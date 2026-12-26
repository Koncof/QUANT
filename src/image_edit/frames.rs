//! Device and window frames: macOS window, Windows window, browser mockup,
//! phone mockup, laptop mockup, Polaroid frame, solid border, and rounded
//! corners with anti-aliased alpha transparency.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{
    FrameKind, Out, Plan, check_cancel, load_image, parse_hex_color, preview_cap, save_rgba,
    stem_of, text::draw_text_line, text::measure_text_width, tr,
};
use image::{Rgba, RgbaImage, imageops};
use std::{path::Path, sync::atomic::AtomicBool};

fn fill_round_rect(canvas: &mut RgbaImage, x: i32, y: i32, w: u32, h: u32, radius: f32, color: Rgba<u8>) {
    let r = radius.min(w as f32 / 2.0).min(h as f32 / 2.0).max(0.0);
    let (cw, ch) = (canvas.width() as i32, canvas.height() as i32);
    for dy in 0..h as i32 {
        let py = y + dy;
        if py < 0 || py >= ch { continue; }
        for dx in 0..w as i32 {
            let px = x + dx;
            if px < 0 || px >= cw { continue; }
            let fx = dx as f32 + 0.5;
            let fy = dy as f32 + 0.5;
            let cx = if fx < r { r } else if fx > w as f32 - r { w as f32 - r } else { fx };
            let cy = if fy < r { r } else if fy > h as f32 - r { h as f32 - r } else { fy };
            let dist = (fx - cx).hypot(fy - cy);
            let cov = (r + 0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.01 {
                let dst = canvas.get_pixel_mut(px as u32, py as u32);
                let sa = (color[3] as f32 / 255.0) * cov;
                let da = dst[3] as f32 / 255.0;
                let oa = sa + da * (1.0 - sa);
                if oa > 0.001 {
                    for c in 0..3 {
                        dst[c] = ((color[c] as f32 * sa + dst[c] as f32 * da * (1.0 - sa)) / oa).round() as u8;
                    }
                    dst[3] = (oa * 255.0).round() as u8;
                }
            }
        }
    }
}

fn fill_circle(canvas: &mut RgbaImage, cx: f32, cy: f32, r: f32, color: Rgba<u8>) {
    let x0 = (cx - r - 1.0).floor() as i32;
    let x1 = (cx + r + 1.0).ceil() as i32;
    let y0 = (cy - r - 1.0).floor() as i32;
    let y1 = (cy + r + 1.0).ceil() as i32;
    for py in y0..=y1 {
        if py < 0 || py >= canvas.height() as i32 { continue; }
        for px in x0..=x1 {
            if px < 0 || px >= canvas.width() as i32 { continue; }
            let d = (px as f32 + 0.5 - cx).hypot(py as f32 + 0.5 - cy);
            let cov = (r + 0.5 - d).clamp(0.0, 1.0);
            if cov > 0.01 {
                let dst = canvas.get_pixel_mut(px as u32, py as u32);
                let sa = (color[3] as f32 / 255.0) * cov;
                let da = dst[3] as f32 / 255.0;
                let oa = sa + da * (1.0 - sa);
                if oa > 0.001 {
                    for c in 0..3 {
                        dst[c] = ((color[c] as f32 * sa + dst[c] as f32 * da * (1.0 - sa)) / oa).round() as u8;
                    }
                    dst[3] = (oa * 255.0).round() as u8;
                }
            }
        }
    }
}

pub fn round_corners(img: &RgbaImage, radius: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    let r = (radius as f32).min(w.min(h) as f32 / 2.0);
    let mut out = img.clone();
    for (x, y, p) in out.enumerate_pixels_mut() {
        let fx = x as f32 + 0.5;
        let fy = y as f32 + 0.5;
        let cx = if fx < r { r } else if fx > w as f32 - r { w as f32 - r } else { fx };
        let cy = if fy < r { r } else if fy > h as f32 - r { h as f32 - r } else { fy };
        let dist = (fx - cx).hypot(fy - cy);
        let cov = (r + 0.5 - dist).clamp(0.0, 1.0);
        p[3] = (p[3] as f32 * cov).round() as u8;
    }
    out
}

pub fn apply_frame(img: &RgbaImage, plan: &Plan) -> RgbaImage {
    let pad = plan.frame_padding.min(240);
    let bg = Rgba(parse_hex_color(&plan.bg_hex).unwrap_or([36, 42, 54, 255]));
    let (w, h) = img.dimensions();
    let title = plan.frame_title.trim();
    let (chrome, bar_fg) = if plan.frame_dark {
        (Rgba([32, 34, 40, 255]), [230, 232, 238, 255])
    } else {
        (Rgba([238, 240, 244, 255]), [40, 44, 52, 255])
    };
    let field_bg = if plan.frame_dark {
        Rgba([22, 24, 28, 255])
    } else {
        Rgba([255, 255, 255, 255])
    };

    match plan.frame_kind {
        FrameKind::RoundedCorners => round_corners(img, plan.corner_radius),
        FrameKind::Border => {
            let border = pad.max(4);
            let mut canvas = RgbaImage::from_pixel(w + border * 2, h + border * 2, bg);
            imageops::overlay(&mut canvas, img, i64::from(border), i64::from(border));
            canvas
        }
        FrameKind::Polaroid => {
            let side = (w.min(h) / 14).max(18);
            let bottom = side * 3;
            let paper = Rgba([250, 248, 243, 255]);
            let mut canvas = RgbaImage::from_pixel(w + side * 2, h + side + bottom, paper);
            imageops::overlay(&mut canvas, img, i64::from(side), i64::from(side));
            if !title.is_empty() {
                let font_size = (bottom as f32 * 0.34).clamp(14.0, 48.0);
                draw_text_line(
                    &mut canvas,
                    title,
                    side as f32 + 6.0,
                    (h + side + bottom / 3) as f32,
                    font_size,
                    [45, 42, 38, 255],
                    1.0,
                    None,
                );
            }
            canvas
        }
        FrameKind::MacWindow | FrameKind::WindowsWindow | FrameKind::Browser => {
            let bar_h = match plan.frame_kind {
                FrameKind::Browser => 46,
                _ => 38,
            };
            let cw = w + pad * 2;
            let ch = h + bar_h + pad * 2;
            let mut canvas = RgbaImage::from_pixel(cw, ch, bg);
            // Soft outer shadow rectangle.
            fill_round_rect(&mut canvas, pad as i32 + 2, pad as i32 + 6, w, h + bar_h, 12.0, Rgba([0, 0, 0, 80]));
            fill_round_rect(&mut canvas, pad as i32, pad as i32, w, h + bar_h, 12.0, chrome);
            imageops::overlay(&mut canvas, img, i64::from(pad), i64::from(pad + bar_h));
            match plan.frame_kind {
                FrameKind::MacWindow => {
                    let cy = pad as f32 + bar_h as f32 / 2.0;
                    for (i, col) in [[255, 95, 87, 255], [254, 188, 46, 255], [40, 200, 64, 255]].iter().enumerate() {
                        fill_circle(&mut canvas, pad as f32 + 20.0 + i as f32 * 20.0, cy, 6.0, Rgba(*col));
                    }
                    if !title.is_empty() {
                        draw_text_line(&mut canvas, title, pad as f32 + 88.0, pad as f32 + 11.0, 15.0, bar_fg, 0.9, None);
                    }
                }
                FrameKind::WindowsWindow => {
                    if !title.is_empty() {
                        draw_text_line(&mut canvas, title, pad as f32 + 14.0, pad as f32 + 11.0, 15.0, bar_fg, 0.95, None);
                    }
                    // Minimize, maximize, close glyphs on right.
                    let rx = (pad + w) as i32;
                    let cy = pad as i32 + bar_h as i32 / 2;
                    let line_col = Rgba(bar_fg);
                    for x in (rx - 102)..(rx - 90) {
                        if x >= 0 && (x as u32) < cw && cy >= 0 && (cy as u32) < ch {
                            canvas.put_pixel(x as u32, cy as u32, line_col);
                        }
                    }
                    for d in 0..10 {
                        for &(x, y) in &[(rx - 64 + d, cy - 5), (rx - 64 + d, cy + 5), (rx - 64, cy - 5 + d), (rx - 54, cy - 5 + d)] {
                            if x >= 0 && y >= 0 && (x as u32) < cw && (y as u32) < ch {
                                canvas.put_pixel(x as u32, y as u32, line_col);
                            }
                        }
                    }
                    for d in -5..=5 {
                        for &(x, y) in &[(rx - 22 + d, cy + d), (rx - 22 + d, cy - d)] {
                            if x >= 0 && y >= 0 && (x as u32) < cw && (y as u32) < ch {
                                canvas.put_pixel(x as u32, y as u32, line_col);
                            }
                        }
                    }
                }
                FrameKind::Browser => {
                    let cy = pad as f32 + bar_h as f32 / 2.0;
                    for (i, col) in [[255, 95, 87, 255], [254, 188, 46, 255], [40, 200, 64, 255]].iter().enumerate() {
                        fill_circle(&mut canvas, pad as f32 + 20.0 + i as f32 * 20.0, cy, 5.5, Rgba(*col));
                    }
                    let addr_w = w.saturating_sub(140).max(40);
                    let addr_x = pad + 88;
                    fill_round_rect(&mut canvas, addr_x as i32, pad as i32 + 9, addr_w, 28, 7.0, field_bg);
                    let addr = if title.is_empty() { "https://example.com" } else { title };
                    draw_text_line(&mut canvas, addr, addr_x as f32 + 12.0, pad as f32 + 15.0, 14.0, bar_fg, 0.85, None);
                }
                _ => {}
            }
            canvas
        }
        FrameKind::Phone => {
            let bezel = (w.min(h) / 22).max(14);
            let body_w = w + bezel * 2;
            let body_h = h + bezel * 2;
            let cw = body_w + pad * 2;
            let ch = body_h + pad * 2;
            let mut canvas = RgbaImage::from_pixel(cw, ch, bg);
            let radius = (bezel as f32 * 2.2).max(28.0);
            fill_round_rect(&mut canvas, pad as i32 + 4, pad as i32 + 8, body_w, body_h, radius, Rgba([0, 0, 0, 90]));
            fill_round_rect(&mut canvas, pad as i32, pad as i32, body_w, body_h, radius, Rgba([22, 24, 28, 255]));
            // Side buttons.
            fill_round_rect(&mut canvas, pad as i32 - 3, pad as i32 + body_h as i32 / 4, 4, 46, 2.0, Rgba([58, 62, 70, 255]));
            fill_round_rect(&mut canvas, (pad + body_w) as i32 - 1, pad as i32 + body_h as i32 / 3, 4, 62, 2.0, Rgba([58, 62, 70, 255]));
            let screen = round_corners(img, (bezel as f32 * 1.3) as u32);
            imageops::overlay(&mut canvas, &screen, i64::from(pad + bezel), i64::from(pad + bezel));
            // Camera island dot at top center.
            fill_round_rect(
                &mut canvas,
                (pad + body_w / 2) as i32 - 32,
                (pad + bezel) as i32 + 8,
                64,
                16,
                8.0,
                Rgba([14, 15, 18, 255]),
            );
            canvas
        }
        FrameKind::Laptop => {
            let bezel = (w / 32).max(16);
            let lid_w = w + bezel * 2;
            let lid_h = h + bezel * 2 + 6;
            let base_w = lid_w + lid_w / 7;
            let base_h = (lid_h / 16).max(20);
            let cw = base_w + pad * 2;
            let ch = lid_h + base_h + pad * 2;
            let mut canvas = RgbaImage::from_pixel(cw, ch, bg);
            let lid_x = pad + (base_w - lid_w) / 2;
            fill_round_rect(&mut canvas, lid_x as i32, pad as i32, lid_w, lid_h, 16.0, Rgba([26, 28, 34, 255]));
            imageops::overlay(&mut canvas, img, i64::from(lid_x + bezel), i64::from(pad + bezel + 6));
            fill_circle(&mut canvas, (lid_x + lid_w / 2) as f32, (pad + bezel / 2 + 2) as f32, 3.5, Rgba([72, 78, 92, 255]));
            fill_round_rect(&mut canvas, pad as i32, (pad + lid_h - 4) as i32, base_w, base_h, 8.0, Rgba([164, 170, 180, 255]));
            fill_round_rect(&mut canvas, (pad + base_w / 2 - base_w / 10) as i32, (pad + lid_h - 4) as i32, base_w / 5, base_h / 3, 4.0, Rgba([115, 120, 130, 255]));
            canvas
        }
    }
}

pub fn run(plan: &Plan, output: &Path, save: bool, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let _ = measure_text_width;
    if plan.files.is_empty() {
        return Err(tr(en, "Vyber obrázek.", "Select an image."));
    }
    let slice: &[std::path::PathBuf] = if save { &plan.files } else { &plan.files[..1] };
    let mut saved = Vec::new();
    let mut preview = None;
    let mut note = String::new();
    for path in slice {
        check_cancel(cancel, en)?;
        let src = load_image(path, en)?;
        let out = apply_frame(&src, plan);
        note = format!("{}×{} px", out.width(), out.height());
        if save {
            saved.push(save_rgba(&out, &format!("{} - frame", stem_of(path)), plan.output_format, output)?);
        }
        if preview.is_none() {
            preview = Some(preview_cap(&out, 900));
        }
    }
    Ok(Out {
        preview,
        note,
        extension: super::format_ext(plan.output_format),
        files: saved,
        ..Default::default()
    })
}
