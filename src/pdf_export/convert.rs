//! PDF conversion tools: DOCX, HTML, Markdown, EPUB 3, and PPTX (pages as
//! images with extracted text inside speaker notes). Keeps paragraphs,
//! headings, list items, and embedded images with explicit heuristic warnings.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Out, Plan, html_escape, publish_bytes, tr, xml_escape};
use crate::pdf_plus::{check_cancel, choose_pages, decode_pdf_string, open_pdf, outline, page_ids, render, stem_of};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use image::{ImageFormat, codecs::jpeg::JpegEncoder};
use lopdf::{Document, Object, ObjectId};
use std::fs;
use std::{
    collections::BTreeSet,
    io::{Cursor, Write},
    path::Path,
    sync::atomic::AtomicBool,
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

#[derive(Clone, Debug)]
pub struct ExtractedImage {
    pub bytes: Vec<u8>,
    pub ext: &'static str, // "png" or "jpg"
    pub mime: &'static str,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ListKind {
    Bullet,
    Number,
}

#[derive(Clone, Debug)]
pub enum DocBlock {
    Paragraph {
        text: String,
        heading: u8, // 0 = body, 1..=3 = heading
        list: Option<ListKind>,
    },
    Image {
        idx: usize,
        page: u32,
    },
    PageBreak {
        page: u32,
    },
}

#[derive(Clone, Debug)]
pub struct ExtractedDoc {
    pub blocks: Vec<DocBlock>,
    pub images: Vec<ExtractedImage>,
    pub pages_without_text: Vec<u32>,
    pub title: String,
    pub author: String,
}

fn read_info_field(doc: &Document, key: &[u8]) -> Option<String> {
    let info_id = doc.trailer.get(b"Info").ok()?.as_reference().ok()?;
    let dict = doc.get_dictionary(info_id).ok()?;
    match dict.get(key).ok()? {
        Object::String(b, _) => {
            let s = decode_pdf_string(b).trim().to_owned();
            if s.is_empty() { None } else { Some(s) }
        }
        _ => None,
    }
}

fn extract_page_images(doc: &Document, page_id: ObjectId, max_images: usize) -> Vec<ExtractedImage> {
    let mut out = Vec::new();
    let res = match doc.get_page_resources(page_id) {
        Ok((Some(d), _)) => d,
        _ => return out,
    };
    let xobjs = match res.get(b"XObject").ok() {
        Some(Object::Dictionary(d)) => d.clone(),
        Some(Object::Reference(id)) => match doc.get_dictionary(*id) {
            Ok(d) => d.clone(),
            Err(_) => return out,
        },
        _ => return out,
    };
    for (_, val) in xobjs.iter() {
        if out.len() >= max_images {
            break;
        }
        let id = match val.as_reference() {
            Ok(r) => r,
            Err(_) => continue,
        };
        let stream = match doc.get_object(id).and_then(|o| o.as_stream()) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let is_img = stream.dict.get(b"Subtype").and_then(|o| o.as_name()).is_ok_and(|n| n == b"Image");
        if !is_img {
            continue;
        }
        let w = stream.dict.get(b"Width").and_then(|o| o.as_i64()).unwrap_or(0) as u32;
        let h = stream.dict.get(b"Height").and_then(|o| o.as_i64()).unwrap_or(0) as u32;
        if w == 0 || h == 0 || (w as u64) * (h as u64) > 16_000_000 {
            continue;
        }
        let filter = stream.dict.get(b"Filter").ok().and_then(|f| match f {
            Object::Name(n) => Some(n.as_slice()),
            Object::Array(a) => a.last().and_then(|x| x.as_name().ok()),
            _ => None,
        });
        if filter == Some(b"DCTDecode") {
            let mut bytes = stream.content.clone();
            if bytes.starts_with(&[0xff, 0xd8]) {
                out.push(ExtractedImage {
                    bytes: std::mem::take(&mut bytes),
                    ext: "jpg",
                    mime: "image/jpeg",
                    width: w,
                    height: h,
                });
                continue;
            }
        }
        // Try decoding raw Flate pixel stream into PNG.
        if let Ok(raw) = stream.decompressed_content() {
            let cs = stream.dict.get(b"ColorSpace").ok().and_then(|o| match o {
                Object::Name(n) => Some(n.as_slice()),
                _ => None,
            });
            let bpc = stream.dict.get(b"BitsPerComponent").and_then(|o| o.as_i64()).unwrap_or(8);
            if bpc == 8 {
                let maybe_rgba = match cs {
                    Some(b"DeviceRGB") if raw.len() == (w as usize) * (h as usize) * 3 => {
                        let mut rgba = Vec::with_capacity((w as usize) * (h as usize) * 4);
                        for px in raw.chunks_exact(3) {
                            rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
                        }
                        image::RgbaImage::from_raw(w, h, rgba)
                    }
                    Some(b"DeviceGray") if raw.len() == (w as usize) * (h as usize) => {
                        let mut rgba = Vec::with_capacity((w as usize) * (h as usize) * 4);
                        for &g in &raw {
                            rgba.extend_from_slice(&[g, g, g, 255]);
                        }
                        image::RgbaImage::from_raw(w, h, rgba)
                    }
                    _ => None,
                };
                if let Some(img) = maybe_rgba {
                    let mut buf = Vec::new();
                    if image::DynamicImage::ImageRgba8(img).write_to(&mut Cursor::new(&mut buf), ImageFormat::Png).is_ok() {
                        out.push(ExtractedImage { bytes: buf, ext: "png", mime: "image/png", width: w, height: h });
                    }
                }
            }
        }
    }
    out
}

fn detect_list(text: &str) -> Option<(ListKind, &str)> {
    let s = text.trim_start();
    for marker in ["• ", "· ", "- ", "* ", "– ", "— "] {
        if let Some(rest) = s.strip_prefix(marker) {
            if !rest.trim().is_empty() {
                return Some((ListKind::Bullet, rest.trim()));
            }
        }
    }
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() && i < 4 {
        i += 1;
    }
    if i > 0 && i + 1 < bytes.len() && (bytes[i] == b'.' || bytes[i] == b')') && bytes[i + 1] == b' ' {
        let rest = s[i + 2..].trim();
        if !rest.is_empty() {
            return Some((ListKind::Number, rest));
        }
    }
    None
}

pub fn extract_document(
    doc: &Document,
    fallback_title: &str,
    pages: &[u32],
    include_images: bool,
    detect_headings: bool,
    page_breaks: bool,
    cancel: &AtomicBool,
    en: bool,
) -> Result<ExtractedDoc, String> {
    let all_pages = page_ids(doc);
    let wanted: BTreeSet<u32> = pages.iter().copied().collect();
    let selected: Vec<(u32, ObjectId)> = all_pages.into_iter().filter(|(n, _)| wanted.contains(n)).collect();

    // First pass: gather text lines with font size to determine median body size.
    struct LineItem {
        text: String,
        size: f32,
        y: f32,
    }
    let mut per_page_lines: Vec<(u32, Vec<LineItem>, Vec<ExtractedImage>)> = Vec::new();
    let mut size_hist: Vec<(u32, usize)> = Vec::new();
    let mut pages_without_text = Vec::new();
    let mut total_imgs = 0usize;

    for (pnum, pid) in selected {
        check_cancel(cancel, en)?;
        let mut runs = render::extract_page_runs(doc, pid);
        // Sort top-to-bottom, left-to-right.
        runs.sort_by(|a, b| b.y.partial_cmp(&a.y).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal)));

        let mut lines: Vec<LineItem> = Vec::new();
        for run in runs {
            let txt = run.text.trim();
            if txt.is_empty() {
                continue;
            }
            if let Some(last) = lines.last_mut()
                && (last.y - run.y).abs() <= last.size.max(run.height) * 0.45
            {
                if !last.text.ends_with('-') && !last.text.ends_with(' ') && !txt.starts_with(['.', ',', ';', ':', ')', '!', '?']) {
                    last.text.push(' ');
                }
                last.text.push_str(txt);
                last.size = last.size.max(run.height);
            } else {
                lines.push(LineItem { text: txt.to_owned(), size: run.height.max(6.0), y: run.y });
            }
        }
        if lines.is_empty() {
            pages_without_text.push(pnum);
        }
        for l in &lines {
            let bucket = (l.size * 2.0).round() as u32;
            let weight = l.text.chars().count().max(1);
            if let Some((_, c)) = size_hist.iter_mut().find(|(b, _)| *b == bucket) {
                *c += weight;
            } else {
                size_hist.push((bucket, weight));
            }
        }
        let imgs = if include_images && total_imgs < 120 {
            let found = extract_page_images(doc, pid, 120 - total_imgs);
            total_imgs += found.len();
            found
        } else {
            Vec::new()
        };
        per_page_lines.push((pnum, lines, imgs));
    }

    let body_bucket = size_hist.iter().max_by_key(|(_, c)| *c).map_or(24, |(b, _)| *b);
    let body_size = (body_bucket as f32 / 2.0).max(6.0);

    let mut blocks = Vec::new();
    let mut images = Vec::new();
    let mut first_page = true;

    for (pnum, lines, imgs) in per_page_lines {
        if !first_page && page_breaks {
            blocks.push(DocBlock::PageBreak { page: pnum });
        }
        first_page = false;

        let mut para_buf = String::new();
        let mut prev_y: Option<f32> = None;
        let mut prev_size = body_size;

        let flush = |buf: &mut String, out: &mut Vec<DocBlock>| {
            let t = buf.trim();
            if !t.is_empty() {
                if let Some((lk, rest)) = detect_list(t) {
                    out.push(DocBlock::Paragraph { text: rest.to_owned(), heading: 0, list: Some(lk) });
                } else {
                    out.push(DocBlock::Paragraph { text: t.to_owned(), heading: 0, list: None });
                }
            }
            buf.clear();
        };

        for line in lines {
            let ratio = line.size / body_size;
            let heading = if detect_headings && line.text.chars().count() <= 140 {
                if ratio >= 1.65 {
                    1
                } else if ratio >= 1.32 {
                    2
                } else if ratio >= 1.15 && !line.text.ends_with('.') {
                    3
                } else {
                    0
                }
            } else {
                0
            };
            if heading > 0 {
                flush(&mut para_buf, &mut blocks);
                blocks.push(DocBlock::Paragraph { text: line.text, heading, list: None });
                prev_y = Some(line.y);
                prev_size = line.size;
                continue;
            }
            if detect_list(&line.text).is_some() {
                flush(&mut para_buf, &mut blocks);
                if let Some((lk, rest)) = detect_list(&line.text) {
                    blocks.push(DocBlock::Paragraph { text: rest.to_owned(), heading: 0, list: Some(lk) });
                }
                prev_y = Some(line.y);
                prev_size = line.size;
                continue;
            }
            let gap = prev_y.map_or(0.0, |py| (py - line.y).max(0.0));
            if gap > prev_size.max(line.size) * 1.75 && !para_buf.is_empty() {
                flush(&mut para_buf, &mut blocks);
            }
            if !para_buf.is_empty() {
                if para_buf.ends_with('-') {
                    para_buf.pop();
                } else {
                    para_buf.push(' ');
                }
            }
            para_buf.push_str(&line.text);
            prev_y = Some(line.y);
            prev_size = line.size;
        }
        flush(&mut para_buf, &mut blocks);

        for img in imgs {
            let idx = images.len();
            images.push(img);
            blocks.push(DocBlock::Image { idx, page: pnum });
        }
    }

    let title = read_info_field(doc, b"Title").unwrap_or_else(|| fallback_title.to_owned());
    let author = read_info_field(doc, b"Author").unwrap_or_default();
    Ok(ExtractedDoc { blocks, images, pages_without_text, title, author })
}

