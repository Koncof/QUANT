//! Barcode generators: Code 128, EAN-13, EAN-8 and UPC-A with GS1 check-digit
//! validation/completion, PNG & SVG rendering, and multi-item batch output.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{BarcodeFormat, ExportFormat, Out, Plan, save_bytes, tr};
use crate::image_edit::{parse_hex_color, text::draw_text_line, text::measure_text_width};
use barcoders::sym::{code128::Code128, ean13::EAN13, ean13::UPCA, ean8::EAN8};
use image::{DynamicImage, Rgba, RgbaImage};
use std::{path::Path, sync::atomic::AtomicBool};

/// Computes the GS1 modulo-10 check digit over the payload digits (excluding check digit).
pub fn gs1_check_digit(digits: &str) -> Option<u8> {
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let sum: u32 = digits
        .bytes()
        .rev()
        .enumerate()
        .map(|(i, b)| {
            let d = u32::from(b - b'0');
            if i.is_multiple_of(2) { d * 3 } else { d }
        })
        .sum();
    Some(((10 - (sum % 10)) % 10) as u8)
}

/// Validates input and completes/verifies the check digit for numeric GS1 barcodes.
pub fn normalize_value(fmt: BarcodeFormat, raw: &str, en: bool) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(tr(en, "Zadej text nebo číslo čárového kódu.", "Enter the barcode text or number."));
    }
    match fmt {
        BarcodeFormat::Code128 => {
            if trimmed.len() > 80 {
                return Err(tr(en, "Code 128 podporuje nejvýše 80 znaků.", "Code 128 supports at most 80 characters."));
            }
            if !trimmed.is_ascii() {
                return Err(tr(en, "Code 128 podporuje jen základní znaky ASCII.", "Code 128 supports ASCII characters only."));
            }
            Ok(trimmed.to_owned())
        }
        BarcodeFormat::Ean13 | BarcodeFormat::Ean8 | BarcodeFormat::UpcA => {
            let (name, base_len, full_len) = match fmt {
                BarcodeFormat::Ean13 => ("EAN-13", 12, 13),
                BarcodeFormat::Ean8 => ("EAN-8", 7, 8),
                _ => ("UPC-A", 11, 12),
            };
            if !trimmed.bytes().all(|b| b.is_ascii_digit()) {
                return Err(format!("{name} {}", tr(en, "může obsahovat pouze číslice 0–9.", "holds digits 0–9 only.")));
            }
            if trimmed.len() == base_len {
                let cd = gs1_check_digit(trimmed).unwrap_or(0);
                Ok(format!("{trimmed}{cd}"))
            } else if trimmed.len() == full_len {
                let body = &trimmed[..base_len];
                let got = trimmed.as_bytes()[base_len] - b'0';
                let expected = gs1_check_digit(body).unwrap_or(0);
                if got != expected {
                    return Err(format!(
                        "{name}: {} ({expected} ≠ {got}).",
                        tr(en, "chybná kontrolní číslice", "invalid check digit")
                    ));
                }
                Ok(trimmed.to_owned())
            } else {
                Err(format!(
                    "{name} {} {base_len} {} {full_len} {}.",
                    tr(en, "vyžaduje", "needs"),
                    tr(en, "nebo", "or"),
                    tr(en, "číslic", "digits")
                ))
            }
        }
    }
}

/// Encodes a normalized value into a sequence of `0`/`1` module bars.
pub fn encode_bits(fmt: BarcodeFormat, value: &str, en: bool) -> Result<Vec<u8>, String> {
    let bits = match fmt {
        BarcodeFormat::Code128 => {
            // Prefix `\u{0181}` selects Code Set B in `barcoders`.
            let input = format!("\u{0181}{value}");
            Code128::new(input)
                .map_err(|e| format!("Code 128: {e}"))?
                .encode()
        }
        BarcodeFormat::Ean13 => EAN13::new(value)
            .map_err(|e| format!("EAN-13: {e}"))?
            .encode(),
        BarcodeFormat::Ean8 => EAN8::new(value)
            .map_err(|e| format!("EAN-8: {e}"))?
            .encode(),
        BarcodeFormat::UpcA => UPCA::new(value)
            .map_err(|e| format!("UPC-A: {e}"))?
            .encode(),
    };
    if bits.is_empty() {
        return Err(tr(en, "Nepodařilo se zakódovat čárový kód.", "Could not encode barcode."));
    }
    Ok(bits)
}

