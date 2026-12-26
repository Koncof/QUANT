//! True irreversible PDF redaction: affected pages (or all pages by default)
//! are rasterized to pixels, opaque black rectangles are painted directly over
//! the pixel buffer, and a brand-new minimal PDF is emitted containing only
//! page dictionaries and Flate-compressed RGB image XObjects. All metadata,
//! XMP streams, attachments, comments, forms, outlines and scripts are dropped.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{
    Out, PdfBox, Plan, check_cancel, choose_pages, decode_pdf_string, open_pdf, page_ids,
    render,
    save_doc_bytes, stem_of, tr,
};
use crate::{engine, pdf_text::Glyph};
use image::{RgbImage, Rgba, RgbaImage};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    sync::atomic::AtomicBool,
};

/// Packs rasterized RGB images into a brand-new minimal PDF with zero metadata,
/// outlines, forms, comments, scripts or embedded files.
pub(crate) fn build_image_pdf(pages: &[(RgbaImage, [f32; 4])], use_jpeg: bool, jpeg_quality: u8) -> Result<Document, String> {
    let mut doc = Document::with_version("1.7");
    let tree = doc.new_object_id();
    let mut kids = Vec::with_capacity(pages.len());

    for (img, [_, _, pw, ph]) in pages {
        let w = img.width().max(1);
        let h = img.height().max(1);
        let mut rgb = RgbImage::new(w, h);
        for (dst, src) in rgb.pixels_mut().zip(img.pixels()) {
            let [r, g, b, a] = src.0.map(u32::from);
            dst.0 = [r, g, b].map(|c| ((c * a + 255 * (255 - a)) / 255) as u8);
        }
        let mut dict = dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => w as i64,
            "Height" => h as i64,
            "ColorSpace" => "DeviceRGB",
            "BitsPerComponent" => 8,
        };
        let stream = if use_jpeg {
            let mut data = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut data, jpeg_quality.clamp(30, 95))
                .encode_image(&rgb)
                .map_err(engine::err)?;
            dict.set("Filter", "DCTDecode");
            Stream::new(dict, data).with_compression(false)
        } else {
            let mut s = Stream::new(dict, rgb.into_raw());
            s.compress().map_err(engine::err)?;
            s
        };
        let img_id = doc.add_object(stream);
        let draw = format!("q {pw:.3} 0 0 {ph:.3} 0 0 cm /Im Do Q");
        let content_id = doc.add_object(Stream::new(Dictionary::new(), draw.into_bytes()));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => tree,
            "Contents" => content_id,
            "MediaBox" => vec![0.into(), 0.into(), (*pw).into(), (*ph).into()],
            "Resources" => dictionary! { "XObject" => dictionary! { "Im" => img_id } },
        });
        kids.push(Object::Reference(page_id));
    }

    let count = kids.len() as i64;
    doc.objects.insert(tree, dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }.into());
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    doc.trailer.set("Root", root);
    Ok(doc)
}

fn contains_bytes_ci(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle))
}

fn search_bytes_for_needle(haystack: &[u8], needle: &str, needle_lower: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    if contains_bytes_ci(haystack, needle.as_bytes()) {
        return true;
    }
    // Check UTF-16BE and UTF-16LE encodings too (PDF strings/bookmarks/metadata).
    let be: Vec<u8> = needle.encode_utf16().flat_map(u16::to_be_bytes).collect();
    if !be.is_empty() && haystack.windows(be.len()).any(|w| w == be.as_slice()) {
        return true;
    }
    let le: Vec<u8> = needle.encode_utf16().flat_map(u16::to_le_bytes).collect();
    if !le.is_empty() && haystack.windows(le.len()).any(|w| w == le.as_slice()) {
        return true;
    }
    let utf8_lossy = String::from_utf8_lossy(haystack).to_lowercase();
    if utf8_lossy.contains(needle_lower) {
        return true;
    }
    let win1252 = encoding_rs::WINDOWS_1252.decode(haystack).0.to_lowercase();
    win1252.contains(needle_lower)
}

