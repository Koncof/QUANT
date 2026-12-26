//! Media inspection & analysis: ffprobe metadata report, spectrogram &
//! waveform PNG rendering, EBU R128 LUFS loudness metering, BPM estimation
//! from decoded PCM onset autocorrelation, and reading/editing tags.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Action, Out, Plan, check_cancel, ffmpeg_cmd, probe_json, stem_of, tr};
use crate::engine::{self, run as run_cmd, tool};
use std::{fs, path::Path, process::Command, sync::atomic::AtomicBool};

/// Estimates BPM from mono float PCM sampled at `sample_rate` using onset energy
/// autocorrelation in the 60..200 BPM band.
pub fn estimate_bpm(samples: &[f32], sample_rate: u32) -> Option<(f64, f64)> {
    let sr = sample_rate as f64;
    let hop = 256usize;
    if samples.len() < hop * 40 {
        return None;
    }
    let mut energy = Vec::with_capacity(samples.len() / hop);
    for chunk in samples.chunks_exact(hop) {
        let e: f64 = chunk.iter().map(|&s| (s as f64) * (s as f64)).sum::<f64>() / hop as f64;
        energy.push(e.sqrt());
    }
    // Positive half-wave rectified onset difference.
    let mut onset = Vec::with_capacity(energy.len().saturating_sub(1));
    for w in energy.windows(2) {
        onset.push((w[1] - w[0]).max(0.0));
    }
    let env_rate = sr / hop as f64;
    let mean: f64 = onset.iter().sum::<f64>() / onset.len().max(1) as f64;
    let centered: Vec<f64> = onset.iter().map(|&x| x - mean).collect();
    let var: f64 = centered.iter().map(|&x| x * x).sum();
    if var <= 1e-9 {
        return None;
    }
    let min_lag = (env_rate * 60.0 / 200.0).floor().max(2.0) as usize;
    let max_lag = (env_rate * 60.0 / 60.0).ceil().min((centered.len() / 2) as f64) as usize;
    if max_lag <= min_lag {
        return None;
    }
    let mut best_lag = min_lag;
    let mut best_score = f64::NEG_INFINITY;
    for lag in min_lag..=max_lag {
        let mut sum = 0.0;
        let count = centered.len() - lag;
        for i in 0..count {
            sum += centered[i] * centered[i + lag];
        }
        let norm = sum / var;
        if norm > best_score {
            best_score = norm;
            best_lag = lag;
        }
    }
    let bpm = (env_rate * 60.0) / best_lag as f64;
    Some((bpm, best_score.clamp(0.0, 1.0)))
}

fn parse_ebur128(stderr: &str) -> (Option<f64>, Option<f64>, Option<f64>) {
    let mut integrated = None;
    let mut lra = None;
    let mut true_peak = None;
    for line in stderr.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("I:")
            && let Some(num) = rest.split_whitespace().next()
            && let Ok(v) = num.parse::<f64>()
        {
            integrated = Some(v);
        } else if let Some(rest) = t.strip_prefix("LRA:")
            && let Some(num) = rest.split_whitespace().next()
            && let Ok(v) = num.parse::<f64>()
        {
            lra = Some(v);
        } else if let Some(rest) = t.strip_prefix("Peak:")
            && let Some(num) = rest.split_whitespace().next()
            && let Ok(v) = num.parse::<f64>()
        {
            true_peak = Some(v);
        }
    }
    (integrated, lra, true_peak)
}

