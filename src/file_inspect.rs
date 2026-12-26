//! Safe read-only file inspection tools: PE/ELF executables, APK, plist,
//! torrent, read-only SQLite 3, TTF/OTF fonts with Czech preview, GZIP/TAR
//! viewers, dummy test-file generator, binary strings extractor and chunk
//! entropy graph PNG. Resilient to intentionally corrupted files.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::engine;
use image::RgbaImage;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

pub mod apk_plist;
pub mod exec;
pub mod font_archive;
pub mod misc;
pub mod msg_parquet;
pub mod sqlite;
pub mod torrent;
mod panel;
pub use panel::{Panel, actions};

const MAX_INSPECT_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    ExecInspect,
    ApkInspect,
    PlistInspect,
    TorrentInspect,
    SqliteInspect,
    FontInspect,
    GzipInspect,
    TarInspect,
    DummyFile,
    StringsExtract,
    EntropyGraph,
    ParquetInspect,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum DummyFill {
    #[default]
    Zeros,
    Pattern,
    Random,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub action: Action,
    pub files: Vec<PathBuf>,
    pub dummy_size_kb: u64,
    pub dummy_fill: DummyFill,
    pub min_string_len: usize,
    pub entropy_chunks: usize,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            action: Action::default(),
            files: Vec::new(),
            dummy_size_kb: 1024,
            dummy_fill: DummyFill::Zeros,
            min_string_len: 4,
            entropy_chunks: 128,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Out {
    pub text: String,
    pub note: String,
    pub warning: Option<String>,
    pub files: Vec<PathBuf>,
    pub preview: Option<RgbaImage>,
}

pub(crate) fn tr(en: bool, cs: &str, text: &str) -> String {
    if en { text.to_owned() } else { cs.to_owned() }
}

fn read_bounded(path: &Path, limit: u64, en: bool) -> Result<Vec<u8>, String> {
    let f = fs::File::open(path).map_err(engine::err)?;
    let mut buf = Vec::new();
    f.take(limit).read_to_end(&mut buf).map_err(engine::err)?;
    if buf.is_empty() && fs::metadata(path).map(|m| m.len()).unwrap_or(0) > 0 {
        return Err(tr(en, "Soubor nelze přečíst.", "Cannot read file."));
    }
    Ok(buf)
}

pub fn apply(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    crate::form::speak(en);
    if cancel.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(tr(en, "Zrušeno.", "Cancelled."));
    }
    if plan.action == Action::DummyFile {
        let bytes = plan.dummy_size_kb.max(1).saturating_mul(1024);
        let saved = misc::create_dummy_file(bytes, plan.dummy_fill, output, cancel)?;
        return Ok(Out {
            text: format!("{}: {} ({} B)", tr(en, "Vytvořen soubor", "Created file"), saved.display(), bytes),
            note: format!("{} kB", plan.dummy_size_kb.max(1)),
            files: vec![saved],
            ..Default::default()
        });
    }

    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber soubor.", "Select a file."))?;
    let data = read_bounded(path, MAX_INSPECT_BYTES, en)?;
    match plan.action {
        Action::ExecInspect => Ok(Out { text: exec::inspect_executable(&data)?, note: "PE / ELF".into(), ..Default::default() }),
        Action::ApkInspect => Ok(Out { text: apk_plist::inspect_apk(&data)?, note: "APK".into(), ..Default::default() }),
        Action::PlistInspect => Ok(Out { text: apk_plist::inspect_plist(&data)?, note: "plist".into(), ..Default::default() }),
        Action::TorrentInspect => Ok(Out { text: torrent::inspect_torrent(&data)?, note: "Torrent".into(), ..Default::default() }),
        Action::SqliteInspect => Ok(Out { text: sqlite::inspect_sqlite(&data)?, note: "SQLite (RO)".into(), ..Default::default() }),
        Action::FontInspect => {
            let (text, preview) = font_archive::inspect_font(&data)?;
            Ok(Out { text, note: "TTF / OTF".into(), preview: Some(preview), ..Default::default() })
        }
        Action::GzipInspect => Ok(Out { text: font_archive::inspect_gzip(&data)?, note: "GZIP".into(), ..Default::default() }),
        Action::TarInspect => Ok(Out { text: font_archive::inspect_tar(&data)?, note: "TAR".into(), ..Default::default() }),
        Action::StringsExtract => Ok(Out {
            text: misc::extract_strings(&data, plan.min_string_len, 5_000),
            note: tr(en, "Řetězce vypsány", "Strings extracted"),
            ..Default::default()
        }),
        Action::EntropyGraph => {
            let (img, text) = misc::entropy_graph(&data, plan.entropy_chunks);
            Ok(Out { text, note: tr(en, "Entropie spočtena", "Entropy computed"), preview: Some(img), ..Default::default() })
        }
        Action::ParquetInspect => Ok(Out { text: msg_parquet::inspect_parquet(&data)?, note: "Parquet".into(), ..Default::default() }),
        Action::DummyFile => Err(tr(en, "Interní chyba výběru akce.", "Internal action dispatch error.")),
    }
}

#[cfg(test)]
mod tests;
