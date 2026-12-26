//! PDF export, conversion, optimization, permissions and inspection tools:
//! DOCX, HTML, Markdown, EPUB 3, PPTX, target-size compression, CSV to PDF,
//! odd/even extraction, two-page spread splitting, reader permission flags
//! (explicitly documented as a polite request, not security), structure
//! inspection, and quick accessibility checks.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::engine;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

pub mod convert;
pub mod inspect;
mod panel;
pub mod ops;
pub use panel::{Panel, actions};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    PdfToDocx,
    PdfToHtml,
    PdfToMarkdown,
    PdfToEpub,
    PdfToPptx,
    PdfToPictures,
    CompressToSize,
    CsvToPdf,
    ExtractOddEven,
    SplitSpreads,
    RestrictPermissions,
    StructureInspect,
    AccessibilityCheck,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum OddEvenMode {
    #[default]
    Odd,
    Even,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SpreadWhich {
    #[default]
    WideOnly,
    AllPages,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SpreadOrder {
    #[default]
    LeftThenRight,
    RightThenLeft,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub action: Action,
    pub files: Vec<PathBuf>,
    pub password: String,
    pub pages: String,
    // Convert options
    pub include_images: bool,
    pub detect_headings: bool,
    pub page_breaks: bool,
    pub pptx_dpi: u32,
    pub picture_format: &'static str,
    pub picture_quality: u8,
    pub epub_title: String,
    pub epub_author: String,
    pub epub_lang: String,
    // Compress to size
    pub target_kb: u32,
    pub allow_rasterize_pages: bool,
    // CSV to PDF
    pub csv_text: String,
    pub csv_delimiter: char,
    pub csv_landscape: bool,
    pub csv_title: String,
    // Odd / Even
    pub odd_even: OddEvenMode,
    // Spreads
    pub spread_cut_pct: u32,
    pub spread_which: SpreadWhich,
    pub spread_order: SpreadOrder,
    // Permissions (request only!)
    pub perm_allow_print: bool,
    pub perm_allow_copy: bool,
    pub perm_allow_modify: bool,
    pub perm_allow_annotate: bool,
    pub perm_owner_password: String,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            action: Action::default(),
            files: Vec::new(),
            password: String::new(),
            pages: String::new(),
            include_images: true,
            detect_headings: true,
            page_breaks: true,
            pptx_dpi: 130,
            picture_format: "jpg",
            picture_quality: 90,
            epub_title: String::new(),
            epub_author: String::new(),
            epub_lang: "cs".into(),
            target_kb: 500,
            allow_rasterize_pages: false,
            csv_text: String::new(),
            csv_delimiter: ';',
            csv_landscape: true,
            csv_title: String::new(),
            odd_even: OddEvenMode::Odd,
            spread_cut_pct: 50,
            spread_which: SpreadWhich::WideOnly,
            spread_order: SpreadOrder::LeftThenRight,
            perm_allow_print: true,
            perm_allow_copy: false,
            perm_allow_modify: false,
            perm_allow_annotate: false,
            perm_owner_password: String::new(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Out {
    pub files: Vec<PathBuf>,
    pub text: String,
    pub note: String,
    pub warning: Option<String>,
}

pub(crate) fn tr(en: bool, cs: &str, eng: &str) -> String {
    if en { eng.to_owned() } else { cs.to_owned() }
}

pub(crate) fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        let cp = ch as u32;
        let ok = matches!(cp, 0x09 | 0x0A | 0x0D)
            || (0x20..=0xD7FF).contains(&cp)
            || (0xE000..=0xFFFD).contains(&cp)
            || cp >= 0x10000;
        if !ok {
            continue;
        }
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn html_escape(text: &str) -> String {
    xml_escape(text)
}

pub(crate) fn publish_bytes(
    bytes: &[u8],
    name: &str,
    ext: &str,
    output: &Path,
) -> Result<PathBuf, String> {
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let safe: String = name
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() {
                '-'
            } else {
                c
            }
        })
        .take(80)
        .collect();
    let safe = safe.trim().trim_end_matches('.');
    let safe = if safe.is_empty() { "vystup" } else { safe };
    let path = temp.path().join(format!("{safe}.{ext}"));
    fs::write(&path, bytes).map_err(engine::err)?;
    engine::publish(&path, output)
}

pub fn apply(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    crate::pdf_plus::check_cancel(cancel, en)?;
    match plan.action {
        Action::PdfToDocx => convert::to_docx(plan, output, en, cancel),
        Action::PdfToHtml => convert::to_html(plan, output, en, cancel),
        Action::PdfToMarkdown => convert::to_markdown(plan, output, en, cancel),
        Action::PdfToEpub => convert::to_epub(plan, output, en, cancel),
        Action::PdfToPptx => convert::to_pptx(plan, output, en, cancel),
        Action::PdfToPictures => convert::to_pictures(plan, output, en, cancel),
        Action::CompressToSize => ops::compress_to_size(plan, output, en, cancel),
        Action::CsvToPdf => ops::csv_to_pdf(plan, output, en, cancel),
        Action::ExtractOddEven => ops::extract_odd_even(plan, output, en, cancel),
        Action::SplitSpreads => ops::split_spreads(plan, output, en, cancel),
        Action::RestrictPermissions => ops::restrict_permissions(plan, output, en, cancel),
        Action::StructureInspect => inspect::structure_report(plan, en, cancel),
        Action::AccessibilityCheck => inspect::accessibility_report(plan, en, cancel),
    }
}

#[cfg(test)]
mod tests;
