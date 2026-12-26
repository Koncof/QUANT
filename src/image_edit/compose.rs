//! Compositing tools: collage grid, horizontal/vertical stitching, contact
//! sheet with filenames, tile splitter, sprite sheet (with JSON coords), and
//! before/after split comparison.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{
    Action, Out, Plan, check_cancel, load_image, parse_hex_color, preview_cap, save_bytes,
    save_rgba, size::contain_pad, size::cover_resize, stem_of, text::draw_text_line, tr,
};
use image::{Rgba, RgbaImage, imageops};
use std::{path::Path, sync::atomic::AtomicBool};

pub fn collage(images: &[RgbaImage], cols: u32, gap: u32, bg: Rgba<u8>) -> RgbaImage {
    let cols = cols.clamp(1, 16).min(images.len().max(1) as u32);
    let rows = (images.len() as u32).div_ceil(cols).max(1);
    let cell_w = images.iter().map(RgbaImage::width).max().unwrap_or(200).clamp(32, 1024);
    let cell_h = images.iter().map(RgbaImage::height).max().unwrap_or(200).clamp(32, 1024);
    let gap = gap.min(128);
    let cw = cols * cell_w + (cols + 1) * gap;
    let ch = rows * cell_h + (rows + 1) * gap;
    let mut canvas = RgbaImage::from_pixel(cw, ch, bg);
    for (idx, img) in images.iter().enumerate() {
        let r = idx as u32 / cols;
        let c = idx as u32 % cols;
        let tile = cover_resize(img, cell_w, cell_h);
        let x = gap + c * (cell_w + gap);
        let y = gap + r * (cell_h + gap);
        imageops::overlay(&mut canvas, &tile, i64::from(x), i64::from(y));
    }
    canvas
}

pub fn stitch_horizontal(images: &[RgbaImage], gap: u32, bg: Rgba<u8>) -> RgbaImage {
    let target_h = images.iter().map(RgbaImage::height).max().unwrap_or(100).clamp(1, 4096);
    let resized: Vec<RgbaImage> = images
        .iter()
        .map(|im| {
            let nw = ((im.width() as f64 * target_h as f64 / im.height().max(1) as f64).round() as u32).max(1);
            imageops::resize(im, nw, target_h, imageops::FilterType::Lanczos3)
        })
        .collect();
    let total_w: u32 = resized
        .iter()
        .map(RgbaImage::width)
        .sum::<u32>()
        .saturating_add(gap.saturating_mul(resized.len().saturating_sub(1) as u32));
    let mut canvas = RgbaImage::from_pixel(total_w.max(1), target_h, bg);
    let mut x = 0u32;
    for im in &resized {
        imageops::overlay(&mut canvas, im, i64::from(x), 0);
        x = x.saturating_add(im.width()).saturating_add(gap);
    }
    canvas
}

pub fn stitch_vertical(images: &[RgbaImage], gap: u32, bg: Rgba<u8>) -> RgbaImage {
    let target_w = images.iter().map(RgbaImage::width).max().unwrap_or(100).clamp(1, 4096);
    let resized: Vec<RgbaImage> = images
        .iter()
        .map(|im| {
            let nh = ((im.height() as f64 * target_w as f64 / im.width().max(1) as f64).round() as u32).max(1);
            imageops::resize(im, target_w, nh, imageops::FilterType::Lanczos3)
        })
        .collect();
    let total_h: u32 = resized
        .iter()
        .map(RgbaImage::height)
        .sum::<u32>()
        .saturating_add(gap.saturating_mul(resized.len().saturating_sub(1) as u32));
    let mut canvas = RgbaImage::from_pixel(target_w, total_h.max(1), bg);
    let mut y = 0u32;
    for im in &resized {
        imageops::overlay(&mut canvas, im, 0, i64::from(y));
        y = y.saturating_add(im.height()).saturating_add(gap);
    }
    canvas
}

