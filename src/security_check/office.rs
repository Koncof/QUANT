//! Removes author names, timestamps, editing stats and custom properties from
//! OOXML (DOCX, XLSX, PPTX) and ODT files into a brand-new copy without
//! altering the source file. Rejects encrypted OLE2 files and guards against
//! zip bombs / path traversal.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Out, Plan, check_cancel, tr};
use crate::engine;
use regex::Regex;
use std::{
    collections::HashMap,
    fs,
    io::{Cursor, Read, Write},
    path::Path,
    sync::{LazyLock, atomic::AtomicBool},
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const MAX_PART_BYTES: u64 = 64 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
const MAX_ENTRIES: usize = 10_000;

const NS_DC: &str = "http://purl.org/dc/elements/1.1/";
const NS_CP: &str = "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";
const NS_DCTERMS: &str = "http://purl.org/dc/terms/";
const NS_EXT: &str = "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties";
const NS_ODF_META: &str = "urn:oasis:names:tc:opendocument:xmlns:meta:1.0";

static RE_RELS_CUSTOM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)<Relationship\b[^>]*custom\.xml[^>]*/>"#).expect("valid regex")
});
static RE_CT_CUSTOM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)<Override\b[^>]*custom\.xml[^>]*/>"#).expect("valid regex")
});

fn should_strip_element(ns: &str, local: &str, part_name: &str) -> bool {
    match part_name {
        "docProps/core.xml" => {
            (ns == NS_DC && matches!(local, "creator" | "title" | "subject" | "description"))
                || (ns == NS_CP && matches!(local, "lastModifiedBy" | "keywords" | "revision" | "category"))
                || (ns == NS_DCTERMS && matches!(local, "created" | "modified"))
                // Also strip known bare/fallback prefixes when no namespace URI was declared
                || (ns.is_empty() && matches!(local, "creator" | "lastModifiedBy" | "title" | "subject" | "description" | "keywords" | "created" | "modified" | "revision" | "category"))
        }
        "docProps/app.xml" => {
            (ns == NS_EXT || ns.is_empty())
                && matches!(local, "Company" | "Manager" | "HyperlinkBase" | "Application" | "AppVersion" | "TotalTime" | "Template")
        }
        "meta.xml" => {
            (ns == NS_ODF_META && matches!(local, "initial-creator" | "creation-date" | "editing-cycles" | "editing-duration" | "generator" | "keyword" | "user-defined"))
                || (ns == NS_DC && matches!(local, "creator" | "date" | "title" | "subject" | "description"))
                || (ns.is_empty() && matches!(local, "initial-creator" | "creator" | "date" | "creation-date" | "editing-cycles" | "editing-duration" | "generator" | "title" | "subject" | "description" | "keyword" | "user-defined"))
        }
        _ => false,
    }
}

fn split_qname(qname: &str) -> (&str, &str) {
    match qname.split_once(':') {
        Some((p, l)) => (p, l),
        None => ("", qname),
    }
}

fn parse_xmlns_attrs(attrs: &str, scope: &mut HashMap<String, String>) {
    let bytes = attrs.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() { i += 1; }
        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' && bytes[i] != b'/' {
            i += 1;
        }
        let name = &attrs[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() { i += 1; }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() { i += 1; }
        if i >= bytes.len() || (bytes[i] != b'"' && bytes[i] != b'\'') {
            continue;
        }
        let q = bytes[i];
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != q { i += 1; }
        let val = &attrs[val_start..i];
        if i < bytes.len() { i += 1; }
        if name == "xmlns" {
            scope.insert(String::new(), val.to_owned());
        } else if let Some(prefix) = name.strip_prefix("xmlns:") {
            scope.insert(prefix.to_owned(), val.to_owned());
        }
    }
}

