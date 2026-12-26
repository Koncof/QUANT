//! Extended image tools complementing `src/image_edit.rs`: monochrome SVG
//! tracing, Adobe `.cube` 1D/3D LUT grading, dithering (Floyd–Steinberg, Bayer),
//! halftones, solarize, histogram & levels, sliding-window median denoise,
//! signature extraction to transparent PNG, color-blindness simulation, image
//! diff highlighting, A4 poster splitter PDF, GIF text/optimize/reverse/loop,
//! interactive pixel-art editor with undo & PNG/ICO export, and LSB
//! steganography (with explicit warning that it is not encryption).
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::engine;
use image::{ImageFormat, RgbaImage};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

pub mod color;
pub mod effects;
pub mod extras;
pub mod gif_tools;
pub mod pixel_art;
pub mod poster;
pub mod stego;
pub mod trace;
mod panel;
pub use panel::{Panel, actions};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    SvgTrace,
    CubeLut,
    Dither,
    Halftone,
    Solarize,
    HistogramLevels,
    Denoise,
    SignatureExtract,
    ColorBlindness,
    ImageDiff,
    PosterSplitter,
    GifText,
    GifOptimize,
    GifReverseLoop,
    PixelArt,
    StegoHide,
    StegoReveal,
    // Part C extensions
    AddBackground,
    ExifEditor,
    SignatureGenerator,
    ImageDpiChanger,
    QuoteCardMaker,
    HeicToJpg,
    AvifToJpg,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum DitherMethod {
    #[default]
    FloydSteinberg,
    Bayer4,
    Bayer8,
    Atkinson,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum DitherPalette {
    #[default]
    Mono,
    Gray4,
    Green4,
    Rgb8,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum LutPreset {
    #[default]
    FromFile,
    TealOrange,
    WarmFilm,
    CoolFade,
    CrispBw,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ColorVisionMode {
    #[default]
    SheetAll,
    Protanopia,
    Deuteranopia,
    Tritanopia,
    Achromatopsia,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum GifMotion {
    #[default]
    Static,
    ScrollLeft,
    Blink,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum GifLoopMode {
    #[default]
    Reverse,
    PingPong,
    SetLoopCount,
}

/// What a photo from a phone turns into.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PhotoFormat {
    /// All photos in one document.
    Pdf,
    #[default]
    Jpg,
    Png,
    Webp,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub action: Action,
    pub files: Vec<PathBuf>,
    pub other_file: Option<PathBuf>,
    // SVG trace
    pub threshold: u8,
    pub invert_mask: bool,
    pub trace_detail: f32,
    pub fg_hex: String,
    pub bg_hex: String,
    pub transparent_bg: bool,
    // LUT
    pub lut_preset: LutPreset,
    pub lut_file: Option<PathBuf>,
    pub lut_strength: f32,
    // Dither
    pub dither_method: DitherMethod,
    pub dither_palette: DitherPalette,
    // Halftone
    pub halftone_cell: u32,
    pub halftone_angle: f32,
    // Solarize
    pub solarize_threshold: u8,
    // Histogram & levels
    pub level_black: u8,
    pub level_white: u8,
    pub level_gamma: f32,
    pub apply_levels: bool,
    // Denoise
    pub denoise_radius: u32,
    // Signature
    pub sig_sensitivity: f32,
    pub sig_blue_ink: bool,
    pub sig_trim: bool,
    pub sig_padding: u32,
    // Color blindness
    pub vision_mode: ColorVisionMode,
    // Diff
    pub diff_tolerance_pct: f32,
    // Poster
    pub poster_width_mm: f32,
    pub poster_landscape: bool,
    pub poster_margin_mm: f32,
    pub poster_overlap_mm: f32,
    // GIF
    pub gif_text: String,
    pub gif_motion: GifMotion,
    pub gif_fps: u32,
    pub gif_duration_frames: u32,
    pub gif_max_width: u32,
    pub gif_drop_step: u32,
    pub gif_loop_mode: GifLoopMode,
    pub gif_loop_count: u16,
    // Pixel art export
    pub pixel_export_scale: u32,
    pub pixel_export_ico: bool,
    pub pixel_canvas: pixel_art::Canvas,
    // Stego
    pub stego_message: String,
    // Part C: AddBackground
    pub bg_mode: extras::BgMode,
    pub bg_padding_pct: f32,
    pub bg_color1: String,
    pub bg_color2: String,
    // Part C: ExifEditor
    pub exif_date: String,
    pub exif_artist: String,
    pub exif_description: String,
    pub exif_lat: String,
    pub exif_lon: String,
    // Part C: SignatureGenerator
    pub sig_strokes: Vec<Vec<[f32; 2]>>,
    pub sig_color: String,
    pub sig_width: f32,
    // Part C: DPI
    pub target_dpi: u32,
    // Part C: Quote card
    pub quote_text: String,
    pub quote_author: String,
    pub quote_size: extras::QuoteSize,
    pub quote_style: extras::QuoteStyle,
    pub quote_bg: String,
    pub quote_fg: String,
    pub quote_accent: String,
    // Part C: HEIC/AVIF -> JPG
    pub photo_format: PhotoFormat,
    /// Pages of A4 instead of pages as large as the photo.
    pub photo_a4: bool,
    pub jpg_quality: u8,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            action: Action::default(),
            files: Vec::new(),
            other_file: None,
            threshold: 128,
            invert_mask: false,
            trace_detail: 65.0,
            fg_hex: "#111111".into(),
            bg_hex: "#ffffff".into(),
            transparent_bg: false,
            lut_preset: LutPreset::WarmFilm,
            lut_file: None,
            lut_strength: 1.0,
            dither_method: DitherMethod::FloydSteinberg,
            dither_palette: DitherPalette::Mono,
            halftone_cell: 8,
            halftone_angle: 45.0,
            solarize_threshold: 128,
            level_black: 0,
            level_white: 255,
            level_gamma: 1.0,
            apply_levels: false,
            denoise_radius: 1,
            sig_sensitivity: 0.5,
            sig_blue_ink: false,
            sig_trim: true,
            sig_padding: 16,
            vision_mode: ColorVisionMode::SheetAll,
            diff_tolerance_pct: 5.0,
            poster_width_mm: 594.0,
            poster_landscape: false,
            poster_margin_mm: 10.0,
            poster_overlap_mm: 8.0,
            gif_text: "QUANT".into(),
            gif_motion: GifMotion::ScrollLeft,
            gif_fps: 10,
            gif_duration_frames: 16,
            gif_max_width: 480,
            gif_drop_step: 1,
            gif_loop_mode: GifLoopMode::Reverse,
            gif_loop_count: 0,
            pixel_export_scale: 16,
            pixel_export_ico: false,
            pixel_canvas: pixel_art::Canvas::new(16, 16),
            stego_message: String::new(),
            bg_mode: extras::BgMode::Gradient,
            bg_padding_pct: 12.0,
            bg_color1: "#1c2438".into(),
            bg_color2: "#3b82f6".into(),
            exif_date: String::new(),
            exif_artist: String::new(),
            exif_description: String::new(),
            exif_lat: String::new(),
            exif_lon: String::new(),
            sig_strokes: Vec::new(),
            sig_color: "#122048".into(),
            sig_width: 4.5,
            target_dpi: 300,
            quote_text: "Jednoduchost je nejvyšší forma dokonalosti.".into(),
            quote_author: "Leonardo da Vinci".into(),
            quote_size: extras::QuoteSize::Square,
            quote_style: extras::QuoteStyle::Classic,
            quote_bg: "#161c2a".into(),
            quote_fg: "#f2f5fa".into(),
            quote_accent: "#60e5a0".into(),
            photo_format: PhotoFormat::Jpg,
            photo_a4: true,
            jpg_quality: 90,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Out {
    pub text: String,
    pub note: String,
    pub warning: Option<String>,
    pub extension: &'static str,
    pub files: Vec<PathBuf>,
    pub preview: Option<RgbaImage>,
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

pub(crate) fn stem_of(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().chars().take(60).collect::<String>())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "obrazek".into())
}

pub(crate) fn load_rgba(path: &Path, en: bool) -> Result<RgbaImage, String> {
    let img = image::open(path).map_err(|_| tr(en, "Obrázek nelze otevřít nebo je poškozený.", "Cannot open image or file is corrupted."))?;
    let (w, h) = (img.width(), img.height());
    if u64::from(w) * u64::from(h) > 64_000_000 {
        return Err(tr(en, "Obrázek je příliš velký (limit 64 MP).", "Image is too large (64 MP limit)."));
    }
    Ok(img.into_rgba8())
}

pub(crate) fn parse_hex(s: &str, fallback: [u8; 4]) -> [u8; 4] {
    let t = s.trim().trim_start_matches('#');
    if t.len() == 6
        && let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&t[0..2], 16),
            u8::from_str_radix(&t[2..4], 16),
            u8::from_str_radix(&t[4..6], 16),
        )
    {
        return [r, g, b, 255];
    }
    if t.len() == 3
        && let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&t[0..1], 16),
            u8::from_str_radix(&t[1..2], 16),
            u8::from_str_radix(&t[2..3], 16),
        )
    {
        return [r * 17, g * 17, b * 17, 255];
    }
    fallback
}