fn convert_warning(ext: &ExtractedDoc, en: bool) -> String {
    let mut parts = vec![tr(
        en,
        "PDF neukládá odstavce ani nadpisy, takže struktura je odhadnutá podle polohy a velikosti písma. Složitější tabulky, sloupce nebo speciální kódování písem nemusí vyjít přesně.",
        "PDF does not store paragraphs or headings, so structure is estimated from text position and font size. Complex tables, columns or custom font encodings may need manual fixes.",
    )];
    if !ext.pages_without_text.is_empty() {
        let list: Vec<String> = ext.pages_without_text.iter().take(12).map(|p| p.to_string()).collect();
        parts.push(format!(
            "{} {}",
            tr(en, "Stránky bez textové vrstvy (pravděpodobně skeny — použij OCR):", "Pages without a text layer (likely scans — try OCR):"),
            list.join(", ")
        ));
    }
    parts.join(" ")
}

fn open_selected(plan: &Plan, en: bool) -> Result<(Document, String, Vec<u32>), String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber PDF soubor.", "Select a PDF file."))?;
    let doc = open_pdf(path, &plan.password, en)?;
    let total = page_ids(&doc).len() as u32;
    let pages = choose_pages(&plan.pages, total, en)?;
    Ok((doc, stem_of(path), pages))
}

