use std::{
    collections::BTreeMap,
    io::{Cursor, Read, Write},
    sync::atomic::{AtomicBool, Ordering},
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};
pub type Parts = BTreeMap<String, String>;
pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
pub fn xml(s: &str) -> Option<roxmltree::Document<'_>> {
    if s.contains("<!DOCTYPE") || s.contains("<!ENTITY") {
        return None;
    }
    roxmltree::Document::parse_with_options(
        s,
        roxmltree::ParsingOptions {
            nodes_limit: 5_000_000,
            ..Default::default()
        },
    )
    .ok()
}
pub fn read(data: &[u8], cancel: &AtomicBool) -> Option<Parts> {
    if data.len() > 100_000_000 {
        return None;
    }
    let mut zip = ZipArchive::new(Cursor::new(data)).ok()?;
    if zip.len() > 2048 {
        return None;
    }
    let mut parts = Parts::new();
    let mut budget = 128_000_000u64;
    for i in 0..zip.len() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let entry = zip.by_index(i).ok()?;
        if entry.is_symlink() || entry.enclosed_name().is_none() || entry.encrypted() {
            return None;
        }
        let name = entry.name().to_owned();
        if name.contains('\\') || name.split('/').any(|p| p == "..") || parts.contains_key(&name) {
            return None;
        }
        if ![".xml", ".rels", ".opf", ".html", ".xhtml"]
            .iter()
            .any(|e| name.ends_with(e))
        {
            continue;
        }
        let limit = budget.min(64_000_000);
        if entry.size() > limit || entry.size() > entry.compressed_size().saturating_mul(500).max(65536) {
            return None;
        }
        let mut bytes = String::new();
        entry.take(limit + 1).read_to_string(&mut bytes).ok()?;
        if bytes.len() as u64 > limit || bytes.contains("<!ENTITY") {
            return None;
        }
        budget -= bytes.len() as u64;
        parts.insert(name, bytes);
    }
    Some(parts)
}
/// Pictures of a document by their path in it.
pub type Media = BTreeMap<String, Vec<u8>>;
pub fn media(data: &[u8], cancel: &AtomicBool) -> Media {
    let mut out = Media::new();
    let Ok(mut zip) = ZipArchive::new(Cursor::new(data)) else { return out };
    let mut budget = 300_000_000u64;
    for i in 0..zip.len().min(5000) {
        let Ok(entry) = zip.by_index(i) else { continue };
        let name = entry.name().to_owned();
        let kind = name.rsplit_once('.').map(|n| n.1.to_ascii_lowercase()).unwrap_or_default();
        if cancel.load(Ordering::Relaxed) || !["png", "jpg", "jpeg", "gif", "bmp", "webp", "svg", "emf", "wmf", "tif", "tiff"].contains(&kind.as_str()) {
            continue;
        }
        let limit = budget.min(60_000_000);
        let mut bytes = Vec::new();
        if entry.size() > limit || entry.take(limit + 1).read_to_end(&mut bytes).is_err() || bytes.len() as u64 > limit {
            continue;
        }
        budget -= bytes.len() as u64;
        out.insert(name, bytes);
    }
    out
}
/// `../media/a.png` seen from `ppt/slides/slide1.xml`.
pub fn resolve(from: &str, target: &str) -> String {
    let mut path: Vec<&str> = if target.starts_with('/') { Vec::new() } else { from.split('/').collect() };
    path.pop();
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => _ = path.pop(),
            part => path.push(part),
        }
    }
    path.join("/")
}
pub fn make(parts: &[(&str, &str)]) -> Option<Vec<u8>> {
    let mut writer = ZipWriter::new(Cursor::new(vec![]));
    for (name, content) in parts {
        xml(content)?;
        writer.start_file(*name, SimpleFileOptions::default()).ok()?;
        writer.write_all(content.as_bytes()).ok()?;
    }
    Some(writer.finish().ok()?.into_inner())
}
pub fn package(kind: &str, body: &str) -> Option<Vec<u8>> {
    let x = kind == "xlsx";
    let main = if x { "xl/workbook.xml" } else { "word/document.xml" };
    let ty = if x {
        "spreadsheetml.sheet"
    } else {
        "wordprocessingml.document"
    };
    let ns = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let rel = "http://schemas.openxmlformats.org/package/2006/relationships";
    let types = if x {
        r#"<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>"#
    } else {
        ""
    };
    let manifest = format!(
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/{main}" ContentType="application/vnd.openxmlformats-officedocument.{ty}.main+xml"/>{types}</Types>"#
    );
    let links = format!(
        r#"<Relationships xmlns="{rel}"><Relationship Id="rId1" Type="{ns}/officeDocument" Target="{main}"/></Relationships>"#
    );
    let book = format!(
        r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="{ns}"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#
    );
    let bookrel = format!(
        r#"<Relationships xmlns="{rel}"><Relationship Id="rId1" Type="{ns}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{ns}/styles" Target="styles.xml"/></Relationships>"#
    );
    let styles = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="3"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1"/><xf numFmtId="14" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#;
    let mut files = vec![
        ("[Content_Types].xml", manifest.as_str()),
        ("_rels/.rels", links.as_str()),
    ];
    if x {
        files.extend([
            (main, book.as_str()),
            ("xl/_rels/workbook.xml.rels", bookrel.as_str()),
            ("xl/styles.xml", styles),
            ("xl/worksheets/sheet1.xml", body),
        ]);
    } else {
        files.push((main, body))
    }
    make(&files)
}