fn inspect_object(obj: &Object, label: &str, needle: &str, needle_lower: &str, hits: &mut Vec<String>) {
    match obj {
        Object::String(bytes, _) => {
            let decoded = decode_pdf_string(bytes).to_lowercase();
            if decoded.contains(needle_lower) || search_bytes_for_needle(bytes, needle, needle_lower) {
                hits.push(format!("{label}: String"));
            }
        }
        Object::Name(bytes) => {
            if search_bytes_for_needle(bytes, needle, needle_lower) {
                hits.push(format!("{label}: Name"));
            }
        }
        Object::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                inspect_object(item, &format!("{label}[{i}]"), needle, needle_lower, hits);
            }
        }
        Object::Dictionary(dict) => {
            for (k, v) in dict.iter() {
                if search_bytes_for_needle(k, needle, needle_lower) {
                    hits.push(format!("{label}: DictKey"));
                }
                inspect_object(v, &format!("{label}/{}", String::from_utf8_lossy(k)), needle, needle_lower, hits);
            }
        }
        Object::Stream(stream) => {
            for (k, v) in stream.dict.iter() {
                inspect_object(v, &format!("{label}.dict/{}", String::from_utf8_lossy(k)), needle, needle_lower, hits);
            }
            if search_bytes_for_needle(&stream.content, needle, needle_lower) {
                hits.push(format!("{label}: raw stream"));
            }
            if let Ok(dec) = stream.decompressed_content()
                && search_bytes_for_needle(&dec, needle, needle_lower)
            {
                hits.push(format!("{label}: decompressed stream"));
            }
        }
        _ => {}
    }
}

/// Searches raw bytes, trailer and EVERY object (including decompressed streams)
/// in a PDF for `needle`. Empty `Vec` proves the string is absent everywhere.
pub fn verify_absent(pdf_bytes: &[u8], needle: &str) -> Result<Vec<String>, String> {
    let needle = needle.trim();
    if needle.is_empty() {
        return Ok(Vec::new());
    }
    let needle_lower = needle.to_lowercase();
    let mut hits = Vec::new();
    if search_bytes_for_needle(pdf_bytes, needle, &needle_lower) {
        hits.push("raw PDF bytes".into());
    }
    let doc = Document::load_mem(pdf_bytes).map_err(engine::err)?;
    for (k, v) in doc.trailer.iter() {
        inspect_object(v, &format!("trailer/{}", String::from_utf8_lossy(k)), needle, &needle_lower, &mut hits);
    }
    for (id, obj) in &doc.objects {
        inspect_object(obj, &format!("obj {} {}", id.0, id.1), needle, &needle_lower, &mut hits);
    }
    Ok(hits)
}

fn expand_ligature(c: char) -> &'static str {
    match c {
        'ﬀ' => "ff",
        'ﬁ' => "fi",
        'ﬂ' => "fl",
        'ﬃ' => "ffi",
        'ﬄ' => "ffl",
        'ﬅ' | 'ﬆ' => "st",
        _ => "",
    }
}

fn normalize_text_query(s: &str, case_sensitive: bool) -> String {
    use unicode_normalization::UnicodeNormalization;
    let mut out = String::with_capacity(s.len());
    for c in s.nfc() {
        if c == '\u{00AD}' {
            continue;
        }
        let lig = expand_ligature(c);
        if !lig.is_empty() {
            out.push_str(lig);
        } else if c.is_whitespace() {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
        } else if case_sensitive {
            out.push(c);
        } else {
            for lc in c.to_lowercase() {
                out.push(lc);
            }
        }
    }
    out.trim().to_owned()
}

/// Transforms a PDF user-space rectangle `(rx0, ry0, rx1, ry1)` relative to
/// visible `CropBox`/`MediaBox` `frame = [left, bottom, pw, ph]` into normalized
/// top-left `(x, y, w, h)` coordinates matching the rotated rendered image.
fn pdf_rect_to_norm_rotated(rx0: f32, ry0: f32, rx1: f32, ry1: f32, frame: [f32; 4], rotate: i64) -> Option<(f32, f32, f32, f32)> {
    let [left, bottom, pw, ph] = frame;
    if pw <= 0.0 || ph <= 0.0 {
        return None;
    }
    let map_pt = |px: f32, py: f32| -> (f32, f32) {
        let u = (px - left) / pw;
        let v = (py - bottom) / ph;
        match rotate {
            90 => (v, u),
            180 => (1.0 - u, v),
            270 => (1.0 - v, 1.0 - u),
            _ => (u, 1.0 - v),
        }
    };
    let (ax, ay) = map_pt(rx0, ry0);
    let (bx, by) = map_pt(rx1, ry1);
    let nx0 = ax.min(bx).clamp(0.0, 1.0);
    let nx1 = ax.max(bx).clamp(0.0, 1.0);
    let ny0 = ay.min(by).clamp(0.0, 1.0);
    let ny1 = ay.max(by).clamp(0.0, 1.0);
    (nx1 > nx0 && ny1 > ny0).then_some((nx0, ny0, nx1 - nx0, ny1 - ny0))
}

