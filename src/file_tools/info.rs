//! File inspection utilities: magic-byte type detector, paginated HEX viewer,
//! binary/text file compare, folder tree generator, text encoding & line-ending
//! converter, and large file splitter/joiner.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{
    EncodingChoice, LineEnding, Out, Plan, SplitUnit, TreeStyle, check_cancel, format_bytes,
    parse_number, tr,
};
use crate::engine;
use encoding_rs::{Encoding, ISO_8859_2, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1250, WINDOWS_1252};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use zip::ZipArchive;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetectedType {
    pub name: String,
    pub mime: &'static str,
    pub extensions: &'static [&'static str],
    pub kind: &'static str,
}

fn starts_at(data: &[u8], offset: usize, magic: &[u8]) -> bool {
    data.len() >= offset + magic.len() && &data[offset..offset + magic.len()] == magic
}

fn refine_zip(path: &Path) -> Option<DetectedType> {
    let f = File::open(path).ok()?;
    let mut z = ZipArchive::new(f).ok()?;
    let names: Vec<String> = (0..z.len().min(200))
        .filter_map(|i| z.by_index_raw(i).ok().map(|e| e.name().to_owned()))
        .collect();
    if names.iter().any(|n| n == "word/document.xml") {
        return Some(DetectedType {
            name: "Word dokument (DOCX)".into(),
            mime: "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            extensions: &["docx", "docm"],
            kind: "document",
        });
    }
    if names.iter().any(|n| n == "xl/workbook.xml") {
        return Some(DetectedType {
            name: "Excel tabulka (XLSX)".into(),
            mime: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            extensions: &["xlsx", "xlsm"],
            kind: "document",
        });
    }
    if names.iter().any(|n| n == "ppt/presentation.xml") {
        return Some(DetectedType {
            name: "PowerPoint prezentace (PPTX)".into(),
            mime: "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            extensions: &["pptx", "pptm"],
            kind: "document",
        });
    }
    if names.iter().any(|n| n == "AndroidManifest.xml") {
        return Some(DetectedType {
            name: "Android APK".into(),
            mime: "application/vnd.android.package-archive",
            extensions: &["apk"],
            kind: "archive",
        });
    }
    if names.iter().any(|n| n == "META-INF/MANIFEST.MF") {
        return Some(DetectedType {
            name: "Java archiv (JAR)".into(),
            mime: "application/java-archive",
            extensions: &["jar"],
            kind: "archive",
        });
    }
    if names.iter().any(|n| n == "mimetype")
        && let Ok(entry) = z.by_name("mimetype")
    {
        let mut mime_buf = Vec::new();
        let _ = entry.take(128).read_to_end(&mut mime_buf);
        let mime_txt = String::from_utf8_lossy(&mime_buf).trim().to_owned();
        if mime_txt == "application/epub+zip" {
            return Some(DetectedType {
                name: "E-kniha (EPUB)".into(),
                mime: "application/epub+zip",
                extensions: &["epub"],
                kind: "document",
            });
        }
        if mime_txt == "application/vnd.oasis.opendocument.text" {
            return Some(DetectedType {
                name: "OpenDocument text (ODT)".into(),
                mime: "application/vnd.oasis.opendocument.text",
                extensions: &["odt"],
                kind: "document",
            });
        }
        if mime_txt == "application/vnd.oasis.opendocument.spreadsheet" {
            return Some(DetectedType {
                name: "OpenDocument tabulka (ODS)".into(),
                mime: "application/vnd.oasis.opendocument.spreadsheet",
                extensions: &["ods"],
                kind: "document",
            });
        }
    }
    None
}

