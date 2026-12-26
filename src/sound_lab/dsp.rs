//! Pure-Rust DSP & synthesis core for `sound_lab` — completely decoupled from
//! audio hardware so every algorithm is verified on synthesized waves.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use rand::{Rng, SeedableRng, rngs::StdRng};
use std::{collections::VecDeque, f32::consts::TAU};

pub const SAMPLE_RATE: u32 = 44_100;
pub const SILENCE_DB: f32 = -80.0;
pub const HEARING_MIN_DB: f32 = -60.0;
pub const HEARING_MAX_DB: f32 = -12.0; // hard safety cap for hearing test
pub const SPEAKER_MIN_DB: f32 = -60.0;
pub const SPEAKER_MAX_DB: f32 = -6.0;  // hard safety cap for speaker test

pub const HEARING_FREQS: &[f32] = &[
    125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 6000.0, 8000.0, 10_000.0, 12_000.0, 14_000.0, 16_000.0,
];

const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

#[derive(Clone, Debug, PartialEq)]
pub struct NoteReading {
    pub name: &'static str,
    pub octave: i32,
    pub freq_hz: f32,
    pub target_hz: f32,
    pub cents: f32,
    pub in_tune: bool,
}

pub fn db_to_gain(db: f32, min_db: f32, max_db: f32) -> f32 {
    let v = if db.is_finite() { db } else { min_db };
    10.0_f32.powf(v.clamp(min_db, max_db) / 20.0)
}

pub fn hearing_gain(db: f32) -> f32 {
    db_to_gain(db, HEARING_MIN_DB, HEARING_MAX_DB)
}

pub fn speaker_gain(db: f32) -> f32 {
    db_to_gain(db, SPEAKER_MIN_DB, SPEAKER_MAX_DB)
}

/// Converts frequency in Hz to nearest equal-temperament note and cents offset.
pub fn freq_to_note(hz: f32, a4_hz: f32, tolerance_cents: f32) -> Option<NoteReading> {
    if !hz.is_finite() || hz < 20.0 || hz > 8000.0 {
        return None;
    }
    let a4 = a4_hz.clamp(415.0, 466.0);
    let midi_f = 69.0 + 12.0 * (hz / a4).log2();
    let midi = midi_f.round() as i32;
    let target_hz = a4 * 2.0_f32.powf((midi - 69) as f32 / 12.0);
    let cents = 1200.0 * (hz / target_hz).log2();
    let note_idx = midi.rem_euclid(12) as usize;
    let octave = midi.div_euclid(12) - 1;
    Some(NoteReading {
        name: NOTE_NAMES[note_idx],
        octave,
        freq_hz: hz,
        target_hz,
        cents,
        in_tune: cents.abs() <= tolerance_cents.max(1.0),
    })
}

/// YIN pitch detector (cumulative mean normalized difference + parabolic lag).
/// Returns detected fundamental frequency in Hz, or `None` on silence/noise.
pub fn detect_pitch_hz(samples: &[f32], sample_rate: f32) -> Option<f32> {
    if samples.len() < 512 || !sample_rate.is_finite() || sample_rate < 8000.0 {
        return None;
    }
    let rms = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt();
    if rms < 0.01 {
        return None;
    }
    let min_lag = (sample_rate / 1200.0).floor().max(2.0) as usize;
    let max_lag = ((sample_rate / 50.0).ceil() as usize).min(samples.len() / 2);
    if max_lag <= min_lag + 2 {
        return None;
    }
    let window = samples.len() - max_lag;
    let mut diff = vec![0.0f32; max_lag + 1];
    for tau in 1..=max_lag {
        let mut sum = 0.0f32;
        for i in 0..window {
            let d = samples[i] - samples[i + tau];
            sum += d * d;
        }
        diff[tau] = sum;
    }
    // Cumulative mean normalized difference function (CMND)
    let mut cmnd = vec![1.0f32; max_lag + 1];
    let mut running = 0.0f32;
    for tau in 1..=max_lag {
        running += diff[tau];
        cmnd[tau] = if running > 1e-12 { diff[tau] * tau as f32 / running } else { 1.0 };
    }

    let threshold = 0.15f32;
    let mut best_tau = None;
    let mut tau = min_lag;
    while tau < max_lag {
        if cmnd[tau] < threshold {
            while tau + 1 < max_lag && cmnd[tau + 1] < cmnd[tau] {
                tau += 1;
            }
            best_tau = Some(tau);
            break;
        }
        tau += 1;
    }
    let t = best_tau.or_else(|| {
        (min_lag..max_lag)
            .min_by(|&a, &b| cmnd[a].total_cmp(&cmnd[b]))
            .filter(|&k| cmnd[k] < 0.35)
    })?;

    // Parabolic interpolation around minimum lag for sub-cent accuracy.
    let refined = if t > 1 && t < max_lag {
        let (a, b, c) = (cmnd[t - 1], cmnd[t], cmnd[t + 1]);
        let denom = 2.0 * (a - 2.0 * b + c);
        if denom.abs() > 1e-8 { t as f32 + (a - c) / denom } else { t as f32 }
    } else {
        t as f32
    };
    (refined > 0.0).then_some(sample_rate / refined)
}

