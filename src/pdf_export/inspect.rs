//! PDF structure inspector and quick PDF/UA accessibility checker.
//! Strictly offline and read-only; never executes embedded JavaScript.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Out, Plan, tr};
use crate::pdf_plus::{check_cancel, decode_pdf_string, open_pdf, outline, page_ids};
use lopdf::{Document, Object, ObjectId, content::Content};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    sync::atomic::AtomicBool,
};

fn count_revisions(raw: &[u8]) -> usize {
    raw.windows(5).filter(|w| *w == b"%%EOF").count()
}

fn read_header_version(raw: &[u8]) -> String {
    if raw.len() >= 8 && &raw[..5] == b"%PDF-" {
        let end = raw[5..raw.len().min(12)].iter().position(|b| !b.is_ascii_digit() && *b != b'.').unwrap_or(raw.len().min(12) - 5);
        return String::from_utf8_lossy(&raw[5..5 + end]).into_owned();
    }
    "?".into()
}

fn get_res_dict<'a>(doc: &'a Document, page_id: ObjectId, key: &[u8]) -> Option<lopdf::Dictionary> {
    let res = doc.get_page_resources(page_id).ok()?.0?;
    match res.get(key).ok()? {
        Object::Dictionary(d) => Some(d.clone()),
        Object::Reference(id) => doc.get_dictionary(*id).ok().cloned(),
        _ => None,
    }
}

fn has_doc_javascript(doc: &Document) -> bool {
    let Ok(cat) = doc.catalog() else { return false };
    if cat.get(b"OpenAction").ok().is_some_and(|o| match o {
        Object::Dictionary(d) => d.get(b"S").and_then(|s| s.as_name()).ok() == Some(b"JavaScript"),
        Object::Reference(id) => doc.get_dictionary(*id).ok().and_then(|d| d.get(b"S").and_then(|s| s.as_name()).ok()) == Some(b"JavaScript"),
        _ => false,
    }) {
        return true;
    }
    let names = match cat.get(b"Names").ok() {
        Some(Object::Dictionary(d)) => Some(d.clone()),
        Some(Object::Reference(id)) => doc.get_dictionary(*id).ok().cloned(),
        _ => None,
    };
    if names.is_some_and(|n| n.has(b"JavaScript")) {
        return true;
    }
    doc.objects.values().any(|o| match o {
        Object::Dictionary(d) => d.get(b"S").and_then(|s| s.as_name()).ok() == Some(b"JavaScript"),
        _ => false,
    })
}

fn attachment_names(doc: &Document) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(cat) = doc.catalog() else { return out };
    let names = match cat.get(b"Names").ok() {
        Some(Object::Dictionary(d)) => d.clone(),
        Some(Object::Reference(id)) => match doc.get_dictionary(*id) {
            Ok(d) => d.clone(),
            Err(_) => return out,
        },
        _ => return out,
    };
    let ef = match names.get(b"EmbeddedFiles").ok() {
        Some(Object::Dictionary(d)) => d.clone(),
        Some(Object::Reference(id)) => match doc.get_dictionary(*id) {
            Ok(d) => d.clone(),
            Err(_) => return out,
        },
        _ => return out,
    };
    if let Ok(arr) = ef.get(b"Names").and_then(|o| o.as_array()) {
        for pair in arr.chunks(2) {
            if let Some(Object::String(b, _)) = pair.first() {
                out.push(decode_pdf_string(b));
            }
        }
    }
    out
}