pub fn detect_bytes(head: &[u8], path: Option<&Path>) -> DetectedType {
    let d = |name: &str, mime: &'static str, extensions: &'static [&'static str], kind: &'static str| {
        DetectedType { name: name.into(), mime, extensions, kind }
    };
    if head.is_empty() {
        return d("Prázdný soubor / Empty file", "application/x-empty", &[], "data");
    }
    if starts_at(head, 0, &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        return d("PNG obrázek", "image/png", &["png"], "image");
    }
    if starts_at(head, 0, &[0xff, 0xd8, 0xff]) {
        return d("JPEG obrázek", "image/jpeg", &["jpg", "jpeg"], "image");
    }
    if starts_at(head, 0, b"GIF87a") || starts_at(head, 0, b"GIF89a") {
        return d("GIF obrázek", "image/gif", &["gif"], "image");
    }
    if starts_at(head, 0, b"RIFF") && starts_at(head, 8, b"WEBP") {
        return d("WebP obrázek", "image/webp", &["webp"], "image");
    }
    if starts_at(head, 0, b"RIFF") && starts_at(head, 8, b"WAVE") {
        return d("WAV zvuk", "audio/wav", &["wav"], "audio");
    }
    if starts_at(head, 0, b"RIFF") && starts_at(head, 8, b"AVI ") {
        return d("AVI video", "video/x-msvideo", &["avi"], "video");
    }
    if starts_at(head, 0, b"BM") && head.len() >= 14 {
        return d("BMP obrázek", "image/bmp", &["bmp"], "image");
    }
    if starts_at(head, 0, b"II*\0") || starts_at(head, 0, b"MM\0*") {
        return d("TIFF obrázek", "image/tiff", &["tif", "tiff"], "image");
    }
    if starts_at(head, 0, &[0, 0, 1, 0]) {
        return d("ICO ikona", "image/x-icon", &["ico"], "image");
    }
    if starts_at(head, 0, b"%PDF-") {
        return d("PDF dokument", "application/pdf", &["pdf"], "document");
    }
    if starts_at(head, 0, b"PK\x03\x04") || starts_at(head, 0, b"PK\x05\x06") || starts_at(head, 0, b"PK\x07\x08") {
        if let Some(p) = path
            && let Some(refined) = refine_zip(p)
        {
            return refined;
        }
        return d("ZIP archiv", "application/zip", &["zip", "docx", "xlsx", "pptx", "odt", "jar", "apk", "epub"], "archive");
    }
    if starts_at(head, 0, &[0x1f, 0x8b]) {
        return d("GZIP archiv", "application/gzip", &["gz", "tgz"], "archive");
    }
    if starts_at(head, 0, b"BZh") {
        return d("BZIP2 archiv", "application/x-bzip2", &["bz2"], "archive");
    }
    if starts_at(head, 0, &[0xfd, b'7', b'z', b'X', b'Z', 0x00]) {
        return d("XZ archiv", "application/x-xz", &["xz", "txz"], "archive");
    }
    if starts_at(head, 0, &[0x37, 0x7a, 0xbc, 0xaf, 0x27, 0x1c]) {
        return d("7-Zip archiv", "application/x-7z-compressed", &["7z"], "archive");
    }
    if starts_at(head, 0, b"Rar!\x1a\x07") {
        return d("RAR archiv", "application/vnd.rar", &["rar"], "archive");
    }
    if starts_at(head, 0, &[0x28, 0xb5, 0x2f, 0xfd]) {
        return d("Zstandard archiv", "application/zstd", &["zst"], "archive");
    }
    if starts_at(head, 257, b"ustar") {
        return d("TAR archiv", "application/x-tar", &["tar"], "archive");
    }
    if starts_at(head, 0, b"QENC\x01") {
        return d("QUANT šifrovaný soubor", "application/octet-stream", &["qenc"], "data");
    }
    if starts_at(head, 0, &[0x7f, b'E', b'L', b'F']) {
        return d("ELF spustitelný soubor (Linux)", "application/x-elf", &["elf", "so", ""], "executable");
    }
    if starts_at(head, 0, b"MZ") {
        return d("Windows spustitelný soubor (PE/MZ)", "application/vnd.microsoft.portable-executable", &["exe", "dll", "sys"], "executable");
    }
    if starts_at(head, 0, &[0x00, b'a', b's', b'm']) {
        return d("WebAssembly modul", "application/wasm", &["wasm"], "executable");
    }
    if starts_at(head, 0, b"SQLite format 3\0") {
        return d("SQLite databáze", "application/vnd.sqlite3", &["sqlite", "sqlite3", "db"], "database");
    }
    if starts_at(head, 0, b"fLaC") {
        return d("FLAC zvuk", "audio/flac", &["flac"], "audio");
    }
    if starts_at(head, 0, b"OggS") {
        return d("OGG kontejner", "application/ogg", &["ogg", "opus", "ogv"], "audio");
    }
    if starts_at(head, 0, b"ID3") || (head.len() >= 2 && head[0] == 0xff && (head[1] & 0xe0) == 0xe0) {
        return d("MP3 zvuk", "audio/mpeg", &["mp3"], "audio");
    }
    if starts_at(head, 0, b"MThd") {
        return d("MIDI zvuk", "audio/midi", &["mid", "midi"], "audio");
    }
    if starts_at(head, 4, b"ftyp") && head.len() >= 12 {
        let brand = &head[8..12];
        if matches!(brand, b"avif" | b"avis") {
            return d("AVIF obrázek", "image/avif", &["avif"], "image");
        }
        if matches!(brand, b"heic" | b"heix" | b"hevc" | b"mif1") {
            return d("HEIC obrázek", "image/heic", &["heic", "heif"], "image");
        }
        if matches!(brand, b"M4A " | b"M4B ") {
            return d("M4A zvuk", "audio/mp4", &["m4a", "m4b"], "audio");
        }
        if brand == b"qt  " {
            return d("QuickTime video (MOV)", "video/quicktime", &["mov"], "video");
        }
        return d("MP4 kontejner (ISOBMFF)", "video/mp4", &["mp4", "m4v", "m4a", "mov"], "video");
    }
    if starts_at(head, 0, &[0x1a, 0x45, 0xdf, 0xa3]) {
        if head.windows(4).any(|w| w == b"webm") {
            return d("WebM video", "video/webm", &["webm"], "video");
        }
        return d("Matroska video (MKV)", "video/x-matroska", &["mkv", "webm"], "video");
    }
    if starts_at(head, 0, &[0x00, 0x01, 0x00, 0x00]) {
        return d("TrueType písmo (TTF)", "font/ttf", &["ttf"], "font");
    }
    if starts_at(head, 0, b"OTTO") {
        return d("OpenType písmo (OTF)", "font/otf", &["otf"], "font");
    }
    if starts_at(head, 0, b"wOFF") {
        return d("WOFF písmo", "font/woff", &["woff"], "font");
    }
    if starts_at(head, 0, b"wOF2") {
        return d("WOFF2 písmo", "font/woff2", &["woff2"], "font");
    }
    if starts_at(head, 0, &[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]) {
        return d("Starší dokument Office (OLE)", "application/x-ole-storage", &["doc", "xls", "ppt", "msg", "msi"], "document");
    }
    if let Ok(txt) = std::str::from_utf8(head) {
        let trimmed = txt.trim_start_matches('\u{feff}').trim_start();
        let low = trimmed.to_ascii_lowercase();
        if low.starts_with("<svg") || (low.starts_with("<?xml") && low.contains("<svg")) {
            return d("SVG vektorový obrázek", "image/svg+xml", &["svg"], "image");
        }
        if low.starts_with("<!doctype html") || low.starts_with("<html") {
            return d("HTML stránka", "text/html", &["html", "htm"], "text");
        }
        if low.starts_with("<?xml") {
            return d("XML dokument", "application/xml", &["xml"], "text");
        }
        if trimmed.starts_with("-----BEGIN ") {
            return d("PEM klíč / certifikát", "application/x-pem-file", &["pem", "crt", "cer", "key"], "text");
        }
        if trimmed.starts_with("BEGIN:VCARD") {
            return d("Kontakty vCard (VCF)", "text/vcard", &["vcf", "vcard"], "text");
        }
        if trimmed.starts_with("BEGIN:VCALENDAR") {
            return d("Kalendář iCalendar (ICS)", "text/calendar", &["ics"], "text");
        }
        if (trimmed.starts_with('{') || trimmed.starts_with('['))
            && serde_json::from_str::<serde_json::Value>(trimmed).is_ok()
        {
            return d("JSON data", "application/json", &["json"], "text");
        }
        if !head.contains(&0) {
            return d("Prostý text (UTF-8)", "text/plain", &["txt", "md", "csv", "log", "rs", "toml", "yaml", "yml", "ini", "cfg"], "text");
        }
    }
    if starts_at(head, 0, &[0xff, 0xfe]) || starts_at(head, 0, &[0xfe, 0xff]) {
        return d("Text UTF-16", "text/plain", &["txt", "csv", "xml"], "text");
    }
    d("Binární data / neznámý typ", "application/octet-stream", &[], "data")
}

pub fn detect_file_type_action(plan: &Plan, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    if plan.files.is_empty() {
        return Err(tr(en, "Vyber soubor ke zjištění typu.", "Select a file to inspect."));
    }
    let mut blocks = Vec::new();
    for path in &plan.files {
        check_cancel(cancel, en)?;
        let meta = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut f = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut head = vec![0u8; 4096];
        let n = f.read(&mut head).map_err(engine::err)?;
        head.truncate(n);
        let det = detect_bytes(&head, Some(path));
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let mismatch = if !ext.is_empty() && !det.extensions.is_empty() && !det.extensions.contains(&ext.as_str()) {
            format!(
                "\n  ⚠ {}: .{ext} ≠ {}",
                tr(en, "Nesoulad přípony", "Extension mismatch"),
                det.extensions.iter().map(|e| format!(".{e}")).collect::<Vec<_>>().join(", ")
            )
        } else {
            String::new()
        };
        let preview_hex: String = head
            .iter()
            .take(16)
            .map(|b| format!("{b:02x}"))
            .collect::<Vec<_>>()
            .join(" ");
        blocks.push(format!(
            "=== {} ===\n  {}: {}\n  MIME: {}\n  {}: {}\n  {}: {}\n  {}: {preview_hex}{mismatch}",
            path.file_name().unwrap_or_default().to_string_lossy(),
            tr(en, "Typ", "Type"),
            det.name,
            det.mime,
            tr(en, "Kategorie", "Kind"),
            det.kind,
            tr(en, "Velikost", "Size"),
            format_bytes(meta.len(), en),
            tr(en, "První bajty", "Leading bytes"),
        ));
    }
    Ok(Out {
        text: blocks.join("\n\n"),
        note: format!("{} {}", plan.files.len(), tr(en, "souborů", "files")),
        extension: "txt",
        ..Default::default()
    })
}

pub fn parse_hex_offset(raw: &str, size: u64, en: bool) -> Result<u64, String> {
    let cleaned = raw.trim().replace([' ', '_', '\u{a0}'], "");
    if cleaned.is_empty() {
        return Ok(0);
    }
    let (negative, body) = match cleaned.strip_prefix('-').or_else(|| cleaned.strip_prefix('−')) {
        Some(rest) => (true, rest),
        None => (false, cleaned.as_str()),
    };
    let val = if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16)
    } else if body.chars().all(|c| c.is_ascii_digit()) {
        body.parse::<u64>()
    } else if let Some(hex) = body.strip_suffix(['h', 'H']) {
        u64::from_str_radix(hex, 16)
    } else if body.chars().all(|c| c.is_ascii_hexdigit()) {
        u64::from_str_radix(body, 16)
    } else {
        return Err(tr(en, "Neplatná pozice (zadej třeba 0, 256 nebo 0x100).", "Invalid offset (e.g. 0, 256 or 0x100)."));
    }
    .map_err(|_| tr(en, "Neplatná pozice v souboru.", "Invalid file offset."))?;
    let off = if negative {
        size.saturating_sub(val)
    } else {
        val
    };
    if (size > 0 && off >= size) || (size == 0 && off > 0) {
        return Err(tr(en, "Pozice je za koncem souboru.", "Offset is past the end of the file."));
    }
    Ok(off)
}

