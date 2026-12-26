//! Image editing tools: sizing & cropping, Czech text & watermarks, tone &
//! color adjustments, compositing, device/window frames, privacy & EXIF,
//! icons & GIFs, and generators. Preserves alpha and EXIF orientation.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::engine;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, RgbaImage};
use std::{
    fs::{self, File},
    io::BufWriter,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

pub mod adjust;
pub mod compose;
pub mod frames;
pub mod generate;
pub mod icons_gif;
pub mod privacy;
pub mod size;
pub mod text;
mod panel;
pub use panel::{Panel, actions};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    // Sizing
    #[default]
    ResizeCrop,
    // Text & watermark
    AddText,
    Caption,
    WatermarkText,
    WatermarkLogo,
    Meme,
    // Adjustments
    Adjust,
    AutoWhiteBalance,
    // Compositing
    Collage,
    StitchHorizontal,
    StitchVertical,
    ContactSheet,
    SplitTiles,
    SpriteSheet,
    CompareBeforeAfter,
    // Frames
    Frame,
    // Privacy & metadata
    Redact,
    ExifView,
    StripMetadata,
    StripGps,
    // Icons & GIF
    FaviconIco,
    AppIcons,
    GifFromImages,
    GifExtractFrames,
    GifEdit,
    // Generation & conversion
    GenerateCanvas,
    SvgToPng,
    ImageToBase64,
    Base64ToImage,
    ImageToAscii,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ResizeMode {
    #[default]
    Crop,
    Exact,
    Percent,
    TargetKb,
    Social,
    SquareCrop,
    SquarePad,
    IdPhoto,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SocialPreset {
    #[default]
    IgSquare,
    IgPortrait,
    IgStory,
    XPost,
    XHeader,
    FbPost,
    FbCover,
    LiPost,
    LiBanner,
    YtThumb,
    Pinterest,
    OpenGraph,
    YtBanner,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum IdSpec {
    #[default]
    EuCzPassport, // 35 x 45 mm
    UsPassport,   // 51 x 51 mm (2 x 2 in)
    UkPassport,   // 35 x 45 mm
    CustomMm,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum OutputFormat {
    #[default]
    Png,
    Jpg,
    Webp,
    Bmp,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BalanceMethod {
    #[default]
    GrayWorld,
    WhitePatch,
    Neutral,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FilterKind {
    #[default]
    None,
    Sepia,
    Duotone,
    Threshold,
    Posterize,
    Noise,
    Vignette,
    Edges,
    Emboss,
    Sketch,
    Hue,
    Tint,
    ReplaceColor,
    RemoveSolidBg,
}

/// How a picture mixes with the one below.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Blend {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FrameKind {
    #[default]
    MacWindow,
    WindowsWindow,
    Browser,
    Phone,
    Laptop,
    Polaroid,
    Border,
    RoundedCorners,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum RedactMode {
    #[default]
    Blackout,
    Blur,
    Pixelate,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CanvasKind {
    #[default]
    Solid,
    LinearGradient,
    RadialGradient,
    Checkerboard,
    Dots,
    Stripes,
    Grid,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TextPos {
    TopLeft,
    TopCenter,
    TopRight,
    Center,
    BottomLeft,
    BottomCenter,
    #[default]
    BottomRight,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum AsciiRamp {
    #[default]
    Ascii,
    Blocks,
}

/// Normalized rectangle in `0.0..=1.0` coordinates relative to the image.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NormRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Default for NormRect {
    fn default() -> Self {
        Self { x: 0.1, y: 0.1, w: 0.8, h: 0.8 }
    }
}

impl NormRect {
    pub fn clamped(self) -> Self {
        let x = self.x.clamp(0.0, 0.99);
        let y = self.y.clamp(0.0, 0.99);
        let w = self.w.clamp(0.01, 1.0 - x);
        let h = self.h.clamp(0.01, 1.0 - y);
        Self { x, y, w, h }
    }

    pub fn to_pixels(self, img_w: u32, img_h: u32) -> (u32, u32, u32, u32) {
        let r = self.clamped();
        let x = ((r.x * img_w as f32).round() as u32).min(img_w.saturating_sub(1));
        let y = ((r.y * img_h as f32).round() as u32).min(img_h.saturating_sub(1));
        let w = ((r.w * img_w as f32).round() as u32).max(1).min(img_w.saturating_sub(x));
        let h = ((r.h * img_h as f32).round() as u32).max(1).min(img_h.saturating_sub(y));
        (x, y, w, h)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub action: Action,
    pub files: Vec<PathBuf>,
    pub logo_file: Option<PathBuf>,
    pub second_file: Option<PathBuf>,
    pub output_format: OutputFormat,
    // Size & crop
    pub resize_mode: ResizeMode,
    /// Quarters of a turn to the right before anything else.
    pub quarters: u8,
    pub mirror: bool,
    pub upside: bool,
    pub crop_rect: NormRect,
    pub width: u32,
    pub height: u32,
    pub keep_aspect: bool,
    pub percent: f32,
    pub target_kb: u32,
    pub min_quality: u8,
    pub social_preset: SocialPreset,
    pub id_spec: IdSpec,
    pub id_mm_w: f32,
    pub id_mm_h: f32,
    // Text & watermark
    pub text: String,
    pub text_bottom: String,
    pub font_size: f32,
    pub color_hex: String,
    pub color2_hex: String,
    pub bg_hex: String,
    pub opacity: f32,
    pub pos: TextPos,
    pub tiled: bool,
    pub uppercase: bool,
    pub logo_scale: f32,
    pub blend: Blend,
    // Adjustments
    pub brightness: f32, // -100..=100
    pub contrast: f32,   // -100..=100
    pub saturation: f32, // -100..=100
    pub temperature: f32, // -100..=100
    pub curve_shadows: u8,
    pub curve_midtones: u8,
    pub curve_highlights: u8,
    pub balance_method: BalanceMethod,
    pub balance_strength: f32,
    pub filter: FilterKind,
    pub filter_amount: f32,
    pub tolerance: f32,
    pub softness: f32,
    // Compositing
    pub cols: u32,
    pub rows: u32,
    pub gap: u32,
    pub compare_split: f32,
    // Frames
    pub frame_kind: FrameKind,
    pub frame_dark: bool,
    pub frame_title: String,
    pub frame_padding: u32,
    pub corner_radius: u32,
    // Privacy
    pub redact_mode: RedactMode,
    pub redact_rects: Vec<NormRect>,
    // Icons & GIF
    pub gif_delay_ms: u32,
    pub gif_speed: f32,
    pub gif_max_width: u32,
    // Generation
    pub canvas_kind: CanvasKind,
    pub angle_deg: f32,
    pub ascii_cols: u32,
    pub ascii_ramp: AsciiRamp,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            action: Action::default(),
            files: Vec::new(),
            logo_file: None,
            second_file: None,
            output_format: OutputFormat::Png,
            resize_mode: ResizeMode::Crop,
            quarters: 0,
            mirror: false,
            upside: false,
            crop_rect: NormRect::default(),
            width: 800,
            height: 600,
            keep_aspect: true,
            percent: 50.0,
            target_kb: 200,
            min_quality: 30,
            social_preset: SocialPreset::IgSquare,
            id_spec: IdSpec::EuCzPassport,
            id_mm_w: 35.0,
            id_mm_h: 45.0,
            text: String::new(),
            text_bottom: String::new(),
            font_size: 42.0,
            color_hex: "#ffffff".into(),
            color2_hex: "#1f6feb".into(),
            bg_hex: "#1e222a".into(),
            opacity: 0.7,
            pos: TextPos::BottomRight,
            tiled: false,
            uppercase: true,
            logo_scale: 0.2,
            blend: Blend::Normal,
            brightness: 0.0,
            contrast: 0.0,
            saturation: 0.0,
            temperature: 0.0,
            curve_shadows: 64,
            curve_midtones: 128,
            curve_highlights: 192,
            balance_method: BalanceMethod::GrayWorld,
            balance_strength: 100.0,
            filter: FilterKind::None,
            filter_amount: 50.0,
            tolerance: 20.0,
            softness: 10.0,
            cols: 2,
            rows: 2,
            gap: 8,
            compare_split: 0.5,
            frame_kind: FrameKind::MacWindow,
            frame_dark: true,
            frame_title: "QUANT".into(),
            frame_padding: 28,
            corner_radius: 24,
            redact_mode: RedactMode::Blackout,
            redact_rects: vec![NormRect { x: 0.25, y: 0.35, w: 0.5, h: 0.2 }],
            gif_delay_ms: 250,
            gif_speed: 1.0,
            gif_max_width: 0,
            canvas_kind: CanvasKind::LinearGradient,
            angle_deg: 135.0,
            ascii_cols: 80,
            ascii_ramp: AsciiRamp::Ascii,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Out {
    pub preview: Option<RgbaImage>,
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

pub fn parse_hex_color(raw: &str) -> Option<[u8; 4]> {
    let s = raw.trim().trim_start_matches('#');
    if s.len() == 3 && s.chars().all(|c| c.is_ascii_hexdigit()) {
        let mut ch = s.chars();
        let d = |c: char| u8::from_str_radix(&format!("{c}{c}"), 16).ok();
        return Some([d(ch.next()?)?, d(ch.next()?)?, d(ch.next()?)?, 255]);
    }
    if (s.len() == 6 || s.len() == 8) && s.chars().all(|c| c.is_ascii_hexdigit()) {
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;
        let a = if s.len() == 8 { u8::from_str_radix(&s[6..8], 16).ok()? } else { 255 };
        return Some([r, g, b, a]);
    }
    None
}

/// Opens an image, preserves alpha, applies EXIF orientation and refuses extreme sizes.
pub fn load_image(path: &Path, en: bool) -> Result<RgbaImage, String> {
    let mut reader = ImageReader::open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .with_guessed_format()
        .map_err(engine::err)?;
    reader.no_limits();
    let mut decoder = reader
        .into_decoder()
        .map_err(|_| tr(en, "Tento formát obrázku nelze otevřít.", "This image format can't be opened."))?;
    let (w, h) = decoder.dimensions();
    let pixels = u64::from(w) * u64::from(h);
    if pixels == 0 || pixels > 120_000_000 {
        return Err(tr(en, "Obrázek je prázdný nebo větší než 120 MP.", "Image is empty or larger than 120 MP."));
    }
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder).map_err(engine::err)?;
    img.apply_orientation(orientation);
    Ok(img.into_rgba8())
}

pub fn composite_on_white(img: &RgbaImage) -> image::RgbImage {
    let (w, h) = img.dimensions();
    let mut rgb = image::RgbImage::new(w, h);
    for (dst, src) in rgb.pixels_mut().zip(img.pixels()) {
        let a = u32::from(src[3]);
        dst.0 = [
            ((u32::from(src[0]) * a + 255 * (255 - a) + 127) / 255) as u8,
            ((u32::from(src[1]) * a + 255 * (255 - a) + 127) / 255) as u8,
            ((u32::from(src[2]) * a + 255 * (255 - a) + 127) / 255) as u8,
        ];
    }
    rgb
}

pub fn encode_image_bytes(img: &RgbaImage, fmt: OutputFormat, quality: u8) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    match fmt {
        OutputFormat::Png => {
            DynamicImage::ImageRgba8(img.clone())
                .write_to(&mut std::io::Cursor::new(&mut bytes), ImageFormat::Png)
                .map_err(engine::err)?;
        }
        OutputFormat::Jpg => {
            let rgb = composite_on_white(img);
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality.clamp(1, 100))
                .encode_image(&rgb)
                .map_err(engine::err)?;
        }
        OutputFormat::Webp => {
            DynamicImage::ImageRgba8(img.clone())
                .write_to(&mut std::io::Cursor::new(&mut bytes), ImageFormat::WebP)
                .map_err(engine::err)?;
        }
        OutputFormat::Bmp => {
            DynamicImage::ImageRgba8(img.clone())
                .write_to(&mut std::io::Cursor::new(&mut bytes), ImageFormat::Bmp)
                .map_err(engine::err)?;
        }
    }
    Ok(bytes)
}

pub fn format_ext(fmt: OutputFormat) -> &'static str {
    match fmt {
        OutputFormat::Png => "png",
        OutputFormat::Jpg => "jpg",
        OutputFormat::Webp => "webp",
        OutputFormat::Bmp => "bmp",
    }
}

pub fn save_rgba(img: &RgbaImage, stem: &str, fmt: OutputFormat, output: &Path) -> Result<PathBuf, String> {
    save_rgba_quality(img, stem, fmt, 90, output)
}

pub fn save_rgba_quality(
    img: &RgbaImage,
    stem: &str,
    fmt: OutputFormat,
    quality: u8,
    output: &Path,
) -> Result<PathBuf, String> {
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let safe_stem: String = stem
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '-' } else { c })
        .take(80)
        .collect();
    let stem = if safe_stem.is_empty() { "obrazek" } else { &safe_stem };
    let path = temp.path().join(format!("{stem}.{}", format_ext(fmt)));
    let bytes = encode_image_bytes(img, fmt, quality)?;
    let mut file = BufWriter::new(File::create(&path).map_err(engine::err)?);
    std::io::Write::write_all(&mut file, &bytes).map_err(engine::err)?;
    drop(file);
    engine::publish(&path, output)
}

/// Applies the image editing plan. When `save` is false, returns only a fast preview.
pub fn apply(plan: &Plan, output: &Path, save: bool, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    check_cancel(cancel, en)?;
    match plan.action {
        Action::ResizeCrop => size::run(plan, output, save, en, cancel),
        Action::AddText | Action::Caption | Action::WatermarkText | Action::WatermarkLogo | Action::Meme => {
            text::run(plan, output, save, en, cancel)
        }
        Action::Adjust | Action::AutoWhiteBalance => adjust::run(plan, output, save, en, cancel),
        Action::Collage
        | Action::StitchHorizontal
        | Action::StitchVertical
        | Action::ContactSheet
        | Action::SplitTiles
        | Action::SpriteSheet
        | Action::CompareBeforeAfter => compose::run(plan, output, save, en, cancel),
        Action::Frame => frames::run(plan, output, save, en, cancel),
        Action::Redact | Action::ExifView | Action::StripMetadata | Action::StripGps => {
            privacy::run(plan, output, save, en, cancel)
        }
        Action::FaviconIco | Action::AppIcons | Action::GifFromImages | Action::GifExtractFrames | Action::GifEdit => {
            icons_gif::run(plan, output, save, en, cancel)
        }
        Action::GenerateCanvas | Action::SvgToPng | Action::ImageToBase64 | Action::Base64ToImage | Action::ImageToAscii => {
            generate::run(plan, output, save, en, cancel)
        }
    }
}

pub(crate) fn stem_of(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "obrazek".into())
}

pub(crate) fn preview_cap(img: &RgbaImage, max_side: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    if w.max(h) <= max_side {
        return img.clone();
    }
    DynamicImage::ImageRgba8(img.clone())
        .resize(max_side, max_side, image::imageops::FilterType::Triangle)
        .into_rgba8()
}

pub(crate) fn save_bytes(bytes: &[u8], name: &str, ext: &str, output: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let path = temp.path().join(format!("{name}.{ext}"));
    fs::write(&path, bytes).map_err(engine::err)?;
    engine::publish(&path, output)
}

#[cfg(test)]
mod tests;