#[derive(Clone, Debug, Default)]
pub struct TapTempo {
    taps_sec: VecDeque<f64>,
}

impl TapTempo {
    pub fn reset(&mut self) {
        self.taps_sec.clear();
    }

    pub fn tap(&mut self, now_sec: f64) -> Option<f32> {
        if let Some(&last) = self.taps_sec.back() {
            let dt = now_sec - last;
            if dt > 3.0 {
                self.taps_sec.clear();
            } else if dt < 0.15 {
                // Ignore accidental bounce double-taps (< 400 BPM).
                return self.bpm();
            }
        }
        if self.taps_sec.len() >= 12 {
            self.taps_sec.pop_front();
        }
        self.taps_sec.push_back(now_sec);
        self.bpm()
    }

    pub fn count(&self) -> usize {
        self.taps_sec.len()
    }

    pub fn bpm(&self) -> Option<f32> {
        if self.taps_sec.len() < 2 {
            return None;
        }
        let mut diffs = Vec::with_capacity(self.taps_sec.len() - 1);
        for i in 1..self.taps_sec.len() {
            let d = self.taps_sec[i] - self.taps_sec[i - 1];
            if d > 0.0 {
                diffs.push(d);
            }
        }
        if diffs.is_empty() {
            return None;
        }
        let avg = diffs.iter().sum::<f64>() / diffs.len() as f64;
        if avg <= 0.0 { None } else { Some((60.0 / avg).clamp(20.0, 300.0) as f32) }
    }
}

/// Sample-accurate metronome click generator.
#[derive(Clone, Debug)]
pub struct MetronomeEngine {
    pub bpm: f32,
    pub beats_per_bar: u32,
    sample_rate: f32,
    sample_in_beat: u64,
    beat_index: u32,
}

impl MetronomeEngine {
    pub fn new(bpm: f32, beats_per_bar: u32, sample_rate: f32) -> Self {
        Self {
            bpm: bpm.clamp(30.0, 300.0),
            beats_per_bar: beats_per_bar.clamp(1, 12),
            sample_rate: sample_rate.max(8000.0),
            sample_in_beat: 0,
            beat_index: 0,
        }
    }

    pub fn next_sample(&mut self) -> f32 {
        let spb = ((self.sample_rate * 60.0) / self.bpm.clamp(30.0, 300.0)).round().max(1.0) as u64;
        let t = self.sample_in_beat as f32 / self.sample_rate;
        let out = if t < 0.045 {
            let accent = self.beat_index == 0;
            let freq = if accent { 1200.0 } else { 850.0 };
            let env = (-t * 95.0).exp();
            (TAU * freq * t).sin() * env * if accent { 0.65 } else { 0.42 }
        } else {
            0.0
        };
        self.sample_in_beat += 1;
        if self.sample_in_beat >= spb {
            self.sample_in_beat = 0;
            self.beat_index = (self.beat_index + 1) % self.beats_per_bar.max(1);
        }
        out
    }

    pub fn current_beat(&self) -> u32 {
        self.beat_index + 1
    }
}

pub fn midi_to_freq(midi: u8) -> f32 {
    440.0 * 2.0_f32.powf((i32::from(midi) - 69) as f32 / 12.0)
}

/// Generates a warm piano-like mono note buffer with safe headroom.
pub fn render_piano_note(midi: u8, duration_sec: f32, sample_rate: u32) -> Vec<f32> {
    let freq = midi_to_freq(midi);
    let sr = sample_rate.max(8000) as f32;
    let len = (duration_sec.clamp(0.1, 3.0) * sr) as usize;
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let t = i as f32 / sr;
        let attack = (t / 0.008).min(1.0);
        let decay = (-t * 3.8).exp();
        let fade_out = ((len - i) as f32 / (sr * 0.03)).min(1.0);
        let wave = (TAU * freq * t).sin() * 0.65
            + (TAU * freq * 2.0 * t).sin() * 0.22 * (-t * 5.0).exp()
            + (TAU * freq * 3.0 * t).sin() * 0.10 * (-t * 7.5).exp();
        out.push((wave * attack * decay * fade_out * 0.45).clamp(-0.9, 0.9));
    }
    out
}

