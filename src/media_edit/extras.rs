//! Part C extensions for `media_edit`:
//! - CropVideo (free crop with frame preview extraction + mouse-drag box + even pixel enforcement)
//! - VideoVolumeBooster (-20 to +20 dB with optional volumedetect clipping guard, video stream copied)
//! - NightcoreMaker (speed + pitch multiplier via `asetrate` + `setpts`)
//! - WebcamPhoto & WebcamRecorder (FFmpeg `v4l2` on Linux, `dshow` on Windows, device list helper)
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Out, Plan, check_cancel, probe_duration, probe_json, push_video_args, select_video_codec, stem_of, tr};
use crate::engine::{self, tool};
use image::RgbaImage;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
};

/// Lists available cameras on the current OS (`v4l2` on Linux, `dshow` on Windows).
pub fn list_cameras() -> Vec<String> {
    #[cfg(not(windows))]
    {
        let mut cams = Vec::new();
        if let Ok(rd) = fs::read_dir("/dev") {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with("video") {
                    cams.push(format!("/dev/{name}"));
                }
            }
        }
        cams.sort();
        cams
    }
    #[cfg(windows)]
    {
        let mut cams = Vec::new();
        if let Ok(out) = engine::hidden(Command::new(tool("ffmpeg.exe")))
            .args(["-hide_banner", "-list_devices", "true", "-f", "dshow", "-i", "dummy"])
            .output()
        {
            let txt = String::from_utf8_lossy(&out.stderr);
            let mut in_video = false;
            for line in txt.lines() {
                if line.contains("(video)") && let Some(start) = line.find('"') {
                    let rest = &line[start + 1..];
                    if let Some(end) = rest.find('"') {
                        cams.push(rest[..end].to_owned());
                    }
                    in_video = true;
                } else if line.contains("DirectShow audio") {
                    in_video = false;
                } else if in_video && line.contains("\"") && !line.contains("Alternative name") {
                    if let Some(start) = line.find('"') {
                        let rest = &line[start + 1..];
                        if let Some(end) = rest.find('"') {
                            cams.push(rest[..end].to_owned());
                        }
                    }
                }
            }
        }
        cams
    }
}

/// Extracts one preview frame from a video for the interactive crop editor.
pub fn extract_preview_frame(video_path: &Path) -> Result<(RgbaImage, u32, u32), String> {
    let tmp = tempfile::tempdir().map_err(engine::err)?;
    let png = tmp.path().join("frame.png");
    let out = engine::hidden(Command::new(tool("ffmpeg.exe")))
        .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(video_path)
        .args(["-frames:v", "1"])
        .arg(&png)
        .output()
        .map_err(engine::err)?;
    if !out.status.success() || !png.is_file() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    let img = image::open(&png).map_err(engine::err)?.into_rgba8();
    let (w, h) = (img.width(), img.height());
    Ok((img, w, h))
}

/// Converts normalized crop rectangle `(0..=1)` to even pixel coordinates inside `(vw, vh)`.
pub fn norm_crop_to_even_px(x: f32, y: f32, w: f32, h: f32, vw: u32, vh: u32) -> (u32, u32, u32, u32) {
    let x0 = (x.clamp(0.0, 0.98) * vw as f32).round() as u32;
    let y0 = (y.clamp(0.0, 0.98) * vh as f32).round() as u32;
    let mut cw = (w.clamp(0.02, 1.0) * vw as f32).round() as u32;
    let mut ch = (h.clamp(0.02, 1.0) * vh as f32).round() as u32;
    let px = (x0 & !1).min(vw.saturating_sub(2));
    let py = (y0 & !1).min(vh.saturating_sub(2));
    cw = (cw.min(vw - px) & !1).max(2);
    ch = (ch.min(vh - py) & !1).max(2);
    (px, py, cw, ch)
}

fn publish_file(tmp_path: &Path, output: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(output).map_err(engine::err)?;
    engine::publish(tmp_path, output)
}