pub fn to_docx(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let (doc, stem, pages) = open_selected(plan, en)?;
    let ext = extract_document(&doc, &stem, &pages, plan.include_images, plan.detect_headings, plan.page_breaks, cancel, en)?;

    let mut body = String::new();
    let mut img_rels = String::new();
    let mut has_png = false;
    let mut has_jpg = false;
    for (i, img) in ext.images.iter().enumerate() {
        let rid = format!("rId{}", i + 2);
        let name = format!("media/img_{}.{}", i + 1, img.ext);
        if img.ext == "png" { has_png = true; } else { has_jpg = true; }
        img_rels.push_str(&format!(
            "<Relationship Id=\"{rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"{name}\"/>"
        ));
    }

    for block in &ext.blocks {
        match block {
            DocBlock::PageBreak { .. } => {
                body.push_str("<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>");
            }
            DocBlock::Paragraph { text, heading, list } => {
                let ppr = if *heading > 0 {
                    format!("<w:pPr><w:pStyle w:val=\"Heading{heading}\"/></w:pPr>")
                } else {
                    String::new()
                };
                let prefix = match list {
                    Some(ListKind::Bullet) => "• ",
                    Some(ListKind::Number) => "",
                    None => "",
                };
                let esc = xml_escape(&format!("{prefix}{text}"));
                let bold = if *heading > 0 { "<w:rPr><w:b/></w:rPr>" } else { "" };
                body.push_str(&format!("<w:p>{ppr}<w:r>{bold}<w:t xml:space=\"preserve\">{esc}</w:t></w:r></w:p>"));
            }
            DocBlock::Image { idx, .. } => {
                if let Some(img) = ext.images.get(*idx) {
                    let rid = format!("rId{}", idx + 2);
                    let max_emu_w = 5_400_000.0_f64; // ~15 cm
                    let aspect = (img.height as f64 / img.width.max(1) as f64).clamp(0.05, 10.0);
                    let cx = (img.width as f64 * 9525.0).min(max_emu_w).round() as u64;
                    let cy = (cx as f64 * aspect).round() as u64;
                    let docpr_id = idx + 1;
                    body.push_str(&format!(
                        "<w:p><w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{docpr_id}\" name=\"Image {docpr_id}\"/><a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:nvPicPr><pic:cNvPr id=\"{docpr_id}\" name=\"img_{docpr_id}.{ext}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>",
                        ext = img.ext
                    ));
                }
            }
        }
    }
    if body.is_empty() {
        body.push_str("<w:p><w:r><w:t></w:t></w:r></w:p>");
    }

    let mut content_types = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>",
    );
    if has_png { content_types.push_str("<Default Extension=\"png\" ContentType=\"image/png\"/>"); }
    if has_jpg { content_types.push_str("<Default Extension=\"jpg\" ContentType=\"image/jpeg\"/>"); }
    content_types.push_str(
        "<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
         <Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
         <Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>\
         </Types>",
    );

    let root_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
        <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/>\
        <Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/>\
        </Relationships>";

    let doc_rels = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>\
         {img_rels}</Relationships>"
    );

    let styles_xml = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
        <w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
        <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>\
        <w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/><w:rPr><w:b/><w:sz w:val=\"36\"/></w:rPr></w:style>\
        <w:style w:type=\"paragraph\" w:styleId=\"Heading2\"><w:name w:val=\"heading 2\"/><w:rPr><w:b/><w:sz w:val=\"28\"/></w:rPr></w:style>\
        <w:style w:type=\"paragraph\" w:styleId=\"Heading3\"><w:name w:val=\"heading 3\"/><w:rPr><w:b/><w:sz w:val=\"24\"/></w:rPr></w:style>\
        </w:styles>";

    let core_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\
         <dc:title>{}</dc:title><dc:creator>{}</dc:creator></cp:coreProperties>",
        xml_escape(&ext.title),
        xml_escape(&ext.author)
    );

    let document_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\">\
         <w:body>{body}<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr></w:body></w:document>"
    );

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let entries = [
            ("[Content_Types].xml", content_types.as_bytes()),
            ("_rels/.rels", root_rels.as_bytes()),
            ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
            ("word/styles.xml", styles_xml.as_bytes()),
            ("docProps/core.xml", core_xml.as_bytes()),
            ("word/document.xml", document_xml.as_bytes()),
        ];
        for (name, data) in entries {
            zip.start_file(name, opts).map_err(|e| e.to_string())?;
            zip.write_all(data).map_err(|e| e.to_string())?;
        }
        for (i, img) in ext.images.iter().enumerate() {
            zip.start_file(format!("word/media/img_{}.{}", i + 1, img.ext), opts).map_err(|e| e.to_string())?;
            zip.write_all(&img.bytes).map_err(|e| e.to_string())?;
        }
        zip.finish().map_err(|e| e.to_string())?;
    }
    let out_file = publish_bytes(&cursor.into_inner(), &stem, "docx", output)?;
    Ok(Out {
        files: vec![out_file],
        note: format!("DOCX: {} {}, {} {}", ext.blocks.len(), tr(en, "bloků", "blocks"), ext.images.len(), tr(en, "obrázků", "images")),
        warning: Some(convert_warning(&ext, en)),
        ..Default::default()
    })
}

