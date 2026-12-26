//! QR code generation (PNG & SVG, custom colors, quiet zone, center logo),
//! automatic read-back verification, and multi-QR decoding via `rqrr`.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{EcLevel, ExportFormat, Out, Plan, payload, save_bytes, tr};
use crate::image_edit::{composite_on_white, load_image, parse_hex_color};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{DynamicImage, GrayImage, Luma, Rgba, RgbaImage, imageops};
use qrcode::{Color as QrColor, EcLevel as QrEc, QrCode};
use std::{path::Path, sync::atomic::AtomicBool};

fn to_qr_ec(ec: EcLevel, has_logo: bool) -> QrEc {
    // Center logos cover modules, so automatically raise error correction to H.
    if has_logo {
        return QrEc::H;
    }
    match ec {
        EcLevel::L => QrEc::L,
        EcLevel::M => QrEc::M,
        EcLevel::Q => QrEc::Q,
        EcLevel::H => QrEc::H,
    }
}

fn rel_luminance(rgb: [u8; 4]) -> f64 {
    let ch = |v: u8| {
        let c = v as f64 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * ch(rgb[0]) + 0.7152 * ch(rgb[1]) + 0.0722 * ch(rgb[2])
}

pub fn contrast_ratio(fg: [u8; 4], bg: [u8; 4]) -> f64 {
    let (l1, l2) = (rel_luminance(fg), rel_luminance(bg));
    (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
}

fn hex_string(rgba: [u8; 4]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgba[0], rgba[1], rgba[2])
}

pub fn render_qr(
    data: &str,
    ec: EcLevel,
    fg: [u8; 4],
    bg: [u8; 4],
    margin: u32,
    target_px: u32,
    logo: Option<&RgbaImage>,
    logo_scale: f32,
    en: bool,
) -> Result<(RgbaImage, String), String> {
    if data.is_empty() {
        return Err(tr(en, "Obsah QR kódu je prázdný.", "QR code payload is empty."));
    }
    let code = QrCode::with_error_correction_level(data.as_bytes(), to_qr_ec(ec, logo.is_some()))
        .map_err(|_| tr(en, "Text je pro zvolený QR kód příliš dlouhý.", "Text is too long for this QR code."))?;
    let modules = code.width() as u32;
    let quiet = margin.clamp(1, 16);
    let total_mods = modules + quiet * 2;
    let cell = (target_px.clamp(128, 2048) / total_mods).max(2);
    let side = cell * total_mods;

    let mut img = RgbaImage::from_pixel(side, side, Rgba(bg));
    let mut svg_rects = String::new();
    for my in 0..modules {
        for mx in 0..modules {
            if code[(mx as usize, my as usize)] == QrColor::Dark {
                let px = (mx + quiet) * cell;
                let py = (my + quiet) * cell;
                for dy in 0..cell {
                    for dx in 0..cell {
                        img.put_pixel(px + dx, py + dy, Rgba(fg));
                    }
                }
                svg_rects.push_str(&format!("<rect x=\"{px}\" y=\"{py}\" width=\"{cell}\" height=\"{cell}\"/>"));
            }
        }
    }

    let mut logo_svg = String::new();
    if let Some(logo_img) = logo {
        let ratio = logo_scale.clamp(0.08, 0.28);
        let box_sz = ((modules as f32 * ratio).round() as u32 * cell).max(cell * 3);
        let pad = (cell * 2).min(box_sz / 5);
        let bx = side.saturating_sub(box_sz) / 2;
        let by = side.saturating_sub(box_sz) / 2;
        for y in by.saturating_sub(pad)..(by + box_sz + pad).min(side) {
            for x in bx.saturating_sub(pad)..(bx + box_sz + pad).min(side) {
                img.put_pixel(x, y, Rgba(bg));
            }
        }
        let scaled = imageops::resize(logo_img, box_sz, box_sz, imageops::FilterType::Lanczos3);
        imageops::overlay(&mut img, &scaled, i64::from(bx), i64::from(by));

        let mut png_buf = Vec::new();
        if DynamicImage::ImageRgba8(scaled)
            .write_to(&mut std::io::Cursor::new(&mut png_buf), image::ImageFormat::Png)
            .is_ok()
        {
            logo_svg = format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\"/><image x=\"{bx}\" y=\"{by}\" width=\"{box_sz}\" height=\"{box_sz}\" href=\"data:image/png;base64,{}\"/>",
                bx.saturating_sub(pad),
                by.saturating_sub(pad),
                box_sz + pad * 2,
                box_sz + pad * 2,
                hex_string(bg),
                STANDARD.encode(&png_buf),
            );
        }
    }

    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {side} {side}\" width=\"{side}\" height=\"{side}\" shape-rendering=\"crispEdges\"><rect width=\"{side}\" height=\"{side}\" fill=\"{}\"/><g fill=\"{}\">{svg_rects}</g>{logo_svg}</svg>",
        hex_string(bg),
        hex_string(fg),
    );
    Ok((img, svg))
}

