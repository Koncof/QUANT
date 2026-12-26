//! Text overlay with full Czech diacritics (via embedded Ubuntu font), caption
//! bars, text and logo watermarks (single or tiled), and meme generator.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{
    Blend,
    Action, Out, Plan, TextPos, check_cancel, load_image, parse_hex_color, preview_cap, save_rgba,
    stem_of, tr,
};
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use image::{Rgba, RgbaImage, imageops};
use std::{path::Path, sync::{LazyLock, atomic::AtomicBool}};

static FONT: LazyLock<Option<FontArc>> = LazyLock::new(|| {
    let fonts = eframe::egui::FontDefinitions::default();
    let data = fonts.font_data.get("Ubuntu-Light")?;
    FontArc::try_from_vec(data.font.to_vec()).ok()
});

fn blend_pixel(dst: &mut Rgba<u8>, src: [u8; 4], alpha_mul: f32) {
    let sa = (src[3] as f32 / 255.0) * alpha_mul.clamp(0.0, 1.0);
    if sa <= 0.001 {
        return;
    }
    let da = dst[3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.0001 {
        return;
    }
    for c in 0..3 {
        let num = src[c] as f32 * sa + dst[c] as f32 * da * (1.0 - sa);
        dst[c] = (num / out_a).round().clamp(0.0, 255.0) as u8;
    }
    dst[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

pub fn measure_text_width(font: &FontArc, text: &str, px_size: f32) -> f32 {
    let scaled = font.as_scaled(PxScale::from(px_size));
    let mut width = 0.0;
    let mut prev = None;
    for ch in text.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            width += scaled.kern(p, gid);
        }
        width += scaled.h_advance(gid);
        prev = Some(gid);
    }
    width
}

pub fn wrap_lines(font: &FontArc, text: &str, px_size: f32, max_width: f32) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.split('\n') {
        let trimmed = para.trim();
        if trimmed.is_empty() {
            out.push(String::new());
            continue;
        }
        let mut line = String::new();
        for word in trimmed.split_whitespace() {
            let candidate = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if !line.is_empty() && measure_text_width(font, &candidate, px_size) > max_width {
                out.push(std::mem::take(&mut line));
                line = word.to_owned();
            } else {
                line = candidate;
            }
        }
        if !line.is_empty() {
            out.push(line);
        }
    }
    out
}

/// Draws a single line of text with optional dark outline for legibility.
pub fn draw_text_line(
    canvas: &mut RgbaImage,
    text: &str,
    x: f32,
    y: f32,
    px_size: f32,
    color: [u8; 4],
    opacity: f32,
    outline: Option<([u8; 4], i32)>,
) {
    let Some(font) = FONT.as_ref() else {
        return;
    };
    let scaled = font.as_scaled(PxScale::from(px_size.max(6.0)));
    let baseline_y = y + scaled.ascent();
    let (cw, ch) = canvas.dimensions();

    if let Some((out_col, stroke)) = outline {
        for oy in -stroke..=stroke {
            for ox in -stroke..=stroke {
                if ox * ox + oy * oy <= stroke * stroke {
                    draw_glyphs(canvas, &scaled, text, x + ox as f32, baseline_y + oy as f32, cw, ch, out_col, opacity);
                }
            }
        }
    }
    draw_glyphs(canvas, &scaled, text, x, baseline_y, cw, ch, color, opacity);
}

#[allow(clippy::too_many_arguments)]
fn draw_glyphs(
    canvas: &mut RgbaImage,
    scaled: &ab_glyph::PxScaleFont<&FontArc>,
    text: &str,
    start_x: f32,
    baseline_y: f32,
    cw: u32,
    ch: u32,
    color: [u8; 4],
    opacity: f32,
) {
    let mut pen_x = start_x;
    let mut prev = None;
    for ch_val in text.chars() {
        let gid = scaled.glyph_id(ch_val);
        if let Some(p) = prev {
            pen_x += scaled.kern(p, gid);
        }
        let glyph = gid.with_scale_and_position(scaled.scale(), ab_glyph::point(pen_x, baseline_y));
        if let Some(outlined) = scaled.font().outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                if px >= 0 && py >= 0 && (px as u32) < cw && (py as u32) < ch {
                    blend_pixel(canvas.get_pixel_mut(px as u32, py as u32), color, cov * opacity);
                }
            });
        }
        pen_x += scaled.h_advance(gid);
        prev = Some(gid);
    }
}

fn anchor_xy(img_w: u32, img_h: u32, box_w: f32, box_h: f32, pos: TextPos, margin: f32) -> (f32, f32) {
    let w = img_w as f32;
    let h = img_h as f32;
    match pos {
        TextPos::TopLeft => (margin, margin),
        TextPos::TopCenter => ((w - box_w) / 2.0, margin),
        TextPos::TopRight => (w - box_w - margin, margin),
        TextPos::Center => ((w - box_w) / 2.0, (h - box_h) / 2.0),
        TextPos::BottomLeft => (margin, h - box_h - margin),
        TextPos::BottomCenter => ((w - box_w) / 2.0, h - box_h - margin),
        TextPos::BottomRight => (w - box_w - margin, h - box_h - margin),
    }
}