pub fn format_hex_dump(bytes: &[u8], start_offset: u64) -> String {
    let mut out = String::new();
    for (i, chunk) in bytes.chunks(16).enumerate() {
        let addr = start_offset.saturating_add((i * 16) as u64);
        out.push_str(&format!("{addr:08x}  "));
        for j in 0..16 {
            if j == 8 {
                out.push(' ');
            }
            if let Some(b) = chunk.get(j) {
                out.push_str(&format!("{b:02x} "));
            } else {
                out.push_str("   ");
            }
        }
        out.push_str(" |");
        for &b in chunk {
            let c = if (0x20..=0x7e).contains(&b) { b as char } else { '.' };
            out.push(c);
        }
        out.push_str("|\n");
    }
    out.trim_end().to_owned()
}

pub fn parse_hex_pattern(query: &str, is_hex: bool, en: bool) -> Result<Vec<u8>, String> {
    if !is_hex {
        return Ok(query.as_bytes().to_vec());
    }
    let clean: String = query
        .chars()
        .filter(|c| !matches!(c, ' ' | '\t' | '\n' | '\r' | ':' | '-' | '_'))
        .collect();
    if clean.is_empty() || !clean.len().is_multiple_of(2) || !clean.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(tr(en, "Hex vzor musí mít sudý počet znaků 0-9 a A-F.", "Hex pattern must have an even number of 0-9 / A-F digits."));
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for i in (0..clean.len()).step_by(2) {
        let byte = u8::from_str_radix(&clean[i..i + 2], 16)
            .map_err(|_| tr(en, "Neplatný hex vzor.", "Invalid hex pattern."))?;
        out.push(byte);
    }
    Ok(out)
}

