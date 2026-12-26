//! Safe ZIP archive creation (with optional AES-256 encryption), inspection,
//! and extraction with traversal, symlink and zip-bomb protection.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Out, Plan, ZipLevel, check_cancel, format_bytes, tr};
use crate::engine;
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use zip::{
    AesMode, CompressionMethod, ZipArchive, ZipWriter,
    result::ZipError,
    write::SimpleFileOptions,
};

pub const MAX_ENTRIES: usize = 50_000;
pub const MAX_FILES_EXTRACT: usize = 10_000;
pub const MAX_SINGLE_FILE_BYTES: u64 = 1024 * 1024 * 1024; // 1 GiB
pub const MAX_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024; // 2 GiB
pub const MAX_COMPRESSION_RATIO: u64 = 200;
const ALREADY_COMPRESSED: &[&str] = &[
    "zip", "gz", "bz2", "xz", "7z", "rar", "png", "jpg", "jpeg", "webp", "avif", "heic", "gif",
    "mp3", "m4a", "aac", "ogg", "opus", "flac", "mp4", "m4v", "mov", "webm", "mkv", "pdf", "docx",
    "xlsx", "pptx", "epub", "woff", "woff2",
];

#[derive(Clone, Debug)]
pub struct ZipEntryInfo {
    pub index: usize,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub compressed_size: u64,
    pub method: String,
    pub encrypted: bool,
    pub crc32: u32,
    pub modified: String,
    pub suspicious: Option<String>,
}

/// Cleans a user-supplied archive name so it cannot escape the output folder.
pub fn archive_file_name(input: &str) -> String {
    let trimmed = input.trim();
    let base = trimmed
        .strip_suffix(".zip")
        .or_else(|| trimmed.strip_suffix(".ZIP"))
        .unwrap_or(trimmed);
    let cleaned: String = base
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (c as u32) < 0x20
            {
                '-'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned
        .trim_start_matches('.')
        .trim_end_matches(['.', ' '])
        .chars()
        .take(120)
        .collect::<String>();
    let name = if cleaned.is_empty() { "archiv" } else { &cleaned };
    format!("{name}.zip")
}

/// Returns a safe relative path or `None` if an entry tries to traverse, use
/// drive letters, absolute roots, or control characters.
pub fn validate_entry_path(raw: &str) -> Option<PathBuf> {
    if raw.is_empty() || raw.chars().any(|c| c == '\0' || (c as u32) < 0x20 || (0x7f..=0x9f).contains(&(c as u32))) {
        return None;
    }
    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') {
        return None;
    }
    let first = normalized.split('/').next().unwrap_or_default();
    if first.len() >= 2 && first.as_bytes()[0].is_ascii_alphabetic() && first.as_bytes()[1] == b':' {
        return None;
    }
    let mut out = PathBuf::new();
    for part in normalized.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return None;
        }
        out.push(part);
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Sanitizes an entry path for archive creation by dropping traversal segments.
pub fn sanitize_entry_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !matches!(*c as u32, 0..=0x1f | 0x7f..=0x9f))
        .map(|c| if c == '\\' { '/' } else { c })
        .collect();
    let mut parts: Vec<&str> = Vec::new();
    for (i, mut part) in cleaned.split('/').enumerate() {
        if i == 0 && part.len() >= 2 && part.as_bytes()[0].is_ascii_alphabetic() && part.as_bytes()[1] == b':' {
            part = part[2..].trim_start_matches(':');
        }
        if part.is_empty() || part == "." || part == ".." {
            continue;
        }
        parts.push(part);
    }
    if parts.is_empty() {
        "file".into()
    } else {
        parts.join("/")
    }
}

pub fn is_already_compressed(name: &str) -> bool {
    let ext = Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    ALREADY_COMPRESSED.contains(&ext.as_str())
}