pub fn apply_text(img: &RgbaImage, plan: &Plan) -> RgbaImage {
    let mut out = img.clone();
    let txt = if plan.text.is_empty() { "Text" } else { &plan.text };
    let color = parse_hex_color(&plan.color_hex).unwrap_or([255, 255, 255, 255]);
    let Some(font) = FONT.as_ref() else {
        return out;
    };
    let size = plan.font_size.clamp(8.0, 400.0);
    let margin = (out.width().min(out.height()) as f32 * 0.04).max(8.0);
    let lines = wrap_lines(font, txt, size, (out.width() as f32 - 2.0 * margin).max(32.0));
    let line_h = size * 1.2;
    let block_w = lines.iter().map(|l| measure_text_width(font, l, size)).fold(0.0f32, f32::max);
    let block_h = line_h * lines.len() as f32;
    let (bx, by) = anchor_xy(out.width(), out.height(), block_w, block_h, plan.pos, margin);
    let stroke = ((size * 0.06).round() as i32).clamp(1, 6);
    for (i, line) in lines.iter().enumerate() {
        let lw = measure_text_width(font, line, size);
        let lx = match plan.pos {
            TextPos::TopCenter | TextPos::Center | TextPos::BottomCenter => bx + (block_w - lw) / 2.0,
            TextPos::TopRight | TextPos::BottomRight => bx + block_w - lw,
            _ => bx,
        };
        draw_text_line(&mut out, line, lx, by + i as f32 * line_h, size, color, plan.opacity, Some(([0, 0, 0, 220], stroke)));
    }
    out
}

pub fn apply_caption(img: &RgbaImage, plan: &Plan) -> RgbaImage {
    let txt = if plan.text.is_empty() { "Popisek k fotografii" } else { &plan.text };
    let bg = Rgba(parse_hex_color(&plan.bg_hex).unwrap_or([24, 26, 32, 255]));
    let fg = parse_hex_color(&plan.color_hex).unwrap_or([255, 255, 255, 255]);
    let size = plan.font_size.clamp(10.0, 200.0);
    let pad = (size * 0.6).round() as u32;
    let Some(font) = FONT.as_ref() else {
        return img.clone();
    };
    let lines = wrap_lines(font, txt, size, (img.width() as f32 - 2.0 * pad as f32).max(32.0));
    let bar_h = (lines.len() as f32 * size * 1.25).ceil() as u32 + pad * 2;
    let mut canvas = RgbaImage::from_pixel(img.width(), img.height() + bar_h, bg);
    imageops::overlay(&mut canvas, img, 0, 0);
    for (i, line) in lines.iter().enumerate() {
        let lw = measure_text_width(font, line, size);
        let lx = ((canvas.width() as f32 - lw) / 2.0).max(pad as f32);
        let ly = img.height() as f32 + pad as f32 + i as f32 * size * 1.25;
        draw_text_line(&mut canvas, line, lx, ly, size, fg, 1.0, None);
    }
    canvas
}

pub fn apply_watermark_text(img: &RgbaImage, plan: &Plan) -> RgbaImage {
    let mut out = img.clone();
    let txt = if plan.text.trim().is_empty() { "© QUANT" } else { plan.text.trim() };
    let color = parse_hex_color(&plan.color_hex).unwrap_or([255, 255, 255, 255]);
    let size = plan.font_size.clamp(10.0, 240.0);
    let alpha = plan.opacity.clamp(0.05, 1.0);
    let Some(font) = FONT.as_ref() else {
        return out;
    };
    let tw = measure_text_width(font, txt, size).max(16.0);
    if plan.tiled {
        let step_x = (tw * 1.6) as u32;
        let step_y = (size * 3.5) as u32;
        let mut row = 0u32;
        let mut y = 0u32;
        while y < out.height() {
            let offset = if row.is_multiple_of(2) { 0 } else { step_x / 2 };
            let mut x = offset;
            while x < out.width() {
                draw_text_line(&mut out, txt, x as f32, y as f32, size, color, alpha, Some(([0, 0, 0, 120], 1)));
                x = x.saturating_add(step_x.max(40));
            }
            y = y.saturating_add(step_y.max(40));
            row += 1;
        }
    } else {
        let margin = (out.width().min(out.height()) as f32 * 0.04).max(8.0);
        let (x, y) = anchor_xy(out.width(), out.height(), tw, size, plan.pos, margin);
        draw_text_line(&mut out, txt, x, y, size, color, alpha, Some(([0, 0, 0, 140], 1)));
    }
    out
}