pub const DRUM_INSTRUMENTS: [&str; 4] = ["Kick", "Snare", "Hi-Hat", "Clap"];

#[derive(Clone, Debug)]
pub struct DrumPattern {
    pub bpm: f32,
    pub steps: [[bool; 16]; 4],
}

impl Default for DrumPattern {
    fn default() -> Self {
        let steps = [
            // Kick: 1, 5, 9, 13
            [true, false, false, false, true, false, false, false, true, false, false, false, true, false, false, false],
            // Snare: 5, 13
            [false, false, false, false, true, false, false, false, false, false, false, false, true, false, false, false],
            // Hi-Hat: 8th notes
            [true, false, true, false, true, false, true, false, true, false, true, false, true, false, true, false],
            // Clap: 13
            [false, false, false, false, false, false, false, false, false, false, false, false, true, false, false, false],
        ];
        Self { bpm: 120.0, steps }
    }
}

pub fn synthesize_drum_hit(inst: usize, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate as f32;
    let mut rng = StdRng::seed_from_u64(0xD800 + inst as u64);
    match inst {
        0 => {
            // Kick: pitch-swept sine 150 -> 45 Hz
            let len = (0.35 * sr) as usize;
            let mut phase = 0.0f32;
            (0..len).map(|i| {
                let t = i as f32 / sr;
                let f = 45.0 + 115.0 * (-t * 28.0).exp();
                phase += TAU * f / sr;
                phase.sin() * (-t * 9.0).exp() * 0.85
            }).collect()
        }
        1 => {
            // Snare: tone body + decaying noise burst
            let len = (0.22 * sr) as usize;
            (0..len).map(|i| {
                let t = i as f32 / sr;
                let n: f32 = rng.gen_range(-1.0..1.0);
                let tone = (TAU * 185.0 * t).sin() * (-t * 25.0).exp();
                (n * (-t * 16.0).exp() * 0.55 + tone * 0.4).clamp(-0.9, 0.9)
            }).collect()
        }
        2 => {
            // Closed Hi-Hat: high-frequency crisp noise
            let len = (0.09 * sr) as usize;
            let mut prev = 0.0f32;
            (0..len).map(|i| {
                let t = i as f32 / sr;
                let n: f32 = rng.gen_range(-1.0..1.0);
                let hp = n - prev * 0.85;
                prev = n;
                (hp * (-t * 55.0).exp() * 0.4).clamp(-0.9, 0.9)
            }).collect()
        }
        _ => {
            // Clap: triple noise burst
            let len = (0.24 * sr) as usize;
            (0..len).map(|i| {
                let t = i as f32 / sr;
                let n: f32 = rng.gen_range(-1.0..1.0);
                let burst = if t < 0.01 || (0.012..0.022).contains(&t) {
                    0.8
                } else {
                    (-((t - 0.022).max(0.0)) * 22.0).exp()
                };
                (n * burst * 0.45).clamp(-0.9, 0.9)
            }).collect()
        }
    }
}

pub fn render_drum_stereo(pattern: &DrumPattern, bars: u32, sample_rate: u32) -> Vec<(f32, f32)> {
    let bpm = pattern.bpm.clamp(40.0, 260.0);
    let step_samples = ((sample_rate as f32 * 60.0) / (bpm * 4.0)).round().max(1.0) as usize;
    let total_steps = 16usize * bars.clamp(1, 16) as usize;
    let hits: [Vec<f32>; 4] = [0, 1, 2, 3].map(|i| synthesize_drum_hit(i, sample_rate));
    let tail = (0.4 * sample_rate as f32) as usize;
    let total_len = total_steps * step_samples + tail;
    let pans = [0.0f32, -0.1, 0.3, -0.25];
    let mut out = vec![(0.0f32, 0.0f32); total_len];

    for step in 0..total_steps {
        let start = step * step_samples;
        for (inst, row) in pattern.steps.iter().enumerate() {
            if !row[step % 16] { continue; }
            let pan = pans[inst];
            let lg = ((1.0 - pan) * 0.5).sqrt();
            let rg = ((1.0 + pan) * 0.5).sqrt();
            for (k, &s) in hits[inst].iter().enumerate() {
                if let Some(slot) = out.get_mut(start + k) {
                    slot.0 += s * lg * 0.7;
                    slot.1 += s * rg * 0.7;
                }
            }
        }
    }
    for (l, r) in &mut out {
        *l = l.clamp(-0.98, 0.98);
        *r = r.clamp(-0.98, 0.98);
    }
    out
}