fn find_pattern_in_file(path: &Path, needle: &[u8], start: u64, cancel: &AtomicBool, en: bool) -> Result<Option<u64>, String> {
    if needle.is_empty() || needle.len() > 1024 {
        return Err(tr(en, "Hledaný vzor musí mít 1 až 1024 bajtů.", "Search pattern must be 1 to 1024 bytes."));
    }
    let mut f = File::open(path).map_err(engine::err)?;
    f.seek(SeekFrom::Start(start)).map_err(engine::err)?;
    let mut pos = start;
    let overlap = needle.len() - 1;
    let mut tail = Vec::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        check_cancel(cancel, en)?;
        let n = f.read(&mut buf).map_err(engine::err)?;
        if n == 0 {
            return Ok(None);
        }
        let mut window = Vec::with_capacity(tail.len() + n);
        let base_pos = pos.saturating_sub(tail.len() as u64);
        window.extend_from_slice(&tail);
        window.extend_from_slice(&buf[..n]);
        if let Some(rel) = window.windows(needle.len()).position(|w| w == needle) {
            return Ok(Some(base_pos + rel as u64));
        }
        tail.clear();
        if overlap > 0 {
            let keep = overlap.min(window.len());
            tail.extend_from_slice(&window[window.len() - keep..]);
        }
        pos = pos.saturating_add(n as u64);
    }
}

pub fn hex_view_action(plan: &Plan, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber soubor pro HEX náhled.", "Select a file for HEX view."))?;
    let size = fs::metadata(path).map_err(engine::err)?.len();
    let mut offset = parse_hex_offset(&plan.hex_offset, size, en)?;
    let mut search_note = String::new();
    if !plan.hex_query.trim().is_empty() {
        let needle = parse_hex_pattern(plan.hex_query.trim(), plan.hex_query_is_hex, en)?;
        if let Some(found) = find_pattern_in_file(path, &needle, offset, cancel, en)? {
            offset = (found / 16) * 16;
            search_note = format!(" · {} 0x{found:x}", tr(en, "nalezeno na", "found at"));
        } else {
            search_note = format!(" · {}", tr(en, "vzor nenalezen", "pattern not found"));
        }
    }
    let len = plan.hex_length.clamp(16, 16_384);
    let mut f = File::open(path).map_err(engine::err)?;
    f.seek(SeekFrom::Start(offset)).map_err(engine::err)?;
    let mut buf = vec![0u8; len];
    let n = f.read(&mut buf).map_err(engine::err)?;
    buf.truncate(n);
    let dump = format_hex_dump(&buf, offset);
    Ok(Out {
        text: if dump.is_empty() { tr(en, "(prázdný soubor)", "(empty file)") } else { dump },
        note: format!("0x{offset:x} / {} ({}){search_note}", format_bytes(size, en), format_bytes(n as u64, en)),
        extension: "txt",
        ..Default::default()
    })
}