fn unique_entry_name(name: &str, seen: &mut HashSet<String>) -> String {
    let key = name.to_lowercase();
    if seen.insert(key) {
        return name.to_owned();
    }
    let path = Path::new(name);
    let parent = path.parent().and_then(|p| p.to_str()).unwrap_or_default();
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ext = path.extension().and_then(|s| s.to_str());
    for n in 2..100_000 {
        let base = match ext {
            Some(e) if !e.is_empty() => format!("{stem} ({n}).{e}"),
            _ => format!("{stem} ({n})"),
        };
        let candidate = if parent.is_empty() {
            base
        } else {
            format!("{parent}/{base}")
        };
        if seen.insert(candidate.to_lowercase()) {
            return candidate;
        }
    }
    format!("{name}.dup")
}

fn collect_inputs(plan: &Plan, en: bool, cancel: &AtomicBool) -> Result<Vec<(PathBuf, String)>, String> {
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    for path in &plan.files {
        check_cancel(cancel, en)?;
        let meta = fs::symlink_metadata(path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_file() {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let safe = sanitize_entry_name(&name);
            items.push((path.clone(), unique_entry_name(&safe, &mut seen)));
        } else if meta.is_dir() {
            collect_dir(path, path.file_name().unwrap_or_default().to_string_lossy().as_ref(), &mut items, &mut seen, 0, cancel, en)?;
        }
    }
    if let Some(dir) = &plan.folder
        && dir.is_dir()
    {
        let root_name = dir.file_name().unwrap_or_default().to_string_lossy();
        collect_dir(dir, &root_name, &mut items, &mut seen, 0, cancel, en)?;
    }
    Ok(items)
}

fn collect_dir(
    dir: &Path,
    prefix: &str,
    out: &mut Vec<(PathBuf, String)>,
    seen: &mut HashSet<String>,
    depth: usize,
    cancel: &AtomicBool,
    en: bool,
) -> Result<(), String> {
    if depth > 64 || out.len() >= MAX_ENTRIES {
        return Ok(());
    }
    let entries = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut list: Vec<_> = entries.filter_map(Result::ok).collect();
    list.sort_by_key(|e| e.file_name());
    for entry in list {
        check_cancel(cancel, en)?;
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
        if meta.is_file() {
            let safe = sanitize_entry_name(&rel);
            out.push((path, unique_entry_name(&safe, seen)));
            if out.len() >= MAX_ENTRIES {
                return Err(tr(
                    en,
                    "Příliš mnoho souborů pro jeden archiv (limit 50 000).",
                    "Too many files for one archive (limit 50,000).",
                ));
            }
        } else if meta.is_dir() {
            collect_dir(&path, &rel, out, seen, depth + 1, cancel, en)?;
        }
    }
    Ok(())
}

pub fn create(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let inputs = collect_inputs(plan, en, cancel)?;
    if inputs.is_empty() {
        return Err(tr(
            en,
            "Vyber aspoň jeden soubor nebo složku k zabalení.",
            "Select at least one file or folder to pack.",
        ));
    }
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let out_name = archive_file_name(&plan.archive_name);
    let temp_path = temp.path().join(&out_name);
    let file = File::create(&temp_path).map_err(engine::err)?;
    let mut writer = ZipWriter::new(file);

    let mut total_in = 0u64;
    let mut buf = vec![0u8; 64 * 1024];
    for (src, entry_name) in &inputs {
        check_cancel(cancel, en)?;
        let (method, level) = match plan.zip_level {
            ZipLevel::Store => (CompressionMethod::Stored, None),
            ZipLevel::Normal if is_already_compressed(entry_name) => (CompressionMethod::Stored, None),
            ZipLevel::Normal => (CompressionMethod::Deflated, Some(6)),
            ZipLevel::Max => (CompressionMethod::Deflated, Some(9)),
        };
        let mut opts = SimpleFileOptions::default().compression_method(method);
        if let Some(lvl) = level {
            opts = opts.compression_level(Some(lvl));
        }
        if !plan.password.is_empty() {
            opts = opts.with_aes_encryption(AesMode::Aes256, &plan.password);
        }
        writer
            .start_file(entry_name, opts)
            .map_err(|e| format!("{entry_name}: {e}"))?;
        let mut f = File::open(src).map_err(|e| format!("{}: {e}", src.display()))?;
        loop {
            check_cancel(cancel, en)?;
            let n = f.read(&mut buf).map_err(engine::err)?;
            if n == 0 {
                break;
            }
            writer.write_all(&buf[..n]).map_err(engine::err)?;
            total_in = total_in.saturating_add(n as u64);
        }
    }
    writer.finish().map_err(engine::err)?;
    let out_size = fs::metadata(&temp_path).map_err(engine::err)?.len();
    let final_path = engine::publish(&temp_path, output)?;
    let enc_note = if plan.password.is_empty() {
        String::new()
    } else {
        tr(en, " · AES-256", " · AES-256")
    };
    let ratio = if total_in > 0 {
        format!(" ({:.0} %)", (out_size as f64 / total_in as f64) * 100.0)
    } else {
        String::new()
    };
    Ok(Out {
        text: format!(
            "{}: {}\n{}: {} → {}{ratio}{enc_note}",
            tr(en, "Soubor", "File"),
            final_path.file_name().unwrap_or_default().to_string_lossy(),
            tr(en, "Položek", "Entries"),
            inputs.len(),
            format_bytes(out_size, en),
        ),
        note: format!("{} · {}", inputs.len(), format_bytes(out_size, en)),
        extension: "zip",
        files: vec![final_path],
        ..Default::default()
    })
}

fn is_symlink_mode(mode: Option<u32>) -> bool {
    mode.is_some_and(|m| (m & 0o170000) == 0o120000)
}

fn check_entry_safety(
    raw_name: &str,
    size: u64,
    compressed_size: u64,
    unix_mode: Option<u32>,
    en: bool,
) -> Option<String> {
    if is_symlink_mode(unix_mode) {
        return Some(tr(en, "Symbolický odkaz (blokováno)", "Symbolic link (blocked)"));
    }
    if validate_entry_path(raw_name).is_none() {
        return Some(tr(en, "Nebezpečná cesta (blokováno)", "Unsafe path (blocked)"));
    }
    if size > MAX_SINGLE_FILE_BYTES {
        return Some(tr(en, "Přesahuje limit velikosti souboru (1 GB)", "Exceeds single-file size limit (1 GB)"));
    }
    if compressed_size > 0 && size > 1024 * 1024 && size / compressed_size > MAX_COMPRESSION_RATIO {
        return Some(tr(en, "Podezřelý kompresní poměr (zip bomba)", "Suspicious compression ratio (zip bomb)"));
    }
    if compressed_size == 0 && size > 1024 * 1024 {
        return Some(tr(en, "Podezřelý kompresní poměr (zip bomba)", "Suspicious compression ratio (zip bomb)"));
    }
    None
}

pub fn list_entries(path: &Path, en: bool, cancel: &AtomicBool) -> Result<Vec<ZipEntryInfo>, String> {
    let file = File::open(path).map_err(|_| tr(en, "ZIP soubor nejde otevřít.", "The ZIP file can't be opened."))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|_| tr(en, "Soubor není platný nebo je poškozený ZIP archiv.", "This file is not a valid or undamaged ZIP archive."))?;
    if archive.len() > MAX_ENTRIES {
        return Err(tr(
            en,
            "Archiv obsahuje příliš mnoho položek (limit 50 000).",
            "The archive has too many entries (limit 50,000).",
        ));
    }
    let mut out = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        check_cancel(cancel, en)?;
        let entry = match archive.by_index_raw(i) {
            Ok(e) => e,
            Err(e) => return Err(format!("{}: {e}", tr(en, "Poškozená položka v ZIPu", "Corrupted entry in ZIP"))),
        };
        let raw_name = entry.name().to_owned();
        let size = entry.size();
        let compressed = entry.compressed_size();
        let method = format!("{:?}", entry.compression());
        let modified = entry
            .last_modified()
            .map(|dt| format!("{:04}-{:02}-{:02} {:02}:{:02}", dt.year(), dt.month(), dt.day(), dt.hour(), dt.minute()))
            .unwrap_or_default();
        let suspicious = if entry.is_symlink() || is_symlink_mode(entry.unix_mode()) {
            Some(tr(en, "Symbolický odkaz (blokováno)", "Symbolic link (blocked)"))
        } else if entry.is_dir() {
            if validate_entry_path(&raw_name).is_none() {
                Some(tr(en, "Nebezpečná cesta (blokováno)", "Unsafe path (blocked)"))
            } else {
                None
            }
        } else {
            check_entry_safety(&raw_name, size, compressed, entry.unix_mode(), en)
        };
        out.push(ZipEntryInfo {
            index: i,
            path: raw_name,
            is_dir: entry.is_dir(),
            size,
            compressed_size: compressed,
            method,
            encrypted: entry.encrypted(),
            crc32: entry.crc32(),
            modified,
            suspicious,
        });
    }
    Ok(out)
}