pub fn to_html(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let (doc, stem, pages) = open_selected(plan, en)?;
    let ext = extract_document(&doc, &stem, &pages, plan.include_images, plan.detect_headings, plan.page_breaks, cancel, en)?;
    let mut body = String::new();
    let mut open_list: Option<ListKind> = None;
    let close_list = |open: &mut Option<ListKind>, out: &mut String| {
        if let Some(k) = open.take() {
            out.push_str(if k == ListKind::Bullet { "</ul>\n" } else { "</ol>\n" });
        }
    };
    for block in &ext.blocks {
        match block {
            DocBlock::PageBreak { page } => {
                close_list(&mut open_list, &mut body);
                body.push_str(&format!("<hr data-page=\"{page}\"/>\n"));
            }
            DocBlock::Paragraph { text, heading, list } => {
                if let Some(k) = list {
                    if open_list != Some(*k) {
                        close_list(&mut open_list, &mut body);
                        body.push_str(if *k == ListKind::Bullet { "<ul>\n" } else { "<ol>\n" });
                        open_list = Some(*k);
                    }
                    body.push_str(&format!("<li>{}</li>\n", html_escape(text)));
                } else {
                    close_list(&mut open_list, &mut body);
                    if *heading > 0 {
                        body.push_str(&format!("<h{heading}>{}</h{heading}>\n", html_escape(text)));
                    } else {
                        body.push_str(&format!("<p>{}</p>\n", html_escape(text)));
                    }
                }
            }
            DocBlock::Image { idx, page } => {
                close_list(&mut open_list, &mut body);
                if let Some(img) = ext.images.get(*idx) {
                    let b64 = B64.encode(&img.bytes);
                    body.push_str(&format!(
                        "<figure><img src=\"data:{};base64,{b64}\" alt=\"Page {page} image {}\" style=\"max-width:100%\"/></figure>\n",
                        img.mime,
                        idx + 1
                    ));
                }
            }
        }
    }
    close_list(&mut open_list, &mut body);

    let html = format!(
        "<!doctype html>\n<html lang=\"{}\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n<title>{}</title>\n<style>body{{max-width:780px;margin:2rem auto;padding:0 1rem;font-family:system-ui,sans-serif;line-height:1.55;color:#1e222a}}h1,h2,h3{{line-height:1.25}}hr{{border:0;border-top:1px dashed #ccc;margin:2rem 0}}figure{{margin:1rem 0}}</style>\n</head>\n<body>\n{body}</body>\n</html>\n",
        html_escape(&plan.epub_lang),
        html_escape(&ext.title)
    );
    let out_file = publish_bytes(html.as_bytes(), &stem, "html", output)?;
    Ok(Out {
        files: vec![out_file],
        text: html,
        note: format!("HTML: {} {}, {} {}", ext.blocks.len(), tr(en, "bloků", "blocks"), ext.images.len(), tr(en, "obrázků", "images")),
        warning: Some(convert_warning(&ext, en)),
    })
}