pub fn encode_wav_stereo(samples: &[(f32, f32)], sample_rate: u32) -> Vec<u8> {
    let data_bytes = (samples.len() * 4) as u32;
    let mut buf = Vec::with_capacity(44 + data_bytes as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36u32 + data_bytes).to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&2u16.to_le_bytes()); // stereo
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&(sample_rate * 4).to_le_bytes());
    buf.extend_from_slice(&4u16.to_le_bytes());
    buf.extend_from_slice(&16u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    for &(l, r) in samples {
        buf.extend_from_slice(&((l.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        buf.extend_from_slice(&((r.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    buf
}

pub fn render_speaker_test(mode: super::SpeakerMode, level_db: f32, sample_rate: u32) -> Vec<(f32, f32)> {
    let gain = speaker_gain(level_db);
    let sr = sample_rate as f32;
    let dur = match mode {
        super::SpeakerMode::Alternate => 3.0f32,
        super::SpeakerMode::Sweep => 4.0,
        _ => 1.5,
    };
    let len = (dur * sr) as usize;
    let mut phase = 0.0f32;
    (0..len).map(|i| {
        let t = i as f32 / sr;
        let fade_in = (t / 0.03).min(1.0);
        let fade_out = ((dur - t) / 0.03).clamp(0.0, 1.0);
        let freq = if mode == super::SpeakerMode::Sweep {
            100.0 * (10_000.0_f32 / 100.0).powf((t / dur).clamp(0.0, 1.0))
        } else {
            440.0
        };
        phase += TAU * freq / sr;
        let s = phase.sin() * gain * fade_in * fade_out;
        match mode {
            super::SpeakerMode::Left => (s, 0.0),
            super::SpeakerMode::Right => (0.0, s),
            super::SpeakerMode::Both | super::SpeakerMode::Sweep => (s, s),
            super::SpeakerMode::Alternate => {
                if t < 1.0 { (s, 0.0) }
                else if t < 2.0 { (0.0, s) }
                else { (s, s) }
            }
        }
    }).collect()
}

pub fn render_hearing_tone(freq_hz: f32, level_db: f32, duration_sec: f32, sample_rate: u32) -> Vec<(f32, f32)> {
    let gain = hearing_gain(level_db); // strictly capped at -12 dBFS!
    let freq = freq_hz.clamp(20.0, 20_000.0);
    let dur = duration_sec.clamp(0.2, 3.0);
    let sr = sample_rate as f32;
    let len = (dur * sr) as usize;
    (0..len).map(|i| {
        let t = i as f32 / sr;
        let env = (t / 0.05).min(1.0) * ((dur - t) / 0.05).clamp(0.0, 1.0);
        let s = (TAU * freq * t).sin() * gain * env;
        (s, s)
    }).collect()
}

#[derive(Clone, Copy, Debug)]
pub struct LevelSnapshot {
    pub rms_db: f32,
    pub peak_db: f32,
    pub clipped: bool,
}

impl Default for LevelSnapshot {
    fn default() -> Self {
        Self { rms_db: SILENCE_DB, peak_db: SILENCE_DB, clipped: false }
    }
}

pub fn compute_level(samples: &[f32]) -> LevelSnapshot {
    if samples.is_empty() {
        return LevelSnapshot::default();
    }
    let mut sum_sq = 0.0f64;
    let mut peak = 0.0f32;
    for &s in samples {
        let v = if s.is_finite() { s } else { 0.0 };
        sum_sq += f64::from(v) * f64::from(v);
        peak = peak.max(v.abs());
    }
    let rms = (sum_sq / samples.len() as f64).sqrt() as f32;
    let to_db = |amp: f32| if amp <= 1e-4 { SILENCE_DB } else { (20.0 * amp.log10()).max(SILENCE_DB) };
    let peak_db = to_db(peak);
    LevelSnapshot {
        rms_db: to_db(rms),
        peak_db,
        clipped: peak_db >= -0.1,
    }
}