type Area = (f32, f32, f32, f32);

/// Finds every phrase in the characters of a page and returns the areas to
/// cover, with a mark for each phrase that was found. Words may be drawn letter
/// by letter, divided at the end of a line or written with ligatures.
fn find_query_boxes(glyphs: &[Glyph], frame: [f32; 4], rotate: i64, queries: &[String], case_sensitive: bool) -> (Vec<Area>, Vec<bool>) {
    use unicode_normalization::UnicodeNormalization;
    // Readable characters with the line and the glyph they come from.
    let lines = crate::pdf_text::lines(glyphs);
    let mut chars: Vec<(char, usize, usize)> = Vec::new();
    for (l, line) in lines.iter().enumerate() {
        for (g, (glyph, space)) in line.glyphs.iter().zip(&line.spaces).enumerate() {
            if *space {
                chars.push((' ', l, g));
            }
            for c in glyph.text.chars() {
                let split = expand_ligature(c);
                for c in if split.is_empty() { c.to_string() } else { split.to_owned() }.chars() {
                    match c {
                        '\u{ad}' => {}
                        c if c.is_whitespace() => chars.push((' ', l, g)),
                        c if case_sensitive => chars.push((c, l, g)),
                        c => chars.extend(c.to_lowercase().map(|c| (c, l, g))),
                    }
                }
            }
        }
        chars.push((' ', l, line.glyphs.len().saturating_sub(1)));
    }
    chars.dedup_by(|b, a| a.0 == ' ' && b.0 == ' ');
    // An accent drawn on its own joins the letter before it.
    let mut joined: Vec<(char, usize, usize)> = Vec::with_capacity(chars.len());
    for c in chars {
        if unicode_normalization::char::is_combining_mark(c.0)
            && let Some(last) = joined.last_mut()
            && let Some(one) = unicode_normalization::char::compose(last.0, c.0)
        {
            last.0 = one;
        } else {
            joined.push(c);
        }
    }
    let dash = |c: char| matches!(c, '-' | '\u{2010}' | '\u{2011}');
    let dense: Vec<(char, usize, usize)> = joined.iter().copied().filter(|c| c.0 != ' ' && !dash(c.0)).collect();

    let mut areas = Vec::new();
    let mut matched = vec![false; queries.len()];
    for (query, found) in queries.iter().zip(&mut matched) {
        let whole: Vec<char> = normalize_text_query(query, case_sensitive).nfc().collect();
        let short: Vec<char> = whole.iter().copied().filter(|c| !c.is_whitespace() && !dash(*c)).collect();
        // Spaces and hyphens are only a matter of drawing. A short word without
        // them could be found across two other words, so it is the last resort.
        for (text, needle, always) in [(&joined, &whole, true), (&dense, &short, short.len() >= 5)] {
            if needle.is_empty() || needle.len() > text.len() || !always && *found {
                continue;
            }
            for at in 0..=text.len() - needle.len() {
                if !text[at..at + needle.len()].iter().zip(needle).all(|(a, b)| a.0 == *b) {
                    continue;
                }
                *found = true;
                let hit = &text[at..at + needle.len()];
                let mut row = 0;
                while row < hit.len() {
                    let line = hit[row].1;
                    let end = row + hit[row..].iter().take_while(|c| c.1 == line).count();
                    let (first, last) = hit[row..end].iter().fold((usize::MAX, 0), |(a, b), c| (a.min(c.2), b.max(c.2)));
                    let part = &lines[line].glyphs[first..=last];
                    // The area of all letters with a margin for slanted ones.
                    let pad = part[0].size * 0.18 + 1.;
                    let edge = |i: usize, most: bool| part.iter().map(|g| g.area[i]).fold(if most { f32::MIN } else { f32::MAX }, |a, b| if most { a.max(b) } else { a.min(b) });
                    areas.extend(pdf_rect_to_norm_rotated(edge(0, false) - pad, edge(1, false) - pad, edge(2, true) + pad, edge(3, true) + pad, frame, rotate));
                    row = end;
                }
            }
        }
    }
    (areas, matched)
}