fn scan_luma(gray: &GrayImage) -> Vec<String> {
    let mut prepared = rqrr::PreparedImage::prepare(gray.clone());
    let mut found = Vec::new();
    for grid in prepared.detect_grids() {
        if let Ok((_, content)) = grid.decode() {
            found.push(content);
        }
    }
    found
}

/// Scans one or more QR codes from an image, retrying inverted grayscale if empty.
pub fn scan_image(img: &RgbaImage) -> Vec<String> {
    let rgb = composite_on_white(img);
    let gray = DynamicImage::ImageRgb8(rgb).into_luma8();
    let mut found = scan_luma(&gray);
    if found.is_empty() {
        let inverted = GrayImage::from_fn(gray.width(), gray.height(), |x, y| {
            Luma([255 - gray.get_pixel(x, y)[0]])
        });
        found = scan_luma(&inverted);
    }
    // Upscale tiny screenshots so finder patterns are wide enough for detection.
    if found.is_empty() && gray.width().max(gray.height()) < 300 {
        let big = imageops::resize(&gray, gray.width() * 2, gray.height() * 2, imageops::FilterType::Nearest);
        found = scan_luma(&big);
    }
    found
}

pub fn generate_action(plan: &Plan, output: &Path, save: bool, en: bool) -> Result<Out, String> {
    let data = payload::build_payload(plan, en)?;
    let fg = parse_hex_color(&plan.fg_hex).unwrap_or([0, 0, 0, 255]);
    let bg = parse_hex_color(&plan.bg_hex).unwrap_or([255, 255, 255, 255]);
    let logo = if let Some(p) = &plan.logo_file {
        Some(load_image(p, en)?)
    } else {
        None
    };
    let (img, svg) = render_qr(
        &data,
        plan.ec_level,
        fg,
        bg,
        plan.margin,
        plan.size_px,
        logo.as_ref(),
        plan.logo_scale,
        en,
    )?;

    // Mandatory read-back verification!
    let scanned = scan_image(&img);
    let verified = scanned.iter().any(|s| s == &data);
    let ratio = contrast_ratio(fg, bg);
    let mut note = if verified {
        tr(en, "✓ Ověřeno — kód lze načíst.", "✓ Verified — code scans cleanly.")
    } else {
        tr(en, "⚠ Pozor: kód nešel zpětně přečíst! Zvyš kontrast nebo zmenši logo.", "⚠ Warning: code failed read-back scan! Increase contrast or shrink the logo.")
    };
    if ratio < 3.0 {
        note.push_str(&format!(" ({}: {:.1}:1)", tr(en, "nízký kontrast", "low contrast"), ratio));
    }

    let mut files = Vec::new();
    if save {
        let mut png_bytes = Vec::new();
        DynamicImage::ImageRgba8(img.clone())
            .write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        if matches!(plan.export, ExportFormat::Png | ExportFormat::Both) {
            files.push(save_bytes(&png_bytes, "qr-kod", "png", output)?);
        }
        if matches!(plan.export, ExportFormat::Svg | ExportFormat::Both) {
            files.push(save_bytes(svg.as_bytes(), "qr-kod", "svg", output)?);
        }
    }
    Ok(Out {
        preview: Some(img),
        text: data,
        svg,
        note,
        verified: Some(verified),
        files,
    })
}

pub fn scan_action(plan: &Plan, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber obrázek s QR kódem.", "Select an image containing QR code(s)."))?;
    if cancel.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(tr(en, "Zrušeno.", "Cancelled."));
    }
    let img = load_image(path, en)?;
    let results = scan_image(&img);
    if results.is_empty() {
        return Ok(Out {
            preview: Some(img),
            text: tr(en, "Na obrázku nebyl nalezen žádný čitelný QR kód.", "No readable QR code was found in this image."),
            note: "0".into(),
            verified: Some(false),
            ..Default::default()
        });
    }
    let formatted: Vec<String> = results
        .iter()
        .enumerate()
        .map(|(i, raw)| format!("=== QR #{} ===\n{}", i + 1, payload::describe_payload(raw, en)))
        .collect();
    Ok(Out {
        preview: Some(img),
        text: formatted.join("\n\n"),
        note: format!("{} {}", results.len(), tr(en, "kódů nalezeno", "codes found")),
        verified: Some(true),
        ..Default::default()
    })
}
