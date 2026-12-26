//! PDF manipulation operations: target-size compression (never writes a file
//! larger than the original), CSV-to-PDF paginated vector tables with full
//! Czech diacritics via outlined glyphs, odd/even page extraction, two-page
//! spread splitting via `/CropBox`, and reader permission flags (RC4-128
//! standard handler with explicit disclaimer that it is not real security).
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{OddEvenMode, Out, Plan, SpreadOrder, SpreadWhich, publish_bytes, tr};
use crate::pdf_plus::{check_cancel, choose_pages, open_pdf, page_ids, render, save_doc, save_doc_bytes, stem_of};
use image::{DynamicImage, codecs::jpeg::JpegEncoder, imageops::FilterType};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, StringFormat, dictionary};
use md5::{Digest, Md5};
use std::{fs, path::Path, sync::atomic::AtomicBool};

fn media_box_of(doc: &Document, page_id: ObjectId) -> [f64; 4] {
    let mut cur = Some(page_id);
    while let Some(id) = cur {
        if let Ok(d) = doc.get_dictionary(id) {
            for key in [b"CropBox".as_slice(), b"MediaBox".as_slice()] {
                if let Ok(arr) = d.get(key).and_then(|o| o.as_array())
                    && arr.len() == 4
                {
                    let v: Vec<f64> = arr
                        .iter()
                        .filter_map(|o| match o {
                            Object::Integer(i) => Some(*i as f64),
                            Object::Real(r) => Some(*r as f64),
                            _ => None,
                        })
                        .collect();
                    if v.len() == 4 {
                        return [v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])];
                    }
                }
            }
            cur = d.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
        } else {
            break;
        }
    }
    [0.0, 0.0, 595.0, 842.0]
}

fn rotate_of(doc: &Document, page_id: ObjectId) -> i64 {
    let mut cur = Some(page_id);
    while let Some(id) = cur {
        if let Ok(d) = doc.get_dictionary(id) {
            if let Ok(r) = d.get(b"Rotate").and_then(|o| o.as_i64()) {
                return ((r % 360) + 360) % 360;
            }
            cur = d.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
        } else {
            break;
        }
    }
    0
}

fn clone_subset(src: &Document, wanted: &[u32], en: bool) -> Result<Document, String> {
    if wanted.is_empty() {
        return Err(tr(en, "Žádné stránky neodpovídají výběru.", "No pages match the selection."));
    }
    let mut doc = src.clone();
    let total = doc.get_pages().len() as u32;
    let keep: std::collections::BTreeSet<u32> = wanted.iter().copied().collect();
    let del: Vec<u32> = (1..=total).filter(|n| !keep.contains(n)).collect();
    if !del.is_empty() {
        doc.delete_pages(&del);
    }
    doc.prune_objects();
    Ok(doc)
}

pub fn extract_odd_even(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber PDF soubor.", "Select a PDF file."))?;
    let src = open_pdf(path, &plan.password, en)?;
    check_cancel(cancel, en)?;
    let total = page_ids(&src).len() as u32;
    let chosen: Vec<u32> = (1..=total)
        .filter(|n| match plan.odd_even {
            OddEvenMode::Odd => n % 2 == 1,
            OddEvenMode::Even => n % 2 == 0,
        })
        .collect();
    if chosen.is_empty() {
        return Err(tr(en, "Dokument nemá žádné sudé stránky.", "Document has no even pages."));
    }
    let mut out_doc = clone_subset(&src, &chosen, en)?;
    let tag = if plan.odd_even == OddEvenMode::Odd { "liche" } else { "sude" };
    let file = save_doc(&mut out_doc, &format!("{}-{tag}", stem_of(path)), output)?;
    Ok(Out {
        files: vec![file],
        note: format!(
            "{} {} ({}/{total})",
            chosen.len(),
            tr(en, "stránek vytaženo", "pages extracted"),
            if plan.odd_even == OddEvenMode::Odd { tr(en, "liché", "odd") } else { tr(en, "sudé", "even") }
        ),
        ..Default::default()
    })
}