pub fn compare_files_action(plan: &Plan, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let a = plan.files.first().ok_or_else(|| tr(en, "Vyber první soubor.", "Select the first file."))?;
    let b = plan.other_file.as_ref().or_else(|| plan.files.get(1)).ok_or_else(|| tr(en, "Vyber druhý soubor k porovnání.", "Select the second file to compare."))?;
    let sa = fs::metadata(a).map_err(engine::err)?.len();
    let sb = fs::metadata(b).map_err(engine::err)?.len();
    let mut fa = File::open(a).map_err(engine::err)?;
    let mut fb = File::open(b).map_err(engine::err)?;
    let mut ba = vec![0u8; 64 * 1024];
    let mut bb = vec![0u8; 64 * 1024];
    let mut pos = 0u64;
    let mut first_diff: Option<u64> = None;
    let mut diff_bytes = 0u64;
    let mut samples = Vec::new();
    loop {
        check_cancel(cancel, en)?;
        let na = fa.read(&mut ba).map_err(engine::err)?;
        let nb = fb.read(&mut bb).map_err(engine::err)?;
        if na == 0 && nb == 0 {
            break;
        }
        let shared = na.min(nb);
        for i in 0..shared {
            if ba[i] != bb[i] {
                let off = pos + i as u64;
                if first_diff.is_none() {
                    first_diff = Some(off);
                }
                diff_bytes += 1;
                if samples.len() < 32 {
                    samples.push(format!("  0x{off:08x}: {:02x} ≠ {:02x}", ba[i], bb[i]));
                }
            }
        }
        if na != nb {
            let extra = na.abs_diff(nb) as u64;
            if first_diff.is_none() {
                first_diff = Some(pos + shared as u64);
            }
            diff_bytes = diff_bytes.saturating_add(extra);
        }
        pos = pos.saturating_add(na.max(nb) as u64);
    }
    if first_diff.is_none() {
        return Ok(Out {
            text: format!(
                "✓ {}\n{}: {}",
                tr(en, "Soubory jsou bajt po bajtu totožné.", "The files are byte-for-byte identical."),
                tr(en, "Velikost", "Size"),
                format_bytes(sa, en),
            ),
            note: tr(en, "Totožné", "Identical"),
            extension: "txt",
            ..Default::default()
        });
    }
    let mut text = format!(
        "✗ {}\nA: {} ({})\nB: {} ({})\n{}: 0x{:x}\n{}: {diff_bytes}",
        tr(en, "Soubory se liší.", "The files differ."),
        a.file_name().unwrap_or_default().to_string_lossy(),
        format_bytes(sa, en),
        b.file_name().unwrap_or_default().to_string_lossy(),
        format_bytes(sb, en),
        tr(en, "První rozdíl na adrese", "First difference at"),
        first_diff.unwrap_or(0),
        tr(en, "Rozdílných bajtů", "Differing bytes"),
    );
    if !samples.is_empty() {
        text.push_str(&format!("\n\n{}:\n{}", tr(en, "Ukázka rozdílů (hex)", "Sample differences (hex)"), samples.join("\n")));
    }
    // Include line diff for small UTF-8 text files.
    if sa <= 512 * 1024 && sb <= 512 * 1024
        && let (Ok(ta), Ok(tb)) = (fs::read_to_string(a), fs::read_to_string(b))
    {
        let diff_plan = crate::text_edit::Plan {
            action: crate::text_edit::Action::Compare,
            text: ta,
            other: tb,
            ..Default::default()
        };
        if let Ok(line_diff) = crate::text_edit::apply(&diff_plan, en) {
            let trimmed: Vec<&str> = line_diff.lines().filter(|l| l.starts_with(['+', '-'])).take(80).collect();
            if !trimmed.is_empty() {
                text.push_str(&format!("\n\n{}:\n{}", tr(en, "Textový rozdíl (řádky +/-)", "Text diff (lines +/-)"), trimmed.join("\n")));
            }
        }
    }
    Ok(Out {
        text,
        note: format!("{} {diff_bytes}", tr(en, "Rozdílů:", "Diffs:")),
        extension: "txt",
        ..Default::default()
    })
}

pub fn folder_tree_action(plan: &Plan, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let root = plan.folder.as_ref().or_else(|| plan.files.first()).ok_or_else(|| {
        tr(en, "Vyber složku pro vygenerování stromu.", "Select a folder to build its tree.")
    })?;
    if !root.is_dir() {
        return Err(tr(en, "Vybraná cesta není složka.", "The selected path is not a folder."));
    }
    let (branch, last, pipe, gap) = match plan.tree_style {
        TreeStyle::Unicode => ("├── ", "└── ", "│   ", "    "),
        TreeStyle::Ascii => ("|-- ", "`-- ", "|   ", "    "),
    };
    let mut lines = vec![format!(
        "{}/",
        root.file_name().unwrap_or_else(|| root.as_os_str()).to_string_lossy()
    )];
    let (mut dirs, mut files, mut total_size) = (0usize, 0usize, 0u64);
    let mut kinds = Kinds::new();
    let max_depth = plan.tree_depth.clamp(1, 32);
    walk_tree(
        root,
        "",
        0,
        max_depth,
        plan.tree_hidden,
        plan.tree_sizes,
        (branch, last, pipe, gap),
        &mut lines,
        &mut dirs,
        &mut files,
        &mut total_size,
        &mut kinds,
        en,
        cancel,
    )?;
    let summary = format!(
        "\n{}: {dirs} · {}: {files} · {}: {}",
        tr(en, "Složek", "Folders"),
        tr(en, "Souborů", "Files"),
        tr(en, "Celkem", "Total"),
        format_bytes(total_size, en)
    );
    lines.push(summary);
    let mut kinds: Vec<_> = kinds.into_iter().collect();
    kinds.sort_by(|a, b| b.1.1.cmp(&a.1.1).then_with(|| a.0.cmp(&b.0)));
    if !kinds.is_empty() {
        lines.push(String::new());
    }
    for (kind, (count, size)) in kinds.iter().take(200) {
        let share = *size as f64 * 100. / total_size.max(1) as f64;
        let share = format!("{share:.1}");
        let name = if kind.is_empty() { tr(en, "bez přípony", "no extension") } else { format!(".{kind}") };
        lines.push(format!("{name}: {count} · {} · {} %", format_bytes(*size, en), if en { share } else { share.replace('.', ",") }));
    }
    Ok(Out {
        text: lines.join("\n"),
        note: format!("{dirs} dir · {files} files · {}", format_bytes(total_size, en)),
        extension: "txt",
        ..Default::default()
    })
}