pub fn browse(plan: &Plan, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber ZIP soubor.", "Select a ZIP file."))?;
    let entries = list_entries(path, en, cancel)?;
    let total_size: u64 = entries.iter().fold(0u64, |acc, e| acc.saturating_add(e.size));
    let total_comp: u64 = entries.iter().fold(0u64, |acc, e| acc.saturating_add(e.compressed_size));
    let enc_count = entries.iter().filter(|e| e.encrypted).count();
    let bad_count = entries.iter().filter(|e| e.suspicious.is_some()).count();
    let mut lines = Vec::with_capacity(entries.len() + 2);
    for e in &entries {
        let mark = if e.encrypted { " [AES/ENC]" } else { "" };
        let warn = e.suspicious.as_deref().map(|w| format!(" ! {w}")).unwrap_or_default();
        if e.is_dir {
            lines.push(format!("  [DIR] {}{warn}", e.path));
        } else {
            lines.push(format!(
                "  {}  ({} → {}, {}, CRC {:08x}){mark}{warn}",
                e.path,
                format_bytes(e.size, en),
                format_bytes(e.compressed_size, en),
                e.method,
                e.crc32
            ));
        }
    }
    let note = format!(
        "{}: {} · {} → {}{}{}",
        tr(en, "Položek", "Entries"),
        entries.len(),
        format_bytes(total_comp, en),
        format_bytes(total_size, en),
        if enc_count > 0 { format!(" · {} {enc_count}", tr(en, "šifrovaných:", "encrypted:")) } else { String::new() },
        if bad_count > 0 { format!(" · {} {bad_count}", tr(en, "podezřelých:", "flagged:")) } else { String::new() },
    );
    Ok(Out {
        text: lines.join("\n"),
        note,
        extension: "txt",
        zip_entries: entries,
        ..Default::default()
    })
}

