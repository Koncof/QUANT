//! File and security tools: ZIP archives, password encryption, hashes, batch
//! renaming, file inspection, keys/certificates, and contacts/calendar.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

pub mod archive;
pub mod contacts;
pub mod crypto;
pub mod hashes;
pub mod info;
pub mod keys;
mod panel;
pub mod rename;
pub use panel::{Panel, actions};

pub const TEXT_LIMIT: usize = 10_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    ZipCreate,
    ZipBrowse,
    ZipExtract,
    EncryptFile,
    DecryptFile,
    EncryptText,
    DecryptText,
    Hash,
    BatchRename,
    FileType,
    HexView,
    FileCompare,
    FolderTree,
    TextEncoding,
    FileSplit,
    FileJoin,
    Passphrase,
    Pin,
    RandomBytes,
    BackupCodes,
    PasswordStrength,
    KeyPair,
    CertDecode,
    VcfToCsv,
    CsvToVcf,
    IcsRead,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ZipLevel {
    Store,
    #[default]
    Normal,
    Max,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Cipher {
    #[default]
    Aes256Gcm,
    ChaCha20Poly1305,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum HashAlgo {
    #[default]
    All,
    Md5,
    Sha1,
    Sha256,
    Sha384,
    Sha512,
    Blake2b,
    Crc32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum RenameCase {
    #[default]
    Keep,
    Lower,
    Upper,
    Title,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TreeStyle {
    #[default]
    Unicode,
    Ascii,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum EncodingChoice {
    #[default]
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Windows1250,
    Windows1252,
    Iso8859_2,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum LineEnding {
    #[default]
    Keep,
    Lf,
    Crlf,
    Cr,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SplitUnit {
    Bytes,
    Kb,
    #[default]
    Mb,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PassLang {
    #[default]
    Czech,
    English,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PassSep {
    #[default]
    Hyphen,
    Space,
    Dot,
    Underscore,
    None,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PassCase {
    #[default]
    Lower,
    Title,
    Upper,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BytesFormat {
    #[default]
    Hex,
    HexUpper,
    Base64,
    Base64Url,
    RustArray,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum KeyAlgo {
    #[default]
    Ed25519,
    Rsa2048,
    Rsa3072,
    Rsa4096,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum IcsFormat {
    #[default]
    Summary,
    Csv,
    Json,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub action: Action,
    pub files: Vec<PathBuf>,
    pub other_file: Option<PathBuf>,
    pub folder: Option<PathBuf>,
    pub text: String,
    pub password: String,
    pub archive_name: String,
    pub zip_level: ZipLevel,
    /// Indices of entries to extract; empty means extract all.
    pub zip_selected: Vec<usize>,
    pub cipher: Cipher,
    pub hash_algo: HashAlgo,
    pub expected_hash: String,
    // Batch rename options.
    pub rename_find: String,
    pub rename_replace: String,
    pub rename_regex: bool,
    pub rename_case_sensitive: bool,
    pub rename_prefix: String,
    pub rename_suffix: String,
    pub rename_number: bool,
    pub rename_start: u32,
    pub rename_step: u32,
    pub rename_pad: usize,
    /// Template using `{n}`, `{name}`, `{ext}`; empty keeps standard prefix/suffix mode.
    pub rename_template: String,
    pub rename_case: RenameCase,
    pub rename_strip_accents: bool,
    // HEX view options.
    pub hex_offset: String,
    pub hex_length: usize,
    pub hex_query: String,
    pub hex_query_is_hex: bool,
    // Folder tree options.
    pub tree_depth: usize,
    pub tree_hidden: bool,
    pub tree_sizes: bool,
    pub tree_style: TreeStyle,
    // Encoding & line endings options.
    pub target_encoding: EncodingChoice,
    pub line_ending: LineEnding,
    pub strip_bom: bool,
    // Split options.
    pub split_by_parts: bool,
    pub split_size: String,
    pub split_unit: SplitUnit,
    pub split_parts: usize,
    // Key & password options.
    pub pass_lang: PassLang,
    pub pass_words: usize,
    pub pass_sep: PassSep,
    pub pass_case: PassCase,
    pub pass_digit: bool,
    pub count: usize,
    pub length: usize,
    pub avoid_repeats: bool,
    pub avoid_sequences: bool,
    pub bytes_format: BytesFormat,
    pub backup_group: usize,
    pub backup_unambiguous: bool,
    pub user_words: String,
    pub key_algo: KeyAlgo,
    pub key_comment: String,
    // Contacts & calendar options.
    pub vcard_version: u8,
    pub vcf_dedupe: bool,
    pub ics_format: IcsFormat,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            action: Action::default(),
            files: Vec::new(),
            other_file: None,
            folder: None,
            text: String::new(),
            password: String::new(),
            archive_name: "archiv".into(),
            zip_level: ZipLevel::default(),
            zip_selected: Vec::new(),
            cipher: Cipher::default(),
            hash_algo: HashAlgo::default(),
            expected_hash: String::new(),
            rename_find: String::new(),
            rename_replace: String::new(),
            rename_regex: false,
            rename_case_sensitive: false,
            rename_prefix: String::new(),
            rename_suffix: String::new(),
            rename_number: false,
            rename_start: 1,
            rename_step: 1,
            rename_pad: 3,
            rename_template: String::new(),
            rename_case: RenameCase::Keep,
            rename_strip_accents: false,
            hex_offset: "0".into(),
            hex_length: 512,
            hex_query: String::new(),
            hex_query_is_hex: false,
            tree_depth: 5,
            tree_hidden: false,
            tree_sizes: true,
            tree_style: TreeStyle::Unicode,
            target_encoding: EncodingChoice::Utf8,
            line_ending: LineEnding::Keep,
            strip_bom: true,
            split_by_parts: false,
            split_size: "10".into(),
            split_unit: SplitUnit::Mb,
            split_parts: 2,
            pass_lang: PassLang::Czech,
            pass_words: 5,
            pass_sep: PassSep::Hyphen,
            pass_case: PassCase::Lower,
            pass_digit: true,
            count: 5,
            length: 6,
            avoid_repeats: true,
            avoid_sequences: true,
            bytes_format: BytesFormat::Hex,
            backup_group: 4,
            backup_unambiguous: true,
            user_words: String::new(),
            key_algo: KeyAlgo::Ed25519,
            key_comment: "quant".into(),
            vcard_version: 3,
            vcf_dedupe: true,
            ics_format: IcsFormat::Summary,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Out {
    pub text: String,
    pub note: String,
    pub extension: &'static str,
    pub files: Vec<PathBuf>,
    pub zip_entries: Vec<archive::ZipEntryInfo>,
    pub rename_preview: Vec<rename::PlannedRename>,
    pub rename_undo: Option<rename::UndoBatch>,
    /// Extra outputs (e.g. second key file content) for copy/save convenience.
    pub secondary_text: String,
    pub secondary_label: String,
    pub secondary_ext: &'static str,
    pub tertiary_text: String,
    pub tertiary_label: String,
    pub tertiary_ext: &'static str,
    pub quaternary_text: String,
    pub quaternary_label: String,
    pub quaternary_ext: &'static str,
}

pub(crate) fn tr(en: bool, cs: &str, text: &str) -> String {
    if en { text.to_owned() } else { cs.to_owned() }
}

/// Accepts both `1 234,50` and `1234.50` formats.
pub fn parse_number(input: &str) -> Option<f64> {
    let mut s = input
        .trim()
        .replace([' ', '\u{a0}', '\u{202f}', '_'], "")
        .replace('−', "-");
    if s.is_empty() {
        return None;
    }
    let has_comma = s.contains(',');
    let has_dot = s.contains('.');
    if has_comma && has_dot {
        // Last separator is treated as the decimal mark.
        if s.rfind(',') > s.rfind('.') {
            s = s.replace('.', "").replace(',', ".");
        } else {
            s = s.replace(',', "");
        }
    } else if has_comma {
        let commas = s.matches(',').count();
        if commas > 1 {
            s = s.replace(',', "");
        } else {
            s = s.replace(',', ".");
        }
    }
    let value: f64 = s.parse().ok()?;
    value.is_finite().then_some(value)
}

pub fn format_decimal(value: f64, decimals: usize, en: bool) -> String {
    let formatted = format!("{value:.decimals$}");
    if en {
        formatted
    } else {
        formatted.replace('.', ",")
    }
}

pub fn format_bytes(bytes: u64, en: bool) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut val = bytes as f64;
    let mut idx = 0;
    while val >= 1024.0 && idx + 1 < UNITS.len() {
        val /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{bytes} B")
    } else {
        format!("{} {}", format_decimal(val, 1, en), UNITS[idx])
    }
}

pub(crate) fn check_cancel(cancel: &AtomicBool, en: bool) -> Result<(), String> {
    if cancel.load(std::sync::atomic::Ordering::SeqCst) {
        Err(tr(en, "Zrušeno.", "Cancelled."))
    } else {
        Ok(())
    }
}

/// Executes the requested action. Only `BatchRename` modifies source file names.
pub fn apply(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    check_cancel(cancel, en)?;
    match plan.action {
        Action::ZipCreate => archive::create(plan, output, en, cancel),
        Action::ZipBrowse => archive::browse(plan, en, cancel),
        Action::ZipExtract => archive::extract(plan, output, en, cancel),
        Action::EncryptFile => crypto::encrypt_file_action(plan, output, en, cancel),
        Action::DecryptFile => crypto::decrypt_file_action(plan, output, en, cancel),
        Action::EncryptText => crypto::encrypt_text_action(plan, en),
        Action::DecryptText => crypto::decrypt_text_action(plan, en),
        Action::Hash => hashes::run(plan, en, cancel),
        Action::BatchRename => rename::preview_action(plan, en),
        Action::FileType => info::detect_file_type_action(plan, en, cancel),
        Action::HexView => info::hex_view_action(plan, en, cancel),
        Action::FileCompare => info::compare_files_action(plan, en, cancel),
        Action::FolderTree => info::folder_tree_action(plan, en, cancel),
        Action::TextEncoding => info::text_encoding_action(plan, output, en, cancel),
        Action::FileSplit => info::split_file_action(plan, output, en, cancel),
        Action::FileJoin => info::join_files_action(plan, output, en, cancel),
        Action::Passphrase => keys::passphrase_action(plan, en),
        Action::Pin => keys::pin_action(plan, en),
        Action::RandomBytes => keys::random_bytes_action(plan, en),
        Action::BackupCodes => keys::backup_codes_action(plan, en),
        Action::PasswordStrength => keys::strength_action(plan, en),
        Action::KeyPair => keys::key_pair_action(plan, en, cancel),
        Action::CertDecode => keys::cert_decode_action(plan, en),
        Action::VcfToCsv => contacts::vcf_to_csv_action(plan, output, en),
        Action::CsvToVcf => contacts::csv_to_vcf_action(plan, output, en),
        Action::IcsRead => contacts::ics_read_action(plan, en),
    }
}

#[cfg(test)]
mod tests;