pub fn render_barcode(
    fmt: BarcodeFormat,
    raw: &str,
    fg: [u8; 4],
    bg: [u8; 4],
    module_w: u32,
    bar_h: u32,
    show_text: bool,
    en: bool,
) -> Result<(String, RgbaImage, String), String> {
    let val = normalize_value(fmt, raw, en)?;
    let bits = encode_bits(fmt, &val, en)?;
    let mw = module_w.clamp(1, 10);
    let bh = bar_h.clamp(30, 400);
    let quiet = 10 * mw;
    let bars_w = bits.len() as u32 * mw;
    let total_w = bars_w + quiet * 2;
    let font_sz = (mw as f32 * 8.0).clamp(14.0, 28.0);
    let text_h = if show_text { (font_sz * 1.4).ceil() as u32 } else { 0 };
    let pad_y = 12u32;
    let total_h = bh + pad_y * 2 + text_h;

    let mut img = RgbaImage::from_pixel(total_w, total_h, Rgba(bg));
    let mut svg_rects = String::new();
    let mut x = 0usize;
    while x < bits.len() {
        if bits[x] == 1 {
            let start = x;
            while x < bits.len() && bits[x] == 1 {
                x += 1;
            }
            let rx = quiet + start as u32 * mw;
            let rw = (x - start) as u32 * mw;
            for py in pad_y..(pad_y + bh) {
                for px in rx..(rx + rw) {
                    img.put_pixel(px, py, Rgba(fg));
                }
            }
            svg_rects.push_str(&format!("<rect x=\"{rx}\" y=\"{pad_y}\" width=\"{rw}\" height=\"{bh}\"/>"));
        } else {
            x += 1;
        }
    }

    let mut svg_text = String::new();
    let hex = |c: [u8; 4]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    if show_text {
        let fonts = eframe::egui::FontDefinitions::default();
        let tw = fonts
            .font_data
            .get("Ubuntu-Light")
            .and_then(|d| ab_glyph::FontArc::try_from_vec(d.font.to_vec()).ok())
            .map(|f| measure_text_width(&f, &val, font_sz))
            .unwrap_or(val.len() as f32 * font_sz * 0.55);
        let tx = ((total_w as f32 - tw) / 2.0).max(4.0);
        let ty = (pad_y + bh + 4) as f32;
        draw_text_line(&mut img, &val, tx, ty, font_sz, fg, 1.0, None);
        let esc = val.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        svg_text = format!(
            "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"monospace\" font-size=\"{font_sz:.0}\" fill=\"{}\">{esc}</text>",
            total_w as f32 / 2.0,
            pad_y as f32 + bh as f32 + font_sz + 2.0,
            hex(fg),
        );
    }
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {total_w} {total_h}\" width=\"{total_w}\" height=\"{total_h}\" shape-rendering=\"crispEdges\"><rect width=\"{total_w}\" height=\"{total_h}\" fill=\"{}\"/><g fill=\"{}\">{svg_rects}</g>{svg_text}</svg>",
        hex(bg),
        hex(fg),
    );
    Ok((val, img, svg))
}

pub fn run(plan: &Plan, output: &Path, save: bool, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let fg = parse_hex_color(&plan.fg_hex).unwrap_or([0, 0, 0, 255]);
    let bg = parse_hex_color(&plan.bg_hex).unwrap_or([255, 255, 255, 255]);
    let items: Vec<&str> = plan
        .barcode_list
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if items.is_empty() {
        return Err(tr(en, "Zadej jeden nebo více kódů (každý na nový řádek).", "Enter one or more codes (one per line)."));
    }
    if items.len() > 200 {
        return Err(tr(en, "Najednou lze vytvořit nejvýše 200 kódů.", "At most 200 barcodes can be generated at once."));
    }
    let mut files = Vec::new();
    let mut preview = None;
    let mut first_svg = String::new();
    let mut report = Vec::with_capacity(items.len());
    for raw in &items {
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(tr(en, "Zrušeno.", "Cancelled."));
        }
        let (norm, img, svg) = render_barcode(
            plan.barcode_format,
            raw,
            fg,
            bg,
            plan.bar_module_w,
            plan.bar_height,
            plan.bar_show_text,
            en,
        )?;
        report.push(norm.clone());
        if save {
            if matches!(plan.export, ExportFormat::Png | ExportFormat::Both) {
                let mut png_bytes = Vec::new();
                DynamicImage::ImageRgba8(img.clone())
                    .write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
                    .map_err(|e| e.to_string())?;
                files.push(save_bytes(&png_bytes, &format!("barcode-{norm}"), "png", output)?);
            }
            if matches!(plan.export, ExportFormat::Svg | ExportFormat::Both) {
                files.push(save_bytes(svg.as_bytes(), &format!("barcode-{norm}"), "svg", output)?);
            }
        }
        if preview.is_none() {
            preview = Some(img);
            first_svg = svg;
        }
    }
    Ok(Out {
        preview,
        text: report.join("\n"),
        svg: first_svg,
        note: format!("{} {}", report.len(), tr(en, "kódů", "codes")),
        files,
        ..Default::default()
    })
}
