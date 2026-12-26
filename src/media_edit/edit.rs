//! FFmpeg editing & audio effect operations: trim, join, reverse audio, pitch
//! shift, fade in/out, 5-band EQ, mix tracks, slowed+reverb, 8D audio, ringtone.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{
    Action, Out, Plan, check_cancel, ffmpeg_cmd, has_audio_stream, has_libx264, has_video_stream,
    parse_time_seconds, probe_duration, probe_json, push_video_args, select_video_codec, stem_of,
    tr,
};
use crate::engine::{self, run as run_cmd};
use std::{fs, path::Path, sync::atomic::AtomicBool};

/// Chains `atempo` stages so any ratio in `(0.1, 10.0)` stays within FFmpeg's `[0.5, 2.0]` range.
/// Key, Czech and English names of the changed voices.
pub const VOICES: [(&str, &str, &str); 6] = [
    ("deep", "Hluboký", "Deep"),
    ("high", "Veverka", "Chipmunk"),
    ("robot", "Robot", "Robot"),
    ("echo", "Ozvěna", "Echo"),
    ("radio", "Staré rádio", "Old radio"),
    ("hall", "Velký sál", "Big hall"),
];

pub fn atempo_chain(mut ratio: f64) -> String {
    let mut parts = Vec::new();
    ratio = ratio.clamp(0.1, 10.0);
    while ratio > 2.0 {
        parts.push("atempo=2.0".to_owned());
        ratio /= 2.0;
    }
    while ratio < 0.5 {
        parts.push("atempo=0.5".to_owned());
        ratio *= 2.0;
    }
    parts.push(format!("atempo={ratio:.5}"));
    parts.join(",")
}