pub fn apply_watermark_logo(img: &RgbaImage, logo: &RgbaImage, plan: &Plan) -> RgbaImage {
    let mut out = img.clone();
    let target_w = ((out.width() as f32 * plan.logo_scale.clamp(0.03, 0.8)).round() as u32).max(8);
    let target_h = ((target_w as f32 * logo.height() as f32 / logo.width().max(1) as f32).round() as u32).max(8);
    let scaled = imageops::resize(logo, target_w, target_h, imageops::FilterType::Lanczos3);
    let opacity = plan.opacity.clamp(0.05, 1.0);
    let stamp = |dst: &mut RgbaImage, ox: u32, oy: u32| {
        for (lx, ly, p) in scaled.enumerate_pixels() {
            let x = ox.saturating_add(lx);
            let y = oy.saturating_add(ly);
            if x < dst.width() && y < dst.height() {
                let below = dst.get_pixel_mut(x, y);
                let mut color = p.0;
                for c in 0..3 {
                    let (a, b) = (f32::from(below[c]) / 255., f32::from(p[c]) / 255.);
                    let mixed = match plan.blend {
                        Blend::Normal => b,
                        Blend::Multiply => a * b,
                        Blend::Screen => 1. - (1. - a) * (1. - b),
                        Blend::Overlay if a < 0.5 => 2. * a * b,
                        Blend::Overlay => 1. - 2. * (1. - a) * (1. - b),
                    };
                    color[c] = (mixed * 255.).round() as u8;
                }
                blend_pixel(below, color, opacity);
            }
        }
    };
    if plan.tiled {
        let sx = (target_w * 2).max(32);
        let sy = (target_h * 2).max(32);
        let mut y = 16;
        while y < out.height() {
            let mut x = 16;
            while x < out.width() {
                stamp(&mut out, x, y);
                x = x.saturating_add(sx);
            }
            y = y.saturating_add(sy);
        }
    } else {
        let margin = (out.width().min(out.height()) as f32 * 0.04).max(8.0);
        let (x, y) = anchor_xy(out.width(), out.height(), target_w as f32, target_h as f32, plan.pos, margin);
        stamp(&mut out, x.max(0.0) as u32, y.max(0.0) as u32);
    }
    out
}

pub fn apply_meme(img: &RgbaImage, plan: &Plan) -> RgbaImage {
    let mut out = img.clone();
    let Some(font) = FONT.as_ref() else {
        return out;
    };
    let margin = (out.width().min(out.height()) as f32 * 0.04).max(6.0);
    let max_w = (out.width() as f32 - 2.0 * margin).max(20.0);
    let max_h = (out.height() as f32 * 0.28).max(20.0);
    let base_size = (out.width() as f32 * 0.1).clamp(16.0, 180.0);

    let draw_slot = |canvas: &mut RgbaImage, raw: &str, top: bool| {
        if raw.trim().is_empty() {
            return;
        }
        let prepared = if plan.uppercase { raw.to_uppercase() } else { raw.to_owned() };
        let mut size = base_size;
        let mut lines = wrap_lines(font, &prepared, size, max_w);
        while size > 10.0 && lines.len() as f32 * size * 1.1 > max_h {
            size *= 0.88;
            lines = wrap_lines(font, &prepared, size, max_w);
        }
        let stroke = ((size * 0.08).round() as i32).clamp(2, 8);
        let line_h = size * 1.1;
        let block_h = lines.len() as f32 * line_h;
        let start_y = if top {
            margin
        } else {
            (canvas.height() as f32 - margin - block_h).max(margin)
        };
        for (i, line) in lines.iter().enumerate() {
            let lw = measure_text_width(font, line, size);
            let lx = (canvas.width() as f32 - lw) / 2.0;
            draw_text_line(canvas, line, lx, start_y + i as f32 * line_h, size, [255, 255, 255, 255], 1.0, Some(([0, 0, 0, 255], stroke)));
        }
    };
    draw_slot(&mut out, &plan.text, true);
    draw_slot(&mut out, &plan.text_bottom, false);
    out
}

pub fn run(plan: &Plan, output: &Path, save: bool, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    if plan.files.is_empty() {
        return Err(tr(en, "Vyber obrázek.", "Select an image."));
    }
    let logo = if plan.action == Action::WatermarkLogo {
        let p = plan.logo_file.as_ref().ok_or_else(|| tr(en, "Vyber logo pro vodoznak.", "Select a logo image."))?;
        Some(load_image(p, en)?)
    } else {
        None
    };
    let slice: &[std::path::PathBuf] = if save { &plan.files } else { &plan.files[..1] };
    let mut saved = Vec::new();
    let mut preview = None;
    for path in slice {
        check_cancel(cancel, en)?;
        let src = load_image(path, en)?;
        let out_img = match plan.action {
            Action::AddText => apply_text(&src, plan),
            Action::Caption => apply_caption(&src, plan),
            Action::WatermarkText => apply_watermark_text(&src, plan),
            Action::WatermarkLogo => match logo.as_ref() {
                Some(l) => apply_watermark_logo(&src, l, plan),
                None => src,
            },
            Action::Meme => apply_meme(&src, plan),
            _ => src,
        };
        if save {
            saved.push(save_rgba(&out_img, &format!("{} - text", stem_of(path)), plan.output_format, output)?);
        }
        if preview.is_none() {
            preview = Some(preview_cap(&out_img, 900));
        }
    }
    Ok(Out {
        preview,
        note: if save { format!("{} {}", saved.len(), tr(en, "uloženo", "saved")) } else { String::new() },
        extension: super::format_ext(plan.output_format),
        files: saved,
        ..Default::default()
    })
}