fn unique_folder(base: &Path, stem: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(base).map_err(engine::err)?;
    for n in 1..10_000 {
        let name = if n == 1 { stem.to_owned() } else { format!("{stem} ({n})") };
        let candidate = base.join(name);
        if !candidate.exists() {
            fs::create_dir(&candidate).map_err(engine::err)?;
            return Ok(candidate);
        }
    }
    Err("Cannot create extraction folder.".into())
}

pub fn extract(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    extract_with_limits(plan, output, en, cancel, MAX_TOTAL_BYTES, MAX_SINGLE_FILE_BYTES)
}

pub fn extract_with_limits(
    plan: &Plan,
    output: &Path,
    en: bool,
    cancel: &AtomicBool,
    max_total_bytes: u64,
    max_single_bytes: u64,
) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber ZIP soubor.", "Select a ZIP file."))?;
    let file = File::open(path).map_err(|_| tr(en, "ZIP soubor nejde otevřít.", "The ZIP file can't be opened."))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|_| tr(en, "Soubor není platný nebo je poškozený ZIP archiv.", "This file is not a valid or undamaged ZIP archive."))?;
    if archive.len() > MAX_ENTRIES {
        return Err(tr(
            en,
            "Archiv obsahuje příliš mnoho položek (limit 50 000).",
            "The archive has too many entries (limit 50,000).",
        ));
    }
    let selected: Option<HashSet<usize>> = if plan.zip_selected.is_empty() {
        None
    } else {
        Some(plan.zip_selected.iter().copied().collect())
    };
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().chars().take(60).collect::<String>())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "archiv".into());
    let dest_dir = unique_folder(output, &stem)?;

    let mut extracted_files = Vec::new();
    let mut total_written = 0u64;
    let mut buf = vec![0u8; 64 * 1024];
    // Pre-scan all selected entries for normalized path collisions before writing anything.
    {
        let mut seen_paths: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        for i in 0..archive.len() {
            if selected.as_ref().is_some_and(|s| !s.contains(&i)) {
                continue;
            }
            let (raw_name, is_dir, is_symlink, unix_mode) = {
                let raw = archive.by_index_raw(i).map_err(engine::err)?;
                (raw.name().to_owned(), raw.is_dir(), raw.is_symlink(), raw.unix_mode())
            };
            if is_symlink || is_symlink_mode(unix_mode) || is_dir {
                continue;
            }
            if let Some(rel) = validate_entry_path(&raw_name) {
                let key = rel.to_string_lossy().replace('\\', "/").to_lowercase();
                if let Some(prev) = seen_paths.insert(key, raw_name.clone()) {
                    let _ = fs::remove_dir_all(&dest_dir);
                    return Err(format!(
                        "{}: '{prev}' a '{raw_name}'",
                        tr(
                            en,
                            "Rozbalení zastaveno: dvě položky v archivu vedou na stejnou cestu",
                            "Extraction blocked: two archive entries map to the same path"
                        )
                    ));
                }
            }
        }
    }
    let result: Result<(), String> = (|| {
        for i in 0..archive.len() {
            check_cancel(cancel, en)?;
            if selected.as_ref().is_some_and(|s| !s.contains(&i)) {
                continue;
            }
            let (raw_name, is_dir, is_symlink, declared_size, compressed_size, unix_mode, encrypted) = {
                let raw = archive.by_index_raw(i).map_err(engine::err)?;
                (
                    raw.name().to_owned(),
                    raw.is_dir(),
                    raw.is_symlink(),
                    raw.size(),
                    raw.compressed_size(),
                    raw.unix_mode(),
                    raw.encrypted(),
                )
            };
            if is_symlink || is_symlink_mode(unix_mode) {
                return Err(format!(
                    "{}: {raw_name}",
                    tr(en, "Rozbalení zastaveno: archiv obsahuje symbolický odkaz", "Extraction blocked: archive contains a symbolic link")
                ));
            }
            let rel = validate_entry_path(&raw_name).ok_or_else(|| {
                format!(
                    "{}: {raw_name}",
                    tr(en, "Rozbalení zastaveno: nebezpečná cesta v archivu", "Extraction blocked: unsafe path in archive")
                )
            })?;
            if is_dir {
                fs::create_dir_all(dest_dir.join(&rel)).map_err(engine::err)?;
                continue;
            }
            if extracted_files.len() >= MAX_FILES_EXTRACT {
                return Err(tr(
                    en,
                    "Rozbalení zastaveno: archiv má příliš mnoho souborů.",
                    "Extraction blocked: archive has too many files.",
                ));
            }
            if declared_size > max_single_bytes {
                return Err(tr(
                    en,
                    "Rozbalení zastaveno: soubor přesahuje povolený limit velikosti.",
                    "Extraction blocked: file exceeds the allowed size limit.",
                ));
            }
            if let Some(reason) = check_entry_safety(&raw_name, declared_size, compressed_size, unix_mode, en) {
                return Err(format!("{reason}: {raw_name}"));
            }
            let target = dest_dir.join(&rel);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(engine::err)?;
            }
            // Never silently skip/clobber an existing target during extraction.
            if target.exists() {
                return Err(format!(
                    "{}: {raw_name}",
                    tr(
                        en,
                        "Rozbalení zastaveno: cílový soubor už existuje (kolize v archivu)",
                        "Extraction blocked: target file already exists (archive path collision)"
                    )
                ));
            }
            let opened = if encrypted {
                if plan.password.is_empty() {
                    return Err(tr(
                        en,
                        "Archiv je zašifrovaný. Zadej heslo.",
                        "The archive is encrypted. Enter the password.",
                    ));
                }
                archive.by_index_decrypt(i, plan.password.as_bytes())
            } else {
                archive.by_index(i)
            };
            let mut reader = match opened {
                Ok(r) => r,
                Err(ZipError::InvalidPassword) => {
                    return Err(tr(en, "Nesprávné heslo pro ZIP archiv.", "Wrong password for the ZIP archive."));
                }
                Err(e) => {
                    return Err(format!("{}: {e}", tr(en, "Soubor z archivu nejde rozbalit", "Could not extract entry")));
                }
            };
            let mut out_file = File::create(&target).map_err(engine::err)?;
            let mut entry_written = 0u64;
            loop {
                check_cancel(cancel, en)?;
                let n = match reader.read(&mut buf) {
                    Ok(n) => n,
                    Err(e) => {
                        let _ = fs::remove_file(&target);
                        return Err(format!("{}: {e}", tr(en, "Chyba při čtení z archivu", "Failed reading archive entry")));
                    }
                };
                if n == 0 {
                    break;
                }
                entry_written = entry_written.saturating_add(n as u64);
                total_written = total_written.saturating_add(n as u64);
                // Guard against lying header sizes (zip bombs with forged headers).
                if entry_written > max_single_bytes || total_written > max_total_bytes {
                    drop(out_file);
                    let _ = fs::remove_file(&target);
                    return Err(tr(
                        en,
                        "Rozbalení zastaveno: překročen bezpečnostní limit velikosti (možná zip bomba).",
                        "Extraction blocked: exceeded safety size limit (possible zip bomb).",
                    ));
                }
                if compressed_size > 0 && entry_written > 1024 * 1024 && entry_written / compressed_size > MAX_COMPRESSION_RATIO {
                    drop(out_file);
                    let _ = fs::remove_file(&target);
                    return Err(tr(
                        en,
                        "Rozbalení zastaveno: příliš vysoký kompresní poměr (možná zip bomba).",
                        "Extraction blocked: compression ratio too high (possible zip bomb).",
                    ));
                }
                if compressed_size == 0 && entry_written > 1024 * 1024 {
                    drop(out_file);
                    let _ = fs::remove_file(&target);
                    return Err(tr(
                        en,
                        "Rozbalení zastaveno: podezřelý kompresní poměr (možná zip bomba).",
                        "Extraction blocked: suspicious compression ratio (possible zip bomb).",
                    ));
                }
                out_file.write_all(&buf[..n]).map_err(engine::err)?;
            }
            extracted_files.push(target);
        }
        Ok(())
    })();
    if let Err(err_msg) = result {
        let _ = fs::remove_dir_all(&dest_dir);
        return Err(err_msg);
    }
    Ok(Out {
        text: format!(
            "{}: {}\n{}: {} ({})",
            tr(en, "Rozbaleno do", "Extracted to"),
            dest_dir.display(),
            tr(en, "Souborů", "Files"),
            extracted_files.len(),
            format_bytes(total_written, en),
        ),
        note: format!("{} · {}", extracted_files.len(), format_bytes(total_written, en)),
        extension: "txt",
        files: extracted_files,
        ..Default::default()
    })
}