/// Computes left/right half crop boxes in user space taking page `/Rotate` into account.
pub fn spread_half_boxes(mb: [f64; 4], rot: i64, cut_pct: f64) -> ([f64; 4], [f64; 4]) {
    let frac = (cut_pct / 100.0).clamp(0.1, 0.9);
    let [x0, y0, x1, y1] = mb;
    let (w, h) = (x1 - x0, y1 - y0);
    match rot {
        90 => {
            // Visual left-to-right runs bottom-to-top in unrotated space.
            let fold = y0 + h * frac;
            ([x0, y0, x1, fold], [x0, fold, x1, y1])
        }
        270 => {
            // Visual left-to-right runs top-to-bottom in unrotated space.
            let fold = y1 - h * frac;
            ([x0, fold, x1, y1], [x0, y0, x1, fold])
        }
        180 => {
            let fold = x1 - w * frac;
            ([fold, y0, x1, y1], [x0, y0, fold, y1])
        }
        _ => {
            let fold = x0 + w * frac;
            ([x0, y0, fold, y1], [fold, y0, x1, y1])
        }
    }
}

pub fn split_spreads(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber PDF soubor.", "Select a PDF file."))?;
    let mut doc = open_pdf(path, &plan.password, en)?;
    check_cancel(cancel, en)?;

    let pages = page_ids(&doc);
    let cut = (plan.spread_cut_pct.clamp(10, 90)) as f64;
    let pages_root_id = doc
        .catalog()
        .and_then(|c| c.get(b"Pages"))
        .and_then(|o| o.as_reference())
        .map_err(|_| tr(en, "PDF nemá kořen stránek.", "PDF has no /Pages root."))?;

    let mut new_kids: Vec<Object> = Vec::new();
    let mut split_count = 0usize;

    for (_, pid) in &pages {
        check_cancel(cancel, en)?;
        let mb = media_box_of(&doc, *pid);
        let rot = rotate_of(&doc, *pid);
        let (vis_w, vis_h) = if matches!(rot, 90 | 270) {
            (mb[3] - mb[1], mb[2] - mb[0])
        } else {
            (mb[2] - mb[0], mb[3] - mb[1])
        };
        let is_wide = vis_w > vis_h;
        if plan.spread_which == SpreadWhich::AllPages || is_wide {
            split_count += 1;
            let (left_box, right_box) = spread_half_boxes(mb, rot, cut);
            let ordered = if plan.spread_order == SpreadOrder::RightThenLeft {
                [right_box, left_box]
            } else {
                [left_box, right_box]
            };
            let orig_dict = doc.get_dictionary(*pid).map_err(|e| e.to_string())?.clone();
            for (k, cb) in ordered.iter().enumerate() {
                let mut d = orig_dict.clone();
                d.set("Parent", Object::Reference(pages_root_id));
                d.set("CropBox", Object::Array(cb.iter().map(|&v| Object::Real(v)).collect()));
                if k == 0 {
                    doc.objects.insert(*pid, Object::Dictionary(d));
                    new_kids.push(Object::Reference(*pid));
                } else {
                    let dup_id = doc.add_object(Object::Dictionary(d));
                    new_kids.push(Object::Reference(dup_id));
                }
            }
        } else {
            new_kids.push(Object::Reference(*pid));
        }
    }
    if split_count == 0 {
        return Err(tr(
            en,
            "Žádná stránka není na šířku. Změň volbu na Všechny stránky.",
            "No landscape spreads found. Switch mode to All pages.",
        ));
    }
    let page_total = new_kids.len() as i64;
    if let Ok(root) = doc.get_dictionary_mut(pages_root_id) {
        root.set("Kids", Object::Array(new_kids));
        root.set("Count", Object::Integer(page_total));
    }
    let file = save_doc(&mut doc, &format!("{}-pulky", stem_of(path)), output)?;
    Ok(Out {
        files: vec![file],
        note: format!(
            "{} {} -> {page_total} {}",
            tr(en, "Rozděleno dvoustran:", "Spreads split:"),
            split_count,
            tr(en, "stránek (bez překreslování)", "pages (lossless CropBox)")
        ),
        ..Default::default()
    })
}