pub fn contact_sheet(images: &[(String, RgbaImage)], cols: u32, gap: u32, bg: Rgba<u8>, fg: [u8; 4]) -> RgbaImage {
    let cols = cols.clamp(1, 12).min(images.len().max(1) as u32);
    let rows = (images.len() as u32).div_ceil(cols).max(1);
    let thumb_w = 240u32;
    let thumb_h = 180u32;
    let label_h = 26u32;
    let cell_h = thumb_h + label_h;
    let gap = gap.clamp(4, 64);
    let cw = cols * thumb_w + (cols + 1) * gap;
    let ch = rows * cell_h + (rows + 1) * gap;
    let mut canvas = RgbaImage::from_pixel(cw, ch, bg);
    for (idx, (name, img)) in images.iter().enumerate() {
        let r = idx as u32 / cols;
        let c = idx as u32 % cols;
        let x = gap + c * (thumb_w + gap);
        let y = gap + r * (cell_h + gap);
        let thumb = contain_pad(img, thumb_w, thumb_h, Rgba([0, 0, 0, 60]));
        imageops::overlay(&mut canvas, &thumb, i64::from(x), i64::from(y));
        let short: String = name.chars().take(28).collect();
        draw_text_line(&mut canvas, &short, x as f32 + 4.0, (y + thumb_h + 4) as f32, 14.0, fg, 1.0, None);
    }
    canvas
}

pub fn split_tiles(img: &RgbaImage, cols: u32, rows: u32) -> Vec<(u32, u32, RgbaImage)> {
    let cols = cols.clamp(1, 16).min(img.width().max(1));
    let rows = rows.clamp(1, 16).min(img.height().max(1));
    let (w, h) = img.dimensions();
    let mut out = Vec::with_capacity((cols * rows) as usize);
    for r in 0..rows {
        let y0 = r * h / rows;
        let y1 = (r + 1) * h / rows;
        for c in 0..cols {
            let x0 = c * w / cols;
            let x1 = (c + 1) * w / cols;
            let tile = imageops::crop_imm(img, x0, y0, (x1 - x0).max(1), (y1 - y0).max(1)).to_image();
            out.push((r + 1, c + 1, tile));
        }
    }
    out
}

pub fn sprite_sheet(images: &[(String, RgbaImage)], cols: u32, gap: u32) -> (RgbaImage, String) {
    let cols = cols.clamp(1, 32).min(images.len().max(1) as u32);
    let rows = (images.len() as u32).div_ceil(cols).max(1);
    let cell_w = images.iter().map(|(_, i)| i.width()).max().unwrap_or(64).clamp(1, 1024);
    let cell_h = images.iter().map(|(_, i)| i.height()).max().unwrap_or(64).clamp(1, 1024);
    let gap = gap.min(64);
    let cw = cols * cell_w + gap * cols.saturating_sub(1);
    let ch = rows * cell_h + gap * rows.saturating_sub(1);
    let mut canvas = RgbaImage::from_pixel(cw.max(1), ch.max(1), Rgba([0, 0, 0, 0]));
    let mut frames = Vec::new();
    for (idx, (name, img)) in images.iter().enumerate() {
        let r = idx as u32 / cols;
        let c = idx as u32 % cols;
        let x = c * (cell_w + gap);
        let y = r * (cell_h + gap);
        let ox = x + (cell_w.saturating_sub(img.width().min(cell_w))) / 2;
        let oy = y + (cell_h.saturating_sub(img.height().min(cell_h))) / 2;
        let fit = contain_pad(img, cell_w, cell_h, Rgba([0, 0, 0, 0]));
        imageops::overlay(&mut canvas, &fit, i64::from(x), i64::from(y));
        let _ = (ox, oy);
        frames.push(serde_json::json!({
            "name": name,
            "x": x,
            "y": y,
            "w": cell_w,
            "h": cell_h,
        }));
    }
    let meta = serde_json::to_string_pretty(&serde_json::json!({
        "width": canvas.width(),
        "height": canvas.height(),
        "cellWidth": cell_w,
        "cellHeight": cell_h,
        "gap": gap,
        "frames": frames,
    }))
    .unwrap_or_default();
    (canvas, meta)
}

pub fn compare_before_after(before: &RgbaImage, after: &RgbaImage, split_ratio: f32) -> RgbaImage {
    let w = before.width().max(after.width()).max(1);
    let h = before.height().max(after.height()).max(1);
    let b = contain_pad(before, w, h, Rgba([0, 0, 0, 0]));
    let a = contain_pad(after, w, h, Rgba([0, 0, 0, 0]));
    let cut_x = ((split_ratio.clamp(0.05, 0.95) * w as f32).round() as u32).clamp(1, w.saturating_sub(1).max(1));
    let mut out = RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let p = if x + 1 >= cut_x && x <= cut_x + 1 {
                Rgba([255, 255, 255, 255])
            } else if x < cut_x {
                *b.get_pixel(x, y)
            } else {
                *a.get_pixel(x, y)
            };
            out.put_pixel(x, y, p);
        }
    }
    out
}

