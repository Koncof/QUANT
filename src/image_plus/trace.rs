//! Monochrome image-to-SVG tracer using marching-edge contour extraction,
//! Ramer–Douglas–Peucker simplification, and even-odd SVG paths.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Out, Plan, check_cancel, load_rgba, parse_hex, save_bytes, stem_of, tr};
use image::RgbaImage;
use std::{
    collections::HashMap,
    path::Path,
    sync::atomic::AtomicBool,
};

fn luma(p: [u8; 4]) -> f32 {
    if p[3] < 128 {
        255.0
    } else {
        0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32
    }
}

fn perp_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let denom = dx.hypot(dy);
    if denom < 1e-6 {
        (p.0 - a.0).hypot(p.1 - a.1)
    } else {
        ((dy * p.0 - dx * p.1 + b.0 * a.1 - b.1 * a.0).abs()) / denom
    }
}

fn rdp(pts: &[(f32, f32)], eps: f32, out: &mut Vec<(f32, f32)>) {
    if pts.len() <= 2 {
        out.extend_from_slice(pts);
        return;
    }
    let a = pts[0];
    let b = pts[pts.len() - 1];
    let mut best_i = 0usize;
    let mut best_d = -1.0f32;
    for (i, &p) in pts.iter().enumerate().skip(1).take(pts.len() - 2) {
        let d = perp_dist(p, a, b);
        if d > best_d {
            best_d = d;
            best_i = i;
        }
    }
    if best_d > eps {
        let mut left = Vec::new();
        let mut right = Vec::new();
        rdp(&pts[..=best_i], eps, &mut left);
        rdp(&pts[best_i..], eps, &mut right);
        out.extend_from_slice(&left[..left.len().saturating_sub(1)]);
        out.extend_from_slice(&right);
    } else {
        out.push(a);
        out.push(b);
    }
}

fn simplify_closed_loop(loop_pts: &[(i32, i32)], eps: f32) -> Vec<(f32, f32)> {
    if loop_pts.len() < 4 {
        return loop_pts.iter().map(|&(x, y)| (x as f32, y as f32)).collect();
    }
    let mut pts: Vec<(f32, f32)> = loop_pts.iter().map(|&(x, y)| (x as f32, y as f32)).collect();
    pts.push(pts[0]);
    let mid = pts.len() / 2;
    let mut a = Vec::new();
    let mut b = Vec::new();
    rdp(&pts[..=mid], eps, &mut a);
    rdp(&pts[mid..], eps, &mut b);
    a.pop();
    a.extend(b);
    a.pop();
    a
}