fn paint_black_rect(img: &mut RgbaImage, bx: f32, by: f32, bw: f32, bh: f32) {
    let w = img.width() as f32;
    let h = img.height() as f32;
    let x0 = (bx.clamp(0.0, 1.0) * w).floor() as i32;
    let y0 = (by.clamp(0.0, 1.0) * h).floor() as i32;
    let x1 = ((bx + bw).clamp(0.0, 1.0) * w).ceil() as i32;
    let y1 = ((by + bh).clamp(0.0, 1.0) * h).ceil() as i32;
    for py in y0.max(0)..y1.min(img.height() as i32) {
        for px in x0.max(0)..x1.min(img.width() as i32) {
            img.put_pixel(px as u32, py as u32, Rgba([0, 0, 0, 255]));
        }
    }
}

/// Copies a single non-redacted page cleanly into `dst` without annotations,
/// forms, outlines or catalog metadata (used only when `redact_all_pages` is false).
fn copy_clean_page(src: &Document, page_id: ObjectId, dst: &mut Document, tree_id: ObjectId) -> Result<ObjectId, String> {
    let mut map: BTreeMap<ObjectId, ObjectId> = BTreeMap::new();
    let mut stack: Vec<ObjectId> = Vec::new();
    let mut page_dict = src.get_dictionary(page_id).map_err(engine::err)?.clone();
    // Strip annotations/comments/widgets and metadata from the copied page.
    page_dict.remove(b"Annots");
    page_dict.remove(b"Metadata");
    page_dict.remove(b"PieceInfo");
    page_dict.remove(b"AA");
    page_dict.remove(b"StructParents");
    for key in ["Resources", "MediaBox", "CropBox", "Rotate"] {
        if !page_dict.has(key.as_bytes())
            && let Some(val) = crate::pdf_edit::inherited(src, page_id, key.as_bytes())
        {
            page_dict.set(key, val);
        }
    }
    page_dict.set("Parent", tree_id);

    fn collect_refs(obj: &Object, out: &mut Vec<ObjectId>) {
        match obj {
            Object::Reference(id) => out.push(*id),
            Object::Array(a) => a.iter().for_each(|x| collect_refs(x, out)),
            Object::Dictionary(d) => d.iter().for_each(|(k, v)| {
                if k != b"Parent" {
                    collect_refs(v, out);
                }
            }),
            Object::Stream(s) => s.dict.iter().for_each(|(k, v)| {
                if k != b"Parent" {
                    collect_refs(v, out);
                }
            }),
            _ => {}
        }
    }

    fn remap_refs(obj: &mut Object, map: &BTreeMap<ObjectId, ObjectId>) {
        match obj {
            Object::Reference(id) => {
                if let Some(new_id) = map.get(id) {
                    *id = *new_id;
                }
            }
            Object::Array(a) => a.iter_mut().for_each(|x| remap_refs(x, map)),
            Object::Dictionary(d) => d.iter_mut().for_each(|(_, v)| remap_refs(v, map)),
            Object::Stream(s) => s.dict.iter_mut().for_each(|(_, v)| remap_refs(v, map)),
            _ => {}
        }
    }

    let page_obj = Object::Dictionary(page_dict);
    collect_refs(&page_obj, &mut stack);
    let mut visited = BTreeSet::new();
    while let Some(old_id) = stack.pop() {
        if old_id == page_id || !visited.insert(old_id) {
            continue;
        }
        if let Ok(o) = src.get_object(old_id) {
            let new_id = dst.new_object_id();
            map.insert(old_id, new_id);
            collect_refs(o, &mut stack);
        }
    }
    for (old_id, new_id) in &map {
        if let Ok(mut o) = src.get_object(*old_id).cloned() {
            remap_refs(&mut o, &map);
            dst.objects.insert(*new_id, o);
        }
    }
    let mut final_page = page_obj;
    remap_refs(&mut final_page, &map);
    let new_page_id = dst.add_object(final_page);
    Ok(new_page_id)
}

/// Whether the page draws any picture, also inside its forms.
fn has_images(doc: &Document, page: ObjectId) -> bool {
    fn look(doc: &Document, resources: &Dictionary, depth: usize) -> bool {
        let open = |o: &Object| doc.dereference(o).map(|r| r.1.clone()).unwrap_or(Object::Null);
        let Ok(Object::Dictionary(list)) = resources.get(b"XObject").map(open) else { return false };
        list.iter().any(|(_, o)| match open(o) {
            Object::Stream(s) if s.dict.get(b"Subtype").is_ok_and(|n| n.as_name().is_ok_and(|n| n == b"Image")) => true,
            Object::Stream(s) if depth < 6 => matches!(s.dict.get(b"Resources").map(open), Ok(Object::Dictionary(d)) if look(doc, &d, depth + 1)),
            _ => false,
        })
    }
    let own = crate::pdf_edit::inherited(doc, page, b"Resources").and_then(|o| doc.dereference(&o).ok().map(|r| r.1.clone()));
    matches!(own, Some(Object::Dictionary(d)) if look(doc, &d, 0))
}

