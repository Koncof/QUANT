//! Pure-Rust WAV audio generator (44.1 kHz, 16-bit PCM): pure tones,
//! linear/logarithmic frequency sweeps, white/pink/brown noise, DTMF keypad
//! tones, binaural beats (stereo), and metronome.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Action, NoiseKind, Out, Plan, SweepMode, WaveKind, check_cancel, tr};
use crate::engine;
use rand::{Rng, SeedableRng};
use std::{
    f64::consts::TAU,
    fs,
    path::Path,
    sync::atomic::AtomicBool,
};

pub const SAMPLE_RATE: u32 = 44_100;

/// Encodes interleaved i16 samples into a standard RIFF WAVE byte buffer.
pub fn encode_wav(samples: &[i16], channels: u16, sample_rate: u32) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let byte_rate = sample_rate * u32::from(channels) * 2;
    let block_align = channels * 2;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    out.extend_from_slice(&1u16.to_le_bytes());  // PCM format
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

fn to_i16(x: f64) -> i16 {
    (x.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

fn osc(kind: WaveKind, phase: f64) -> f64 {
    let p = phase.rem_euclid(1.0);
    match kind {
        WaveKind::Sine => (p * TAU).sin(),
        WaveKind::Square => if p < 0.5 { 1.0 } else { -1.0 },
        WaveKind::Triangle => if p < 0.5 { 4.0 * p - 1.0 } else { 3.0 - 4.0 * p },
        WaveKind::Sawtooth => 2.0 * p - 1.0,
    }
}

pub fn synth_tone(freq: f64, duration_s: f64, volume: f32, kind: WaveKind) -> Vec<i16> {
    let f = freq.clamp(20.0, 20_000.0);
    let frames = (duration_s.clamp(0.05, 120.0) * SAMPLE_RATE as f64).round() as usize;
    let vol = volume.clamp(0.0, 1.0) as f64;
    let fade = (SAMPLE_RATE as usize / 200).min(frames / 4).max(1);
    let mut out = Vec::with_capacity(frames);
    let mut phase = 0.0;
    for i in 0..frames {
        let env = if i < fade {
            i as f64 / fade as f64
        } else if i + fade >= frames {
            (frames - i) as f64 / fade as f64
        } else {
            1.0
        };
        out.push(to_i16(osc(kind, phase) * vol * env));
        phase += f / SAMPLE_RATE as f64;
    }
    out
}

pub fn synth_sweep(f0: f64, f1: f64, duration_s: f64, volume: f32, mode: SweepMode) -> Vec<i16> {
    let start = f0.clamp(20.0, 20_000.0);
    let end = f1.clamp(20.0, 20_000.0);
    let dur = duration_s.clamp(0.1, 120.0);
    let frames = (dur * SAMPLE_RATE as f64).round() as usize;
    let vol = volume.clamp(0.0, 1.0) as f64;
    let mut out = Vec::with_capacity(frames);
    let mut phase = 0.0;
    for i in 0..frames {
        let t = i as f64 / frames.max(1) as f64;
        let freq = match mode {
            SweepMode::Linear => start + (end - start) * t,
            SweepMode::Log => start * (end / start).powf(t),
        };
        out.push(to_i16((phase * TAU).sin() * vol));
        phase += freq / SAMPLE_RATE as f64;
    }
    out
}

pub fn synth_noise(kind: NoiseKind, duration_s: f64, volume: f32, seed: u64) -> Vec<i16> {
    let frames = (duration_s.clamp(0.1, 120.0) * SAMPLE_RATE as f64).round() as usize;
    let vol = volume.clamp(0.0, 1.0) as f64;
    let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
    let mut out = Vec::with_capacity(frames);
    // Paul Kellet pink-noise filter state.
    let (mut b0, mut b1, mut b2, mut b3, mut b4, mut b5, mut b6) = (0.0f64, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let mut brown = 0.0f64;
    for _ in 0..frames {
        let white: f64 = rng.gen_range(-1.0..=1.0);
        let sample = match kind {
            NoiseKind::White => white,
            NoiseKind::Pink => {
                b0 = 0.99886 * b0 + white * 0.0555179;
                b1 = 0.99332 * b1 + white * 0.0750759;
                b2 = 0.96900 * b2 + white * 0.1538520;
                b3 = 0.86650 * b3 + white * 0.3104856;
                b4 = 0.55000 * b4 + white * 0.5329522;
                b5 = -0.7616 * b5 - white * 0.0168980;
                let pink = b0 + b1 + b2 + b3 + b4 + b5 + b6 + white * 0.5362;
                b6 = white * 0.115926;
                pink * 0.11
            }
            NoiseKind::Brown => {
                brown = (brown + 0.02 * white) / 1.02;
                brown * 3.5
            }
        };
        out.push(to_i16(sample * vol));
    }
    out
}

pub fn dtmf_freqs(key: char) -> Option<(f64, f64)> {
    const ROWS: [f64; 4] = [697.0, 770.0, 852.0, 941.0];
    const COLS: [f64; 4] = [1209.0, 1336.0, 1477.0, 1633.0];
    const GRID: [&str; 4] = ["123A", "456B", "789C", "*0#D"];
    let up = key.to_ascii_uppercase();
    for (r, row) in GRID.iter().enumerate() {
        if let Some(c) = row.find(up) {
            return Some((ROWS[r], COLS[c]));
        }
    }
    None
}

pub fn synth_dtmf(keys: &str, tone_ms: u32, gap_ms: u32, volume: f32) -> Result<Vec<i16>, String> {
    let tone_frames = ((tone_ms.clamp(20, 2000) as f64 / 1000.0) * SAMPLE_RATE as f64).round() as usize;
    let gap_frames = ((gap_ms.clamp(0, 2000) as f64 / 1000.0) * SAMPLE_RATE as f64).round() as usize;
    let vol = volume.clamp(0.0, 1.0) as f64 * 0.5;
    let mut out = Vec::new();
    let mut count = 0usize;
    for ch in keys.chars() {
        if ch.is_whitespace() || ch == '-' { continue; }
        let Some((fr, fc)) = dtmf_freqs(ch) else {
            return Err(format!("Unknown DTMF key: {ch}"));
        };
        if count >= 200 { break; }
        count += 1;
        let fade = (SAMPLE_RATE as usize / 200).min(tone_frames / 4).max(1);
        for i in 0..tone_frames {
            let t = i as f64 / SAMPLE_RATE as f64;
            let env = if i < fade { i as f64 / fade as f64 } else if i + fade >= tone_frames { (tone_frames - i) as f64 / fade as f64 } else { 1.0 };
            let s = ((TAU * fr * t).sin() + (TAU * fc * t).sin()) * vol * env;
            out.push(to_i16(s));
        }
        out.extend(std::iter::repeat_n(0i16, gap_frames));
    }
    if out.is_empty() {
        return Err("Enter DTMF keys (0-9, *, #, A-D).".into());
    }
    Ok(out)
}

/// Returns interleaved stereo `[L, R, L, R, ...]` samples.
pub fn synth_binaural(carrier_hz: f64, beat_hz: f64, duration_s: f64, volume: f32) -> Vec<i16> {
    let f_l = carrier_hz.clamp(40.0, 10_000.0);
    let f_r = (f_l + beat_hz.clamp(0.5, 100.0)).clamp(40.0, 10_000.0);
    let frames = (duration_s.clamp(0.2, 300.0) * SAMPLE_RATE as f64).round() as usize;
    let vol = volume.clamp(0.0, 1.0) as f64;
    let fade = (SAMPLE_RATE as usize / 20).min(frames / 4).max(1);
    let mut out = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let t = i as f64 / SAMPLE_RATE as f64;
        let env = if i < fade { i as f64 / fade as f64 } else if i + fade >= frames { (frames - i) as f64 / fade as f64 } else { 1.0 };
        out.push(to_i16((TAU * f_l * t).sin() * vol * env));
        out.push(to_i16((TAU * f_r * t).sin() * vol * env));
    }
    out
}

pub fn synth_metronome(bpm: f64, beats_per_bar: u32, duration_s: f64, volume: f32) -> Vec<i16> {
    let bpm = bpm.clamp(20.0, 300.0);
    let bar = beats_per_bar.clamp(1, 16);
    let frames = (duration_s.clamp(1.0, 300.0) * SAMPLE_RATE as f64).round() as usize;
    let beat_len = ((60.0 / bpm) * SAMPLE_RATE as f64).round().max(1.0) as usize;
    let click_len = (SAMPLE_RATE as usize / 25).min(beat_len);
    let vol = volume.clamp(0.0, 1.0) as f64;
    let mut out = vec![0i16; frames];
    let mut beat_idx = 0u32;
    let mut pos = 0usize;
    while pos < frames {
        let freq = if beat_idx.is_multiple_of(bar) { 1200.0 } else { 800.0 };
        for i in 0..click_len.min(frames - pos) {
            let t = i as f64 / SAMPLE_RATE as f64;
            let env = (-t * 70.0).exp();
            out[pos + i] = to_i16((TAU * freq * t).sin() * env * vol);
        }
        beat_idx += 1;
        pos += beat_len;
    }
    out
}

pub fn run(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    check_cancel(cancel, en)?;
    let (samples, channels, stem, summary) = match plan.action {
        Action::SynthTone => (
            synth_tone(plan.synth_freq, plan.synth_duration_s, plan.synth_volume, plan.wave_kind),
            1u16,
            format!("ton-{}hz", plan.synth_freq.round() as u32),
            format!("{:.1} Hz · {:.1} s · {:?}", plan.synth_freq, plan.synth_duration_s, plan.wave_kind),
        ),
        Action::SynthSweep => (
            synth_sweep(plan.synth_freq, plan.synth_freq_end, plan.synth_duration_s, plan.synth_volume, plan.sweep_mode),
            1,
            format!("sweep-{}-{}", plan.synth_freq.round() as u32, plan.synth_freq_end.round() as u32),
            format!("{:.0} → {:.0} Hz · {:.1} s ({:?})", plan.synth_freq, plan.synth_freq_end, plan.synth_duration_s, plan.sweep_mode),
        ),
        Action::SynthNoise => (
            synth_noise(plan.noise_kind, plan.synth_duration_s, plan.synth_volume, 42),
            1,
            format!("sum-{:?}", plan.noise_kind).to_lowercase(),
            format!("{:?} · {:.1} s", plan.noise_kind, plan.synth_duration_s),
        ),
        Action::SynthDtmf => (
            synth_dtmf(&plan.dtmf_keys, plan.dtmf_tone_ms, plan.dtmf_gap_ms, plan.synth_volume)?,
            1,
            "dtmf".into(),
            format!("DTMF: {}", plan.dtmf_keys.trim()),
        ),
        Action::SynthBinaural => (
            synth_binaural(plan.synth_freq, plan.binaural_beat_hz, plan.synth_duration_s, plan.synth_volume),
            2,
            format!("binaural-{}hz", plan.binaural_beat_hz.round() as u32),
            format!("L {:.1} Hz / R {:.1} Hz (Δ {:.1} Hz)", plan.synth_freq, plan.synth_freq + plan.binaural_beat_hz, plan.binaural_beat_hz),
        ),
        Action::SynthMetronome => (
            synth_metronome(plan.bpm, plan.beats_per_bar, plan.synth_duration_s, plan.synth_volume),
            1,
            format!("metronom-{}bpm", plan.bpm.round() as u32),
            format!("{:.0} BPM · {}/4 · {:.1} s", plan.bpm, plan.beats_per_bar, plan.synth_duration_s),
        ),
        _ => return Err(tr(en, "Neznámá akce.", "Unknown action.")),
    };
    let wav = encode_wav(&samples, channels, SAMPLE_RATE);
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let p = temp.path().join(format!("{stem}.wav"));
    fs::write(&p, &wav).map_err(engine::err)?;
    let saved = engine::publish(&p, output)?;
    Ok(Out {
        text: format!("{summary}\n{} B ({})", wav.len(), saved.file_name().unwrap_or_default().to_string_lossy()),
        note: summary,
        extension: "wav",
        files: vec![saved],
    })
}
