//! Audio and video tools: trimming/joining/effects (via FFmpeg + engine::run),
//! visual video generation, file inspection/LUFS/BPM/tags, pure-Rust subtitle
//! conversion and retiming (SRT/VTT/ASS), and pure-Rust WAV audio synthesis.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::engine::{self, tool};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{OnceLock, atomic::AtomicBool},
};

pub mod analyze;
pub mod edit;
pub mod extras;
pub mod subtitles;
pub mod synth;
pub mod visual;
mod panel;
pub use panel::{Panel, actions};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    // Cut & join
    #[default]
    Trim,
    Join,
    ReverseAudio,
    // Audio effects
    PitchShift,
    VoicePreset,
    Fade,
    Equalizer,
    MixTracks,
    SlowedReverb,
    Audio8D,
    Ringtone,
    // Video/image
    VideoText,
    ExtractFrames,
    ThumbnailGrid,
    ImagesToVideo,
    AudioWaveformVideo,
    // Analysis & tags
    Inspect,
    Spectrogram,
    WaveformImage,
    LoudnessLufs,
    BpmDetect,
    ReadTags,
    EditTags,
    // Subtitles (pure Rust)
    SubtitleConvert,
    SubtitleRetime,
    // Synthesis (pure Rust WAV)
    SynthTone,
    SynthSweep,
    SynthNoise,
    SynthDtmf,
    SynthBinaural,
    SynthMetronome,
    // Part C extensions
    CropVideo,
    VideoVolumeBooster,
    NightcoreMaker,
    WebcamPhoto,
    WebcamRecorder,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum VideoEncoder {
    /// Uses `libx264` if available, otherwise falls back to `mpeg4` (MP4) or `libvpx` (WebM).
    #[default]
    Auto,
    H264,
    Mpeg4,
    Vp8Webm,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SubtitleFormat {
    #[default]
    Srt,
    Vtt,
    Ass,
    Txt,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum WaveKind {
    #[default]
    Sine,
    Square,
    Triangle,
    Sawtooth,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum NoiseKind {
    #[default]
    White,
    Pink,
    Brown,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SweepMode {
    #[default]
    Linear,
    Log,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub action: Action,
    pub files: Vec<PathBuf>,
    pub audio_file: Option<PathBuf>,
    pub text: String,
    pub video_encoder: VideoEncoder,
    /// Test/fallback switch: when true, behaves as if FFmpeg has no `libx264`.
    pub force_no_h264: bool,
    // Trim / Fade / Ringtone
    pub start_time: String,
    pub end_time: String,
    pub fade_in_s: f64,
    pub fade_out_s: f64,
    pub ringtone_len_s: u32,
    // Pitch / Slowed+Reverb / EQ
    pub semitones: f32,
    /// Place in `VOICES`.
    pub voice: usize,
    pub eq_bands: [f32; 5], // 60, 230, 910, 3600, 14000 Hz in dB
    pub slow_factor: f32,
    pub reverb_wet: f32,
    // Video/Frames/Grid
    pub interval_s: f64,
    pub cols: u32,
    pub rows: u32,
    pub image_duration_s: f64,
    pub font_size: u32,
    pub text_color: String,
    pub bg_color: String,
    // Tags
    pub tag_title: String,
    pub tag_artist: String,
    pub tag_album: String,
    pub tag_year: String,
    pub tag_genre: String,
    pub tag_comment: String,
    // Subtitles
    pub sub_target: SubtitleFormat,
    pub sub_shift_ms: String,
    pub sub_speed: String,
    // Synthesis
    pub synth_duration_s: f64,
    pub synth_volume: f32,
    pub synth_freq: f64,
    pub synth_freq_end: f64,
    pub wave_kind: WaveKind,
    pub sweep_mode: SweepMode,
    pub noise_kind: NoiseKind,
    pub dtmf_keys: String,
    pub dtmf_tone_ms: u32,
    pub dtmf_gap_ms: u32,
    pub binaural_beat_hz: f64,
    pub bpm: f64,
    pub beats_per_bar: u32,
    // Part C: crop video (normalized 0..=1)
    pub crop_x: f32,
    pub crop_y: f32,
    pub crop_w: f32,
    pub crop_h: f32,
    // Part C: volume booster & nightcore & webcam
    pub boost_db: f32,
    pub boost_guard: bool,
    pub nightcore_speed: f32,
    pub webcam_device: String,
    pub webcam_duration_s: u32,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            action: Action::default(),
            files: Vec::new(),
            audio_file: None,
            text: String::new(),
            video_encoder: VideoEncoder::Auto,
            force_no_h264: false,
            start_time: "0".into(),
            end_time: "10".into(),
            fade_in_s: 1.0,
            fade_out_s: 1.0,
            ringtone_len_s: 30,
            semitones: 0.0,
            voice: 0,
            eq_bands: [0.0; 5],
            slow_factor: 0.85,
            reverb_wet: 0.4,
            interval_s: 1.0,
            cols: 3,
            rows: 3,
            image_duration_s: 2.0,
            font_size: 36,
            text_color: "#ffffff".into(),
            bg_color: "#141820".into(),
            tag_title: String::new(),
            tag_artist: String::new(),
            tag_album: String::new(),
            tag_year: String::new(),
            tag_genre: String::new(),
            tag_comment: String::new(),
            sub_target: SubtitleFormat::Srt,
            sub_shift_ms: "0".into(),
            sub_speed: "1.0".into(),
            synth_duration_s: 3.0,
            synth_volume: 0.6,
            synth_freq: 440.0,
            synth_freq_end: 880.0,
            wave_kind: WaveKind::Sine,
            sweep_mode: SweepMode::Linear,
            noise_kind: NoiseKind::Pink,
            dtmf_keys: "123456789*0#".into(),
            dtmf_tone_ms: 120,
            dtmf_gap_ms: 80,
            binaural_beat_hz: 10.0,
            bpm: 120.0,
            beats_per_bar: 4,
            crop_x: 0.1,
            crop_y: 0.1,
            crop_w: 0.8,
            crop_h: 0.8,
            boost_db: 6.0,
            boost_guard: true,
            nightcore_speed: 1.25,
            webcam_device: String::new(),
            webcam_duration_s: 10,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Out {
    pub text: String,
    pub note: String,
    pub extension: &'static str,
    pub files: Vec<PathBuf>,
}

pub(crate) fn tr(en: bool, cs: &str, text: &str) -> String {
    if en { text.to_owned() } else { cs.to_owned() }
}

pub(crate) fn check_cancel(cancel: &AtomicBool, en: bool) -> Result<(), String> {
    if cancel.load(std::sync::atomic::Ordering::SeqCst) {
        Err(tr(en, "Zrušeno.", "Cancelled."))
    } else {
        Ok(())
    }
}

pub(crate) fn ffmpeg_cmd(dir: &Path) -> Command {
    let mut c = Command::new(tool("ffmpeg.exe"));
    c.current_dir(dir).args(["-nostdin", "-v", "error", "-y"]);
    c
}

/// Checks once whether the available FFmpeg build includes the `libx264` encoder.
pub fn has_libx264() -> bool {
    static HAS: OnceLock<bool> = OnceLock::new();
    *HAS.get_or_init(|| {
        engine::hidden(Command::new(tool("ffmpeg.exe")))
            .args(["-hide_banner", "-encoders"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).contains("libx264"))
            .unwrap_or(false)
    })
}

/// Selected video encoder arguments and container extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectedCodec {
    pub codec: &'static str,
    pub ext: &'static str,
    pub audio_codec: &'static str,
    pub used_fallback: bool,
}

pub fn select_video_codec(pref: VideoEncoder, x264_available: bool, en: bool) -> Result<SelectedCodec, String> {
    match pref {
        VideoEncoder::H264 => {
            if !x264_available {
                return Err(tr(
                    en,
                    "Tento FFmpeg neobsahuje kodér H.264 (libx264). Zvol automatický výběr, MPEG-4 nebo VP8 WebM.",
                    "This FFmpeg build does not include H.264 (libx264). Choose Auto, MPEG-4, or VP8 WebM.",
                ));
            }
            Ok(SelectedCodec { codec: "libx264", ext: "mp4", audio_codec: "aac", used_fallback: false })
        }
        VideoEncoder::Mpeg4 => Ok(SelectedCodec { codec: "mpeg4", ext: "mp4", audio_codec: "aac", used_fallback: false }),
        VideoEncoder::Vp8Webm => Ok(SelectedCodec { codec: "libvpx", ext: "webm", audio_codec: "libopus", used_fallback: false }),
        VideoEncoder::Auto => {
            if x264_available {
                Ok(SelectedCodec { codec: "libx264", ext: "mp4", audio_codec: "aac", used_fallback: false })
            } else {
                // Fedora's stock FFmpeg lacks libx264; fall back to widely supported MPEG-4 Part 2 in MP4.
                Ok(SelectedCodec { codec: "mpeg4", ext: "mp4", audio_codec: "aac", used_fallback: true })
            }
        }
    }
}

pub(crate) fn push_video_args(cmd: &mut Command, sc: SelectedCodec) {
    match sc.codec {
        "libx264" => {
            cmd.args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "21", "-pix_fmt", "yuv420p", "-movflags", "+faststart"]);
        }
        "libvpx" => {
            cmd.args(["-c:v", "libvpx", "-b:v", "1M", "-pix_fmt", "yuv420p"]);
        }
        _ => {
            cmd.args(["-c:v", "mpeg4", "-q:v", "4", "-pix_fmt", "yuv420p"]);
        }
    }
}

/// Parses timestamps like `90`, `90,5`, `1:30`, `01:02:03.500` into seconds.
pub fn parse_time_seconds(raw: &str) -> Option<f64> {
    let s = raw.trim().replace(',', ".").replace(' ', "");
    if s.is_empty() {
        return None;
    }
    let parts: Vec<&str> = s.split(':').collect();
    let val = match parts.as_slice() {
        [secs] => secs.parse::<f64>().ok()?,
        [mins, secs] => mins.parse::<f64>().ok()? * 60.0 + secs.parse::<f64>().ok()?,
        [hrs, mins, secs] => hrs.parse::<f64>().ok()? * 3600.0 + mins.parse::<f64>().ok()? * 60.0 + secs.parse::<f64>().ok()?,
        _ => return None,
    };
    (val.is_finite() && val >= 0.0).then_some(val)
}

pub(crate) fn probe_json(path: &Path, dir: &Path, cancel: &AtomicBool) -> Result<serde_json::Value, String> {
    check_cancel(cancel, false)?;
    let out = engine::hidden(Command::new(tool("ffprobe.exe")))
        .args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams"])
        .arg(path)
        .current_dir(dir)
        .output()
        .map_err(engine::err)?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    serde_json::from_slice(&out.stdout).map_err(engine::err)
}

pub(crate) fn has_video_stream(info: &serde_json::Value) -> bool {
    info["streams"]
        .as_array()
        .is_some_and(|arr| arr.iter().any(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1))
}

pub(crate) fn has_audio_stream(info: &serde_json::Value) -> bool {
    info["streams"]
        .as_array()
        .is_some_and(|arr| arr.iter().any(|s| s["codec_type"] == "audio"))
}

pub(crate) fn probe_duration(info: &serde_json::Value) -> Option<f64> {
    info["format"]["duration"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
}

pub(crate) fn stem_of(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().chars().take(60).collect::<String>())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "media".into())
}

pub fn apply(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    check_cancel(cancel, en)?;
    match plan.action {
        Action::Trim
        | Action::Join
        | Action::ReverseAudio
        | Action::PitchShift
        | Action::VoicePreset
        | Action::Fade
        | Action::Equalizer
        | Action::MixTracks
        | Action::SlowedReverb
        | Action::Audio8D
        | Action::Ringtone => edit::run(plan, output, en, cancel),
        Action::VideoText
        | Action::ExtractFrames
        | Action::ThumbnailGrid
        | Action::ImagesToVideo
        | Action::AudioWaveformVideo => visual::run(plan, output, en, cancel),
        Action::Inspect
        | Action::Spectrogram
        | Action::WaveformImage
        | Action::LoudnessLufs
        | Action::BpmDetect
        | Action::ReadTags
        | Action::EditTags => analyze::run(plan, output, en, cancel),
        Action::SubtitleConvert | Action::SubtitleRetime => subtitles::run(plan, output, en),
        Action::SynthTone
        | Action::SynthSweep
        | Action::SynthNoise
        | Action::SynthDtmf
        | Action::SynthBinaural
        | Action::SynthMetronome => synth::run(plan, output, en, cancel),
        Action::CropVideo => extras::crop_video(plan, output, en, cancel),
        Action::VideoVolumeBooster => extras::volume_booster(plan, output, en, cancel),
        Action::NightcoreMaker => extras::nightcore(plan, output, en, cancel),
        Action::WebcamPhoto => extras::webcam_capture(plan, output, false, en, cancel),
        Action::WebcamRecorder => extras::webcam_capture(plan, output, true, en, cancel),
    }
}

#[cfg(test)]
mod tests;