pub fn crop_video(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber video soubor.", "Select a video file."))?;
    let tmp = tempfile::tempdir().map_err(engine::err)?;
    let info = probe_json(path, tmp.path(), cancel)?;
    let vstream = info["streams"]
        .as_array()
        .and_then(|a| a.iter().find(|s| s["codec_type"] == "video"))
        .ok_or_else(|| tr(en, "Soubor neobsahuje obrazovou stopu.", "File has no video stream."))?;
    let vw = vstream["width"].as_u64().unwrap_or(0) as u32;
    let vh = vstream["height"].as_u64().unwrap_or(0) as u32;
    if vw < 4 || vh < 4 {
        return Err(tr(en, "Neplatné rozměry videa.", "Invalid video dimensions."));
    }
    let (px, py, cw, ch) = norm_crop_to_even_px(plan.crop_x, plan.crop_y, plan.crop_w, plan.crop_h, vw, vh);
    let sc = select_video_codec(plan.video_encoder, !plan.force_no_h264 && super::has_libx264(), en)?;
    let dst = tmp.path().join(format!("{}-vyrez.{}", stem_of(path), sc.ext));
    let mut cmd = engine::hidden(Command::new(tool("ffmpeg.exe")));
    cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-i"]).arg(path);
    cmd.args(["-vf", &format!("crop={cw}:{ch}:{px}:{py}")]);
    push_video_args(&mut cmd, sc);
    cmd.args(["-c:a", "copy"]).arg(&dst);
    let res = cmd.output().map_err(engine::err)?;
    if !res.status.success() {
        return Err(String::from_utf8_lossy(&res.stderr).trim().to_owned());
    }
    let saved = publish_file(&dst, output)?;
    Ok(Out {
        files: vec![saved],
        note: format!("{} {cw}×{ch} px @ ({px}, {py})", tr(en, "Výřez videa:", "Video cropped:")),
        ..Default::default()
    })
}

fn measure_max_volume_db(path: &Path) -> Option<f64> {
    let out = engine::hidden(Command::new(tool("ffmpeg.exe")))
        .args(["-hide_banner", "-i"])
        .arg(path)
        .args(["-af", "volumedetect", "-f", "null", "-"])
        .output()
        .ok()?;
    let txt = String::from_utf8_lossy(&out.stderr);
    for line in txt.lines() {
        if let Some(pos) = line.find("max_volume:") {
            let rest = line[pos + "max_volume:".len()..].trim();
            if let Some(num) = rest.split_whitespace().next() {
                if let Ok(v) = num.parse::<f64>() {
                    return Some(v);
                }
            }
        }
    }
    None
}