pub fn to_markdown(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let (doc, stem, pages) = open_selected(plan, en)?;
    let ext = extract_document(&doc, &stem, &pages, plan.include_images, plan.detect_headings, plan.page_breaks, cancel, en)?;
    let mut md = String::new();
    let mut num_idx = 0usize;
    let mut files = Vec::new();
    for (i, img) in ext.images.iter().enumerate() {
        let p = publish_bytes(&img.bytes, &format!("{stem}-img-{}", i + 1), img.ext, output)?;
        files.push(p);
    }
    for block in &ext.blocks {
        match block {
            DocBlock::PageBreak { .. } => {
                num_idx = 0;
                md.push_str("\n---\n\n");
            }
            DocBlock::Paragraph { text, heading, list } => {
                if *heading > 0 {
                    num_idx = 0;
                    md.push_str(&format!("{} {text}\n\n", "#".repeat(*heading as usize)));
                } else if let Some(ListKind::Bullet) = list {
                    num_idx = 0;
                    md.push_str(&format!("- {text}\n"));
                } else if let Some(ListKind::Number) = list {
                    num_idx += 1;
                    md.push_str(&format!("{num_idx}. {text}\n"));
                } else {
                    num_idx = 0;
                    md.push_str(&format!("{text}\n\n"));
                }
            }
            DocBlock::Image { idx, page } => {
                num_idx = 0;
                let fname = files
                    .get(*idx)
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| format!("image_{}.png", idx + 1));
                md.push_str(&format!("\n![Page {page}]({fname})\n\n"));
            }
        }
    }
    let md_file = publish_bytes(md.as_bytes(), &stem, "md", output)?;
    files.insert(0, md_file);
    Ok(Out {
        files,
        text: md,
        note: format!("Markdown: {} {}, {} {}", ext.blocks.len(), tr(en, "bloků", "blocks"), ext.images.len(), tr(en, "obrázků", "images")),
        warning: Some(convert_warning(&ext, en)),
    })
}