/// Number and size of files for each extension.
type Kinds = std::collections::HashMap<String, (usize, u64)>;

#[allow(clippy::too_many_arguments)]
fn walk_tree(
    dir: &Path,
    prefix: &str,
    depth: usize,
    max_depth: usize,
    show_hidden: bool,
    show_sizes: bool,
    chars: (&str, &str, &str, &str),
    lines: &mut Vec<String>,
    dirs: &mut usize,
    files: &mut usize,
    total_size: &mut u64,
    kinds: &mut Kinds,
    en: bool,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if depth >= max_depth || lines.len() >= 10_000 {
        return Ok(());
    }
    let Ok(read) = fs::read_dir(dir) else {
        return Ok(());
    };
    let mut entries: Vec<_> = read
        .filter_map(Result::ok)
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            show_hidden || !name.starts_with('.')
        })
        .collect();
    entries.sort_by(|a, b| {
        let a_dir = a.file_type().map(|t| t.is_dir()).unwrap_or(false);
        let b_dir = b.file_type().map(|t| t.is_dir()).unwrap_or(false);
        b_dir.cmp(&a_dir).then_with(|| a.file_name().to_string_lossy().to_lowercase().cmp(&b.file_name().to_string_lossy().to_lowercase()))
    });
    let len = entries.len();
    for (idx, entry) in entries.into_iter().enumerate() {
        check_cancel(cancel, en)?;
        if lines.len() >= 10_000 {
            lines.push(format!("{prefix}{}", tr(en, "… (další položky zkráceny, limit 10 000 řádků)", "… (truncated, limit 10,000 lines)")));
            return Ok(());
        }
        let is_last = idx + 1 == len;
        let conn = if is_last { chars.1 } else { chars.0 };
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if meta.file_type().is_symlink() {
            lines.push(format!("{prefix}{conn}{name} -> [symlink]"));
        } else if meta.is_dir() {
            *dirs += 1;
            lines.push(format!("{prefix}{conn}{name}/"));
            let next_prefix = format!("{prefix}{}", if is_last { chars.3 } else { chars.2 });
            walk_tree(&path, &next_prefix, depth + 1, max_depth, show_hidden, show_sizes, chars, lines, dirs, files, total_size, kinds, en, cancel)?;
        } else {
            *files += 1;
            *total_size = total_size.saturating_add(meta.len());
            let kind = kinds.entry(path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()).or_default();
            *kind = (kind.0 + 1, kind.1.saturating_add(meta.len()));
            if show_sizes {
                lines.push(format!("{prefix}{conn}{name} ({})", format_bytes(meta.len(), en)));
            } else {
                lines.push(format!("{prefix}{conn}{name}"));
            }
        }
    }
    Ok(())
}

pub fn detect_encoding(bytes: &[u8]) -> (&'static str, bool, Option<&'static Encoding>) {
    if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        return ("UTF-8 BOM", true, Some(UTF_8));
    }
    if bytes.starts_with(&[0xff, 0xfe]) {
        return ("UTF-16 LE BOM", true, Some(UTF_16LE));
    }
    if bytes.starts_with(&[0xfe, 0xff]) {
        return ("UTF-16 BE BOM", true, Some(UTF_16BE));
    }
    if bytes.contains(&0) {
        return ("Binární / UTF-16 bez BOM", false, None);
    }
    if std::str::from_utf8(bytes).is_ok() {
        let label = if bytes.is_ascii() { "ASCII / UTF-8" } else { "UTF-8" };
        return (label, false, Some(UTF_8));
    }
    ("Windows-1250 / ANSI", false, Some(WINDOWS_1250))
}

pub fn detect_line_endings(text: &str) -> (usize, usize, usize) {
    let mut crlf = 0usize;
    let mut lf = 0usize;
    let mut cr = 0usize;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            if bytes.get(i + 1) == Some(&b'\n') {
                crlf += 1;
                i += 2;
            } else {
                cr += 1;
                i += 1;
            }
        } else if bytes[i] == b'\n' {
            lf += 1;
            i += 1;
        } else {
            i += 1;
        }
    }
    (crlf, lf, cr)
}

pub fn convert_line_endings(text: &str, mode: LineEnding) -> String {
    if mode == LineEnding::Keep {
        return text.to_owned();
    }
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    match mode {
        LineEnding::Keep => text.to_owned(),
        LineEnding::Lf => normalized,
        LineEnding::Crlf => normalized.replace('\n', "\r\n"),
        LineEnding::Cr => normalized.replace('\n', "\r"),
    }
}

pub fn encode_text(text: &str, choice: EncodingChoice, strip_bom: bool) -> Vec<u8> {
    let body = if strip_bom { text.trim_start_matches('\u{feff}') } else { text };
    match choice {
        EncodingChoice::Utf8 => body.as_bytes().to_vec(),
        EncodingChoice::Utf8Bom => {
            let mut out = vec![0xef, 0xbb, 0xbf];
            out.extend_from_slice(body.as_bytes());
            out
        }
        EncodingChoice::Utf16Le => {
            let mut out = vec![0xff, 0xfe];
            for u in body.encode_utf16() {
                out.extend_from_slice(&u.to_le_bytes());
            }
            out
        }
        EncodingChoice::Utf16Be => {
            let mut out = vec![0xfe, 0xff];
            for u in body.encode_utf16() {
                out.extend_from_slice(&u.to_be_bytes());
            }
            out
        }
        EncodingChoice::Windows1250 => WINDOWS_1250.encode(body).0.into_owned(),
        EncodingChoice::Windows1252 => WINDOWS_1252.encode(body).0.into_owned(),
        EncodingChoice::Iso8859_2 => ISO_8859_2.encode(body).0.into_owned(),
    }
}

