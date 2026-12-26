use super::*;
use std::fs;

fn no_cancel() -> AtomicBool {
    AtomicBool::new(false)
}

fn make_test_video(path: &Path, secs: u32) {
    assert!(
        engine::hidden(Command::new(tool("ffmpeg.exe")))
            .args(["-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg(format!("testsrc2=size=320x240:rate=25:duration={secs}"))
            .args(["-f", "lavfi", "-i"])
            .arg(format!("sine=frequency=440:duration={secs}"))
            .args(["-c:v", "libx264", "-c:a", "aac"])
            .arg(path)
            .status()
            .unwrap()
            .success()
    );
}

fn make_test_wav(path: &Path, secs: f64) {
    let samples = synth::synth_tone(440.0, secs, 0.7, WaveKind::Sine);
    fs::write(path, synth::encode_wav(&samples, 1, synth::SAMPLE_RATE)).unwrap();
}

#[test]
fn time_parsing_and_codec_fallback() {
    assert_eq!(parse_time_seconds("90"), Some(90.0));
    assert_eq!(parse_time_seconds("1:30"), Some(90.0));
    assert_eq!(parse_time_seconds("01:02:03,500"), Some(3723.5));
    assert_eq!(parse_time_seconds("-5"), None);
    assert_eq!(parse_time_seconds("abc"), None);

    // Without libx264 (like Fedora stock FFmpeg):
    let auto = select_video_codec(VideoEncoder::Auto, false, true).unwrap();
    assert_eq!(auto.codec, "mpeg4");
    assert!(auto.used_fallback);
    assert!(select_video_codec(VideoEncoder::H264, false, true).is_err());
    let webm = select_video_codec(VideoEncoder::Vp8Webm, false, true).unwrap();
    assert_eq!(webm.codec, "libvpx");
    assert_eq!(webm.ext, "webm");

    assert_eq!(edit::atempo_chain(4.0), "atempo=2.0,atempo=2.00000");
    assert_eq!(edit::atempo_chain(0.25), "atempo=0.5,atempo=0.50000");
}

#[test]
fn subtitles_convert_and_retime() {
    let srt = "1\n00:00:01,000 --> 00:00:03,500\nAhoj světe\n\n2\n00:00:04,000 --> 00:00:06,250\nDruhý řádek";
    let (fmt, cues) = subtitles::parse_subtitles(srt);
    assert_eq!(fmt, SubtitleFormat::Srt);
    assert_eq!(cues.len(), 2);

    let vtt = subtitles::write_subtitles(&cues, SubtitleFormat::Vtt);
    assert!(vtt.starts_with("WEBVTT\n\n"));
    assert!(vtt.contains("00:00:01.000 --> 00:00:03.500"));

    let ass = subtitles::write_subtitles(&cues, SubtitleFormat::Ass);
    assert!(ass.contains("[Script Info]") && ass.contains("Dialogue: 0,0:00:01.00,0:00:03.50"));
    let (_, back_from_ass) = subtitles::parse_subtitles(&ass);
    assert_eq!(back_from_ass.len(), 2);
    assert_eq!(back_from_ass[0].text, "Ahoj světe");

    let shifted = subtitles::retime(&cues, 500, 1.0);
    assert_eq!(shifted[0].start_ms, 1500);
    let clamped = subtitles::retime(&cues, -5000, 1.0);
    assert_eq!(clamped[0].start_ms, 0);
}

#[test]
fn synth_generates_valid_wav_with_expected_properties() {
    let dir = tempfile::tempdir().unwrap();
    // 440 Hz tone, verify peak count via zero crossings (~880 crossings/s).
    let tone = synth::synth_tone(440.0, 1.0, 0.8, WaveKind::Sine);
    assert_eq!(tone.len(), 44_100);
    let crossings = tone.windows(2).filter(|w| w[0] <= 0 && w[1] > 0).count();
    assert!((435..=445).contains(&crossings), "got {crossings} cycles/s");

    let dtmf = synth::synth_dtmf("1*#", 100, 50, 0.8).unwrap();
    assert!(dtmf.len() > 15_000);
    assert_eq!(synth::dtmf_freqs('5'), Some((770.0, 1336.0)));
    assert!(synth::synth_dtmf("Z", 100, 50, 0.8).is_err());

    let bin = synth::synth_binaural(200.0, 10.0, 0.5, 0.6);
    assert_eq!(bin.len(), 44_100); // 0.5 s stereo interleaved = 22050 * 2

    let noise = synth::synth_noise(NoiseKind::Pink, 0.5, 0.7, 1);
    assert!(noise.iter().any(|&s| s.abs() > 100));

    let sweep = synth::synth_sweep(200.0, 800.0, 0.5, 0.7, SweepMode::Log);
    assert_eq!(sweep.len(), 22_050);

    // BPM detection on synthesized 120 BPM metronome!
    let metro = synth::synth_metronome(120.0, 4, 8.0, 0.9);
    let metro_f32: Vec<f32> = metro.iter().map(|&s| s as f32 / 32768.0).collect();
    let (bpm, _) = analyze::estimate_bpm(&metro_f32, synth::SAMPLE_RATE).unwrap();
    assert!((bpm - 120.0).abs() < 4.0, "estimated {bpm} BPM instead of ~120");

    // End-to-end WAV output check.
    let res = apply(&Plan { action: Action::SynthTone, synth_duration_s: 0.5, ..Default::default() }, dir.path(), true, &no_cancel()).unwrap();
    let header = fs::read(&res.files[0]).unwrap();
    assert_eq!(&header[0..4], b"RIFF");
    assert_eq!(&header[8..12], b"WAVE");
}

#[test]
fn ffmpeg_actions_with_and_without_libx264() {
    let dir = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let vid = dir.path().join("sample.mp4");
    let aud = dir.path().join("tone.wav");
    make_test_video(&vid, 2);
    make_test_wav(&aud, 2.0);

    // Trim WITH libx264 (Auto when container has libx264).
    let trim_x264 = apply(
        &Plan { action: Action::Trim, files: vec![vid.clone()], start_time: "0".into(), end_time: "1".into(), ..Default::default() },
        out.path(),
        true,
        &no_cancel(),
    )
    .unwrap();
    assert!(trim_x264.files[0].is_file());

    // Trim WITHOUT libx264 simulation (must fall back cleanly to mpeg4!).
    let trim_fallback = apply(
        &Plan {
            action: Action::Trim,
            files: vec![vid.clone()],
            start_time: "0".into(),
            end_time: "1".into(),
            force_no_h264: true,
            video_encoder: VideoEncoder::Auto,
            ..Default::default()
        },
        out.path(),
        true,
        &no_cancel(),
    )
    .unwrap();
    assert!(trim_fallback.note.contains("mpeg4"), "{}", trim_fallback.note);
    assert!(trim_fallback.files[0].is_file());

    // Explicit H.264 WITHOUT libx264 returns clear error.
    let forced_err = apply(
        &Plan {
            action: Action::Trim,
            files: vec![vid.clone()],
            start_time: "0".into(),
            end_time: "1".into(),
            force_no_h264: true,
            video_encoder: VideoEncoder::H264,
            ..Default::default()
        },
        out.path(),
        true,
        &no_cancel(),
    );
    assert!(forced_err.unwrap_err().contains("H.264"));

    // VP8 WebM works without libx264.
    let webm = apply(
        &Plan {
            action: Action::VideoText,
            files: vec![vid.clone()],
            text: "Příliš žluťoučký".into(),
            force_no_h264: true,
            video_encoder: VideoEncoder::Vp8Webm,
            ..Default::default()
        },
        out.path(),
        true,
        &no_cancel(),
    )
    .unwrap();
    assert!(webm.files[0].extension().is_some_and(|e| e == "webm"));

    // Audio effects.
    for action in [Action::ReverseAudio, Action::PitchShift, Action::VoicePreset, Action::Fade, Action::Equalizer, Action::SlowedReverb, Action::Audio8D, Action::Ringtone] {
        let res = apply(&Plan { action, files: vec![aud.clone()], semitones: 2.0, eq_bands: [3., 0., -2., 1., 2.], ringtone_len_s: 5, ..Default::default() }, out.path(), true, &no_cancel()).unwrap();
        assert!(res.files[0].is_file(), "{action:?}");
    }

    // Mix & join audio.
    let mix = apply(&Plan { action: Action::MixTracks, files: vec![aud.clone(), aud.clone()], ..Default::default() }, out.path(), true, &no_cancel()).unwrap();
    assert!(mix.files[0].is_file());
    let join = apply(&Plan { action: Action::Join, files: vec![aud.clone(), aud.clone()], ..Default::default() }, out.path(), true, &no_cancel()).unwrap();
    assert!(join.files[0].is_file());

    // Visuals: frames, thumbnail grid, images->video, waveform video.
    let frames = apply(&Plan { action: Action::ExtractFrames, files: vec![vid.clone()], interval_s: 1.0, ..Default::default() }, out.path(), true, &no_cancel()).unwrap();
    assert!(!frames.files.is_empty());
    let grid = apply(&Plan { action: Action::ThumbnailGrid, files: vec![vid.clone()], cols: 2, rows: 2, ..Default::default() }, out.path(), true, &no_cancel()).unwrap();
    assert_eq!(image::open(&grid.files[0]).unwrap().width() > 300, true);
    let img_p = dir.path().join("pic.png");
    image::RgbaImage::from_pixel(160, 120, image::Rgba([40, 120, 220, 255])).save(&img_p).unwrap();
    let slide = apply(&Plan { action: Action::ImagesToVideo, files: vec![img_p], audio_file: Some(aud.clone()), image_duration_s: 1.0, force_no_h264: true, ..Default::default() }, out.path(), true, &no_cancel()).unwrap();
    assert!(slide.files[0].is_file());
    let wave_vid = apply(&Plan { action: Action::AudioWaveformVideo, files: vec![aud.clone()], force_no_h264: true, ..Default::default() }, out.path(), true, &no_cancel()).unwrap();
    assert!(wave_vid.files[0].is_file());

    // Analysis & tags.
    let inspect = apply(&Plan { action: Action::Inspect, files: vec![vid.clone()], ..Default::default() }, out.path(), true, &no_cancel()).unwrap();
    assert!(inspect.text.contains("320×240"));
    let spec = apply(&Plan { action: Action::Spectrogram, files: vec![aud.clone()], ..Default::default() }, out.path(), true, &no_cancel()).unwrap();
    assert!(spec.files[0].is_file());
    let wimg = apply(&Plan { action: Action::WaveformImage, files: vec![aud.clone()], ..Default::default() }, out.path(), true, &no_cancel()).unwrap();
    assert!(wimg.files[0].is_file());
    let lufs = apply(&Plan { action: Action::LoudnessLufs, files: vec![aud.clone()], ..Default::default() }, out.path(), true, &no_cancel()).unwrap();
    assert!(lufs.text.contains("LUFS"));

    let tagged = apply(&Plan { action: Action::EditTags, files: vec![aud], tag_title: "Test Skladba".into(), tag_artist: "QUANT".into(), ..Default::default() }, out.path(), true, &no_cancel()).unwrap();
    let read_back = apply(&Plan { action: Action::ReadTags, files: vec![tagged.files[0].clone()], ..Default::default() }, out.path(), true, &no_cancel()).unwrap();
    assert!(read_back.text.contains("Test Skladba") && read_back.text.contains("QUANT"));
}

#[test]
fn weird_inputs_never_panic() {
    let dir = tempfile::tempdir().unwrap();
    assert!(apply(&Plan { action: Action::Trim, files: vec![], ..Default::default() }, dir.path(), true, &no_cancel()).is_err());
    assert!(apply(&Plan { action: Action::SubtitleConvert, text: "   ".into(), ..Default::default() }, dir.path(), true, &no_cancel()).is_err());
    assert!(apply(&Plan { action: Action::SubtitleRetime, text: "1\n00:00:01,000 --> 00:00:02,000\nHi".into(), sub_speed: "-1".into(), ..Default::default() }, dir.path(), true, &no_cancel()).is_err());
    assert!(apply(&Plan { action: Action::SubtitleRetime, text: "1\n00:00:01,000 --> 00:00:02,000\nHi".into(), sub_speed: "0".into(), ..Default::default() }, dir.path(), true, &no_cancel()).is_err());
    assert_eq!(subtitles::parse_subtitles("1\n00:00:01,abc --> 00:00:02,000\nBad").1.len(), 0);
    assert!(synth::synth_dtmf("", 100, 50, 0.5).is_err());
    assert_eq!(analyze::estimate_bpm(&[0.0; 500], 11025), None);
    let _ = synth::synth_tone(f64::NAN, -5.0, f32::INFINITY, WaveKind::Square);
}

#[test]
fn part_c_crop_volume_nightcore_and_webcam_validation() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let vid = dir.path().join("clip.mp4");
    let made = std::process::Command::new(crate::engine::tool("ffmpeg.exe"))
        .args(["-y", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=size=160x120:rate=15:duration=1", "-f", "lavfi", "-i", "sine=frequency=440:duration=1", "-c:v", "mpeg4", "-c:a", "aac"])
        .arg(&vid).status().unwrap();
    assert!(made.success());

    // Even pixel helper
    assert_eq!(extras::norm_crop_to_even_px(0.25, 0.25, 0.5, 0.5, 160, 120), (40, 30, 80, 60));
    let (_, _, cw, ch) = extras::norm_crop_to_even_px(0.11, 0.13, 0.33, 0.37, 161, 121);
    assert_eq!((cw % 2, ch % 2), (0, 0));

    // Preview frame extraction + real CropVideo
    let (_, fw, fh) = extras::extract_preview_frame(&vid).unwrap();
    assert_eq!((fw, fh), (160, 120));
    let cr = apply(
        &Plan { action: Action::CropVideo, files: vec![vid.clone()], crop_x: 0.25, crop_y: 0.25, crop_w: 0.5, crop_h: 0.5, ..Default::default() },
        &out, true, &no_cancel(),
    ).unwrap();
    let p = probe_json(&cr.files[0], dir.path(), &no_cancel()).unwrap();
    assert_eq!((p["streams"][0]["width"].as_u64().unwrap(), p["streams"][0]["height"].as_u64().unwrap()), (80, 60));

    // Volume booster (+6 dB on quiet tone)
    let vb = apply(
        &Plan { action: Action::VideoVolumeBooster, files: vec![vid.clone()], boost_db: -6.0, boost_guard: true, ..Default::default() },
        &out, true, &no_cancel(),
    ).unwrap();
    assert!(vb.files[0].is_file());

    // Nightcore 1.25x -> duration shorter (~0.8s instead of 1.0s)
    let nc = apply(
        &Plan { action: Action::NightcoreMaker, files: vec![vid], nightcore_speed: 1.25, ..Default::default() },
        &out, true, &no_cancel(),
    ).unwrap();
    let np = probe_json(&nc.files[0], dir.path(), &no_cancel()).unwrap();
    let dur = probe_duration(&np).unwrap();
    assert!(dur < 0.95 && dur > 0.5, "unexpected nightcore duration {dur}");

    // Webcam without device errors cleanly with bilingual guidance
    assert!(apply(&Plan { action: Action::WebcamPhoto, webcam_device: String::new(), ..Default::default() }, &out, false, &no_cancel()).is_err());
    assert!(apply(&Plan { action: Action::WebcamRecorder, webcam_device: "/dev/nonexistent_cam_99".into(), webcam_duration_s: 1, ..Default::default() }, &out, true, &no_cancel()).is_err());
}
