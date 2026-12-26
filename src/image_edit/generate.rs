//! Image generators and converters: solid/gradient/pattern/placeholder canvas,
//! SVG -> PNG (via resvg), Image <-> Base64 data URI, and Image -> ASCII/blocks.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{
    Action, AsciiRamp, CanvasKind, Out, OutputFormat, Plan, check_cancel,
    load_image, parse_hex_color, preview_cap, save_bytes, save_rgba, stem_of,
    tr,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{Rgba, RgbaImage, imageops};
use std::{fs, path::Path, sync::atomic::AtomicBool};

pub fn render_canvas(plan: &Plan) -> RgbaImage {
    let w = plan.width.clamp(16, 4096);
    let h = plan.height.clamp(16, 4096);
    let c1 = parse_hex_color(&plan.bg_hex).unwrap_or([30, 36, 48, 255]);
    let c2 = parse_hex_color(&plan.color2_hex).unwrap_or([47, 129, 247, 255]);
    let mut img = RgbaImage::from_pixel(w, h, Rgba(c1));

    match plan.canvas_kind {
        CanvasKind::Solid => {}
        CanvasKind::LinearGradient => {
            let rad = plan.angle_deg.to_radians();
            let (dx, dy) = (rad.cos(), rad.sin());
            let half_w = w as f32 / 2.0;
            let half_h = h as f32 / 2.0;
            let span = (half_w * dx.abs() + half_h * dy.abs()).max(1.0);
            for (x, y, p) in img.enumerate_pixels_mut() {
                let proj = (x as f32 - half_w) * dx + (y as f32 - half_h) * dy;
                let t = ((proj / span) * 0.5 + 0.5).clamp(0.0, 1.0);
                for ch in 0..4 {
                    p[ch] = (c1[ch] as f32 * (1.0 - t) + c2[ch] as f32 * t).round() as u8;
                }
            }
        }
        CanvasKind::RadialGradient => {
            let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
            let max_r = cx.hypot(cy).max(1.0);
            for (x, y, p) in img.enumerate_pixels_mut() {
                let t = ((x as f32 - cx).hypot(y as f32 - cy) / max_r).clamp(0.0, 1.0);
                for ch in 0..4 {
                    p[ch] = (c2[ch] as f32 * (1.0 - t) + c1[ch] as f32 * t).round() as u8;
                }
            }
        }
        CanvasKind::Checkerboard => {
            let cell = plan.gap.clamp(8, 256);
            for (x, y, p) in img.enumerate_pixels_mut() {
                if ((x / cell) + (y / cell)).is_multiple_of(2) {
                    p.0 = c2;
                }
            }
        }
        CanvasKind::Dots => {
            let step = plan.gap.clamp(12, 200);
            let r = (step as f32 * 0.22).max(2.0);
            for (x, y, p) in img.enumerate_pixels_mut() {
                let lx = (x % step) as f32 + 0.5 - step as f32 / 2.0;
                let ly = (y % step) as f32 + 0.5 - step as f32 / 2.0;
                if lx.hypot(ly) <= r {
                    p.0 = c2;
                }
            }
        }
        CanvasKind::Stripes => {
            let step = plan.gap.clamp(8, 200);
            for (x, y, p) in img.enumerate_pixels_mut() {
                if ((x + y) / step).is_multiple_of(2) {
                    p.0 = c2;
                }
            }
        }
        CanvasKind::Grid => {
            let step = plan.gap.clamp(12, 200);
            for (x, y, p) in img.enumerate_pixels_mut() {
                if x % step == 0 || y % step == 0 {
                    p.0 = c2;
                }
            }
        }
    }
    img
}

