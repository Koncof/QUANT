//! Extended PDF tools complementing `src/pdf_edit.rs`: true irreversible
//! raster redaction, text & visual PDF comparison, AcroForm inspect/fill/flatten,
//! multi-file search, outlines/links/comments, visual transforms (grayscale,
//! invert, scan effect, rasterize, long image, letterhead, remove blanks), and
//! table-to-CSV extraction with confidence warning.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::engine;
use lopdf::{Document, Object, ObjectId};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

pub mod draw;
pub mod forms;
pub mod look;
pub mod outline;
pub mod redact;
pub mod render;
pub mod tables;
mod panel;
pub use panel::{Panel, actions};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    Redact,
    Draw,
    Compare,
    FormsInspect,
    FormsFill,
    SearchMulti,
    BookmarksList,
    BookmarksEdit,
    SplitByBookmarks,
    SplitBySize,
    LinksComments,
    Grayscale,
    Invert,
    ScanEffect,
    Rasterize,
    LongImage,
    Letterhead,
    RemoveBlank,
    TablesToCsv,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PdfBox {
    /// 1-based page number (`0` means all selected pages).
    pub page: u32,
    /// Normalized `(0..=1)` coordinates from top-left of rendered page.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Default for PdfBox {
    fn default() -> Self {
        Self { page: 0, x: 0.1, y: 0.1, w: 0.8, h: 0.08 }
    }
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub action: Action,
    pub files: Vec<PathBuf>,
    pub other_file: Option<PathBuf>,
    pub password: String,
    pub pages: String,
    // Redact
    pub redact_query: String,
    pub redact_case_sensitive: bool,
    pub redact_boxes: Vec<PdfBox>,
    /// What the mouse put on the pages.
    pub marks: Vec<draw::Mark>,
    pub redact_all_pages: bool,
    pub render_dpi: u32,
    // Search
    pub search_query: String,
    // Forms (`key=value` per line)
    pub form_values: String,
    /// Changed fields with their new values.
    pub form_fields: Vec<(String, String)>,
    pub form_flatten: bool,
    // Bookmarks (`level|title|page` per line)
    pub bookmarks_text: String,
    pub split_level: usize,
    // Split by size
    pub target_size_kb: u64,
    // Blank detection
    pub blank_threshold: f32,
    // Letterhead
    pub letterhead_opacity: f32,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            action: Action::default(),
            files: Vec::new(),
            other_file: None,
            password: String::new(),
            pages: String::new(),
            redact_query: String::new(),
            redact_case_sensitive: false,
            redact_boxes: Vec::new(),
            marks: Vec::new(),
            redact_all_pages: true,
            render_dpi: 150,
            search_query: String::new(),
            form_values: String::new(),
            form_fields: Vec::new(),
            form_flatten: false,
            bookmarks_text: String::new(),
            split_level: 1,
            target_size_kb: 500,
            blank_threshold: 0.995,
            letterhead_opacity: 1.0,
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
    pub preview: Option<image::RgbaImage>,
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
        .unwrap_or_else(|| "dokument".into())
}

pub(crate) fn save_doc(doc: &mut Document, name: &str, output: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let safe: String = name
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '-' } else { c })
        .take(80)
        .collect();
    let path = temp.path().join(format!("{safe}.pdf"));
    let mut file = std::io::BufWriter::new(fs::File::create(&path).map_err(engine::err)?);
    doc.save_to(&mut file).map_err(engine::err)?;
    drop(file);
    engine::publish(&path, output)
}

pub(crate) fn save_doc_bytes(doc: &mut Document) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    doc.save_to(&mut buf).map_err(engine::err)?;
    Ok(buf)
}

pub(crate) fn page_ids(doc: &Document) -> Vec<(u32, ObjectId)> {
    doc.get_pages().into_iter().collect()
}

pub(crate) fn open_pdf(path: &Path, password: &str, en: bool) -> Result<Document, String> {
    crate::pdf_edit::open(path, password).map_err(|e| crate::pdf_edit::explain(en, &e))
}

pub(crate) fn choose_pages(spec: &str, total: u32, en: bool) -> Result<Vec<u32>, String> {
    crate::pdf_edit::pages(spec, total).map_err(|e| crate::pdf_edit::explain(en, &e))
}

/// Decodes PDF text strings including UTF-16BE BOM (`FE FF`) and PDFDocEncoding ASCII/Latin-1.
pub fn decode_pdf_string(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xfe, 0xff]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if bytes.starts_with(&[0xff, 0xfe]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    // Check UTF-8 first, fallback to Windows-1252 / Latin-1 for legacy Type1 strings.
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned(),
    }
}

/// Encodes a string as a PDF string object: literal ASCII if safe, otherwise UTF-16BE with BOM.
pub fn encode_pdf_string(text: &str) -> Object {
    if text.is_ascii() {
        Object::String(text.as_bytes().to_vec(), lopdf::StringFormat::Literal)
    } else {
        let mut bytes = vec![0xfe, 0xff];
        for u in text.encode_utf16() {
            bytes.extend_from_slice(&u.to_be_bytes());
        }
        Object::String(bytes, lopdf::StringFormat::Hexadecimal)
    }
}

pub fn apply(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    check_cancel(cancel, en)?;
    match plan.action {
        Action::Draw => draw::run(plan, output, en, cancel),
        Action::Redact => redact::run(plan, output, en, cancel),
        Action::Compare => look::compare_pdfs(plan, output, en, cancel),
        Action::FormsInspect | Action::FormsFill => forms::run(plan, output, en, cancel),
        Action::SearchMulti => tables::search_multi(plan, en, cancel),
        Action::BookmarksList | Action::BookmarksEdit | Action::SplitByBookmarks | Action::SplitBySize | Action::LinksComments => {
            outline::run(plan, output, en, cancel)
        }
        Action::Grayscale
        | Action::Invert
        | Action::ScanEffect
        | Action::Rasterize
        | Action::LongImage
        | Action::Letterhead
        | Action::RemoveBlank => look::run(plan, output, en, cancel),
        Action::TablesToCsv => tables::extract_tables(plan, output, en, cancel),
    }
}

#[cfg(test)]
mod tests;