fn recompress_doc_images(src: &Document, max_dim: u32, quality: u8) -> (Document, usize) {
    let mut doc = src.clone();
    let ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
    let mut changed = 0usize;
    for id in ids {
        let Some(Object::Stream(stream)) = doc.objects.get(&id).cloned() else {
            continue;
        };
        if stream.dict.get(b"Subtype").and_then(|o| o.as_name()).ok() != Some(b"Image") {
            continue;
        }
        let w = stream.dict.get(b"Width").and_then(|o| o.as_i64()).unwrap_or(0) as u32;
        let h = stream.dict.get(b"Height").and_then(|o| o.as_i64()).unwrap_or(0) as u32;
        if w < 8 || h < 8 || (w as u64) * (h as u64) > 25_000_000 {
            continue;
        }
        let filter = stream.dict.get(b"Filter").ok().and_then(|f| match f {
            Object::Name(n) => Some(n.as_slice()),
            Object::Array(a) => a.last().and_then(|x| x.as_name().ok()),
            _ => None,
        });
        let img = if filter == Some(b"DCTDecode") {
            image::load_from_memory(&stream.content).ok()
        } else if let Ok(raw) = stream.decompressed_content() {
            let cs = stream.dict.get(b"ColorSpace").ok().and_then(|o| o.as_name().ok());
            match cs {
                Some(b"DeviceRGB") if raw.len() == (w as usize) * (h as usize) * 3 => {
                    image::RgbImage::from_raw(w, h, raw).map(DynamicImage::ImageRgb8)
                }
                Some(b"DeviceGray") if raw.len() == (w as usize) * (h as usize) => {
                    image::GrayImage::from_raw(w, h, raw).map(DynamicImage::ImageLuma8)
                }
                _ => None,
            }
        } else {
            None
        };
        let Some(img) = img else { continue };
        let scaled = if w > max_dim || h > max_dim {
            img.resize(max_dim, max_dim, FilterType::Triangle)
        } else {
            img
        };
        let rgb = scaled.to_rgb8();
        let mut buf = Vec::new();
        if JpegEncoder::new_with_quality(&mut buf, quality).encode_image(&rgb).is_ok()
            && buf.len() < stream.content.len()
        {
            let mut d = stream.dict.clone();
            d.set("Filter", Object::Name(b"DCTDecode".to_vec()));
            d.set("ColorSpace", Object::Name(b"DeviceRGB".to_vec()));
            d.set("BitsPerComponent", Object::Integer(8));
            d.set("Width", Object::Integer(rgb.width() as i64));
            d.set("Height", Object::Integer(rgb.height() as i64));
            d.set("Length", Object::Integer(buf.len() as i64));
            d.remove(b"DecodeParms");
            doc.objects.insert(id, Object::Stream(Stream::new(d, buf)));
            changed += 1;
        }
    }
    doc.compress();
    (doc, changed)
}