pub fn volume_booster(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber video nebo zvuk.", "Select a video or audio file."))?;
    let req_db = plan.boost_db.clamp(-20.0, 20.0);
    if req_db.abs() < 0.05 {
        return Err(tr(en, "Nastav změnu hlasitosti různou od 0 dB.", "Set a non-zero gain in dB."));
    }
    check_cancel(cancel, en)?;
    let mut applied_db = req_db;
    let mut limited = false;
    if plan.boost_guard && req_db > 0.0 && let Some(peak_db) = measure_max_volume_db(path) {
        let headroom = (-0.5 - peak_db).max(0.0) as f32;
        if applied_db > headroom {
            applied_db = headroom;
            limited = true;
        }
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("mp4").to_lowercase();
    let out_ext = if matches!(ext.as_str(), "mp4" | "mkv" | "webm" | "mov" | "mp3" | "wav" | "flac" | "ogg" | "m4a") {
        ext.as_str()
    } else {
        "mp4"
    };
    let tmp = tempfile::tempdir().map_err(engine::err)?;
    let dst = tmp.path().join(format!("{}-hlasitost.{out_ext}", stem_of(path)));
    let out = engine::hidden(Command::new(tool("ffmpeg.exe")))
        .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args(["-c:v", "copy", "-af", &format!("volume={applied_db:.2}dB")])
        .arg(&dst)
        .output()
        .map_err(engine::err)?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    let saved = publish_file(&dst, output)?;
    let note = if limited {
        format!(
            "{} {:+.1} dB ({} {:+.1} dB)",
            tr(en, "Použito:", "Applied:"),
            applied_db,
            tr(en, "omezeno ochranou proti přebuzení z", "capped against clipping from"),
            req_db
        )
    } else {
        format!("{} {:+.1} dB", tr(en, "Změna hlasitosti:", "Gain applied:"), applied_db)
    };
    Ok(Out { files: vec![saved], note, ..Default::default() })
}

pub fn nightcore(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber zvukový nebo video soubor.", "Select an audio or video file."))?;
    let speed = plan.nightcore_speed.clamp(1.05, 1.80);
    let tmp = tempfile::tempdir().map_err(engine::err)?;
    let info = probe_json(path, tmp.path(), cancel)?;
    let has_video = super::has_video_stream(&info);
    let sr = info["streams"]
        .as_array()
        .and_then(|a| a.iter().find(|s| s["codec_type"] == "audio"))
        .and_then(|s| s["sample_rate"].as_str())
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(44100.0);
    let new_rate = (sr * speed as f64).round() as u32;
    let af = format!("asetrate={new_rate},aresample={}", sr.round() as u32);
    let _ = probe_duration(&info);
    let dst;
    let mut cmd = engine::hidden(Command::new(tool("ffmpeg.exe")));
    cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-i"]).arg(path);
    if has_video {
        let sc = select_video_codec(plan.video_encoder, !plan.force_no_h264 && super::has_libx264(), en)?;
        dst = tmp.path().join(format!("{}-nightcore.{}", stem_of(path), sc.ext));
        cmd.args(["-vf", &format!("setpts=PTS/{speed:.4}"), "-af", &af]);
        push_video_args(&mut cmd, sc);
        cmd.args(["-c:a", sc.audio_codec]).arg(&dst);
    } else {
        dst = tmp.path().join(format!("{}-nightcore.mp3", stem_of(path)));
        cmd.args(["-af", &af, "-c:a", "libmp3lame", "-q:a", "2"]).arg(&dst);
    }
    let res = cmd.output().map_err(engine::err)?;
    if !res.status.success() {
        return Err(String::from_utf8_lossy(&res.stderr).trim().to_owned());
    }
    let saved = publish_file(&dst, output)?;
    Ok(Out {
        files: vec![saved],
        note: format!("Nightcore {speed:.2}× ({new_rate} Hz -> {} Hz)", sr.round() as u32),
        ..Default::default()
    })
}

pub fn webcam_capture(plan: &Plan, output: &Path, is_video: bool, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let device = plan.webcam_device.trim();
    if device.is_empty() {
        return Err(tr(
            en,
            "Vyber nebo zadej kameru (např. /dev/video0 v Linuxu nebo název kamery ve Windows).",
            "Select or enter a camera device (e.g. /dev/video0 on Linux or camera name on Windows).",
        ));
    }
    check_cancel(cancel, en)?;
    let tmp = tempfile::tempdir().map_err(engine::err)?;
    let dst = if is_video {
        tmp.path().join("webkamera.mp4")
    } else {
        tmp.path().join("webkamera.png")
    };
    let mut cmd = engine::hidden(Command::new(tool("ffmpeg.exe")));
    cmd.args(["-y", "-hide_banner", "-loglevel", "error"]);
    #[cfg(not(windows))]
    {
        cmd.args(["-f", "v4l2", "-i", device]);
    }
    #[cfg(windows)]
    {
        cmd.args(["-f", "dshow", "-i", &format!("video={device}")]);
    }
    if is_video {
        let secs = plan.webcam_duration_s.clamp(1, 300);
        let sc = select_video_codec(plan.video_encoder, !plan.force_no_h264 && super::has_libx264(), en)?;
        cmd.args(["-t", &secs.to_string()]);
        push_video_args(&mut cmd, sc);
        cmd.arg(&dst);
    } else {
        cmd.args(["-frames:v", "1"]).arg(&dst);
    }
    let res = cmd.output().map_err(engine::err)?;
    if !res.status.success() || !dst.is_file() {
        return Err(format!(
            "{}\n{}",
            String::from_utf8_lossy(&res.stderr).trim(),
            tr(en, "Zkontroluj, že je kamera připojená a nepoužívá ji jiný program.", "Check that the camera is connected and not busy.")
        ));
    }
    let saved = publish_file(&dst, output)?;
    Ok(Out {
        files: vec![saved],
        note: if is_video {
            format!("{} ({} s)", tr(en, "Záznam z webkamery uložen", "Webcam recording saved"), plan.webcam_duration_s.clamp(1, 300))
        } else {
            tr(en, "Snímek z webkamery uložen.", "Webcam snapshot saved.")
        },
        ..Default::default()
    })
}
