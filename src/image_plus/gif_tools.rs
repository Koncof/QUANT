//! GIF tools: text-to-animation (static, scrolling or blinking with full Czech
//! diacritics), size optimization (downscale + frame dropping + fast palette),
//! reverse / ping-pong / loop-count editing.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Action, GifLoopMode, GifMotion, Out, Plan, check_cancel, save_bytes, stem_of, tr};
use crate::engine;
use image::{
    AnimationDecoder, Delay, Frame, Rgba, RgbaImage,
    codecs::gif::{GifDecoder, GifEncoder, Repeat},
    imageops,
};
use std::{fs, io::Cursor, path::Path, sync::atomic::AtomicBool};

fn decode_gif_frames(path: &Path, en: bool) -> Result<Vec<(RgbaImage, u32)>, String> {
    let bytes = fs::read(path).map_err(engine::err)?;
    let dec = GifDecoder::new(Cursor::new(bytes))
        .map_err(|_| tr(en, "Soubor není platný GIF.", "File is not a valid GIF."))?;
    let frames = dec
        .into_frames()
        .collect_frames()
        .map_err(|_| tr(en, "Snímky GIFu nelze přečíst.", "Cannot decode GIF frames."))?;
    if frames.is_empty() {
        return Err(tr(en, "GIF neobsahuje žádné snímky.", "GIF has no frames."));
    }
    let out = frames
        .into_iter()
        .take(300)
        .map(|f| {
            let (num, den) = f.delay().numer_denom_ms();
            let ms = if den == 0 { 100 } else { (num / den).max(20) };
            (f.into_buffer(), ms)
        })
        .collect();
    Ok(out)
}

fn encode_gif(frames: &[(RgbaImage, u32)], repeat: Repeat, speed: i32) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    {
        let mut enc = GifEncoder::new_with_speed(&mut buf, speed.clamp(1, 30));
        enc.set_repeat(repeat).map_err(engine::err)?;
        for (img, ms) in frames {
            let delay = Delay::from_numer_denom_ms((*ms).max(20), 1);
            let frame = Frame::from_parts(img.clone(), 0, 0, delay);
            enc.encode_frame(frame).map_err(engine::err)?;
        }
    }
    Ok(buf)
}

fn repeat_from_count(count: u16) -> Repeat {
    if count == 0 { Repeat::Infinite } else { Repeat::Finite(count) }
}