pub fn compress_to_size(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber PDF soubor.", "Select a PDF file."))?;
    let orig_bytes = fs::read(path).map_err(|e| e.to_string())?;
    let orig_len = orig_bytes.len();
    let target_bytes = (plan.target_kb.max(10) as usize).saturating_mul(1024);

    if orig_len <= target_bytes {
        return Ok(Out {
            note: format!(
                "{} ({} kB ≤ {} kB) — {}",
                tr(en, "Soubor už je menší než cíl", "File is already smaller than target"),
                (orig_len + 1023) / 1024,
                plan.target_kb,
                tr(en, "nebyl uložen větší soubor.", "nothing larger was saved.")
            ),
            ..Default::default()
        });
    }

    let src = open_pdf(path, &plan.password, en)?;
    check_cancel(cancel, en)?;

    let mut best_bytes: Option<(Vec<u8>, String)> = None;
    let try_candidate = |bytes: Vec<u8>, label: String, best: &mut Option<(Vec<u8>, String)>| {
        if bytes.len() < orig_len && best.as_ref().is_none_or(|(b, _)| bytes.len() < b.len()) {
            *best = Some((bytes, label));
        }
    };

    // Step 1: lossless compress + prune
    let mut lossless = src.clone();
    lossless.prune_objects();
    lossless.compress();
    if let Ok(b) = save_doc_bytes(&mut lossless) {
        try_candidate(b, tr(en, "bezztrátová komprese", "lossless compression"), &mut best_bytes);
    }

    // Step 2: progressive image downscale & JPEG quality ladder
    if best_bytes.as_ref().is_none_or(|(b, _)| b.len() > target_bytes) {
        let ladder: [(u32, u8); 7] = [
            (2200, 82),
            (1800, 72),
            (1400, 60),
            (1100, 50),
            (900, 42),
            (720, 35),
            (540, 28),
        ];
        for (dim, q) in ladder {
            check_cancel(cancel, en)?;
            let (cand, n) = recompress_doc_images(&src, dim, q);
            if n == 0 {
                break;
            }
            let mut c = cand;
            if let Ok(b) = save_doc_bytes(&mut c) {
                let lbl = format!("max {dim} px, q={q}");
                try_candidate(b, lbl, &mut best_bytes);
                if best_bytes.as_ref().is_some_and(|(b, _)| b.len() <= target_bytes) {
                    break;
                }
            }
        }
    }

    // Step 3: optional whole-page rasterize fallback
    if plan.allow_rasterize_pages && best_bytes.as_ref().is_none_or(|(b, _)| b.len() > target_bytes) {
        let pages = page_ids(&src);
        if pages.len() <= 80 {
            for (dpi, q) in [(110u32, 58u8), (85, 48), (65, 38)] {
                check_cancel(cancel, en)?;
                let mut rdoc = Document::with_version("1.5");
                let tree = rdoc.new_object_id();
                let mut kids = Vec::with_capacity(pages.len());
                for (pnum, pid) in &pages {
                    let img = render::render_page(path, &src, *pnum, dpi, cancel)?;
                    let rgb = DynamicImage::ImageRgba8(img).to_rgb8();
                    let mut jpeg = Vec::new();
                    JpegEncoder::new_with_quality(&mut jpeg, q).encode_image(&rgb).map_err(|e| e.to_string())?;
                    let mb = media_box_of(&src, *pid);
                    let (pw, ph) = ((mb[2] - mb[0]).max(1.0), (mb[3] - mb[1]).max(1.0));
                    let img_id = rdoc.add_object(Stream::new(
                        dictionary! {
                            "Type" => "XObject",
                            "Subtype" => "Image",
                            "Width" => rgb.width() as i64,
                            "Height" => rgb.height() as i64,
                            "ColorSpace" => "DeviceRGB",
                            "BitsPerComponent" => 8,
                            "Filter" => "DCTDecode",
                            "Length" => jpeg.len() as i64,
                        },
                        jpeg,
                    ));
                    let cs = format!("q {pw:.2} 0 0 {ph:.2} 0 0 cm /Im0 Do Q").into_bytes();
                    let cid = rdoc.add_object(Stream::new(dictionary! {}, cs));
                    let page_id = rdoc.add_object(dictionary! {
                        "Type" => "Page",
                        "Parent" => tree,
                        "MediaBox" => vec![0.into(), 0.into(), Object::Real(pw), Object::Real(ph)],
                        "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => img_id } },
                        "Contents" => cid,
                    });
                    kids.push(page_id.into());
                }
                let count = kids.len() as i64;
                rdoc.objects.insert(tree, dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }.into());
                let cat = rdoc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
                rdoc.trailer.set("Root", cat);
                rdoc.compress();
                if let Ok(b) = save_doc_bytes(&mut rdoc) {
                    try_candidate(b, format!("{dpi} DPI raster, q={q}"), &mut best_bytes);
                    if best_bytes.as_ref().is_some_and(|(b, _)| b.len() <= target_bytes) {
                        break;
                    }
                }
            }
        }
    }

    match best_bytes {
        Some((bytes, step)) => {
            let final_len = bytes.len();
            let file = publish_bytes(&bytes, &format!("{}-mens", stem_of(path)), "pdf", output)?;
            let fits = final_len <= target_bytes;
            let warn = if fits {
                None
            } else {
                Some(tr(
                    en,
                    "Cílové velikosti nešlo dosáhnout bez překročení kvality. Uložen nejmenší možný soubor menší než původní.",
                    "Could not reach target size with these settings. Saved the smallest file still smaller than the original.",
                ))
            };
            Ok(Out {
                files: vec![file],
                note: format!(
                    "{} kB -> {} kB ({step})",
                    (orig_len + 1023) / 1024,
                    (final_len + 1023) / 1024
                ),
                warning: warn,
                ..Default::default()
            })
        }
        None => Ok(Out {
            note: tr(
                en,
                "Soubor nešlo zmenšit — originál je už úsporný. Nebyl uložen větší soubor.",
                "File could not be made smaller — original is already compact. No larger file was saved.",
            ),
            warning: Some(tr(
                en,
                "Pokud PDF obsahuje velké vektorové prvky nebo skeny, zapni volbu převodu stránek na obrázky.",
                "If the PDF holds heavy pages or scans, enable page rasterization fallback.",
            )),
            ..Default::default()
        }),
    }
}