pub fn run(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    if plan.files.is_empty() {
        return Err(tr(en, "Vyber zvukový nebo video soubor.", "Select an audio or video file."));
    }
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let dir = temp.path();
    let x264_ok = !plan.force_no_h264 && has_libx264();
    let first = &plan.files[0];
    let stem = stem_of(first);

    match plan.action {
        Action::Trim => {
            let start = parse_time_seconds(&plan.start_time)
                .ok_or_else(|| tr(en, "Neplatný čas začátku (třeba 0 nebo 1:30).", "Invalid start time (e.g. 0 or 1:30)."))?;
            let end = parse_time_seconds(&plan.end_time)
                .ok_or_else(|| tr(en, "Neplatný čas konce (třeba 10 nebo 2:15).", "Invalid end time (e.g. 10 or 2:15)."))?;
            if end <= start {
                return Err(tr(en, "Konec musí být větší než začátek.", "End time must be greater than start time."));
            }
            let info = probe_json(first, dir, cancel)?;
            let is_video = has_video_stream(&info);
            let mut cmd = ffmpeg_cmd(dir);
            cmd.args(["-ss", &format!("{start:.3}"), "-to", &format!("{end:.3}"), "-i"]).arg(first);
            let (out_path, note, ext) = if is_video {
                let sc = select_video_codec(plan.video_encoder, x264_ok, en)?;
                push_video_args(&mut cmd, sc);
                if has_audio_stream(&info) {
                    cmd.args(["-c:a", sc.audio_codec, "-b:a", "192k"]);
                } else {
                    cmd.arg("-an");
                }
                let p = dir.join(format!("{stem} - trim.{}", sc.ext));
                cmd.arg(&p);
                let fb = if sc.used_fallback { " (fallback mpeg4)" } else { "" };
                (p, format!("{start:.1}–{end:.1} s · {}{fb}", sc.codec), sc.ext)
            } else {
                cmd.args(["-vn", "-c:a", "libmp3lame", "-q:a", "2"]);
                let p = dir.join(format!("{stem} - trim.mp3"));
                cmd.arg(&p);
                (p, format!("{start:.1}–{end:.1} s · MP3"), "mp3")
            };
            run_cmd(cmd, dir, cancel)?;
            let final_path = engine::publish(&out_path, output)?;
            Ok(Out { text: note.clone(), note, extension: ext, files: vec![final_path] })
        }
        Action::Join => {
            if plan.files.len() < 2 {
                return Err(tr(en, "Vyber aspoň dva soubory ke spojení.", "Select at least two files to join."));
            }
            let mut infos = Vec::with_capacity(plan.files.len());
            for f in &plan.files {
                check_cancel(cancel, en)?;
                infos.push(probe_json(f, dir, cancel)?);
            }
            let any_video = infos.iter().any(has_video_stream);
            let mut cmd = ffmpeg_cmd(dir);
            for f in &plan.files {
                cmd.arg("-i").arg(f);
            }
            let (out_path, ext, note) = if any_video {
                let sc = select_video_codec(plan.video_encoder, x264_ok, en)?;
                let mut fc = String::new();
                for (i, info) in infos.iter().enumerate() {
                    fc.push_str(&format!("[{i}:v]scale=1280:720:force_original_aspect_ratio=decrease,pad=1280:720:(ow-iw)/2:(oh-ih)/2,setsar=1,fps=30,format=yuv420p[v{i}];"));
                    if has_audio_stream(info) {
                        fc.push_str(&format!("[{i}:a]aformat=sample_rates=48000:channel_layouts=stereo[a{i}];"));
                    } else {
                        let dur = probe_duration(info).unwrap_or(1.0);
                        fc.push_str(&format!("anullsrc=r=48000:cl=stereo:d={dur:.3}[a{i}];"));
                    }
                }
                for i in 0..infos.len() {
                    fc.push_str(&format!("[v{i}][a{i}]"));
                }
                fc.push_str(&format!("concat=n={}:v=1:a=1[v][a]", infos.len()));
                cmd.args(["-filter_complex", &fc, "-map", "[v]", "-map", "[a]"]);
                push_video_args(&mut cmd, sc);
                cmd.args(["-c:a", sc.audio_codec, "-b:a", "192k"]);
                let p = dir.join(format!("spojene.{}", sc.ext));
                cmd.arg(&p);
                let fb = if sc.used_fallback { " (fallback mpeg4)" } else { "" };
                (p, sc.ext, format!("{} {} · {}{fb}", plan.files.len(), tr(en, "souborů", "files"), sc.codec))
            } else {
                let mut fc = String::new();
                for i in 0..infos.len() {
                    fc.push_str(&format!("[{i}:a]aformat=sample_rates=48000:channel_layouts=stereo[a{i}];"));
                }
                for i in 0..infos.len() {
                    fc.push_str(&format!("[a{i}]"));
                }
                fc.push_str(&format!("concat=n={}:v=0:a=1[a]", infos.len()));
                cmd.args(["-filter_complex", &fc, "-map", "[a]", "-c:a", "libmp3lame", "-q:a", "2"]);
                let p = dir.join("spojene.mp3");
                cmd.arg(&p);
                (p, "mp3", format!("{} {} · MP3", plan.files.len(), tr(en, "stop", "tracks")))
            };
            run_cmd(cmd, dir, cancel)?;
            let final_path = engine::publish(&out_path, output)?;
            Ok(Out { text: note.clone(), note, extension: ext, files: vec![final_path] })
        }
        Action::ReverseAudio => {
            let p = dir.join(format!("{stem} - pozpatku.mp3"));
            let mut cmd = ffmpeg_cmd(dir);
            cmd.arg("-i").arg(first).args(["-vn", "-af", "areverse", "-c:a", "libmp3lame", "-q:a", "2"]).arg(&p);
            run_cmd(cmd, dir, cancel)?;
            let final_path = engine::publish(&p, output)?;
            Ok(Out { note: "areverse".into(), extension: "mp3", files: vec![final_path], ..Default::default() })
        }
        Action::PitchShift => {
            let semi = plan.semitones.clamp(-12.0, 12.0) as f64;
            let info = probe_json(first, dir, cancel)?;
            let sr = info["streams"]
                .as_array()
                .and_then(|arr| arr.iter().find(|s| s["codec_type"] == "audio"))
                .and_then(|s| s["sample_rate"].as_str())
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|&r| r >= 8000.0)
                .unwrap_or(44100.0);
            let factor = 2.0_f64.powf(semi / 12.0);
            let af = format!("asetrate={:.0},aresample=48000,{}", sr * factor, atempo_chain(1.0 / factor));
            let p = dir.join(format!("{stem} - pitch.mp3"));
            let mut cmd = ffmpeg_cmd(dir);
            cmd.arg("-i").arg(first).args(["-vn", "-af", &af, "-c:a", "libmp3lame", "-q:a", "2"]).arg(&p);
            run_cmd(cmd, dir, cancel)?;
            let final_path = engine::publish(&p, output)?;
            let note = format!("{semi:+.1} st");
            Ok(Out { text: note.clone(), note, extension: "mp3", files: vec![final_path] })
        }
        Action::VoicePreset => {
            let (key, _, name) = VOICES[plan.voice.min(VOICES.len() - 1)];
            // The pitch changes and the speed stays.
            let pitch = |semi: f64| {
                let factor = 2.0_f64.powf(semi / 12.0);
                format!("aresample=48000,asetrate={:.0},aresample=48000,{}", 48_000. * factor, atempo_chain(1.0 / factor))
            };
            let af = match key {
                "deep" => pitch(-5.),
                "high" => pitch(8.),
                "robot" => "aresample=48000,afftfilt=real='hypot(re,im)*sin(0)':imag='hypot(re,im)*cos(0)':win_size=512:overlap=0.75".into(),
                "echo" => "aecho=0.8:0.8:350|700:0.45|0.2".into(),
                "radio" => "highpass=f=400,lowpass=f=3000,acompressor=threshold=0.1:ratio=6:attack=5:release=80,volume=1.6,alimiter=limit=0.9".into(),
                _ => "aecho=0.8:0.85:43|71|113|167:0.45|0.35|0.28|0.2".to_owned(),
            };
            let p = dir.join(format!("{stem} - {key}.mp3"));
            let mut cmd = ffmpeg_cmd(dir);
            cmd.arg("-i").arg(first).args(["-vn", "-af", &af, "-c:a", "libmp3lame", "-q:a", "2"]).arg(&p);
            run_cmd(cmd, dir, cancel)?;
            Ok(Out { note: name.into(), extension: "mp3", files: vec![engine::publish(&p, output)?], ..Default::default() })
        }
        Action::Fade => {
            let info = probe_json(first, dir, cancel)?;
            let dur = probe_duration(&info).unwrap_or(10.0);
            let fi = plan.fade_in_s.clamp(0.0, dur / 2.0);
            let fo = plan.fade_out_s.clamp(0.0, dur / 2.0);
            let mut filters = Vec::new();
            if fi > 0.01 {
                filters.push(format!("afade=t=in:st=0:d={fi:.3}"));
            }
            if fo > 0.01 {
                let st = (dur - fo).max(0.0);
                filters.push(format!("afade=t=out:st={st:.3}:d={fo:.3}"));
            }
            let af = if filters.is_empty() { "anull".to_owned() } else { filters.join(",") };
            let p = dir.join(format!("{stem} - fade.mp3"));
            let mut cmd = ffmpeg_cmd(dir);
            cmd.arg("-i").arg(first).args(["-vn", "-af", &af, "-c:a", "libmp3lame", "-q:a", "2"]).arg(&p);
            run_cmd(cmd, dir, cancel)?;
            let final_path = engine::publish(&p, output)?;
            let note = format!("in {fi:.1} s · out {fo:.1} s");
            Ok(Out { text: note.clone(), note, extension: "mp3", files: vec![final_path] })
        }
        Action::Equalizer => {
            const FREQS: [u32; 5] = [60, 230, 910, 3600, 14000];
            let mut filters = Vec::new();
            for (freq, &gain) in FREQS.iter().zip(&plan.eq_bands) {
                let g = gain.clamp(-12.0, 12.0);
                if g.abs() > 0.05 {
                    filters.push(format!("equalizer=f={freq}:t=q:w=1.2:g={g:.1}"));
                }
            }
            let af = if filters.is_empty() { "anull".to_owned() } else { filters.join(",") };
            let p = dir.join(format!("{stem} - eq.mp3"));
            let mut cmd = ffmpeg_cmd(dir);
            cmd.arg("-i").arg(first).args(["-vn", "-af", &af, "-c:a", "libmp3lame", "-q:a", "2"]).arg(&p);
            run_cmd(cmd, dir, cancel)?;
            let final_path = engine::publish(&p, output)?;
            Ok(Out { note: "5-band EQ".into(), extension: "mp3", files: vec![final_path], ..Default::default() })
        }
        Action::MixTracks => {
            if plan.files.len() < 2 {
                return Err(tr(en, "Vyber aspoň dva soubory ke smíchání.", "Select at least two tracks to mix."));
            }
            let mut cmd = ffmpeg_cmd(dir);
            for f in &plan.files {
                cmd.arg("-i").arg(f);
            }
            let af = format!("amix=inputs={}:duration=longest:dropout_transition=2", plan.files.len());
            let p = dir.join("mix.mp3");
            cmd.args(["-filter_complex", &af, "-vn", "-c:a", "libmp3lame", "-q:a", "2"]).arg(&p);
            run_cmd(cmd, dir, cancel)?;
            let final_path = engine::publish(&p, output)?;
            let note = format!("{} {}", plan.files.len(), tr(en, "smíchaných stop", "mixed tracks"));
            Ok(Out { text: note.clone(), note, extension: "mp3", files: vec![final_path] })
        }
        Action::SlowedReverb => {
            let factor = plan.slow_factor.clamp(0.5, 1.0) as f64;
            let wet = plan.reverb_wet.clamp(0.1, 0.9);
            let info = probe_json(first, dir, cancel)?;
            let sr = info["streams"]
                .as_array()
                .and_then(|arr| arr.iter().find(|s| s["codec_type"] == "audio"))
                .and_then(|s| s["sample_rate"].as_str())
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|&r| r >= 8000.0)
                .unwrap_or(44100.0);
            let af = format!(
                "asetrate={:.0},aresample=48000,aecho=0.8:0.88:60|120:{wet:.2}|{:.2}",
                sr * factor,
                (wet * 0.7).min(0.9)
            );
            let p = dir.join(format!("{stem} - slowed-reverb.mp3"));
            let mut cmd = ffmpeg_cmd(dir);
            cmd.arg("-i").arg(first).args(["-vn", "-af", &af, "-c:a", "libmp3lame", "-q:a", "2"]).arg(&p);
            run_cmd(cmd, dir, cancel)?;
            let final_path = engine::publish(&p, output)?;
            Ok(Out { note: format!("{factor:.2}× + reverb"), extension: "mp3", files: vec![final_path], ..Default::default() })
        }
        Action::Audio8D => {
            let af = "aformat=channel_layouts=stereo,apulsator=hz=0.125:amount=0.85,aecho=0.8:0.85:40:0.25";
            let p = dir.join(format!("{stem} - 8d.mp3"));
            let mut cmd = ffmpeg_cmd(dir);
            cmd.arg("-i").arg(first).args(["-vn", "-af", af, "-c:a", "libmp3lame", "-q:a", "2"]).arg(&p);
            run_cmd(cmd, dir, cancel)?;
            let final_path = engine::publish(&p, output)?;
            Ok(Out { note: "8D spatial audio".into(), extension: "mp3", files: vec![final_path], ..Default::default() })
        }
        Action::Ringtone => {
            let start = parse_time_seconds(&plan.start_time).unwrap_or(0.0);
            let len = plan.ringtone_len_s.clamp(5, 45) as f64;
            let fade_out_start = (len - 1.5).max(0.0);
            let af = format!("loudnorm=I=-14:TP=-1.0:LRA=11,afade=t=in:st=0:d=0.5,afade=t=out:st={fade_out_start:.2}:d=1.5");
            let p = dir.join(format!("{stem} - vyzvaneni.mp3"));
            let mut cmd = ffmpeg_cmd(dir);
            cmd.args(["-ss", &format!("{start:.3}"), "-t", &format!("{len:.2}"), "-i"])
                .arg(first)
                .args(["-vn", "-af", &af, "-c:a", "libmp3lame", "-b:a", "192k"])
                .arg(&p);
            run_cmd(cmd, dir, cancel)?;
            let final_path = engine::publish(&p, output)?;
            Ok(Out { note: format!("{len:.0} s ringtone"), extension: "mp3", files: vec![final_path], ..Default::default() })
        }
        _ => Err(tr(en, "Neznámá akce.", "Unknown action.")),
    }
}