pub fn render_svg(svg_data: &[u8], target_w: u32, target_h: u32, en: bool) -> Result<RgbaImage, String> {
    if svg_data.is_empty() {
        return Err(tr(en, "Vlož SVG kód nebo vyber soubor .svg.", "Paste SVG markup or pick an .svg file."));
    }
    let opts = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(svg_data, &opts)
        .map_err(|e| format!("{}: {e}", tr(en, "Neplatné SVG", "Invalid SVG")))?;
    let size = tree.size();
    let (w, h) = if target_w > 0 && target_h > 0 {
        (target_w.clamp(16, 4096), target_h.clamp(16, 4096))
    } else {
        (size.width().ceil().clamp(16.0, 4096.0) as u32, size.height().ceil().clamp(16.0, 4096.0) as u32)
    };
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)
        .ok_or_else(|| tr(en, "Nelze vytvořit plátno pro SVG.", "Cannot allocate SVG canvas."))?;
    let sx = w as f32 / size.width().max(1.0);
    let sy = h as f32 / size.height().max(1.0);
    let scale = sx.min(sy);
    let tx = (w as f32 - size.width() * scale) / 2.0;
    let ty = (h as f32 - size.height() * scale) / 2.0;
    let transform = resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(tx, ty);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    // tiny-skia uses premultiplied RGBA; un-premultiply so PNG keeps exact RGB colors.
    let mut rgba = RgbaImage::new(w, h);
    for (dst, chunk) in rgba.pixels_mut().zip(pixmap.data().chunks_exact(4)) {
        let a = chunk[3];
        if a == 0 {
            dst.0 = [0, 0, 0, 0];
        } else if a == 255 {
            dst.0 = [chunk[0], chunk[1], chunk[2], 255];
        } else {
            let af = a as f32 / 255.0;
            dst.0 = [
                (chunk[0] as f32 / af).round().clamp(0.0, 255.0) as u8,
                (chunk[1] as f32 / af).round().clamp(0.0, 255.0) as u8,
                (chunk[2] as f32 / af).round().clamp(0.0, 255.0) as u8,
                a,
            ];
        }
    }
    Ok(rgba)
}

pub fn image_to_ascii(img: &RgbaImage, columns: u32, ramp: AsciiRamp) -> String {
    let chars: Vec<char> = match ramp {
        AsciiRamp::Ascii => " .:-=+*#%@".chars().collect(),
        AsciiRamp::Blocks => " ░▒▓█".chars().collect(),
    };
    let (w, h) = img.dimensions();
    let cols = columns.clamp(12, 240).min(w.max(1));
    let rows = (((h as f32 / w.max(1) as f32) * cols as f32 * 0.5).round() as u32).clamp(1, 200);
    let sampled = imageops::resize(img, cols, rows, imageops::FilterType::Triangle);
    let mut lines = Vec::with_capacity(rows as usize);
    let max_idx = (chars.len() - 1) as f32;
    for y in 0..rows {
        let mut line = String::with_capacity(cols as usize);
        for x in 0..cols {
            let p = sampled.get_pixel(x, y);
            let a = p[3] as f32 / 255.0;
            let luma = (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32) / 255.0;
            let dark = luma * a;
            let idx = (dark * max_idx).round().clamp(0.0, max_idx) as usize;
            line.push(chars[idx]);
        }
        lines.push(line);
    }
    lines.join("\n")
}

pub fn decode_base64_image(raw: &str, en: bool) -> Result<(Vec<u8>, &'static str, RgbaImage), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(tr(en, "Vlož Base64 řetězec obrázku.", "Paste a Base64 image string."));
    }
    let body = if let Some((_, after)) = trimmed.split_once("base64,") {
        after
    } else {
        trimmed
    };
    let compact: String = body.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = STANDARD
        .decode(compact)
        .map_err(|_| tr(en, "Neplatný Base64 řetězec.", "Invalid Base64 string."))?;
    let img = image::load_from_memory(&bytes)
        .map_err(|_| tr(en, "Data v Base64 nejsou platný obrázek.", "The Base64 data is not a valid image."))?
        .into_rgba8();
    let ext = if bytes.starts_with(b"\x89PNG") {
        "png"
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "jpg"
    } else if bytes.starts_with(b"RIFF") {
        "webp"
    } else if bytes.starts_with(b"GIF8") {
        "gif"
    } else {
        "png"
    };
    Ok((bytes, ext, img))
}