fn parse_csv_rows(text: &str, delim: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    cell.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                cell.push(ch);
            }
        } else if ch == '"' && cell.is_empty() {
            in_quotes = true;
        } else if ch == delim {
            row.push(std::mem::take(&mut cell));
        } else if ch == '\n' {
            row.push(std::mem::take(&mut cell));
            if row.iter().any(|c| !c.is_empty()) {
                rows.push(std::mem::take(&mut row));
            } else {
                row.clear();
            }
        } else if ch != '\r' {
            cell.push(ch);
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

/// Renders a clean paginated PDF table with full Czech diacritics via vector glyph outlines.
pub fn csv_to_pdf(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let (raw, stem) = if !plan.csv_text.trim().is_empty() {
        (plan.csv_text.clone(), "tabulka".to_owned())
    } else if let Some(p) = plan.files.first() {
        let bytes = fs::read(p).map_err(|e| e.to_string())?;
        let text = match String::from_utf8(bytes) {
            Ok(s) => s,
            Err(e) => encoding_rs::WINDOWS_1250.decode(e.as_bytes()).0.into_owned(),
        };
        (text, stem_of(p))
    } else {
        return Err(tr(en, "Vlož CSV text nebo vyber soubor CSV.", "Paste CSV text or select a CSV file."));
    };
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    let rows = parse_csv_rows(raw, plan.csv_delimiter);
    if rows.is_empty() {
        return Err(tr(en, "CSV neobsahuje žádné řádky.", "CSV contains no rows."));
    }
    let font = crate::pdf_edit::font().map_err(|e| e.to_string())?;
    let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(1).clamp(1, 32);
    let (page_w, page_h) = if plan.csv_landscape { (841.89_f32, 595.28_f32) } else { (595.28_f32, 841.89_f32) };
    let margin = 32.0_f32;
    let usable_w = page_w - 2.0 * margin;
    let col_w = usable_w / ncols as f32;
    let font_size = (9.5_f32).min((col_w / 10.0).max(5.5));
    let row_h = font_size + 7.5;
    let title_h = if plan.csv_title.trim().is_empty() { 0.0 } else { 22.0 };
    let max_rows_per_page = (((page_h - 2.0 * margin - title_h - 14.0) / row_h).floor() as usize).max(2);

    let header = &rows[0];
    let data_rows = &rows[1..];
    let body_per_page = (max_rows_per_page - 1).max(1);
    let chunks: Vec<&[Vec<String>]> = if data_rows.is_empty() {
        vec![&[]]
    } else {
        data_rows.chunks(body_per_page).collect()
    };

    let mut doc = Document::with_version("1.5");
    let tree = doc.new_object_id();
    let mut kids = Vec::new();
    let total_pages = chunks.len();

    let clip_cell = |text: &str, max_w: f32, fs: f32| -> String {
        let mut s = String::new();
        for ch in text.chars() {
            s.push(ch);
            if s.chars().count() > 1 && crate::pdf_edit::shapes(&font, &s).1 * fs > max_w {
                s.pop();
                if !s.is_empty() {
                    s.pop();
                    s.push('…');
                }
                break;
            }
        }
        s
    };

    for (pidx, chunk) in chunks.iter().enumerate() {
        check_cancel(cancel, en)?;
        let mut ops = String::new();
        let mut y_top = page_h - margin;
        if !plan.csv_title.trim().is_empty() {
            let (sh, _) = crate::pdf_edit::shapes(&font, plan.csv_title.trim());
            ops.push_str(&format!("0.1 0.12 0.16 rg q 13 0 0 13 {margin:.2} {:.2} cm {sh} Q\n", y_top - 13.0));
            y_top -= title_h;
        }
        let draw_row = |ops: &mut String, r: &[String], y_t: f32, is_header: bool, stripe: bool| {
            if is_header {
                ops.push_str(&format!("0.16 0.22 0.30 rg {margin:.2} {:.2} {usable_w:.2} {row_h:.2} re f\n", y_t - row_h));
            } else if stripe {
                ops.push_str(&format!("0.95 0.96 0.98 rg {margin:.2} {:.2} {usable_w:.2} {row_h:.2} re f\n", y_t - row_h));
            }
            ops.push_str(&format!("0.80 0.82 0.86 RG 0.4 w {margin:.2} {:.2} {usable_w:.2} {row_h:.2} re S\n", y_t - row_h));
            let text_col = if is_header { "1 1 1 rg" } else { "0.10 0.12 0.16 rg" };
            for c in 0..ncols {
                let x = margin + c as f32 * col_w;
                if c > 0 {
                    ops.push_str(&format!("{x:.2} {:.2} m {x:.2} {y_t:.2} l S\n", y_t - row_h));
                }
                if let Some(val) = r.get(c) {
                    let fitted = clip_cell(val, col_w - 6.0, font_size);
                    if !fitted.is_empty() {
                        let (sh, _) = crate::pdf_edit::shapes(&font, &fitted);
                        ops.push_str(&format!("{text_col} q {font_size:.2} 0 0 {font_size:.2} {:.2} {:.2} cm {sh} Q\n", x + 3.0, y_t - row_h + 4.5));
                    }
                }
            }
        };
        draw_row(&mut ops, header, y_top, true, false);
        y_top -= row_h;
        for (ri, row) in chunk.iter().enumerate() {
            draw_row(&mut ops, row, y_top, false, ri % 2 == 1);
            y_top -= row_h;
        }
        let footer = format!("{} / {}", pidx + 1, total_pages);
        let (fsh, fw) = crate::pdf_edit::shapes(&font, &footer);
        ops.push_str(&format!("0.45 0.48 0.54 rg q 8 0 0 8 {:.2} {:.2} cm {fsh} Q\n", page_w - margin - fw * 8.0, margin - 14.0));

        let cid = doc.add_object(Stream::new(dictionary! {}, ops.into_bytes()));
        let pid = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => tree,
            "MediaBox" => vec![0.into(), 0.into(), Object::Real(page_w as f64), Object::Real(page_h as f64)],
            "Contents" => cid,
        });
        kids.push(pid.into());
    }
    let count = kids.len() as i64;
    doc.objects.insert(tree, dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }.into());
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    doc.trailer.set("Root", cat);
    doc.compress();
    let file = save_doc(&mut doc, &stem, output)?;
    Ok(Out {
        files: vec![file],
        note: format!("{} {} ({ncols} {}, {total_pages} {})", rows.len(), tr(en, "řádků", "rows"), tr(en, "sl.", "cols"), tr(en, "str.", "pages")),
        ..Default::default()
    })
}