pub(crate) fn save_png(img: &RgbaImage, name: &str, output: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let safe: String = name
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '-' } else { c })
        .take(80)
        .collect();
    let path = temp.path().join(format!("{safe}.png"));
    img.save_with_format(&path, ImageFormat::Png).map_err(engine::err)?;
    engine::publish(&path, output)
}

pub(crate) fn save_bytes(bytes: &[u8], name: &str, ext: &str, output: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let safe: String = name
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '-' } else { c })
        .take(80)
        .collect();
    let path = temp.path().join(format!("{safe}.{ext}"));
    fs::write(&path, bytes).map_err(engine::err)?;
    engine::publish(&path, output)
}

pub fn apply(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    crate::form::speak(en);
    check_cancel(cancel, en)?;
    match plan.action {
        Action::SvgTrace => trace::run(plan, output, en, cancel),
        Action::CubeLut | Action::ColorBlindness | Action::ImageDiff => color::run(plan, output, en, cancel),
        Action::Dither | Action::Halftone | Action::Solarize | Action::HistogramLevels | Action::Denoise | Action::SignatureExtract => {
            effects::run(plan, output, en, cancel)
        }
        Action::PosterSplitter => poster::run(plan, output, en, cancel),
        Action::GifText | Action::GifOptimize | Action::GifReverseLoop => gif_tools::run(plan, output, en, cancel),
        Action::PixelArt => pixel_art::run(plan, output, en),
        Action::StegoHide | Action::StegoReveal => stego::run(plan, output, en, cancel),
        Action::AddBackground => extras::add_background(plan, output, en, cancel),
        Action::ExifEditor => extras::edit_exif(plan, output, en),
        Action::SignatureGenerator => extras::generate_signature(plan, output, en),
        Action::ImageDpiChanger => extras::change_dpi(plan, output, en),
        Action::QuoteCardMaker => extras::make_quote_card(plan, output, en),
        Action::HeicToJpg => extras::convert_heif_avif_to_jpg(plan, output, true, en, cancel),
        Action::AvifToJpg => extras::convert_heif_avif_to_jpg(plan, output, false, en, cancel),
    }
}

#[cfg(test)]
mod tests;