fn xmp_metadata_text(doc: &Document) -> Option<String> {
    let cat = doc.catalog().ok()?;
    let id = cat.get(b"Metadata").ok()?.as_reference().ok()?;
    let s = doc.get_object(id).ok()?.as_stream().ok()?;
    let bytes = s.decompressed_content().unwrap_or_else(|_| s.content.clone());
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn collect_fonts_and_images(doc: &Document) -> (BTreeMap<String, (String, bool)>, BTreeSet<String>, usize) {
    let mut fonts: BTreeMap<String, (String, bool)> = BTreeMap::new();
    let mut colorspaces: BTreeSet<String> = BTreeSet::new();
    let mut image_count = 0usize;
    let mut seen_imgs = BTreeSet::new();

    for (_, pid) in page_ids(doc) {
        if let Some(fdict) = get_res_dict(doc, pid, b"Font") {
            for (_, val) in fdict.iter() {
                let fd = match val {
                    Object::Dictionary(d) => Some(d.clone()),
                    Object::Reference(id) => doc.get_dictionary(*id).ok().cloned(),
                    _ => None,
                };
                let Some(fd) = fd else { continue };
                let base = fd.get(b"BaseFont").and_then(|o| o.as_name()).map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_else(|_| "?".into());
                let subtype = fd.get(b"Subtype").and_then(|o| o.as_name()).map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_else(|_| "?".into());
                let embedded = if subtype == "Type0" {
                    fd.get(b"DescendantFonts").and_then(|o| o.as_array()).ok().and_then(|a| a.first()).and_then(|o| o.as_reference().ok()).and_then(|id| doc.get_dictionary(id).ok()).and_then(|d| d.get(b"FontDescriptor").ok()).and_then(|o| o.as_reference().ok()).and_then(|id| doc.get_dictionary(id).ok()).is_some_and(|dd| dd.has(b"FontFile") || dd.has(b"FontFile2") || dd.has(b"FontFile3"))
                } else {
                    match fd.get(b"FontDescriptor").ok() {
                        Some(Object::Dictionary(dd)) => dd.has(b"FontFile") || dd.has(b"FontFile2") || dd.has(b"FontFile3"),
                        Some(Object::Reference(id)) => doc.get_dictionary(*id).is_ok_and(|dd| dd.has(b"FontFile") || dd.has(b"FontFile2") || dd.has(b"FontFile3")),
                        _ => false,
                    }
                };
                fonts.entry(base).or_insert((subtype, embedded));
            }
        }
        if let Some(xdict) = get_res_dict(doc, pid, b"XObject") {
            for (_, val) in xdict.iter() {
                let Ok(id) = val.as_reference() else { continue };
                if !seen_imgs.insert(id) {
                    continue;
                }
                let Ok(stream) = doc.get_object(id).and_then(|o| o.as_stream()) else { continue };
                if stream.dict.get(b"Subtype").and_then(|o| o.as_name()).ok() != Some(b"Image") {
                    continue;
                }
                image_count += 1;
                let cs = match stream.dict.get(b"ColorSpace").ok() {
                    Some(Object::Name(n)) => String::from_utf8_lossy(n).into_owned(),
                    Some(Object::Array(a)) => a.first().and_then(|o| o.as_name().ok()).map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_else(|| "Array".into()),
                    _ => "?".into(),
                };
                colorspaces.insert(cs);
            }
        }
    }
    (fonts, colorspaces, image_count)
}

pub fn structure_report(plan: &Plan, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber PDF soubor.", "Select a PDF file."))?;
    let raw = fs::read(path).map_err(|e| e.to_string())?;
    check_cancel(cancel, en)?;

    let version = read_header_version(&raw);
    let revisions = count_revisions(&raw);
    let linearized = raw[..raw.len().min(2048)].windows(b"/Linearized".len()).any(|w| w == b"/Linearized");

    let doc = match open_pdf(path, &plan.password, en) {
        Ok(d) => d,
        Err(e) => {
            let text = format!(
                "{}: PDF {version}\n{}: {} B\n{}: {revisions}\n{}: {linearized}\n{}: {e}",
                tr(en, "Hlavička", "Header"),
                tr(en, "Velikost", "Size"),
                raw.len(),
                tr(en, "Revize (%%EOF)", "Revisions (%%EOF)"),
                tr(en, "Linearizováno", "Linearized"),
                tr(en, "Obsah nelze přečíst", "Body unreadable"),
            );
            return Ok(Out { text, note: format!("PDF {version} ({})", tr(en, "šifrované/poškozené", "encrypted/damaged")), ..Default::default() });
        }
    };

    let pages = page_ids(&doc);
    let mut size_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut annot_count = 0usize;
    for (_, pid) in &pages {
        if let Ok(d) = doc.get_dictionary(*pid) {
            if let Ok(arr) = d.get(b"MediaBox").and_then(|o| o.as_array()) && arr.len() == 4 {
                let nums: Vec<f64> = arr.iter().filter_map(|o| match o { Object::Integer(i) => Some(*i as f64), Object::Real(r) => Some(*r), _ => None }).collect();
                if nums.len() == 4 {
                    let key = format!("{:.0}×{:.0} pt", (nums[2] - nums[0]).abs(), (nums[3] - nums[1]).abs());
                    *size_counts.entry(key).or_insert(0) += 1;
                }
            }
            if let Ok(arr) = d.get(b"Annots").and_then(|o| o.as_array()) {
                annot_count += arr.len();
            }
        }
    }

    let (fonts, colorspaces, image_count) = collect_fonts_and_images(&doc);
    let missing_fonts = fonts.values().filter(|(_, e)| !e).count();
    let attachments = attachment_names(&doc);
    let bookmarks = outline::read_bookmarks(&doc);
    let has_js = has_doc_javascript(&doc);
    let cat = doc.catalog().ok();
    let has_acroform = cat.is_some_and(|c| c.has(b"AcroForm"));
    let tagged = cat.is_some_and(|c| c.has(b"StructTreeRoot"));
    let lang = cat.and_then(|c| c.get(b"Lang").ok()).and_then(|o| match o { Object::String(b, _) => Some(decode_pdf_string(b)), _ => None }).unwrap_or_default();
    let encrypted = doc.trailer.has(b"Encrypt");
    let xmp = xmp_metadata_text(&doc).unwrap_or_default();
    let mut claims = Vec::new();
    if xmp.contains("pdfaid:part") { claims.push("PDF/A"); }
    if xmp.contains("pdfxid:GTS_PDFXVersion") || xmp.contains("GTS_PDFXVersion") { claims.push("PDF/X"); }
    if xmp.contains("pdfuaid:part") { claims.push("PDF/UA"); }

    let mut lines = vec![
        format!("=== {} ===", tr(en, "Struktura PDF", "PDF Structure")),
        format!("{}: PDF {version} | {}: {} B | {}: {revisions}", tr(en, "Verze", "Version"), tr(en, "Velikost", "Size"), raw.len(), tr(en, "Revizí", "Revisions")),
        format!("{}: {} | {}: {}", tr(en, "Linearizováno", "Linearized"), linearized, tr(en, "Šifrováno", "Encrypted"), encrypted),
        format!("{}: {} | {}: {}", tr(en, "Stránek", "Pages"), pages.len(), tr(en, "Rozměry", "Sizes"), size_counts.iter().map(|(k, v)| format!("{k} ({v}×)")).collect::<Vec<_>>().join(", ")),
        format!("{}: {} ({} {})", tr(en, "Písma", "Fonts"), fonts.len(), missing_fonts, tr(en, "nevložených", "not embedded")),
    ];
    for (name, (sub, emb)) in &fonts {
        lines.push(format!("  - {name} [{sub}] {}", if *emb { tr(en, "vložené", "embedded") } else { tr(en, "NEVLOŽENÉ", "NOT embedded") }));
    }
    lines.push(format!("{}: {image_count} | {}: {}", tr(en, "Obrázků", "Images"), tr(en, "Barevné prostory", "Color spaces"), if colorspaces.is_empty() { "-".into() } else { colorspaces.into_iter().collect::<Vec<_>>().join(", ") }));
    lines.push(format!("{}: {} | {}: {} | {}: {}", tr(en, "Záložky", "Bookmarks"), bookmarks.len(), tr(en, "Anotace", "Annotations"), annot_count, tr(en, "Formulář AcroForm", "AcroForm"), has_acroform));
    lines.push(format!("{}: {} | JavaScript: {}", tr(en, "Přílohy", "Attachments"), if attachments.is_empty() { "0".into() } else { attachments.join(", ") }, if has_js { tr(en, "ANO (nikdy se nespouští)", "YES (never executed)") } else { tr(en, "ne", "no") }));
    lines.push(format!("{}: {} | {}: {} | {}: {}", tr(en, "Tagované (StructTreeRoot)", "Tagged (StructTreeRoot)"), tagged, tr(en, "Jazyk (/Lang)", "Language (/Lang)"), if lang.is_empty() { "-" } else { &lang }, tr(en, "Standardy v XMP", "XMP claims"), if claims.is_empty() { "-".into() } else { claims.join(", ") }));

    Ok(Out {
        text: lines.join("\n"),
        note: format!("PDF {version}, {} {}", pages.len(), tr(en, "str.", "pages")),
        warning: if has_js {
            Some(tr(en, "PDF obsahuje JavaScript. Tento nástroj skripty nikdy nespouští.", "This PDF contains JavaScript. Scripts are never executed here."))
        } else if revisions > 1 {
            Some(tr(en, "Soubor má více revizí (inkrementálních uložení) — může obsahovat zbytky starších verzí.", "Multiple revisions detected — earlier replaced content may still exist inside the file."))
        } else {
            None
        },
        ..Default::default()
    })
}

fn walk_struct_tree(doc: &Document, node_id: ObjectId, visited: &mut BTreeSet<ObjectId>, figs_no_alt: &mut usize, figs_total: &mut usize, tables_total: &mut usize, th_total: &mut usize, headings: &mut Vec<u8>) {
    if visited.len() > 20_000 || !visited.insert(node_id) {
        return;
    }
    let Ok(d) = doc.get_dictionary(node_id) else { return };
    if let Ok(s) = d.get(b"S").and_then(|o| o.as_name()) {
        if s == b"Figure" {
            *figs_total += 1;
            let has_alt = d.get(b"Alt").ok().and_then(|o| match o {
                Object::String(b, _) => {
                    let t = decode_pdf_string(b);
                    if t.trim().is_empty() { None } else { Some(t) }
                }
                _ => None,
            }).is_some();
            if !has_alt {
                *figs_no_alt += 1;
            }
        } else if s == b"Table" {
            *tables_total += 1;
        } else if s == b"TH" {
            *th_total += 1;
        } else if s.len() == 2 && s[0] == b'H' && (b'1'..=b'6').contains(&s[1]) {
            headings.push(s[1] - b'0');
        }
    }
    match d.get(b"K").ok() {
        Some(Object::Reference(child)) => walk_struct_tree(doc, *child, visited, figs_no_alt, figs_total, tables_total, th_total, headings),
        Some(Object::Array(items)) => {
            for it in items {
                if let Ok(child) = it.as_reference() {
                    walk_struct_tree(doc, child, visited, figs_no_alt, figs_total, tables_total, th_total, headings);
                }
            }
        }
        _ => {}
    }
}

pub fn accessibility_report(plan: &Plan, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber PDF soubor.", "Select a PDF file."))?;
    let doc = open_pdf(path, &plan.password, en)?;
    check_cancel(cancel, en)?;

    let cat = doc.catalog().map_err(|_| tr(en, "PDF nemá katalog.", "PDF has no catalog."))?;
    let mark_info_tagged = cat
        .get(b"MarkInfo")
        .ok()
        .and_then(|o| match o { Object::Dictionary(d) => Some(d), Object::Reference(id) => doc.get_dictionary(*id).ok(), _ => None })
        .and_then(|d| d.get(b"Marked").ok())
        .and_then(|o| o.as_bool().ok())
        .unwrap_or(false);
    let struct_root_id = cat.get(b"StructTreeRoot").ok().and_then(|o| o.as_reference().ok());
    let lang = cat
        .get(b"Lang")
        .ok()
        .and_then(|o| match o { Object::String(b, _) => Some(decode_pdf_string(b)), _ => None })
        .unwrap_or_default();
    let title = doc
        .trailer
        .get(b"Info")
        .ok()
        .and_then(|o| o.as_reference().ok())
        .and_then(|id| doc.get_dictionary(id).ok())
        .and_then(|d| d.get(b"Title").ok())
        .and_then(|o| match o { Object::String(b, _) => Some(decode_pdf_string(b)), _ => None })
        .unwrap_or_default();
    let display_doc_title = cat
        .get(b"ViewerPreferences")
        .ok()
        .and_then(|o| match o { Object::Dictionary(d) => Some(d), Object::Reference(id) => doc.get_dictionary(*id).ok(), _ => None })
        .and_then(|d| d.get(b"DisplayDocTitle").ok())
        .and_then(|o| o.as_bool().ok())
        .unwrap_or(false);

    let mut visited = BTreeSet::new();
    let (mut figs_no_alt, mut figs_total, mut tables_total, mut th_total) = (0, 0, 0, 0);
    let mut headings = Vec::new();
    if let Some(root) = struct_root_id {
        walk_struct_tree(&doc, root, &mut visited, &mut figs_no_alt, &mut figs_total, &mut tables_total, &mut th_total, &mut headings);
    }

    let pages = page_ids(&doc);
    let mut tabs_missing = 0usize;
    let mut untagged_pages = 0usize;
    for (_, pid) in &pages {
        if let Ok(d) = doc.get_dictionary(*pid) {
            if d.get(b"Tabs").and_then(|o| o.as_name()).ok() != Some(b"S") {
                tabs_missing += 1;
            }
        }
        let raw = doc.get_page_content(*pid);
        if let Ok(c) = Content::decode(&raw) {
            let mut depth = 0i32;
            let mut saw_untagged = false;
            for op in &c.operations {
                match op.operator.as_str() {
                    "BMC" | "BDC" => depth += 1,
                    "EMC" => depth = (depth - 1).max(0),
                    "Tj" | "TJ" | "Do" if depth == 0 => saw_untagged = true,
                    _ => {}
                }
            }
            if saw_untagged {
                untagged_pages += 1;
            }
        }
    }

    let (fonts, _, _) = collect_fonts_and_images(&doc);
    let unembedded = fonts.values().filter(|(_, e)| !e).count();
    let bookmarks = outline::read_bookmarks(&doc);
    let heading_skip = headings.windows(2).any(|w| w[1] > w[0] + 1);

    let pass = tr(en, "PROŠLO", "PASS");
    let fail = tr(en, "CHYBA", "FAIL");
    let unk = tr(en, "NELZE URČIT", "CANNOT TELL");
    let mut lines = vec![format!("=== {} ===", tr(en, "Rychlá kontrola přístupnosti PDF", "PDF Accessibility Quick Check"))];
    lines.push(format!("[{}] {}", if mark_info_tagged && struct_root_id.is_some() { &pass } else { &fail }, tr(en, "Tagované PDF (MarkInfo + StructTreeRoot)", "Tagged PDF (MarkInfo + StructTreeRoot)")));
    lines.push(format!("[{}] {} ({})", if !lang.trim().is_empty() { &pass } else { &fail }, tr(en, "Jazyk dokumentu (/Lang)", "Document language (/Lang)"), if lang.is_empty() { "-" } else { &lang }));
    lines.push(format!("[{}] {} ({})", if !title.trim().is_empty() { &pass } else { &fail }, tr(en, "Název dokumentu (/Title)", "Document title (/Title)"), if title.is_empty() { "-" } else { &title }));
    lines.push(format!("[{}] {}", if display_doc_title { &pass } else { &fail }, tr(en, "Zobrazovat název v liště (DisplayDocTitle)", "DisplayDocTitle viewer preference")));
    lines.push(format!("[{}] {} ({figs_no_alt}/{figs_total})", if struct_root_id.is_none() { &unk } else if figs_no_alt == 0 { &pass } else { &fail }, tr(en, "Alternativní text u obrázků (chybějící/celkem)", "Figure alt text (missing/total)")));
    lines.push(format!("[{}] {} ({tables_total} tab., {th_total} TH)", if struct_root_id.is_none() || tables_total == 0 { &unk } else if th_total > 0 { &pass } else { &fail }, tr(en, "Záhlaví tabulek (TH)", "Table header cells (TH)")));
    lines.push(format!("[{}] {} ({headings:?})", if headings.is_empty() { &unk } else if !heading_skip { &pass } else { &fail }, tr(en, "Posloupnost úrovní nadpisů", "Heading level hierarchy")));
    lines.push(format!("[{}] {} ({untagged_pages}/{})", if untagged_pages == 0 { &pass } else { &fail }, tr(en, "Stránky s netagovaným obsahem", "Pages with untagged content"), pages.len()));
    lines.push(format!("[{}] {} ({tabs_missing}/{})", if tabs_missing == 0 { &pass } else { &fail }, tr(en, "Pořadí tabulátoru bez /Tabs /S", "Pages missing /Tabs /S"), pages.len()));
    lines.push(format!("[{}] {} ({unembedded}/{})", if fonts.is_empty() { &unk } else if unembedded == 0 { &pass } else { &fail }, tr(en, "Nevložená písma", "Unembedded fonts"), fonts.len()));
    lines.push(format!("[{}] {} ({})", if !bookmarks.is_empty() || pages.len() <= 5 { &pass } else { &fail }, tr(en, "Záložky pro delší dokumenty (>5 str.)", "Bookmarks for longer docs (>5 pages)"), bookmarks.len()));

    let fails = lines.iter().filter(|l| l.starts_with(&format!("[{fail}]"))).count();
    Ok(Out {
        text: lines.join("\n"),
        note: format!("{fails} {}", tr(en, "nalezených problémů", "failed checks")),
        warning: Some(tr(
            en,
            "Jde jen o rychlou automatickou kontrolu části PDF/UA. I bez chyb musí člověk posoudit kvalitu alt textů, kontrast barev a správné pořadí čtení.",
            "This is a quick automated check of part of PDF/UA. Passing it does not replace human review of alt text quality, color contrast and reading order.",
        )),
        ..Default::default()
    })
}