/// Namespace-aware XML stripper: resolves `xmlns` and `xmlns:*` bindings per
/// element scope so alternate prefixes like `<d:creator xmlns:d=".../dc/...">`
/// are always removed. Returns `Err` if XML is malformed or invalid UTF-8.
fn strip_xml_by_namespace(part_name: &str, data: &[u8], en: bool) -> Result<(Vec<u8>, bool), String> {
    let text = std::str::from_utf8(data).map_err(|_| {
        format!(
            "{}: {part_name}",
            tr(en, "Část metadat není platné UTF-8 — čištění zastaveno", "Metadata part is not valid UTF-8 — stripping aborted")
        )
    })?;
    let mut out = String::with_capacity(text.len());
    let mut ns_stack: Vec<HashMap<String, String>> = vec![HashMap::new()];
    let mut skip_depth: usize = 0;
    let mut changed = false;
    let mut pos = 0usize;

    while pos < text.len() {
        let Some(rel_lt) = text[pos..].find('<') else {
            if skip_depth == 0 { out.push_str(&text[pos..]); }
            break;
        };
        if skip_depth == 0 {
            out.push_str(&text[pos..pos + rel_lt]);
        }
        let lt = pos + rel_lt;
        if text[lt..].starts_with("<!--") {
            let Some(rel_end) = text[lt + 4..].find("-->") else {
                return Err(format!("{}: {part_name}", tr(en, "Neuzavřený XML komentář", "Unclosed XML comment")));
            };
            let end = lt + 4 + rel_end + 3;
            if skip_depth == 0 { out.push_str(&text[lt..end]); }
            pos = end;
            continue;
        }
        if text[lt..].starts_with("<?") {
            let Some(rel_end) = text[lt + 2..].find("?>") else {
                return Err(format!("{}: {part_name}", tr(en, "Neuzavřená XML deklarace", "Unclosed XML declaration")));
            };
            let end = lt + 2 + rel_end + 2;
            if skip_depth == 0 { out.push_str(&text[lt..end]); }
            pos = end;
            continue;
        }
        // Find matching '>' respecting quotes.
        let mut q = None;
        let mut gt_opt = None;
        for (off, ch) in text[lt + 1..].char_indices() {
            if q == Some(ch) { q = None; }
            else if q.is_none() && (ch == '"' || ch == '\'') { q = Some(ch); }
            else if q.is_none() && ch == '>' { gt_opt = Some(lt + 1 + off); break; }
        }
        let Some(gt) = gt_opt else {
            return Err(format!("{}: {part_name}", tr(en, "Neuzavřená XML značka", "Unclosed XML tag")));
        };
        let raw_tag = &text[lt..=gt];
        let inner = text[lt + 1..gt].trim();
        pos = gt + 1;

        if inner.starts_with('/') {
            if skip_depth > 0 {
                skip_depth -= 1;
            } else {
                out.push_str(raw_tag);
            }
            if ns_stack.len() > 1 { ns_stack.pop(); }
            continue;
        }
        let self_closing = inner.ends_with('/');
        let body = if self_closing { inner[..inner.len() - 1].trim() } else { inner };
        let name_end = body.find(|c: char| c.is_ascii_whitespace()).unwrap_or(body.len());
        let qname = &body[..name_end];
        let attrs = &body[name_end..];
        let mut scope = ns_stack.last().cloned().unwrap_or_default();
        parse_xmlns_attrs(attrs, &mut scope);
        let (prefix, local) = split_qname(qname);
        let uri = scope.get(prefix).map(String::as_str).unwrap_or("");
        let strip_this = skip_depth > 0 || should_strip_element(uri, local, part_name);
        if strip_this {
            changed = true;
            if !self_closing {
                skip_depth += 1;
                ns_stack.push(scope);
            }
        } else {
            out.push_str(raw_tag);
            if !self_closing {
                ns_stack.push(scope);
            }
        }
    }
    Ok((out.into_bytes(), changed))
}

fn clean_xml_part(name: &str, data: &[u8], cleaned: &mut Vec<String>, en: bool) -> Result<Option<Vec<u8>>, String> {
    match name {
        "docProps/core.xml" | "docProps/app.xml" | "meta.xml" => {
            let (out, changed) = strip_xml_by_namespace(name, data, en)?;
            if changed { cleaned.push(name.into()); }
            Ok(Some(out))
        }
        "_rels/.rels" => {
            let text = std::str::from_utf8(data).map_err(|_| tr(en, "Neplatné UTF-8 v _rels/.rels.", "Invalid UTF-8 in _rels/.rels."))?;
            let out = RE_RELS_CUSTOM.replace_all(text, "").into_owned();
            Ok(Some(out.into_bytes()))
        }
        "[Content_Types].xml" => {
            let text = std::str::from_utf8(data).map_err(|_| tr(en, "Neplatné UTF-8 v [Content_Types].xml.", "Invalid UTF-8 in [Content_Types].xml."))?;
            let out = RE_CT_CUSTOM.replace_all(text, "").into_owned();
            Ok(Some(out.into_bytes()))
        }
        _ => Ok(None),
    }
}

