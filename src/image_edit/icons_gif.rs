//! Icons and animated GIF tools: multi-size ICO/favicon writer, app icon pack,
//! GIF creation from images, GIF frame extraction, and GIF speed/size editing.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{
    Action, Out, OutputFormat, Plan, check_cancel, encode_image_bytes, load_image, preview_cap,
    save_bytes, save_rgba, size::contain_pad, stem_of, tr,
};
use crate::engine;
use image::{
    AnimationDecoder, Delay, Frame, Rgba, RgbaImage,
    codecs::gif::{GifDecoder, GifEncoder, Repeat},
    imageops::{self, FilterType},
};
use std::{
    fs::{self, File},
    io::BufReader,
    path::Path,
    sync::atomic::AtomicBool,
};

/// Packs multiple PNG-encoded square icons into a valid Windows `.ico` container.
pub fn encode_ico(img: &RgbaImage, sizes: &[u32]) -> Result<Vec<u8>, String> {
    let mut payloads = Vec::with_capacity(sizes.len());
    for &sz in sizes {
        let clamped = sz.clamp(16, 256);
        let sq = contain_pad(img, clamped, clamped, Rgba([0, 0, 0, 0]));
        let png = encode_image_bytes(&sq, OutputFormat::Png, 100)?;
        payloads.push((clamped, png));
    }
    let count = payloads.len() as u16;
    let mut out = Vec::new();
    // ICONDIR header (6 bytes)
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type: 1 = icon
    out.extend_from_slice(&count.to_le_bytes());

    let mut offset = 6u32 + 16u32 * payloads.len() as u32;
    for (sz, png) in &payloads {
        let dim = if *sz >= 256 { 0u8 } else { *sz as u8 };
        out.push(dim); // width
        out.push(dim); // height
        out.push(0);   // palette count
        out.push(0);   // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // color planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset = offset.saturating_add(png.len() as u32);
    }
    for (_, png) in payloads {
        out.extend_from_slice(&png);
    }
    Ok(out)
}

pub fn encode_gif(frames: &[(RgbaImage, u32)]) -> Result<Vec<u8>, String> {
    if frames.is_empty() {
        return Err("No frames to encode.".into());
    }
    let mut buf = Vec::new();
    {
        let mut encoder = GifEncoder::new_with_speed(&mut buf, 10);
        encoder.set_repeat(Repeat::Infinite).map_err(engine::err)?;
        for (img, delay_ms) in frames {
            let delay = Delay::from_numer_denom_ms((*delay_ms).max(20), 1);
            let frame = Frame::from_parts(img.clone(), 0, 0, delay);
            encoder.encode_frame(frame).map_err(engine::err)?;
        }
    }
    Ok(buf)
}

pub fn decode_gif_frames(path: &Path, en: bool) -> Result<Vec<(RgbaImage, u32)>, String> {
    let f = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let decoder = GifDecoder::new(BufReader::new(f))
        .map_err(|_| tr(en, "Soubor není platný GIF.", "This file is not a valid GIF."))?;
    let raw_frames = decoder.into_frames();
    let mut out = Vec::new();
    for frame_res in raw_frames.take(500) {
        let frame = frame_res.map_err(engine::err)?;
        let (num, den) = frame.delay().numer_denom_ms();
        let ms = if den == 0 { 100 } else { (num / den).max(20) };
        out.push((frame.into_buffer(), ms));
    }
    if out.is_empty() {
        return Err(tr(en, "GIF neobsahuje žádné snímky.", "GIF contains no frames."));
    }
    Ok(out)
}