pub fn text_encoding_action(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    check_cancel(cancel, en)?;
    let (raw, name) = if let Some(path) = plan.files.first() {
        let size = fs::metadata(path).map_err(engine::err)?.len();
        if size > 50_000_000 {
            return Err(tr(en, "Soubor je větší než 50 MB.", "File is larger than 50 MB."));
        }
        let data = fs::read(path).map_err(engine::err)?;
        let stem = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        (data, stem)
    } else {
        (plan.text.as_bytes().to_vec(), "text.txt".into())
    };
    let (enc_label, has_bom, enc_opt) = detect_encoding(&raw);
    let Some(enc) = enc_opt else {
        return Err(tr(en, "Soubor vypadá jako binární (obsahuje nulové bajty bez UTF-16 BOM).", "File looks binary (contains null bytes without a UTF-16 BOM)."));
    };
    let (decoded, _, _) = enc.decode(&raw);
    let decoded = if plan.strip_bom {
        decoded.trim_start_matches('\u{feff}').to_owned()
    } else {
        decoded.into_owned()
    };
    let (crlf, lf, cr) = detect_line_endings(&decoded);
    let ending_label = match (crlf > 0, lf > 0, cr > 0) {
        (true, true, _) | (true, _, true) | (_, true, true) => tr(en, "smíšené", "mixed"),
        (true, false, false) => "CRLF (Windows)".into(),
        (false, true, false) => "LF (Linux/macOS)".into(),
        (false, false, true) => "CR (starý Mac)".into(),
        _ => tr(en, "žádné konce řádků", "no line breaks"),
    };
    let converted = convert_line_endings(&decoded, plan.line_ending);
    let out_bytes = encode_text(&converted, plan.target_encoding, plan.strip_bom);

    let mut files = Vec::new();
    if plan.files.first().is_some() {
        fs::create_dir_all(output).map_err(engine::err)?;
        let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
        let p = Path::new(&name);
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("text");
        let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("txt");
        let temp_path = temp.path().join(format!("{stem} - utf.{ext}"));
        fs::write(&temp_path, &out_bytes).map_err(engine::err)?;
        files.push(engine::publish(&temp_path, output)?);
    }
    let report = format!(
        "{}: {enc_label}{}\n{}: {ending_label} (CRLF: {crlf}, LF: {lf}, CR: {cr})\n{}: {} → {}",
        tr(en, "Zjištěné kódování", "Detected encoding"),
        if has_bom { " (BOM)" } else { "" },
        tr(en, "Konce řádků", "Line endings"),
        tr(en, "Velikost", "Size"),
        format_bytes(raw.len() as u64, en),
        format_bytes(out_bytes.len() as u64, en),
    );
    let text = if plan.files.is_empty() && converted.len() <= 200_000 {
        format!("{report}\n\n{converted}")
    } else {
        report
    };
    Ok(Out {
        text,
        note: format!("{enc_label} · {ending_label}"),
        extension: "txt",
        files,
        ..Default::default()
    })
}

pub fn split_file_action(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let src = plan.files.first().ok_or_else(|| tr(en, "Vyber soubor k rozdělení.", "Select a file to split."))?;
    let total = fs::metadata(src).map_err(engine::err)?.len();
    if total == 0 {
        return Err(tr(en, "Soubor je prázdný.", "The file is empty."));
    }
    let chunk_size: u64 = if plan.split_by_parts {
        let parts = plan.split_parts.clamp(2, 999) as u64;
        total.div_ceil(parts).max(1)
    } else {
        let val = parse_number(&plan.split_size).unwrap_or(0.0);
        if val <= 0.0 {
            return Err(tr(en, "Zadej kladnou velikost jedné části.", "Enter a positive part size."));
        }
        let mult = match plan.split_unit {
            SplitUnit::Bytes => 1.0,
            SplitUnit::Kb => 1024.0,
            SplitUnit::Mb => 1024.0 * 1024.0,
        };
        let bytes = (val * mult).round();
        if !bytes.is_finite() || bytes < 1.0 {
            return Err(tr(en, "Neplatná velikost části.", "Invalid part size."));
        }
        bytes as u64
    };
    let est_parts = total.div_ceil(chunk_size);
    if est_parts > 999 {
        return Err(tr(
            en,
            "Vzniklo by více než 999 částí. Zvětši velikost jedné části.",
            "This would create more than 999 parts. Increase the part size.",
        ));
    }
    let base_name = src.file_name().unwrap_or_default().to_string_lossy().into_owned();
    fs::create_dir_all(output).map_err(engine::err)?;
    let folder_stem = format!("{base_name} - {}", tr(en, "části", "parts"));
    let dest_dir = (1..10_000)
        .map(|i| output.join(if i == 1 { folder_stem.clone() } else { format!("{folder_stem} ({i})") }))
        .find(|p| !p.exists())
        .ok_or_else(|| tr(en, "Nelze vytvořit cílovou složku.", "Cannot create output folder."))?;
    fs::create_dir(&dest_dir).map_err(engine::err)?;

    let mut reader = File::open(src).map_err(engine::err)?;
    let mut created = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut part_idx = 1usize;
    let res: Result<(), String> = (|| {
        loop {
            check_cancel(cancel, en)?;
            let part_path = dest_dir.join(format!("{base_name}.{part_idx:03}"));
            let mut written_this = 0u64;
            let mut writer: Option<File> = None;
            while written_this < chunk_size {
                check_cancel(cancel, en)?;
                let want = ((chunk_size - written_this) as usize).min(buf.len());
                let n = reader.read(&mut buf[..want]).map_err(engine::err)?;
                if n == 0 {
                    break;
                }
                let f = match writer.as_mut() {
                    Some(f) => f,
                    None => writer.insert(File::create(&part_path).map_err(engine::err)?),
                };
                f.write_all(&buf[..n]).map_err(engine::err)?;
                written_this += n as u64;
            }
            if writer.is_none() {
                break;
            }
            created.push(part_path);
            part_idx += 1;
        }
        Ok(())
    })();
    if let Err(e) = res {
        let _ = fs::remove_dir_all(&dest_dir);
        return Err(e);
    }
    Ok(Out {
        text: format!(
            "{}: {}\n{}: {} ({} {})",
            tr(en, "Rozděleno do", "Split into"),
            dest_dir.display(),
            tr(en, "Částí", "Parts"),
            created.len(),
            tr(en, "po", "of"),
            format_bytes(chunk_size, en)
        ),
        note: format!("{} {}", created.len(), tr(en, "částí", "parts")),
        extension: "txt",
        files: created,
        ..Default::default()
    })
}