/// Traces a foreground binary mask into clean SVG path markup.
pub fn trace_image_to_svg(img: &RgbaImage, threshold: u8, invert: bool, detail: f32, fg: &str, bg: Option<&str>) -> String {
    // Downscale huge images gently so tracing stays fast and SVG remains compact.
    let work = if img.width().max(img.height()) > 1024 {
        let scale = 1024.0 / img.width().max(img.height()) as f32;
        image::imageops::resize(
            img,
            ((img.width() as f32 * scale).round() as u32).max(1),
            ((img.height() as f32 * scale).round() as u32).max(1),
            image::imageops::FilterType::Triangle,
        )
    } else {
        img.clone()
    };
    let w = work.width() as usize;
    let h = work.height() as usize;
    let mut mask = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let v = luma(work.get_pixel(x as u32, y as u32).0);
            let on = v < threshold as f32;
            mask[y * w + x] = if invert { !on } else { on };
        }
    }
    let is_on = |x: i32, y: i32| -> bool {
        x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h && mask[y as usize * w + x as usize]
    };

    // Emit directed boundary edges keeping foreground on the right side (CW outer, CCW holes).
    let mut adj: HashMap<(i32, i32), Vec<(i32, i32)>> = HashMap::new();
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            if !is_on(x, y) {
                continue;
            }
            if !is_on(x, y - 1) {
                adj.entry((x, y)).or_default().push((x + 1, y));
            }
            if !is_on(x + 1, y) {
                adj.entry((x + 1, y)).or_default().push((x + 1, y + 1));
            }
            if !is_on(x, y + 1) {
                adj.entry((x + 1, y + 1)).or_default().push((x, y + 1));
            }
            if !is_on(x - 1, y) {
                adj.entry((x, y + 1)).or_default().push((x, y));
            }
        }
    }

    let eps = 3.5 * 0.08_f32.powf((detail.clamp(0.0, 100.0)) / 100.0);
    let mut loops = Vec::new();
    let mut keys: Vec<(i32, i32)> = adj.keys().copied().collect();
    keys.sort_unstable();
    for start in keys {
        loop {
            let next_opt = adj.get_mut(&start).and_then(Vec::pop);
            let Some(mut cur) = next_opt else { break };
            let mut ring = vec![start];
            let mut guard = 0usize;
            while cur != start && guard < w * h * 4 + 16 {
                ring.push(cur);
                let Some(n) = adj.get_mut(&cur).and_then(Vec::pop) else { break };
                cur = n;
                guard += 1;
            }
            if ring.len() >= 4 {
                loops.push(ring);
            }
        }
    }

    let mut path_data = String::new();
    for ring in &loops {
        let simp = simplify_closed_loop(ring, eps);
        if simp.len() < 3 {
            continue;
        }
        path_data.push_str(&format!("M{:.2} {:.2}", simp[0].0, simp[0].1));
        for &(x, y) in &simp[1..] {
            path_data.push_str(&format!("L{x:.2} {y:.2}"));
        }
        path_data.push('Z');
    }

    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\">\n"
    );
    if let Some(bg_col) = bg {
        svg.push_str(&format!("  <rect width=\"{w}\" height=\"{h}\" fill=\"{bg_col}\"/>\n"));
    }
    if !path_data.is_empty() {
        svg.push_str(&format!("  <path fill=\"{fg}\" fill-rule=\"evenodd\" d=\"{path_data}\"/>\n"));
    }
    svg.push_str("</svg>\n");
    svg
}

pub fn run(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber obrázek.", "Select an image."))?;
    let src = load_rgba(path, en)?;
    check_cancel(cancel, en)?;
    let fg_arr = parse_hex(&plan.fg_hex, [17, 17, 17, 255]);
    let fg_css = format!("#{:02x}{:02x}{:02x}", fg_arr[0], fg_arr[1], fg_arr[2]);
    let bg_css = if plan.transparent_bg {
        None
    } else {
        let b = parse_hex(&plan.bg_hex, [255, 255, 255, 255]);
        Some(format!("#{:02x}{:02x}{:02x}", b[0], b[1], b[2]))
    };
    let svg = trace_image_to_svg(&src, plan.threshold, plan.invert_mask, plan.trace_detail, &fg_css, bg_css.as_deref());
    let saved = save_bytes(svg.as_bytes(), &format!("{} - vektor", stem_of(path)), "svg", output)?;
    // Preview rendered through resvg so user sees exact SVG output.
    let preview = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default())
        .ok()
        .and_then(|tree| {
            let sz = tree.size().to_int_size();
            let scale = (600.0 / sz.width().max(sz.height()).max(1) as f32).min(1.0);
            let pw = ((sz.width() as f32 * scale).round() as u32).max(1);
            let ph = ((sz.height() as f32 * scale).round() as u32).max(1);
            let mut pix = resvg::tiny_skia::Pixmap::new(pw, ph)?;
            resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pix.as_mut());
            image::RgbaImage::from_raw(pw, ph, pix.take())
        });

    Ok(Out {
        text: format!("{} ({} B)", saved.file_name().unwrap_or_default().to_string_lossy(), svg.len()),
        note: format!("SVG {:.1} kB", svg.len() as f32 / 1024.0),
        extension: "svg",
        files: vec![saved],
        preview,
        ..Default::default()
    })
}