pub fn run(plan: &Plan, output: &Path, save: bool, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    if plan.files.is_empty() {
        return Err(tr(en, "Vyber obrázek nebo GIF.", "Select an image or GIF."));
    }
    check_cancel(cancel, en)?;
    match plan.action {
        Action::FaviconIco => {
            let src = load_image(&plan.files[0], en)?;
            let sizes = [16, 24, 32, 48, 64, 128, 256];
            let ico_bytes = encode_ico(&src, &sizes)?;
            let mut saved = Vec::new();
            if save {
                saved.push(save_bytes(&ico_bytes, "favicon", "ico", output)?);
            }
            Ok(Out {
                preview: Some(preview_cap(&contain_pad(&src, 256, 256, Rgba([0, 0, 0, 0])), 256)),
                text: format!("ICO: 16, 24, 32, 48, 64, 128, 256 px ({} B)", ico_bytes.len()),
                note: format!("7 {} · {} B", tr(en, "velikostí", "sizes"), ico_bytes.len()),
                extension: "ico",
                files: saved,
            })
        }
        Action::AppIcons => {
            let src = load_image(&plan.files[0], en)?;
            let specs: &[(&str, u32)] = &[
                ("favicon-16x16", 16),
                ("favicon-32x32", 32),
                ("apple-touch-icon", 180),
                ("android-chrome-192x192", 192),
                ("android-chrome-512x512", 512),
                ("icon-1024", 1024),
            ];
            let mut saved = Vec::new();
            if save {
                let dir_name = format!("{} - ikony", stem_of(&plan.files[0]));
                let folder = (1..10_000)
                    .map(|i| output.join(if i == 1 { dir_name.clone() } else { format!("{dir_name} ({i})") }))
                    .find(|p| !p.exists())
                    .ok_or_else(|| tr(en, "Nelze vytvořit složku.", "Cannot create folder."))?;
                fs::create_dir_all(&folder).map_err(engine::err)?;
                for (name, sz) in specs {
                    check_cancel(cancel, en)?;
                    let icon = contain_pad(&src, *sz, *sz, Rgba([0, 0, 0, 0]));
                    saved.push(save_rgba(&icon, name, OutputFormat::Png, &folder)?);
                }
                let ico = encode_ico(&src, &[16, 32, 48, 256])?;
                saved.push(save_bytes(&ico, "favicon", "ico", &folder)?);
            }
            Ok(Out {
                preview: Some(preview_cap(&contain_pad(&src, 256, 256, Rgba([0, 0, 0, 0])), 256)),
                text: "favicon.ico + 16, 32, 180, 192, 512, 1024 px PNG".into(),
                note: tr(en, "7 souborů", "7 files"),
                extension: "png",
                files: saved,
            })
        }
        Action::GifFromImages => {
            let mut imgs = Vec::new();
            for p in plan.files.iter().take(100) {
                check_cancel(cancel, en)?;
                imgs.push(load_image(p, en)?);
            }
            let max_w = if plan.gif_max_width > 0 { plan.gif_max_width.clamp(32, 1600) } else { imgs.iter().map(RgbaImage::width).max().unwrap_or(480).min(800) };
            let aspect = imgs[0].height() as f32 / imgs[0].width().max(1) as f32;
            let h = ((max_w as f32 * aspect).round() as u32).clamp(16, 1600);
            let delay = plan.gif_delay_ms.clamp(20, 10_000);
            let frames: Vec<(RgbaImage, u32)> = imgs
                .iter()
                .map(|i| (contain_pad(i, max_w, h, Rgba([0, 0, 0, 0])), delay))
                .collect();
            let preview = Some(preview_cap(&frames[0].0, 640));
            let mut saved = Vec::new();
            let mut note = format!("{} {} · {max_w}×{h} px", frames.len(), tr(en, "snímků", "frames"));
            if save {
                let bytes = encode_gif(&frames)?;
                note.push_str(&format!(" · {:.1} KB", bytes.len() as f64 / 1000.0));
                saved.push(save_bytes(&bytes, "animace", "gif", output)?);
            }
            Ok(Out { preview, text: note.clone(), note, extension: "gif", files: saved })
        }
        Action::GifExtractFrames => {
            let frames = decode_gif_frames(&plan.files[0], en)?;
            let preview = Some(preview_cap(&frames[0].0, 640));
            let mut saved = Vec::new();
            if save {
                let stem = stem_of(&plan.files[0]);
                let folder = (1..10_000)
                    .map(|i| output.join(if i == 1 { format!("{stem} - snimky") } else { format!("{stem} - snimky ({i})") }))
                    .find(|p| !p.exists())
                    .ok_or_else(|| tr(en, "Nelze vytvořit složku.", "Cannot create folder."))?;
                fs::create_dir_all(&folder).map_err(engine::err)?;
                for (idx, (img, _)) in frames.iter().enumerate() {
                    check_cancel(cancel, en)?;
                    saved.push(save_rgba(img, &format!("{stem} - {:03}", idx + 1), OutputFormat::Png, &folder)?);
                }
            }
            let note = format!("{} {}", frames.len(), tr(en, "snímků", "frames"));
            Ok(Out { preview, text: note.clone(), note, extension: "png", files: saved })
        }
        Action::GifEdit => {
            let frames = decode_gif_frames(&plan.files[0], en)?;
            let speed = plan.gif_speed.clamp(0.1, 10.0);
            let max_w = plan.gif_max_width;
            let edited: Vec<(RgbaImage, u32)> = frames
                .into_iter()
                .map(|(img, ms)| {
                    let new_ms = ((ms as f32 / speed).round() as u32).clamp(20, 10_000);
                    let resized = if max_w > 0 && img.width() > max_w {
                        let nh = ((img.height() as f32 * max_w as f32 / img.width() as f32).round() as u32).max(1);
                        imageops::resize(&img, max_w, nh, FilterType::Lanczos3)
                    } else {
                        img
                    };
                    (resized, new_ms)
                })
                .collect();
            let preview = Some(preview_cap(&edited[0].0, 640));
            let mut saved = Vec::new();
            let mut note = format!("{} {} · {speed:.2}×", edited.len(), tr(en, "snímků", "frames"));
            if save {
                let bytes = encode_gif(&edited)?;
                note.push_str(&format!(" · {:.1} KB", bytes.len() as f64 / 1000.0));
                saved.push(save_bytes(&bytes, &format!("{} - gif", stem_of(&plan.files[0])), "gif", output)?);
            }
            Ok(Out { preview, text: note.clone(), note, extension: "gif", files: saved })
        }
        _ => Err(tr(en, "Neznámá akce.", "Unknown action.")),
    }
}
