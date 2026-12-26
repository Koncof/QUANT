//! Video & image visual actions via FFmpeg: burn text into video (with embedded
//! Ubuntu font supporting Czech diacritics), extract frames at interval,
//! thumbnail contact grid, slideshow video from images + music, and waveform
//! audiogram video from audio.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{
    Action, Out, Plan, ffmpeg_cmd, has_audio_stream, has_libx264, probe_duration,
    probe_json, push_video_args, select_video_codec, stem_of, tr,
};
use crate::engine::{self, run as run_cmd};
use std::{fs, path::Path, sync::atomic::AtomicBool};

fn write_embedded_font(dir: &Path) -> Result<std::path::PathBuf, String> {
    let fonts = eframe::egui::FontDefinitions::default();
    let data = fonts
        .font_data
        .get("Ubuntu-Light")
        .ok_or_else(|| "Embedded font missing.".to_owned())?;
    let font_path = dir.join("quant-font.ttf");
    fs::write(&font_path, &data.font).map_err(engine::err)?;
    Ok(font_path)
}

fn ff_color(hex: &str, fallback: &str) -> String {
    let clean = hex.trim().trim_start_matches('#');
    if (clean.len() == 6 || clean.len() == 8) && clean.chars().all(|c| c.is_ascii_hexdigit()) {
        format!("0x{clean}")
    } else {
        fallback.to_owned()
    }
}