pub fn to_epub(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let (doc, stem, pages) = open_selected(plan, en)?;
    let ext = extract_document(&doc, &stem, &pages, false, plan.detect_headings, false, cancel, en)?;
    let title = if plan.epub_title.trim().is_empty() { ext.title.clone() } else { plan.epub_title.trim().to_owned() };
    let author = if plan.epub_author.trim().is_empty() { ext.author.clone() } else { plan.epub_author.trim().to_owned() };
    let lang = {
        let l = plan.epub_lang.trim().replace('_', "-");
        if l.is_empty() || l.len() > 24 || !l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            "cs".to_owned()
        } else {
            l
        }
    };
    let bookmarks = outline::read_bookmarks(&doc);
    let _ = bookmarks; // Chapters split by heading 1 or fallback single chapter.

    let mut chapters: Vec<(String, String)> = Vec::new();
    let mut cur_title = title.clone();
    let mut cur_body = String::new();
    for block in &ext.blocks {
        if let DocBlock::Paragraph { text, heading, list } = block {
            if *heading == 1 && !cur_body.is_empty() {
                chapters.push((std::mem::replace(&mut cur_title, text.clone()), std::mem::take(&mut cur_body)));
                cur_body.push_str(&format!("<h1>{}</h1>\n", xml_escape(text)));
            } else if *heading > 0 {
                cur_body.push_str(&format!("<h{heading}>{}</h{heading}>\n", xml_escape(text)));
            } else if list.is_some() {
                cur_body.push_str(&format!("<p>• {}</p>\n", xml_escape(text)));
            } else {
                cur_body.push_str(&format!("<p>{}</p>\n", xml_escape(text)));
            }
        }
    }
    if !cur_body.is_empty() || chapters.is_empty() {
        if cur_body.is_empty() {
            cur_body.push_str("<p>(empty)</p>");
        }
        chapters.push((cur_title, cur_body));
    }

    let uuid = format!("urn:uuid:{}", uuid::Uuid::new_v4());
    let modified = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();

    let mut manifest = String::from(
        "<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n\
         <item id=\"ncx\" href=\"toc.ncx\" media-type=\"application/x-dtbncx+xml\"/>\n",
    );
    let mut spine = String::new();
    let mut nav_items = String::new();
    let mut ncx_points = String::new();
    for (i, (ch_title, _)) in chapters.iter().enumerate() {
        let idx = i + 1;
        let href = format!("ch_{idx:03}.xhtml");
        manifest.push_str(&format!("<item id=\"ch{idx}\" href=\"{href}\" media-type=\"application/xhtml+xml\"/>\n"));
        spine.push_str(&format!("<itemref idref=\"ch{idx}\"/>\n"));
        nav_items.push_str(&format!("<li><a href=\"{href}\">{}</a></li>\n", xml_escape(ch_title)));
        ncx_points.push_str(&format!(
            "<navPoint id=\"np{idx}\" playOrder=\"{idx}\"><navLabel><text>{}</text></navLabel><content src=\"{href}\"/></navPoint>\n",
            xml_escape(ch_title)
        ));
    }

    let container = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
        <container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\
        <rootfiles><rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>";
    let opf = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"uid\">\
         <metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\
         <dc:identifier id=\"uid\">{uuid}</dc:identifier>\
         <dc:title>{}</dc:title><dc:language>{lang}</dc:language><dc:creator>{}</dc:creator>\
         <meta property=\"dcterms:modified\">{modified}</meta></metadata>\
         <manifest>{manifest}</manifest><spine toc=\"ncx\">{spine}</spine></package>",
        xml_escape(&title),
        xml_escape(&author)
    );
    let nav = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <!DOCTYPE html><html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"{lang}\">\
         <head><title>{}</title></head><body><nav epub:type=\"toc\"><h1>{}</h1><ol>{nav_items}</ol></nav></body></html>",
        xml_escape(&title),
        xml_escape(&title)
    );
    let ncx = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\">\
         <head><meta name=\"dtb:uid\" content=\"{uuid}\"/></head>\
         <docTitle><text>{}</text></docTitle><navMap>{ncx_points}</navMap></ncx>",
        xml_escape(&title)
    );

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        // EPUB 3 requires `mimetype` as the very first entry, uncompressed.
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zip.start_file("mimetype", stored).map_err(|e| e.to_string())?;
        zip.write_all(b"application/epub+zip").map_err(|e| e.to_string())?;
        for (name, data) in [
            ("META-INF/container.xml", container.as_bytes()),
            ("OEBPS/content.opf", opf.as_bytes()),
            ("OEBPS/nav.xhtml", nav.as_bytes()),
            ("OEBPS/toc.ncx", ncx.as_bytes()),
        ] {
            zip.start_file(name, deflated).map_err(|e| e.to_string())?;
            zip.write_all(data).map_err(|e| e.to_string())?;
        }
        for (i, (ch_title, ch_body)) in chapters.iter().enumerate() {
            let xhtml = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
                 <!DOCTYPE html><html xmlns=\"http://www.w3.org/1999/xhtml\" lang=\"{lang}\">\
                 <head><meta charset=\"utf-8\"/><title>{}</title></head><body>{ch_body}</body></html>",
                xml_escape(ch_title)
            );
            zip.start_file(format!("OEBPS/ch_{:03}.xhtml", i + 1), deflated).map_err(|e| e.to_string())?;
            zip.write_all(xhtml.as_bytes()).map_err(|e| e.to_string())?;
        }
        zip.finish().map_err(|e| e.to_string())?;
    }
    let out_file = publish_bytes(&cursor.into_inner(), &stem, "epub", output)?;
    Ok(Out {
        files: vec![out_file],
        note: format!("EPUB 3: {} {}", chapters.len(), tr(en, "kapitol", "chapters")),
        warning: Some(convert_warning(&ext, en)),
        ..Default::default()
    })
}

/// WebP with a chosen quality. Without FFmpeg it stays lossless and larger.
fn webp(picture: &image::RgbImage, quality: u8, temp: &std::path::Path) -> Result<Vec<u8>, String> {
    let (from, to) = (temp.join("page.bmp"), temp.join("page.webp"));
    picture.save(&from).map_err(|e| e.to_string())?;
    let done = crate::engine::hidden(std::process::Command::new(crate::engine::tool("ffmpeg.exe"))).args(["-y", "-loglevel", "error", "-i"]).arg(&from).args(["-c:v", "libwebp", "-quality", &quality.clamp(10, 100).to_string()]).arg(&to).output();
    if done.is_ok_and(|o| o.status.success())
        && let Ok(bytes) = fs::read(&to)
    {
        return Ok(bytes);
    }
    let mut bytes = Vec::new();
    picture.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::WebP).map_err(|e| e.to_string())?;
    Ok(bytes)
}
/// Every chosen page as one picture, all of them in a folder of their own.
pub fn to_pictures(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber PDF soubor.", "Select a PDF file."))?;
    let (doc, stem, pages) = open_selected(plan, en)?;
    let digits = pages.iter().max().map_or(1, |n| n.to_string().len());
    fs::create_dir_all(output).map_err(crate::engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(crate::engine::err)?;
    let ext = plan.picture_format;
    let mut made = Vec::new();
    for page in &pages {
        check_cancel(cancel, en)?;
        let picture = image::DynamicImage::ImageRgba8(render::render_page(path, &doc, *page, plan.pptx_dpi.clamp(72, 300), cancel)?).to_rgb8();
        let mut bytes = Vec::new();
        match ext {
            "jpg" => JpegEncoder::new_with_quality(&mut bytes, plan.picture_quality.clamp(10, 100)).encode_image(&picture),
            "webp" => {
                bytes = webp(&picture, plan.picture_quality, temp.path())?;
                Ok(())
            }
            _ => picture.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png),
        }
        .map_err(|e| e.to_string())?;
        let file = temp.path().join(format!("{stem}-{page:0digits$}.{ext}"));
        fs::write(&file, bytes).map_err(crate::engine::err)?;
        made.push(file);
    }
    let files = made.iter().map(|f| crate::engine::publish(f, output)).collect::<Result<Vec<_>, _>>()?;
    Ok(Out { note: format!("{} {}", tr(en, "Uložených obrázků:", "Pictures saved:"), files.len()), files, ..Default::default() })
}

