//! Sizing, aspect cropping, percentage scaling, target KB compression,
//! social media presets, square framing and ID/passport photo sizing.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{
    IdSpec, Out, OutputFormat, Plan, ResizeMode, SocialPreset, check_cancel, encode_image_bytes,
    load_image, parse_hex_color, preview_cap, save_bytes, save_rgba, stem_of,
    tr,
};
use image::{
    DynamicImage, Rgba, RgbaImage,
    imageops::{self, FilterType},
};
use std::{path::Path, sync::atomic::AtomicBool};

pub fn social_dims(preset: SocialPreset) -> (u32, u32) {
    match preset {
        SocialPreset::IgSquare => (1080, 1080),
        SocialPreset::IgPortrait => (1080, 1350),
        SocialPreset::IgStory => (1080, 1920),
        SocialPreset::XPost => (1600, 900),
        SocialPreset::XHeader => (1500, 500),
        SocialPreset::FbPost => (1200, 630),
        SocialPreset::FbCover => (1640, 624),
        SocialPreset::LiPost => (1200, 627),
        SocialPreset::LiBanner => (1584, 396),
        SocialPreset::YtThumb => (1280, 720),
        SocialPreset::Pinterest => (1000, 1500),
        SocialPreset::OpenGraph => (1200, 630),
        SocialPreset::YtBanner => (2560, 1440),
    }
}

pub fn id_dims_px(spec: IdSpec, custom_w_mm: f32, custom_h_mm: f32) -> (u32, u32) {
    let mm_to_px = |mm: f32| ((mm.clamp(10.0, 200.0) / 25.4) * 300.0).round() as u32;
    match spec {
        IdSpec::EuCzPassport | IdSpec::UkPassport => (mm_to_px(35.0), mm_to_px(45.0)), // 413 x 531 px @ 300 DPI
        IdSpec::UsPassport => (mm_to_px(50.8), mm_to_px(50.8)),                       // 600 x 600 px @ 300 DPI
        IdSpec::CustomMm => (mm_to_px(custom_w_mm), mm_to_px(custom_h_mm)),
    }
}

/// Center-crops `img` to match `tw:th` and resizes cleanly to `(tw, th)`.
pub fn cover_resize(img: &RgbaImage, tw: u32, th: u32) -> RgbaImage {
    let tw = tw.max(1);
    let th = th.max(1);
    let (sw, sh) = img.dimensions();
    let target_ratio = tw as f64 / th as f64;
    let src_ratio = sw as f64 / sh as f64;
    let (cw, ch) = if src_ratio > target_ratio {
        (((sh as f64 * target_ratio).round() as u32).clamp(1, sw), sh)
    } else {
        (sw, ((sw as f64 / target_ratio).round() as u32).clamp(1, sh))
    };
    let cx = (sw - cw) / 2;
    let cy = (sh - ch) / 2;
    let cropped = imageops::crop_imm(img, cx, cy, cw, ch).to_image();
    imageops::resize(&cropped, tw, th, FilterType::Lanczos3)
}

/// Fits `img` inside `(tw, th)` keeping aspect ratio and pads with `bg`.
pub fn contain_pad(img: &RgbaImage, tw: u32, th: u32, bg: Rgba<u8>) -> RgbaImage {
    let tw = tw.max(1);
    let th = th.max(1);
    let (sw, sh) = img.dimensions();
    let scale = (tw as f64 / sw.max(1) as f64).min(th as f64 / sh.max(1) as f64);
    let nw = ((sw as f64 * scale).round() as u32).clamp(1, tw);
    let nh = ((sh as f64 * scale).round() as u32).clamp(1, th);
    let resized = imageops::resize(img, nw, nh, FilterType::Lanczos3);
    let mut canvas = RgbaImage::from_pixel(tw, th, bg);
    let x = i64::from((tw - nw) / 2);
    let y = i64::from((th - nh) / 2);
    imageops::overlay(&mut canvas, &resized, x, y);
    canvas
}

/// Binary-searches JPEG quality (and scales down if needed) to stay at or under `max_bytes`.
pub fn compress_to_target(img: &RgbaImage, target_kb: u32, min_quality: u8) -> Result<(Vec<u8>, u8, (u32, u32)), String> {
    let max_bytes = u64::from(target_kb.max(4)) * 1000;
    let min_q = min_quality.clamp(5, 95);
    let mut cur = img.clone();
    for _round in 0..10 {
        let mut lo = min_q;
        let mut hi = 95u8;
        let mut best: Option<(Vec<u8>, u8)> = None;
        while lo <= hi {
            let mid = lo + (hi - lo) / 2;
            let bytes = encode_image_bytes(&cur, OutputFormat::Jpg, mid)?;
            if bytes.len() as u64 <= max_bytes {
                best = Some((bytes, mid));
                if mid == 95 {
                    break;
                }
                lo = mid + 1;
            } else {
                if mid == lo {
                    break;
                }
                hi = mid - 1;
            }
        }
        if let Some((bytes, q)) = best {
            return Ok((bytes, q, cur.dimensions()));
        }
        let (w, h) = cur.dimensions();
        if w.max(h) <= 32 {
            let bytes = encode_image_bytes(&cur, OutputFormat::Jpg, min_q)?;
            return Ok((bytes, min_q, cur.dimensions()));
        }
        let nw = ((w as f32 * 0.8).round() as u32).max(16);
        let nh = ((h as f32 * 0.8).round() as u32).max(16);
        cur = imageops::resize(&cur, nw, nh, FilterType::Lanczos3);
    }
    let bytes = encode_image_bytes(&cur, OutputFormat::Jpg, min_q)?;
    Ok((bytes, min_q, cur.dimensions()))
}