pub fn run(plan: &Plan, output: &Path, save: bool, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    check_cancel(cancel, en)?;
    match plan.action {
        Action::GenerateCanvas => {
            let img = render_canvas(plan);
            let mut saved = Vec::new();
            if save {
                saved.push(save_rgba(&img, "pozadi", plan.output_format, output)?);
            }
            Ok(Out {
                preview: Some(preview_cap(&img, 900)),
                note: format!("{}×{} px", img.width(), img.height()),
                extension: super::format_ext(plan.output_format),
                files: saved,
                ..Default::default()
            })
        }
        Action::SvgToPng => {
            let data = if let Some(path) = plan.files.first() {
                fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?
            } else {
                plan.text.as_bytes().to_vec()
            };
            let img = render_svg(&data, plan.width, plan.height, en)?;
            let mut saved = Vec::new();
            if save {
                let stem = plan.files.first().map(|p| stem_of(p)).unwrap_or_else(|| "svg".into());
                saved.push(save_rgba(&img, &stem, OutputFormat::Png, output)?);
            }
            Ok(Out {
                preview: Some(preview_cap(&img, 900)),
                note: format!("{}×{} px", img.width(), img.height()),
                extension: "png",
                files: saved,
                ..Default::default()
            })
        }
        Action::ImageToBase64 => {
            let path = plan.files.first().ok_or_else(|| tr(en, "Vyber obrázek.", "Select an image."))?;
            let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            if bytes.len() > 20_000_000 {
                return Err(tr(en, "Soubor je větší než 20 MB.", "File is larger than 20 MB."));
            }
            let mime = match path.extension().and_then(|s| s.to_str()).map(str::to_ascii_lowercase).as_deref() {
                Some("jpg" | "jpeg") => "image/jpeg",
                Some("webp") => "image/webp",
                Some("gif") => "image/gif",
                Some("bmp") => "image/bmp",
                Some("svg") => "image/svg+xml",
                _ => "image/png",
            };
            let uri = format!("data:{mime};base64,{}", STANDARD.encode(&bytes));
            let preview = load_image(path, en).ok().map(|i| preview_cap(&i, 480));
            let note = format!("{} B → {} chars", bytes.len(), uri.len());
            let mut saved = Vec::new();
            if save {
                saved.push(save_bytes(uri.as_bytes(), &format!("{} - base64", stem_of(path)), "txt", output)?);
            }
            Ok(Out { preview, text: uri, note, extension: "txt", files: saved })
        }
        Action::Base64ToImage => {
            let (bytes, ext, img) = decode_base64_image(&plan.text, en)?;
            let mut saved = Vec::new();
            if save {
                saved.push(save_bytes(&bytes, "obrazek-z-base64", ext, output)?);
            }
            Ok(Out {
                preview: Some(preview_cap(&img, 900)),
                note: format!("{}×{} px ({ext})", img.width(), img.height()),
                extension: ext,
                files: saved,
                ..Default::default()
            })
        }
        Action::ImageToAscii => {
            let path = plan.files.first().ok_or_else(|| tr(en, "Vyber obrázek.", "Select an image."))?;
            let img = load_image(path, en)?;
            let art = image_to_ascii(&img, plan.ascii_cols, plan.ascii_ramp);
            let mut saved = Vec::new();
            if save {
                saved.push(save_bytes(art.as_bytes(), &format!("{} - ascii", stem_of(path)), "txt", output)?);
            }
            Ok(Out {
                preview: Some(preview_cap(&img, 420)),
                text: art.clone(),
                note: format!("{} lines", art.lines().count()),
                extension: "txt",
                files: saved,
            })
        }
        _ => Err(tr(en, "Neznámá akce.", "Unknown action.")),
    }
}