pub fn to_pptx(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber PDF soubor.", "Select a PDF file."))?;
    let (doc, stem, pages) = open_selected(plan, en)?;
    let dpi = plan.pptx_dpi.clamp(72, 240);
    let all_pages = page_ids(&doc);
    let wanted: BTreeSet<u32> = pages.iter().copied().collect();
    let selected: Vec<(u32, ObjectId)> = all_pages.into_iter().filter(|(n, _)| wanted.contains(n)).collect();

    // Slide size: standard 16:9 widescreen (12192000 x 6858000 EMU)
    let (slide_w, slide_h) = (12_192_000i64, 6_858_000i64);
    let mut slide_jpegs = Vec::new();
    let mut slide_notes = Vec::new();
    for (pnum, pid) in &selected {
        check_cancel(cancel, en)?;
        let img = render::render_page(path, &doc, *pnum, dpi, cancel)?;
        let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8();
        let (iw, ih) = (rgb.width(), rgb.height());
        let mut jpg = Vec::new();
        let mut enc = JpegEncoder::new_with_quality(&mut jpg, 85);
        enc.encode_image(&rgb).map_err(|e| e.to_string())?;
        slide_jpegs.push((jpg, iw, ih));
        slide_notes.push(render::extract_page_text(&doc, *pid));
    }

    let n = slide_jpegs.len();
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        let mut ct = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
             <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
             <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
             <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
             <Default Extension=\"jpg\" ContentType=\"image/jpeg\"/>\
             <Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/>\
             <Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml\"/>\
             <Override PartName=\"/ppt/slideLayouts/slideLayout1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml\"/>\
             <Override PartName=\"/ppt/theme/theme1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>",
        );
        for i in 1..=n {
            ct.push_str(&format!(
                "<Override PartName=\"/ppt/slides/slide{i}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>\
                 <Override PartName=\"/ppt/notesSlides/notesSlide{i}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml\"/>"
            ));
        }
        ct.push_str("</Types>");
        zip.start_file("[Content_Types].xml", opts).map_err(|e| e.to_string())?;
        zip.write_all(ct.as_bytes()).map_err(|e| e.to_string())?;

        zip.start_file("_rels/.rels", opts).map_err(|e| e.to_string())?;
        zip.write_all(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/></Relationships>"#).map_err(|e| e.to_string())?;

        let mut pres_rels = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
             <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
             <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster\" Target=\"slideMasters/slideMaster1.xml\"/>\
             <Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"theme/theme1.xml\"/>",
        );
        let mut sld_ids = String::new();
        for i in 1..=n {
            let rid = i + 2;
            pres_rels.push_str(&format!(
                "<Relationship Id=\"rId{rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"slides/slide{i}.xml\"/>"
            ));
            sld_ids.push_str(&format!("<p:sldId id=\"{}\" r:id=\"rId{rid}\"/>", 255 + i));
        }
        pres_rels.push_str("</Relationships>");
        zip.start_file("ppt/_rels/presentation.xml.rels", opts).map_err(|e| e.to_string())?;
        zip.write_all(pres_rels.as_bytes()).map_err(|e| e.to_string())?;

        let pres = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
             <p:presentation xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\">\
             <p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst>\
             <p:sldIdLst>{sld_ids}</p:sldIdLst>\
             <p:sldSz cx=\"{slide_w}\" cy=\"{slide_h}\" type=\"screen16x9\"/>\
             <p:notesSz cx=\"6858000\" cy=\"9144000\"/></p:presentation>"
        );
        zip.start_file("ppt/presentation.xml", opts).map_err(|e| e.to_string())?;
        zip.write_all(pres.as_bytes()).map_err(|e| e.to_string())?;

        zip.start_file("ppt/slideMasters/slideMaster1.xml", opts).map_err(|e| e.to_string())?;
        zip.write_all(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:sldMaster xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst></p:sldMaster>"#).map_err(|e| e.to_string())?;
        zip.start_file("ppt/slideMasters/_rels/slideMaster1.xml.rels", opts).map_err(|e| e.to_string())?;
        zip.write_all(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout" Target="../slideLayouts/slideLayout1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="../theme/theme1.xml"/></Relationships>"#).map_err(|e| e.to_string())?;
        zip.start_file("ppt/slideLayouts/slideLayout1.xml", opts).map_err(|e| e.to_string())?;
        zip.write_all(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:sldLayout xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" type="blank"><p:cSld name="Blank"><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld></p:sldLayout>"#).map_err(|e| e.to_string())?;
        zip.start_file("ppt/slideLayouts/_rels/slideLayout1.xml.rels", opts).map_err(|e| e.to_string())?;
        zip.write_all(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster" Target="../slideMasters/slideMaster1.xml"/></Relationships>"#).map_err(|e| e.to_string())?;
        zip.start_file("ppt/theme/theme1.xml", opts).map_err(|e| e.to_string())?;
        zip.write_all(br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="QUANT"><a:themeElements><a:clrScheme name="QUANT"><a:dk1><a:srgbClr val="111111"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="222222"/></a:dk2><a:lt2><a:srgbClr val="EEEEEE"/></a:lt2><a:accent1><a:srgbClr val="60E5A0"/></a:accent1><a:accent2><a:srgbClr val="4488FF"/></a:accent2><a:accent3><a:srgbClr val="F5BE58"/></a:accent3><a:accent4><a:srgbClr val="FF747E"/></a:accent4><a:accent5><a:srgbClr val="888888"/></a:accent5><a:accent6><a:srgbClr val="AAAAAA"/></a:accent6><a:hlink><a:srgbClr val="2266CC"/></a:hlink><a:folHlink><a:srgbClr val="7733AA"/></a:folHlink></a:clrScheme><a:fontScheme name="QUANT"><a:majorFont><a:latin typeface="Calibri"/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/></a:minorFont></a:fontScheme><a:fmtScheme name="QUANT"><a:fillStyleLst/><a:lnStyleLst/><a:effectStyleLst/><a:bgFillStyleLst/></a:fmtScheme></a:themeElements></a:theme>"#).map_err(|e| e.to_string())?;

        for (i, ((jpg, iw, ih), notes)) in slide_jpegs.iter().zip(slide_notes.iter()).enumerate() {
            let idx = i + 1;
            let scale = (slide_w as f64 / (*iw).max(1) as f64).min(slide_h as f64 / (*ih).max(1) as f64);
            let cx = (*iw as f64 * scale).round() as i64;
            let cy = (*ih as f64 * scale).round() as i64;
            let ox = (slide_w - cx) / 2;
            let oy = (slide_h - cy) / 2;

            zip.start_file(format!("ppt/media/page{idx}.jpg"), opts).map_err(|e| e.to_string())?;
            zip.write_all(jpg).map_err(|e| e.to_string())?;

            let slide_xml = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
                 <p:sld xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\">\
                 <p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>\
                 <p:pic><p:nvPicPr><p:cNvPr id=\"2\" name=\"Page {idx}\" descr=\"Page {idx}\"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr>\
                 <p:blipFill><a:blip r:embed=\"rId2\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>\
                 <p:spPr><a:xfrm><a:off x=\"{ox}\" y=\"{oy}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>\
                 </p:spTree></p:cSld></p:sld>"
            );
            zip.start_file(format!("ppt/slides/slide{idx}.xml"), opts).map_err(|e| e.to_string())?;
            zip.write_all(slide_xml.as_bytes()).map_err(|e| e.to_string())?;

            let slide_rels = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
                 <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
                 <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/>\
                 <Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"../media/page{idx}.jpg\"/>\
                 <Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesSlide\" Target=\"../notesSlides/notesSlide{idx}.xml\"/>\
                 </Relationships>"
            );
            zip.start_file(format!("ppt/slides/_rels/slide{idx}.xml.rels"), opts).map_err(|e| e.to_string())?;
            zip.write_all(slide_rels.as_bytes()).map_err(|e| e.to_string())?;

            let notes_xml = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
                 <p:notes xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\">\
                 <p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>\
                 <p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Notes\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr></p:nvSpPr>\
                 <p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>{}</a:t></a:r></a:p></p:txBody></p:sp>\
                 </p:spTree></p:cSld></p:notes>",
                xml_escape(notes)
            );
            zip.start_file(format!("ppt/notesSlides/notesSlide{idx}.xml"), opts).map_err(|e| e.to_string())?;
            zip.write_all(notes_xml.as_bytes()).map_err(|e| e.to_string())?;

            let notes_rels = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
                 <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
                 <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"../slides/slide{idx}.xml\"/>\
                 </Relationships>"
            );
            zip.start_file(format!("ppt/notesSlides/_rels/notesSlide{idx}.xml.rels"), opts).map_err(|e| e.to_string())?;
            zip.write_all(notes_rels.as_bytes()).map_err(|e| e.to_string())?;
        }
        zip.finish().map_err(|e| e.to_string())?;
    }
    let out_file = publish_bytes(&cursor.into_inner(), &stem, "pptx", output)?;
    Ok(Out {
        files: vec![out_file],
        note: format!("PPTX: {n} {}", tr(en, "snímků (obrázek stránky + text v poznámkách)", "slides (page image + text in notes)")),
        warning: Some(tr(
            en,
            "Každý snímek obsahuje obrázek stránky (ne upravitelná textová pole); vytažený text je uložen v poznámkách řečníka.",
            "Each slide places the page as an image (not editable text boxes); extracted text is saved in speaker notes.",
        )),
        ..Default::default()
    })
}