fn box_applies(b: &PdfBox, page_num: u32) -> bool {
    b.w > 0.001 && b.h > 0.001 && (b.page == 0 || b.page == page_num)
}

pub fn run(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber PDF soubor.", "Select a PDF file."))?;
    let doc = open_pdf(path, &plan.password, en)?;
    let all_pages = page_ids(&doc);
    let total = all_pages.len() as u32;
    let selected: BTreeSet<u32> = choose_pages(&plan.pages, total, en)?.into_iter().collect();
    let queries: Vec<String> = plan
        .redact_query
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    let dpi = plan.render_dpi.clamp(96, 300);

    let mut total_boxes = 0usize;
    let mut query_hits = 0usize;
    let mut query_matched = vec![false; queries.len()];
    let mut any_text_layer = false;
    let (mut unread, mut pictures): (Vec<String>, Vec<String>) = Default::default();
    let mut out_doc = Document::with_version("1.7");
    let tree = out_doc.new_object_id();
    let mut kids = Vec::with_capacity(all_pages.len());
    let mut preview = None;

    for (page_num, page_id) in &all_pages {
        check_cancel(cancel, en)?;
        let is_selected = selected.contains(page_num);
        let frame = crate::pdf_edit::frame(&doc, *page_id);
        let rot = crate::pdf_edit::turn(&doc, *page_id);
        let mut rects: Vec<(f32, f32, f32, f32)> = Vec::new();
        if is_selected {
            for b in &plan.redact_boxes {
                if box_applies(b, *page_num) {
                    rects.push((b.x, b.y, b.w, b.h));
                }
            }
            if !queries.is_empty() {
                let glyphs = crate::pdf_text::glyphs(&doc, *page_id);
                any_text_layer |= !glyphs.is_empty();
                // Letters without a known meaning cannot be searched.
                if glyphs.iter().any(|g| g.text.contains('\u{fffd}')) {
                    unread.push(page_num.to_string());
                }
                if has_images(&doc, *page_id) {
                    pictures.push(page_num.to_string());
                }
                let (found, flags) = find_query_boxes(&glyphs, frame, rot, &queries, plan.redact_case_sensitive);
                for (dst, f) in query_matched.iter_mut().zip(flags) {
                    *dst |= f;
                }
                query_hits += found.len();
                rects.extend(found);
            }
        }
        total_boxes += rects.len();

        let rasterize = plan.redact_all_pages || !rects.is_empty();
        if rasterize {
            let mut img = render::render_page(path, &doc, *page_num, dpi, cancel)?;
            for &(bx, by, bw, bh) in &rects {
                paint_black_rect(&mut img, bx, by, bw, bh);
            }
            if preview.is_none() {
                preview = Some(crate::image_edit::preview_cap(&img, 900));
            }
            let w = img.width().max(1);
            let h = img.height().max(1);
            let mut rgb = RgbImage::new(w, h);
            for (dst, src) in rgb.pixels_mut().zip(img.pixels()) {
                let [r, g, b, a] = src.0.map(u32::from);
                dst.0 = [r, g, b].map(|c| ((c * a + 255 * (255 - a)) / 255) as u8);
            }
            let dict = dictionary! {
                "Type" => "XObject",
                "Subtype" => "Image",
                "Width" => w as i64,
                "Height" => h as i64,
                "ColorSpace" => "DeviceRGB",
                "BitsPerComponent" => 8,
            };
            let mut stream = Stream::new(dict, rgb.into_raw());
            stream.compress().map_err(engine::err)?;
            let img_id = out_doc.add_object(stream);
            let [_, _, raw_pw, raw_ph] = frame;
            let (pw, ph) = if matches!(rot, 90 | 270) { (raw_ph, raw_pw) } else { (raw_pw, raw_ph) };
            let draw = format!("q {pw:.3} 0 0 {ph:.3} 0 0 cm /Im Do Q");
            let content_id = out_doc.add_object(Stream::new(Dictionary::new(), draw.into_bytes()));
            let page_obj_id = out_doc.add_object(dictionary! {
                "Type" => "Page",
                "Parent" => tree,
                "Contents" => content_id,
                "MediaBox" => vec![0.into(), 0.into(), pw.into(), ph.into()],
                "Resources" => dictionary! { "XObject" => dictionary! { "Im" => img_id } },
            });
            kids.push(Object::Reference(page_obj_id));
        } else {
            let new_page = copy_clean_page(&doc, *page_id, &mut out_doc, tree)?;
            kids.push(Object::Reference(new_page));
        }
    }

    // Fail closed: if ANY search phrase had zero matches, NEVER save a "redacted" PDF!
    if !queries.is_empty() {
        if !any_text_layer {
            return Err(tr(
                en,
                "PDF nemá čitelnou textovou vrstvu (pravděpodobně jde o sken). Hledání textu nemůže bezpečně začernit obrázek — označ oblasti ručně. Soubor nebyl uložen.",
                "This PDF has no readable text layer (likely a scan). Text search cannot safely redact pixels — mark boxes manually. No file was saved.",
            ));
        }
        let missing: Vec<&str> = queries
            .iter()
            .zip(query_matched.iter())
            .filter(|(_, ok)| !**ok)
            .map(|(q, _)| q.as_str())
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "{}: {}. {}",
                tr(
                    en,
                    "Tyto hledané fráze nebyly v textové vrstvě nalezeny",
                    "These search phrases were not found in the text layer"
                ),
                missing.join(", "),
                tr(
                    en,
                    "Soubor nebyl uložen, aby neunikly nezačerněné údaje. Zkontroluj pravopis nebo oblast označ ručně.",
                    "No file was saved so unredacted data cannot leak. Check spelling or draw boxes manually."
                )
            ));
        }
    }

    let count = kids.len() as i64;
    out_doc.objects.insert(tree, dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }.into());
    let root = out_doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    out_doc.trailer.set("Root", root);

    // Serialize into memory and run a mandatory fail-closed leak check.
    let pdf_bytes = save_doc_bytes(&mut out_doc)?;
    for q in &queries {
        let leaks = verify_absent(&pdf_bytes, q)?;
        if !leaks.is_empty() {
            return Err(format!(
                "{}: {} ({})",
                tr(
                    en,
                    "Bezpečnostní kontrola selhala — hledaný text v souboru stále zůstal",
                    "Safety check failed — target text is still present in output PDF"
                ),
                q,
                leaks.first().map(String::as_str).unwrap_or("")
            ));
        }
    }

    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let out_path = temp.path().join(format!("{} - {}.pdf", stem_of(path), tr(en, "začerněno", "redacted")));
    fs::write(&out_path, &pdf_bytes).map_err(engine::err)?;
    let saved = engine::publish(&out_path, output)?;

    let mut warnings = Vec::new();
    if !unread.is_empty() {
        warnings.push(format!("{} {}.", tr(en, "Část písmen nejde přečíst a hledání ji mohlo minout. Zkontroluj očima stránky", "Some letters cannot be read and the search may have missed them. Look over pages"), unread.join(", ")));
    }
    if !pictures.is_empty() {
        warnings.push(format!("{} {}.", tr(en, "Hledání nevidí text v obrázcích. Prohlédni si stránky", "The search does not see text in pictures. Look over pages"), pictures.join(", ")));
    }
    if !plan.redact_all_pages {
        warnings.push(tr(en, "Stránky bez začernění zůstaly, jak byly. Metadata, formuláře, přílohy a komentáře zmizely z celého souboru.", "Pages without a cover stayed as they were. Metadata, forms, attachments and comments are gone from the whole file."));
    }
    let warning = (!warnings.is_empty()).then(|| warnings.join("\n"));

    let summary = format!(
        "{}\n{}: {}\n{}: {}\n{}: {}",
        tr(
            en,
            "PDF bylo nově vytvořeno bez metadat, komentářů, příloh, formulářů a osnovy.",
            "PDF was rebuilt without metadata, comments, attachments, forms or outlines."
        ),
        tr(en, "Začerněných oblastí", "Redacted areas"),
        total_boxes,
        tr(en, "Nalezených výskytů textu", "Matched text occurrences"),
        query_hits,
        tr(en, "Ověření úniku textu", "Text leak verification"),
        if queries.is_empty() {
            tr(en, "bez hledaného slova (pouze oblasti a očištění)", "no search word (areas and stripping only)")
        } else {
            tr(en, "OK — hledaná slova v žádném objektu nejsou", "OK — target words absent from every object")
        }
    );

    Ok(Out {
        text: summary,
        note: format!("{} {}", total_boxes, tr(en, "oblastí začerněno", "areas redacted")),
        warning,
        extension: "pdf",
        files: vec![saved],
        preview,
    })
}