fn part_number(path: &Path) -> Option<(String, u32)> {
    let name = path.file_name()?.to_str()?;
    let (base, ext) = name.rsplit_once('.')?;
    if ext.len() >= 2 && ext.chars().all(|c| c.is_ascii_digit()) {
        let num = ext.parse::<u32>().ok()?;
        return Some((base.to_owned(), num));
    }
    None
}

pub fn join_files_action(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    if plan.files.is_empty() {
        return Err(tr(en, "Vyber části souboru (.001, .002, …) ke složení.", "Select file parts (.001, .002, …) to join."));
    }
    let mut parts: Vec<(PathBuf, Option<(String, u32)>)> = plan
        .files
        .iter()
        .map(|p| (p.clone(), part_number(p)))
        .collect();
    // If only one `.001` file was dropped, discover siblings automatically.
    if parts.len() == 1
        && let Some((base, _)) = parts[0].1.clone()
        && let Some(dir) = parts[0].0.parent()
        && let Ok(entries) = fs::read_dir(dir)
    {
        parts.clear();
        for entry in entries.filter_map(Result::ok) {
            let p = entry.path();
            if p.is_file()
                && let Some((b, num)) = part_number(&p)
                && b == base
            {
                parts.push((p, Some((b, num))));
            }
        }
    }
    parts.sort_by(|a, b| match (&a.1, &b.1) {
        (Some((_, na)), Some((_, nb))) => na.cmp(nb),
        _ => a.0.file_name().cmp(&b.0.file_name()),
    });
    // Check sequence continuity when all files have numeric extensions.
    if parts.iter().all(|(_, p)| p.is_some()) {
        let nums: Vec<u32> = parts.iter().filter_map(|(_, p)| p.as_ref().map(|x| x.1)).collect();
        for w in nums.windows(2) {
            if w[1] == w[0] {
                return Err(format!("{} {:03}", tr(en, "Duplicitní část číslo", "Duplicate part number"), w[0]));
            }
            if w[1] != w[0] + 1 {
                return Err(format!(
                    "{}: {:03} → {:03}",
                    tr(en, "Chybí část souboru mezi", "Missing file part between"),
                    w[0],
                    w[1]
                ));
            }
        }
    }
    let joined_name = parts
        .first()
        .and_then(|(_, p)| p.as_ref().map(|x| x.0.clone()))
        .unwrap_or_else(|| "slouceny_soubor.bin".into());
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let temp_path = temp.path().join(&joined_name);
    let mut writer = File::create(&temp_path).map_err(engine::err)?;
    let mut total = 0u64;
    let mut buf = vec![0u8; 64 * 1024];
    for (p, _) in &parts {
        let mut reader = File::open(p).map_err(|e| format!("{}: {e}", p.display()))?;
        loop {
            check_cancel(cancel, en)?;
            let n = reader.read(&mut buf).map_err(engine::err)?;
            if n == 0 {
                break;
            }
            writer.write_all(&buf[..n]).map_err(engine::err)?;
            total = total.saturating_add(n as u64);
        }
    }
    drop(writer);
    let final_path = engine::publish(&temp_path, output)?;
    Ok(Out {
        text: format!(
            "{}: {}\n{}: {} → {}",
            tr(en, "Složeno do", "Joined into"),
            final_path.file_name().unwrap_or_default().to_string_lossy(),
            tr(en, "Částí", "Parts"),
            parts.len(),
            format_bytes(total, en)
        ),
        note: format!("{} · {}", parts.len(), format_bytes(total, en)),
        extension: "bin",
        files: vec![final_path],
        ..Default::default()
    })
}