pub fn run(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let first = plan.files.first().ok_or_else(|| tr(en, "Vyber zvukový nebo video soubor.", "Select an audio or video file."))?;
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let dir = temp.path();
    let stem = stem_of(first);

    match plan.action {
        Action::Inspect => {
            let info = probe_json(first, dir, cancel)?;
            let fmt = &info["format"];
            let mut lines = vec![
                format!("{}: {}", tr(en, "Formát", "Format"), fmt["format_long_name"].as_str().unwrap_or("?")),
                format!("{}: {} s", tr(en, "Délka", "Duration"), fmt["duration"].as_str().unwrap_or("?")),
                format!("{}: {} B", tr(en, "Velikost", "Size"), fmt["size"].as_str().unwrap_or("?")),
                format!("{}: {} b/s", tr(en, "Datový tok", "Bitrate"), fmt["bit_rate"].as_str().unwrap_or("?")),
            ];
            if let Some(streams) = info["streams"].as_array() {
                for (i, s) in streams.iter().enumerate() {
                    let kind = s["codec_type"].as_str().unwrap_or("?");
                    let codec = s["codec_name"].as_str().unwrap_or("?");
                    if kind == "video" {
                        let w = s["width"].as_u64().unwrap_or(0);
                        let h = s["height"].as_u64().unwrap_or(0);
                        let fps = s["r_frame_rate"].as_str().unwrap_or("?");
                        lines.push(format!("Stream #{i} [video]: {codec}, {w}×{h}, {fps} fps"));
                    } else if kind == "audio" {
                        let sr = s["sample_rate"].as_str().unwrap_or("?");
                        let ch = s["channels"].as_u64().unwrap_or(0);
                        lines.push(format!("Stream #{i} [audio]: {codec}, {sr} Hz, {ch} ch"));
                    } else {
                        lines.push(format!("Stream #{i} [{kind}]: {codec}"));
                    }
                }
            }
            Ok(Out { text: lines.join("\n"), note: "ffprobe".into(), extension: "txt", ..Default::default() })
        }
        Action::Spectrogram => {
            let out_path = dir.join(format!("{stem} - spektrogram.png"));
            let mut cmd = ffmpeg_cmd(dir);
            cmd.arg("-i")
                .arg(first)
                .args(["-lavfi", "showspectrumpic=s=1280x512:legend=1:color=intensity"])
                .arg(&out_path);
            run_cmd(cmd, dir, cancel)?;
            let final_path = engine::publish(&out_path, output)?;
            Ok(Out { note: "1280×512 PNG".into(), extension: "png", files: vec![final_path], ..Default::default() })
        }
        Action::WaveformImage => {
            let out_path = dir.join(format!("{stem} - vlna.png"));
            let mut cmd = ffmpeg_cmd(dir);
            cmd.arg("-i")
                .arg(first)
                .args(["-filter_complex", "showwavespic=s=1280x320:colors=0x38bdf8"])
                .args(["-frames:v", "1"])
                .arg(&out_path);
            run_cmd(cmd, dir, cancel)?;
            let final_path = engine::publish(&out_path, output)?;
            Ok(Out { note: "1280×320 PNG".into(), extension: "png", files: vec![final_path], ..Default::default() })
        }
        Action::LoudnessLufs => {
            check_cancel(cancel, en)?;
            let out = engine::hidden(Command::new(tool("ffmpeg.exe")))
                .args(["-nostdin", "-hide_banner", "-i"])
                .arg(first)
                .args(["-af", "ebur128=peak=true", "-f", "null", "-"])
                .current_dir(dir)
                .output()
                .map_err(engine::err)?;
            let stderr = String::from_utf8_lossy(&out.stderr);
            let (lufs, lra, peak) = parse_ebur128(&stderr);
            let Some(i_val) = lufs else {
                return Err(tr(en, "Nepodařilo se změřit hlasitost (má soubor zvukovou stopu?).", "Could not measure loudness (does the file have audio?)."));
            };
            let text = format!(
                "{}: {i_val:.1} LUFS\nLRA: {} LU\nTrue Peak: {} dBTP\n\n{}: -14 LUFS ({}), -16 LUFS ({}), -23 LUFS (EBU R128)",
                tr(en, "Integrovaná hlasitost", "Integrated loudness"),
                lra.map(|v| format!("{v:.1}")).unwrap_or_else(|| "?".into()),
                peak.map(|v| format!("{v:.1}")).unwrap_or_else(|| "?".into()),
                tr(en, "Cíle", "Targets"),
                tr(en, "streaming", "streaming"),
                tr(en, "podcast", "podcast"),
            );
            Ok(Out { text, note: format!("{i_val:.1} LUFS"), extension: "txt", ..Default::default() })
        }
        Action::BpmDetect => {
            let raw_path = dir.join("bpm.f32");
            let mut cmd = ffmpeg_cmd(dir);
            cmd.arg("-i")
                .arg(first)
                .args(["-vn", "-ac", "1", "-ar", "11025", "-t", "90", "-f", "f32le"])
                .arg(&raw_path);
            run_cmd(cmd, dir, cancel)?;
            let bytes = fs::read(&raw_path).map_err(engine::err)?;
            let samples: Vec<f32> = bytes
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect();
            let Some((bpm, conf)) = estimate_bpm(&samples, 11025) else {
                return Err(tr(en, "Nepodařilo se odhadnout BPM (zvuk je moc krátký nebo tichý).", "Could not estimate BPM (audio too short or silent)."));
            };
            let note = format!("{bpm:.1} BPM ({:.0} %)", conf * 100.0);
            let text = format!(
                "{}: {bpm:.1} BPM\n{}: {:.1} BPM / {:.1} BPM\n{}: {:.0} %",
                tr(en, "Odhad tempa", "Estimated tempo"),
                tr(en, "Poloviční / dvojnásobné", "Half / double"),
                bpm / 2.0,
                bpm * 2.0,
                tr(en, "Spolehlivost", "Confidence"),
                conf * 100.0
            );
            Ok(Out { text, note, extension: "txt", ..Default::default() })
        }
        Action::ReadTags => {
            let info = probe_json(first, dir, cancel)?;
            let tags = info["format"]["tags"].as_object();
            let mut lines = Vec::new();
            if let Some(map) = tags {
                for (k, v) in map {
                    lines.push(format!("{k}: {}", v.as_str().unwrap_or_default()));
                }
            }
            let text = if lines.is_empty() {
                tr(en, "Soubor nemá žádné štítky.", "File has no tags.")
            } else {
                lines.join("\n")
            };
            Ok(Out { text, note: format!("{} {}", lines.len(), tr(en, "štítků", "tags")), extension: "txt", ..Default::default() })
        }
        Action::EditTags => {
            let ext = first
                .extension()
                .and_then(|s| s.to_str())
                .map(str::to_ascii_lowercase)
                .filter(|e| matches!(e.as_str(), "mp3" | "m4a" | "flac" | "ogg" | "wav" | "mp4" | "mkv"))
                .unwrap_or_else(|| "mp3".into());
            let out_path = dir.join(format!("{stem} - tags.{ext}"));
            let mut cmd = ffmpeg_cmd(dir);
            cmd.arg("-i").arg(first).args(["-c", "copy"]);
            for (key, val) in [
                ("title", &plan.tag_title),
                ("artist", &plan.tag_artist),
                ("album", &plan.tag_album),
                ("date", &plan.tag_year),
                ("genre", &plan.tag_genre),
                ("comment", &plan.tag_comment),
            ] {
                if !val.trim().is_empty() {
                    cmd.args(["-metadata", &format!("{key}={}", val.trim())]);
                }
            }
            cmd.arg(&out_path);
            run_cmd(cmd, dir, cancel)?;
            let final_path = engine::publish(&out_path, output)?;
            Ok(Out {
                note: tr(en, "Štítky aktualizovány bez překódování.", "Tags updated without re-encoding."),
                extension: "mp3",
                files: vec![final_path],
                ..Default::default()
            })
        }
        _ => Err(tr(en, "Neznámá akce.", "Unknown action.")),
    }
}
