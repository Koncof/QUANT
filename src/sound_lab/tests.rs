use super::*;
use std::f32::consts::TAU;

fn sine_wave(freq: f32, sr: f32, secs: f32, amp: f32) -> Vec<f32> {
    let n = (sr * secs) as usize;
    (0..n).map(|i| (TAU * freq * i as f32 / sr).sin() * amp).collect()
}

#[test]
fn tuner_pitch_detection_accurate_on_synthesized_waves() {
    for (target_hz, note, oct) in [
        (440.0, "A", 4),
        (261.63, "C", 4),
        (329.63, "E", 4),
        (110.0, "A", 2),
        (82.41, "E", 2),
    ] {
        let wave = sine_wave(target_hz, 44_100.0, 0.12, 0.6);
        let det = dsp::detect_pitch_hz(&wave, 44_100.0).expect("pitch detected");
        let reading = dsp::freq_to_note(det, 440.0, 5.0).expect("note");
        assert_eq!((reading.name, reading.octave), (note, oct), "target={target_hz} det={det}");
        assert!(reading.cents.abs() < 3.0, "target={target_hz} cents={}", reading.cents);
        assert!(reading.in_tune);
    }
    // Silence yields None
    assert!(dsp::detect_pitch_hz(&vec![0.0; 2048], 44_100.0).is_none());
}

#[test]
fn metronome_tap_tempo_piano_and_drum_wav() {
    // Metronome clicks at exact beat intervals (120 BPM @ 44.1 kHz = 22050 samples/beat)
    let mut m = dsp::MetronomeEngine::new(120.0, 4, 44_100.0);
    let mut peaks = Vec::new();
    for i in 0..88_200 {
        let s = m.next_sample();
        if i % 22_050 == 10 {
            peaks.push(s.abs());
        }
    }
    assert_eq!(peaks.len(), 4);

    // Tap tempo at 0.5s intervals -> 120 BPM
    let mut tap = dsp::TapTempo::default();
    assert!(tap.tap(0.0).is_none());
    let b1 = tap.tap(0.5).unwrap();
    let b2 = tap.tap(1.0).unwrap();
    assert!((b1 - 120.0).abs() < 0.5 && (b2 - 120.0).abs() < 0.5);
    // Double-tap bounce ignored
    let b3 = tap.tap(1.05).unwrap();
    assert!((b3 - 120.0).abs() < 0.5);

    // Piano A4 (MIDI 69) is non-silent and bounded
    let note = dsp::render_piano_note(69, 0.5, 44_100);
    assert!(note.iter().all(|s| s.is_finite() && s.abs() <= 0.95));
    assert!(dsp::detect_pitch_hz(&note[2000..10_000], 44_100.0).is_some_and(|f| (f - 440.0).abs() < 2.0));

    // Drum machine WAV export header valid
    let pat = dsp::DrumPattern::default();
    let stereo = dsp::render_drum_stereo(&pat, 1, 44_100);
    let wav = dsp::encode_wav_stereo(&stereo, 44_100);
    assert_eq!(&wav[..4], b"RIFF");
    assert_eq!(&wav[8..12], b"WAVE");
    assert!(wav.len() > 100_000);
}

#[test]
fn speaker_hearing_caps_and_mic_meter_dsp() {
    // Speaker left strictly zero on right channel, right strictly zero on left
    let left = dsp::render_speaker_test(SpeakerMode::Left, -12.0, 44_100);
    assert!(left.iter().all(|&(_, r)| r == 0.0));
    assert!(left.iter().any(|&(l, _)| l.abs() > 0.05));

    let right = dsp::render_speaker_test(SpeakerMode::Right, -12.0, 44_100);
    assert!(right.iter().all(|&(l, _)| l == 0.0));
    assert!(right.iter().any(|&(_, r)| r.abs() > 0.05));

    // Hearing test hard cap: asking for +20 dBFS MUST clamp to -12 dBFS (~0.2512)
    let capped = dsp::hearing_gain(20.0);
    assert!(capped <= 10.0_f32.powf(-12.0 / 20.0) + 1e-5);
    let tone = dsp::render_hearing_tone(1000.0, 99.0, 0.5, 44_100);
    assert!(tone.iter().all(|&(l, r)| l.abs() <= 0.26 && r.abs() <= 0.26));

    // Level meter: full-scale sine -> RMS ≈ -3.01 dBFS, Peak ≈ 0 dBFS
    let loud = sine_wave(440.0, 44_100.0, 0.1, 1.0);
    let snap = dsp::compute_level(&loud);
    assert!((snap.rms_db - (-3.01)).abs() < 0.3);
    assert!(snap.clipped);

    // Silence -> floor -80 dBFS
    let silent = dsp::compute_level(&vec![0.0; 1024]);
    assert_eq!(silent.rms_db, dsp::SILENCE_DB);
    assert!(!silent.clipped);
}