pub fn run(plan: &Plan, output: &Path, save: bool, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    if plan.files.is_empty() {
        return Err(tr(en, "Vyber obrázek nebo více obrázků.", "Select one or more images."));
    }
    let bg = Rgba(parse_hex_color(&plan.bg_hex).unwrap_or([24, 26, 32, 255]));
    let fg = parse_hex_color(&plan.color_hex).unwrap_or([255, 255, 255, 255]);
    let mut saved = Vec::new();
    let mut text_out = String::new();

    let result_img = match plan.action {
        Action::SplitTiles => {
            let src = load_image(&plan.files[0], en)?;
            let tiles = split_tiles(&src, plan.cols, plan.rows);
            let stem = stem_of(&plan.files[0]);
            if save {
                for (r, c, tile) in &tiles {
                    check_cancel(cancel, en)?;
                    saved.push(save_rgba(tile, &format!("{stem} - r{r}c{c}"), plan.output_format, output)?);
                }
            }
            text_out = format!("{} {} ({}×{})", tiles.len(), tr(en, "dílků", "tiles"), plan.cols, plan.rows);
            // Preview the first tile or the original grid lines overlaid.
            let mut prev = src;
            let (w, h) = prev.dimensions();
            for c in 1..plan.cols.clamp(1, 16) {
                let x = (c * w / plan.cols.clamp(1, 16)).min(w - 1);
                for y in 0..h {
                    prev.put_pixel(x, y, Rgba([255, 80, 80, 255]));
                }
            }
            for r in 1..plan.rows.clamp(1, 16) {
                let y = (r * h / plan.rows.clamp(1, 16)).min(h - 1);
                for x in 0..w {
                    prev.put_pixel(x, y, Rgba([255, 80, 80, 255]));
                }
            }
            prev
        }
        Action::CompareBeforeAfter => {
            let first = load_image(&plan.files[0], en)?;
            let second_path = plan.second_file.as_ref().or_else(|| plan.files.get(1))
                .ok_or_else(|| tr(en, "Vyber druhý obrázek pro porovnání.", "Select a second image to compare."))?;
            let second = load_image(second_path, en)?;
            let out = compare_before_after(&first, &second, plan.compare_split);
            if save {
                saved.push(save_rgba(&out, "porovnani", plan.output_format, output)?);
            }
            out
        }
        Action::Collage | Action::StitchHorizontal | Action::StitchVertical | Action::ContactSheet | Action::SpriteSheet => {
            let mut loaded = Vec::with_capacity(plan.files.len());
            for p in plan.files.iter().take(64) {
                check_cancel(cancel, en)?;
                let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                loaded.push((name, load_image(p, en)?));
            }
            let imgs: Vec<RgbaImage> = loaded.iter().map(|(_, i)| i.clone()).collect();
            let (out, meta) = match plan.action {
                Action::Collage => (collage(&imgs, plan.cols, plan.gap, bg), String::new()),
                Action::StitchHorizontal => (stitch_horizontal(&imgs, plan.gap, bg), String::new()),
                Action::StitchVertical => (stitch_vertical(&imgs, plan.gap, bg), String::new()),
                Action::ContactSheet => (contact_sheet(&loaded, plan.cols, plan.gap, bg, fg), String::new()),
                _ => sprite_sheet(&loaded, plan.cols, plan.gap),
            };
            text_out = meta;
            if save {
                let stem = match plan.action {
                    Action::Collage => "kolaz",
                    Action::StitchHorizontal => "spojene-vedle",
                    Action::StitchVertical => "spojene-pod",
                    Action::ContactSheet => "arch-nahledu",
                    _ => "sprite-sheet",
                };
                saved.push(save_rgba(&out, stem, plan.output_format, output)?);
                if !text_out.is_empty() {
                    saved.push(save_bytes(text_out.as_bytes(), "sprite-sheet", "json", output)?);
                }
            }
            out
        }
        _ => load_image(&plan.files[0], en)?,
    };
    let note = format!("{}×{} px", result_img.width(), result_img.height());
    Ok(Out {
        preview: Some(preview_cap(&result_img, 900)),
        text: text_out,
        note,
        extension: super::format_ext(plan.output_format),
        files: saved,
    })
}