const PDF_PADDING: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41,
    0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08,
    0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80,
    0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
];

fn rc4(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut s: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut j = 0usize;
    for i in 0..256 {
        j = (j + s[i] as usize + key[i % key.len()] as usize) & 0xff;
        s.swap(i, j);
    }
    let (mut i, mut j) = (0usize, 0usize);
    let mut out = Vec::with_capacity(data.len());
    for &b in data {
        i = (i + 1) & 0xff;
        j = (j + s[i] as usize) & 0xff;
        s.swap(i, j);
        out.push(b ^ s[(s[i] as usize + s[j] as usize) & 0xff]);
    }
    out
}

fn pad_pdf_password(pw: &str) -> [u8; 32] {
    let mut out = PDF_PADDING;
    let raw = encoding_rs::WINDOWS_1252.encode(pw).0;
    let n = raw.len().min(32);
    out[..n].copy_from_slice(&raw[..n]);
    if n < 32 {
        out[n..].copy_from_slice(&PDF_PADDING[..32 - n]);
    }
    out
}

/// Applies PDF Standard Security Handler V=2, R=3 (RC4-128) with empty user password
/// and requested `/P` permission bits. Always warns that this is only a reader request.
pub fn restrict_permissions(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber PDF soubor.", "Select a PDF file."))?;
    let mut doc = open_pdf(path, &plan.password, en)?;
    check_cancel(cancel, en)?;

    // Build permission flags per PDF 1.7 Table 22 (bits 1-2 = 0, bits 7-8 = 1, 13..=32 = 1).
    let mut p_bits: u32 = 0xFFFF_F0C0;
    if plan.perm_allow_print {
        p_bits |= (1 << 2) | (1 << 11); // print + high-quality print
    }
    if plan.perm_allow_modify {
        p_bits |= (1 << 3) | (1 << 10); // modify + assemble
    }
    if plan.perm_allow_copy {
        p_bits |= (1 << 4) | (1 << 9); // copy + accessibility extract
    }
    if plan.perm_allow_annotate {
        p_bits |= (1 << 5) | (1 << 8); // annotations + fill forms
    }
    let p_signed = p_bits as i32;

    let owner_pw = if plan.perm_owner_password.is_empty() {
        uuid::Uuid::new_v4().to_string()
    } else {
        plan.perm_owner_password.clone()
    };
    let user_pad = pad_pdf_password("");
    let owner_pad = pad_pdf_password(&owner_pw);

    // Algorithm 3: Compute /O
    let mut h = Md5::digest(owner_pad);
    for _ in 0..50 {
        h = Md5::digest(h);
    }
    let mut o_val = rc4(&h[..16], &user_pad);
    for iter in 1u8..=19 {
        let mut tmp_key = [0u8; 16];
        for (i, &b) in h[..16].iter().enumerate() {
            tmp_key[i] = b ^ iter;
        }
        o_val = rc4(&tmp_key, &o_val);
    }

    // Ensure document /ID exists.
    let doc_id_bytes: Vec<u8> = doc
        .trailer
        .get(b"ID")
        .ok()
        .and_then(|o| o.as_array().ok())
        .and_then(|a| a.first())
        .and_then(|o| o.as_str().ok())
        .map(|s| s.to_vec())
        .unwrap_or_else(|| uuid::Uuid::new_v4().as_bytes().to_vec());
    doc.trailer.set(
        "ID",
        Object::Array(vec![
            Object::String(doc_id_bytes.clone(), StringFormat::Hexadecimal),
            Object::String(doc_id_bytes.clone(), StringFormat::Hexadecimal),
        ]),
    );

    // Algorithm 2: Compute encryption key (128-bit)
    let mut md = Md5::new();
    md.update(user_pad);
    md.update(&o_val);
    md.update(p_bits.to_le_bytes());
    md.update(&doc_id_bytes);
    let mut key = md.finalize();
    for _ in 0..50 {
        key = Md5::digest(&key[..16]);
    }
    let enc_key = key[..16].to_vec();

    // Algorithm 5: Compute /U
    let mut u_md = Md5::new();
    u_md.update(PDF_PADDING);
    u_md.update(&doc_id_bytes);
    let mut u_val = rc4(&enc_key, &u_md.finalize());
    for iter in 1u8..=19 {
        let mut tmp_key = [0u8; 16];
        for (i, &b) in enc_key.iter().enumerate() {
            tmp_key[i] = b ^ iter;
        }
        u_val = rc4(&tmp_key, &u_val);
    }
    u_val.resize(32, 0);

    // Encrypt every indirect object's strings and stream bytes (skip /Encrypt itself).
    let enc_dict: Dictionary = dictionary! {
        "Filter" => "Standard",
        "V" => 2,
        "R" => 3,
        "Length" => 128,
        "P" => p_signed as i64,
        "O" => Object::String(o_val, StringFormat::Hexadecimal),
        "U" => Object::String(u_val, StringFormat::Hexadecimal),
    };
    let enc_id = doc.add_object(Object::Dictionary(enc_dict));

    fn obj_key(base_key: &[u8], id: ObjectId) -> Vec<u8> {
        let mut m = Md5::new();
        m.update(base_key);
        m.update((id.0).to_le_bytes()[..3].iter().copied().collect::<Vec<_>>());
        m.update((id.1).to_le_bytes()[..2].iter().copied().collect::<Vec<_>>());
        let d = m.finalize();
        d[..(base_key.len() + 5).min(16)].to_vec()
    }
    fn encrypt_object(obj: &mut Object, key: &[u8]) {
        match obj {
            Object::String(bytes, _) => *bytes = rc4(key, bytes),
            Object::Array(items) => {
                for item in items {
                    encrypt_object(item, key);
                }
            }
            Object::Dictionary(d) => {
                for (_, v) in d.iter_mut() {
                    encrypt_object(v, key);
                }
            }
            Object::Stream(s) => {
                for (_, v) in s.dict.iter_mut() {
                    encrypt_object(v, key);
                }
                s.content = rc4(key, &s.content);
            }
            _ => {}
        }
    }

    let ids: Vec<ObjectId> = doc.objects.keys().copied().filter(|id| *id != enc_id).collect();
    for id in ids {
        let k = obj_key(&enc_key, id);
        if let Some(o) = doc.objects.get_mut(&id) {
            encrypt_object(o, &k);
        }
    }
    doc.trailer.set("Encrypt", Object::Reference(enc_id));

    let file = save_doc(&mut doc, &format!("{}-opravneni", stem_of(path)), output)?;
    let _ = choose_pages;
    Ok(Out {
        files: vec![file],
        note: format!(
            "PDF /P={p_signed} | {}: {} | {}: {} | {}: {} | {}: {}",
            tr(en, "tisk", "print"), plan.perm_allow_print,
            tr(en, "kopie", "copy"), plan.perm_allow_copy,
            tr(en, "úpravy", "modify"), plan.perm_allow_modify,
            tr(en, "komentáře", "annotate"), plan.perm_allow_annotate,
        ),
        warning: Some(tr(
            en,
            "POZOR: Omezení tisku, kopírování a úprav v PDF je pouze PROSBA na čtečku, NE skutečné zabezpečení! Kdokoli s běžným nástrojem nebo snímkem obrazovky je dokáže obejít.",
            "WARNING: PDF print, copy and edit restrictions are only a POLITE REQUEST to the viewer, NOT real security! Anyone can strip them or take a screenshot.",
        )),
        ..Default::default()
    })
}