pub fn run(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    if plan.files.is_empty() {
        return Err(tr(en, "Vyber vstupní soubor.", "Select an input file."));
    }
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let dir = temp.path();
    let x264_ok = !plan.force_no_h264 && has_libx264();
    let first = &plan.files[0];
    let stem = stem_of(first);

    match plan.action {
        Action::VideoText => {
            if plan.text.trim().is_empty() {
                return Err(tr(en, "Zadej text pro vložení do videa.", "Enter text to burn into the video."));
            }
            write_embedded_font(dir)?;
            // Write text to a file so Czech diacritics, colons and quotes never break filter syntax.
            fs::write(dir.join("label.txt"), plan.text.trim()).map_err(engine::err)?;
            let sc = select_video_codec(plan.video_encoder, x264_ok, en)?;
            let info = probe_json(first, dir, cancel)?;
            let color = ff_color(&plan.text_color, "0xffffff");
            let size = plan.font_size.clamp(12, 200);
            let vf = format!(
                "drawtext=fontfile=quant-font.ttf:textfile=label.txt:fontsize={size}:fontcolor={color}:box=1:boxcolor=0x00000088:boxborderw=8:x=(w-text_w)/2:y=h-text_h-32"
            );
            let out_path = dir.join(format!("{stem} - text.{}", sc.ext));
            let mut cmd = ffmpeg_cmd(dir);
            cmd.arg("-i").arg(first).args(["-vf", &vf]);
            push_video_args(&mut cmd, sc);
            if has_audio_stream(&info) {
                cmd.args(["-c:a", sc.audio_codec, "-b:a", "192k"]);
            } else {
                cmd.arg("-an");
            }
            cmd.arg(&out_path);
            run_cmd(cmd, dir, cancel)?;
            let final_path = engine::publish(&out_path, output)?;
            let fb = if sc.used_fallback { " (fallback mpeg4)" } else { "" };
            Ok(Out { note: format!("{}{fb}", sc.codec), extension: sc.ext, files: vec![final_path], ..Default::default() })
        }
        Action::ExtractFrames => {
            let interval = plan.interval_s.clamp(0.1, 3600.0);
            let fps_expr = 1.0 / interval;
            let folder_name = format!("{stem} - snímky");
            let folder = (1..10_000)
                .map(|i| output.join(if i == 1 { folder_name.clone() } else { format!("{folder_name} ({i})") }))
                .find(|p| !p.exists())
                .ok_or_else(|| tr(en, "Nelze vytvořit složku.", "Cannot create output folder."))?;
            fs::create_dir(&folder).map_err(engine::err)?;
            let mut cmd = ffmpeg_cmd(dir);
            cmd.arg("-i")
                .arg(first)
                .args(["-vf", &format!("fps={fps_expr:.5}"), "-frames:v", "120"])
                .arg(dir.join("frame_%03d.png"));
            run_cmd(cmd, dir, cancel)?;
            let mut saved = Vec::new();
            let mut entries: Vec<_> = fs::read_dir(dir)
                .map_err(engine::err)?
                .filter_map(Result::ok)
                .filter(|e| e.path().extension().is_some_and(|x| x == "png"))
                .collect();
            entries.sort_by_key(|e| e.file_name());
            for e in entries {
                saved.push(engine::publish(&e.path(), &folder)?);
            }
            if saved.is_empty() {
                let _ = fs::remove_dir(&folder);
                return Err(tr(en, "Nepodařilo se vytáhnout žádný snímek.", "No frames could be extracted."));
            }
            Ok(Out {
                note: format!("{} {}", saved.len(), tr(en, "snímků", "frames")),
                extension: "png",
                files: saved,
                ..Default::default()
            })
        }
        Action::ThumbnailGrid => {
            let cols = plan.cols.clamp(1, 8);
            let rows = plan.rows.clamp(1, 8);
            let count = cols * rows;
            let info = probe_json(first, dir, cancel)?;
            let dur = probe_duration(&info).unwrap_or(10.0).max(0.2);
            let fps_val = (count as f64 / dur).clamp(0.01, 30.0);
            let vf = format!("fps={fps_val:.5},scale=320:-2,tile={cols}x{rows}:margin=6:padding=6");
            let out_path = dir.join(format!("{stem} - mrizka.png"));
            let mut cmd = ffmpeg_cmd(dir);
            cmd.arg("-i").arg(first).args(["-frames:v", "1", "-vf", &vf]).arg(&out_path);
            run_cmd(cmd, dir, cancel)?;
            let final_path = engine::publish(&out_path, output)?;
            Ok(Out { note: format!("{cols}×{rows}"), extension: "png", files: vec![final_path], ..Default::default() })
        }
        Action::ImagesToVideo => {
            let sc = select_video_codec(plan.video_encoder, x264_ok, en)?;
            let per_img = plan.image_duration_s.clamp(0.5, 30.0);
            let mut cmd = ffmpeg_cmd(dir);
            for img in &plan.files {
                cmd.args(["-loop", "1", "-t", &format!("{per_img:.2}"), "-i"]).arg(img);
            }
            let audio_idx = plan.audio_file.as_ref().map(|a| {
                cmd.arg("-i").arg(a);
                plan.files.len()
            });
            let mut fc = String::new();
            for i in 0..plan.files.len() {
                fc.push_str(&format!("[{i}:v]scale=1280:720:force_original_aspect_ratio=decrease,pad=1280:720:(ow-iw)/2:(oh-ih)/2,setsar=1,fps=25,format=yuv420p[v{i}];"));
            }
            for i in 0..plan.files.len() {
                fc.push_str(&format!("[v{i}]"));
            }
            fc.push_str(&format!("concat=n={}:v=1:a=0[v]", plan.files.len()));
            let out_path = dir.join(format!("slideshow.{}", sc.ext));
            cmd.args(["-filter_complex", &fc, "-map", "[v]"]);
            if let Some(ai) = audio_idx {
                cmd.args(["-map", &format!("{ai}:a:0"), "-c:a", sc.audio_codec, "-b:a", "192k", "-shortest"]);
            }
            push_video_args(&mut cmd, sc);
            cmd.arg(&out_path);
            run_cmd(cmd, dir, cancel)?;
            let final_path = engine::publish(&out_path, output)?;
            let fb = if sc.used_fallback { " (fallback mpeg4)" } else { "" };
            Ok(Out {
                note: format!("{} {} · {}{fb}", plan.files.len(), tr(en, "snímků", "images"), sc.codec),
                extension: sc.ext,
                files: vec![final_path],
                ..Default::default()
            })
        }
        Action::AudioWaveformVideo => {
            let sc = select_video_codec(plan.video_encoder, x264_ok, en)?;
            let fg = ff_color(&plan.text_color, "0x38bdf8");
            let bg = ff_color(&plan.bg_color, "0x141820");
            let fc = format!(
                "color=c={bg}:s=1280x720:r=25[bg];[0:a]showwaves=s=1280x360:mode=cline:rate=25:colors={fg}[wv];[bg][wv]overlay=x=0:y=(H-h)/2:shortest=1,format=yuv420p[v]"
            );
            let out_path = dir.join(format!("{stem} - vlna.{}", sc.ext));
            let mut cmd = ffmpeg_cmd(dir);
            cmd.arg("-i")
                .arg(first)
                .args(["-filter_complex", &fc, "-map", "[v]", "-map", "0:a:0", "-shortest"]);
            push_video_args(&mut cmd, sc);
            cmd.args(["-c:a", sc.audio_codec, "-b:a", "192k"]).arg(&out_path);
            run_cmd(cmd, dir, cancel)?;
            let final_path = engine::publish(&out_path, output)?;
            let fb = if sc.used_fallback { " (fallback mpeg4)" } else { "" };
            Ok(Out { note: format!("waveform · {}{fb}", sc.codec), extension: sc.ext, files: vec![final_path], ..Default::default() })
        }
        _ => Err(tr(en, "Neznámá akce.", "Unknown action.")),
    }
}