pub fn run(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    match plan.action {
        Action::GifText => {
            let text = if plan.gif_text.trim().is_empty() { "QUANT" } else { plan.gif_text.trim() };
            let fps = plan.gif_fps.clamp(2, 24);
            let ms = (1000 / fps).max(40);
            let count = plan.gif_duration_frames.clamp(4, 60) as usize;
            let (w, h) = (400u32, 120u32);
            let fg = super::parse_hex(&plan.fg_hex, [255, 255, 255, 255]);
            let bg = super::parse_hex(&plan.bg_hex, [24, 28, 38, 255]);

            let mut frames = Vec::with_capacity(count);
            let own = plan.files.first().filter(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif")));
            if let Some(path) = own {
                let source = decode_gif_frames(path, en)?;
                let all = source.len();
                for (i, (img, ms)) in source.into_iter().enumerate() {
                    check_cancel(cancel, en)?;
                    let (w, h) = (img.width() as f32, img.height() as f32);
                    let size = (h * 0.13).clamp(9.0, 90.0);
                    let words = crate::image_edit::Plan { text: text.into(), color_hex: plan.fg_hex.clone(), font_size: size, opacity: 1.0, pos: crate::image_edit::TextPos::BottomCenter, ..Default::default() };
                    let made = match plan.gif_motion {
                        GifMotion::Blink if !(i / 2).is_multiple_of(2) => img,
                        GifMotion::ScrollLeft => {
                            let mut img = img;
                            let long = text.chars().count() as f32 * size * 0.62;
                            let x = w - (w + long) * i as f32 / all.max(1) as f32;
                            crate::image_edit::text::draw_text_line(&mut img, text, x, h - size * 1.6, size, fg, 1.0, Some(([0, 0, 0, 255], (size * 0.06).round().max(1.0) as i32)));
                            img
                        }
                        _ => crate::image_edit::text::apply_text(&img, &words),
                    };
                    frames.push((made, ms));
                }
            }
            for i in 0..if own.is_some() { 0 } else { count } {
                check_cancel(cancel, en)?;
                let mut canvas = RgbaImage::from_pixel(w, h, Rgba(bg));
                let progress = i as f32 / count.max(1) as f32;
                match plan.gif_motion {
                    GifMotion::Static => {
                        crate::image_edit::text::draw_text_line(&mut canvas, text, 24.0, 42.0, 34.0, fg, 1.0, None);
                    }
                    GifMotion::ScrollLeft => {
                        let start_x = w as f32 + 20.0;
                        let end_x = -((text.chars().count() as f32) * 22.0 + 40.0);
                        let x = start_x + (end_x - start_x) * progress;
                        crate::image_edit::text::draw_text_line(&mut canvas, text, x, 42.0, 34.0, fg, 1.0, None);
                    }
                    GifMotion::Blink => {
                        if (i / 2).is_multiple_of(2) {
                            crate::image_edit::text::draw_text_line(&mut canvas, text, 24.0, 42.0, 34.0, fg, 1.0, None);
                        }
                    }
                }
                frames.push((canvas, ms));
            }
            let preview = frames.first().map(|(img, _)| img.clone());
            let bytes = encode_gif(&frames, repeat_from_count(plan.gif_loop_count), 10)?;
            let saved = save_bytes(&bytes, &own.map_or("text-animace".into(), |p| format!("{} - text", stem_of(p))), "gif", output)?;
            Ok(Out {
                text: format!("{}: {} ({:.1} kB)", tr(en, "Snímků", "Frames"), frames.len(), bytes.len() as f32 / 1024.0),
                note: format!("{:.1} kB", bytes.len() as f32 / 1024.0),
                extension: "gif",
                files: vec![saved],
                preview,
                ..Default::default()
            })
        }
        Action::GifOptimize => {
            let path = plan.files.first().ok_or_else(|| tr(en, "Vyber GIF soubor.", "Select a GIF file."))?;
            let orig_bytes = fs::metadata(path).map_err(engine::err)?.len();
            let frames = decode_gif_frames(path, en)?;
            let max_w = plan.gif_max_width.clamp(64, 1920);
            let step = plan.gif_drop_step.clamp(1, 6) as usize;
            let mut optimized = Vec::new();
            let mut acc_ms = 0u32;
            for (i, (img, ms)) in frames.into_iter().enumerate() {
                check_cancel(cancel, en)?;
                acc_ms = acc_ms.saturating_add(ms);
                if i % step != 0 {
                    continue;
                }
                let scaled = if img.width() > max_w {
                    let nh = ((img.height() as f32 * max_w as f32 / img.width().max(1) as f32).round() as u32).max(1);
                    imageops::resize(&img, max_w, nh, imageops::FilterType::Triangle)
                } else {
                    img
                };
                optimized.push((scaled, acc_ms));
                acc_ms = 0;
            }
            if optimized.is_empty() {
                return Err(tr(en, "Žádné snímky k optimalizaci.", "No frames left to optimize."));
            }
            let preview = optimized.first().map(|(img, _)| crate::image_edit::preview_cap(img, 600));
            let bytes = encode_gif(&optimized, repeat_from_count(plan.gif_loop_count), 20)?;
            let saved = save_bytes(&bytes, &format!("{} - menší", stem_of(path)), "gif", output)?;
            let pct = if orig_bytes > 0 { (1.0 - bytes.len() as f64 / orig_bytes as f64) * 100.0 } else { 0.0 };
            Ok(Out {
                text: format!(
                    "{:.1} kB → {:.1} kB ({pct:+.1} %)\n{}: {}",
                    orig_bytes as f32 / 1024.0,
                    bytes.len() as f32 / 1024.0,
                    tr(en, "Snímků", "Frames"),
                    optimized.len()
                ),
                note: format!("{:.1} kB", bytes.len() as f32 / 1024.0),
                extension: "gif",
                files: vec![saved],
                preview,
                ..Default::default()
            })
        }
        Action::GifReverseLoop => {
            let path = plan.files.first().ok_or_else(|| tr(en, "Vyber GIF soubor.", "Select a GIF file."))?;
            let mut frames = decode_gif_frames(path, en)?;
            match plan.gif_loop_mode {
                GifLoopMode::Reverse => frames.reverse(),
                GifLoopMode::PingPong => {
                    if frames.len() > 2 {
                        let tail: Vec<_> = frames[1..frames.len() - 1].iter().rev().cloned().collect();
                        frames.extend(tail);
                    }
                }
                GifLoopMode::SetLoopCount => {}
            }
            let preview = frames.first().map(|(img, _)| crate::image_edit::preview_cap(img, 600));
            let bytes = encode_gif(&frames, repeat_from_count(plan.gif_loop_count), 10)?;
            let saved = save_bytes(&bytes, &format!("{} - smyčka", stem_of(path)), "gif", output)?;
            Ok(Out {
                text: format!("{}: {} ({:?})", tr(en, "Snímků", "Frames"), frames.len(), plan.gif_loop_mode),
                note: format!("{} {}", frames.len(), tr(en, "snímků", "frames")),
                extension: "gif",
                files: vec![saved],
                preview,
                ..Default::default()
            })
        }
        _ => Err(tr(en, "Neznámá GIF akce.", "Unknown GIF action.")),
    }
}