pub fn strip_office_bytes(bytes: &[u8], en: bool) -> Result<(Vec<u8>, Vec<String>), String> {
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return Err(tr(
            en,
            "Soubor je starý formát Office 97–2003 nebo je zašifrovaný heslem (OLE2). Podporovány jsou nezašifrované DOCX, XLSX, PPTX a ODT.",
            "File is a legacy Office 97–2003 or password-protected OLE2 document. Only unencrypted DOCX, XLSX, PPTX and ODT are supported.",
        ));
    }
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| tr(en, "Soubor není platný dokument ZIP/Office.", "File is not a valid ZIP/Office document."))?;
    if archive.len() > MAX_ENTRIES {
        return Err(tr(en, "Dokument obsahuje příliš mnoho vnitřních položek.", "Document has too many archive entries."));
    }
    let is_office = (0..archive.len()).any(|i| {
        archive
            .by_index_raw(i)
            .ok()
            .is_some_and(|e| matches!(e.name(), "[Content_Types].xml" | "meta.xml"))
    });
    if !is_office {
        return Err(tr(
            en,
            "Soubor nevypadá jako DOCX, XLSX, PPTX ani ODT.",
            "File does not appear to be a DOCX, XLSX, PPTX or ODT document.",
        ));
    }

    let mut out_buf = Vec::with_capacity(bytes.len());
    let mut cleaned = Vec::new();
    let mut total_unpacked = 0u64;

    {
        let mut writer = ZipWriter::new(Cursor::new(&mut out_buf));
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).map_err(|_| tr(en, "Poškozená položka v archivu.", "Corrupted archive entry."))?;
            let name = entry.name().to_owned();
            if name.contains("..") || name.starts_with('/') || name.starts_with('\\') || entry.is_symlink() {
                return Err(tr(en, "Dokument obsahuje nebezpečnou cestu uvnitř archivu.", "Document contains an unsafe internal path."));
            }
            if name == "docProps/custom.xml" {
                cleaned.push("docProps/custom.xml (smazáno)".into());
                continue;
            }
            if entry.size() > MAX_PART_BYTES {
                return Err(tr(en, "Vnitřní část dokumentu je příliš velká.", "Internal document part exceeds size limit."));
            }
            let mut buf = Vec::new();
            entry.by_ref().take(MAX_PART_BYTES + 1).read_to_end(&mut buf).map_err(engine::err)?;
            if buf.len() as u64 > MAX_PART_BYTES {
                return Err(tr(en, "Rozbalená část překročila bezpečnostní limit.", "Decompressed part exceeded safety limit."));
            }
            total_unpacked = total_unpacked.saturating_add(buf.len() as u64);
            if total_unpacked > MAX_TOTAL_BYTES {
                return Err(tr(en, "Celková rozbalená velikost překročila limit.", "Total decompressed size exceeded limit."));
            }

            let final_data = clean_xml_part(&name, &buf, &mut cleaned, en)?.unwrap_or(buf);
            let opts = SimpleFileOptions::default().compression_method(if name == "mimetype" {
                CompressionMethod::Stored
            } else {
                CompressionMethod::Deflated
            });
            writer.start_file(&name, opts).map_err(engine::err)?;
            writer.write_all(&final_data).map_err(engine::err)?;
        }
        writer.finish().map_err(engine::err)?;
    }

    Ok((out_buf, cleaned))
}

pub fn run(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    check_cancel(cancel, en)?;
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber soubor DOCX, XLSX, PPTX nebo ODT.", "Select a DOCX, XLSX, PPTX or ODT file."))?;
    let ext = path.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let bytes = fs::read(path).map_err(engine::err)?;
    let (clean_bytes, cleaned) = strip_office_bytes(&bytes, en)?;
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let safe_ext = if ext.is_empty() { "zip" } else { ext.as_str() };
    let saved = super::save_bytes(&clean_bytes, &format!("{stem} - bez metadat"), safe_ext, output)?;
    Ok(Out {
        text: if cleaned.is_empty() {
            tr(en, "Vytvořena nová kopie (v dokumentu nebyly nalezeny běžné části s metadaty).", "New copy saved (no standard metadata parts were modified).")
        } else {
            format!("{}:\n- {}", tr(en, "Vyčištěné části", "Cleaned parts"), cleaned.join("\n- "))
        },
        note: format!("{} {}", cleaned.len(), tr(en, "vyčištěno", "cleaned")),
        warning: Some(tr(
            en,
            "Upozornění: Odstraněna byla metadata vlastností souboru. Jména uvnitř samotného textu, revizí nebo obrázků dokumentu zůstávají.",
            "Note: File property metadata was stripped. Names inside document text, tracked changes or embedded images remain.",
        )),
        files: vec![saved],
    })
}