pub fn transform_one(img: &RgbaImage, plan: &Plan) -> RgbaImage {
    if plan.quarters % 4 != 0 || plan.mirror || plan.upside {
        let mut turned = match plan.quarters % 4 {
            1 => imageops::rotate90(img),
            2 => imageops::rotate180(img),
            3 => imageops::rotate270(img),
            _ => img.clone(),
        };
        if plan.mirror {
            imageops::flip_horizontal_in_place(&mut turned);
        }
        if plan.upside {
            imageops::flip_vertical_in_place(&mut turned);
        }
        return transform_one(&turned, &Plan { quarters: 0, mirror: false, upside: false, ..plan.clone() });
    }
    let bg = Rgba(parse_hex_color(&plan.bg_hex).unwrap_or([255, 255, 255, 255]));
    match plan.resize_mode {
        ResizeMode::Crop => {
            let (x, y, w, h) = plan.crop_rect.to_pixels(img.width(), img.height());
            imageops::crop_imm(img, x, y, w, h).to_image()
        }
        ResizeMode::Exact => {
            let tw = plan.width.clamp(1, 16_384);
            let th = plan.height.clamp(1, 16_384);
            if plan.keep_aspect {
                DynamicImage::ImageRgba8(img.clone())
                    .resize(tw, th, FilterType::Lanczos3)
                    .into_rgba8()
            } else {
                imageops::resize(img, tw, th, FilterType::Lanczos3)
            }
        }
        ResizeMode::Percent => {
            let pct = if plan.percent.is_finite() { plan.percent } else { 100.0 };
            let scale = (pct.clamp(1.0, 800.0)) / 100.0;
            let nw = ((img.width() as f32 * scale).round() as u32).clamp(1, 16_384);
            let nh = ((img.height() as f32 * scale).round() as u32).clamp(1, 16_384);
            imageops::resize(img, nw, nh, FilterType::Lanczos3)
        }
        ResizeMode::TargetKb => img.clone(),
        ResizeMode::Social => {
            let (tw, th) = social_dims(plan.social_preset);
            cover_resize(img, tw, th)
        }
        ResizeMode::SquareCrop => {
            let side = img.width().min(img.height()).max(1);
            cover_resize(img, side, side)
        }
        ResizeMode::SquarePad => {
            let side = img.width().max(img.height()).max(1);
            contain_pad(img, side, side, bg)
        }
        ResizeMode::IdPhoto => {
            let (tw, th) = id_dims_px(plan.id_spec, plan.id_mm_w, plan.id_mm_h);
            cover_resize(img, tw, th)
        }
    }
}

pub fn run(plan: &Plan, output: &Path, save: bool, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let first = plan.files.first().ok_or_else(|| tr(en, "Vyber obrázek.", "Select an image."))?;
    let files_to_run: &[std::path::PathBuf] = if save { &plan.files } else { &plan.files[..1] };
    let mut saved_paths = Vec::new();
    let mut preview = None;
    let mut note = String::new();

    for path in files_to_run {
        check_cancel(cancel, en)?;
        let src = load_image(path, en)?;
        if plan.resize_mode == ResizeMode::TargetKb {
            let (bytes, q, (w, h)) = compress_to_target(&src, plan.target_kb, plan.min_quality)?;
            note = format!("{w}×{h} px · q={q} · {:.1} KB", bytes.len() as f64 / 1000.0);
            if save {
                saved_paths.push(save_bytes(&bytes, &format!("{} - {}kb", stem_of(path), plan.target_kb), "jpg", output)?);
            }
            if preview.is_none() {
                let decoded = image::load_from_memory(&bytes).map(|d| d.into_rgba8()).unwrap_or(src);
                preview = Some(preview_cap(&decoded, 900));
            }
        } else {
            let res = transform_one(&src, plan);
            note = format!("{}×{} px", res.width(), res.height());
            if save {
                saved_paths.push(save_rgba(&res, &format!("{} - size", stem_of(path)), plan.output_format, output)?);
            }
            if preview.is_none() {
                preview = Some(preview_cap(&res, 900));
            }
        }
    }
    let _ = first;
    Ok(Out {
        preview,
        text: note.clone(),
        note: if save && saved_paths.len() > 1 {
            format!("{} {}", saved_paths.len(), tr(en, "souborů uloženo", "files saved"))
        } else {
            note
        },
        extension: if plan.resize_mode == ResizeMode::TargetKb { "jpg" } else { super::format_ext(plan.output_format) },
        files: saved_paths,
    })
}
