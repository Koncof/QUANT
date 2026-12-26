//! PDF outlines (bookmarks) listing/editing, splitting by bookmark level,
//! splitting by target file size (binary search over actual saved bytes),
//! and inspecting links and comments/annotations.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{
    Action, Out, Plan, check_cancel, decode_pdf_string, encode_pdf_string, open_pdf, page_ids,
    save_doc, save_doc_bytes, stem_of, tr,
};
use crate::engine;
use lopdf::{Dictionary, Document, Object, ObjectId, dictionary};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    sync::atomic::AtomicBool,
};

#[derive(Clone, Debug)]
pub struct Bookmark {
    pub level: usize,
    pub title: String,
    pub page: u32,
}

fn page_map(doc: &Document) -> BTreeMap<ObjectId, u32> {
    doc.get_pages().into_iter().map(|(n, id)| (id, n)).collect()
}

fn resolve_dest_page(doc: &Document, dest: &Object, pages: &BTreeMap<ObjectId, u32>) -> Option<u32> {
    let resolved = doc.dereference(dest).ok().map(|(_, o)| o).unwrap_or(dest);
    match resolved {
        Object::Array(arr) => {
            let first = arr.first()?;
            if let Ok(id) = first.as_reference() {
                pages.get(&id).copied()
            } else {
                None
            }
        }
        Object::Name(name) | Object::String(name, _) => {
            // Try Catalog -> Dests or Names -> Dests
            let cat = doc.catalog().ok()?;
            if let Ok(dests) = cat.get(b"Dests").and_then(|o| doc.dereference(o)).map(|(_, o)| o)
                && let Ok(dict) = dests.as_dict()
                && let Ok(target) = dict.get(name)
            {
                return resolve_dest_page(doc, target, pages);
            }
            if let Ok(names) = cat.get(b"Names").and_then(|o| doc.dereference(o)).map(|(_, o)| o)
                && let Ok(nd) = names.as_dict()
                && let Ok(dests) = nd.get(b"Dests").and_then(|o| doc.dereference(o)).map(|(_, o)| o)
            {
                return find_in_name_tree(doc, dests, name, pages, 0);
            }
            None
        }
        _ => None,
    }
}

fn find_in_name_tree(doc: &Document, node: &Object, needle: &[u8], pages: &BTreeMap<ObjectId, u32>, depth: usize) -> Option<u32> {
    if depth > 16 {
        return None;
    }
    let dict = node.as_dict().ok()?;
    if let Ok(arr) = dict.get(b"Names").and_then(Object::as_array) {
        let mut iter = arr.chunks_exact(2);
        for pair in &mut iter {
            let key = match &pair[0] {
                Object::String(b, _) | Object::Name(b) => b.as_slice(),
                _ => continue,
            };
            if key == needle {
                return resolve_dest_page(doc, &pair[1], pages);
            }
        }
    }
    if let Ok(kids) = dict.get(b"Kids").and_then(Object::as_array) {
        for kid in kids {
            if let Ok((_, obj)) = doc.dereference(kid)
                && let Some(p) = find_in_name_tree(doc, obj, needle, pages, depth + 1)
            {
                return Some(p);
            }
        }
    }
    None
}

pub fn read_bookmarks(doc: &Document) -> Vec<Bookmark> {
    let pages = page_map(doc);
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();

    let Ok(cat) = doc.catalog() else {
        return out;
    };
    let Ok(first_root) = cat
        .get(b"Outlines")
        .and_then(|o| doc.dereference(o))
        .and_then(|(_, o)| o.as_dict())
        .and_then(|d| d.get(b"First"))
        .and_then(Object::as_reference)
    else {
        return out;
    };

    fn walk(
        doc: &Document,
        mut cur: ObjectId,
        level: usize,
        pages: &BTreeMap<ObjectId, u32>,
        seen: &mut BTreeSet<ObjectId>,
        out: &mut Vec<Bookmark>,
    ) {
        if level > 16 {
            return;
        }
        while seen.insert(cur) && out.len() < 10_000 {
            let Ok(dict) = doc.get_dictionary(cur) else {
                break;
            };
            let title = dict
                .get(b"Title")
                .ok()
                .and_then(|o| doc.dereference(o).ok())
                .and_then(|(_, o)| o.as_str().ok())
                .map(decode_pdf_string)
                .unwrap_or_default();
            let page = dict
                .get(b"Dest")
                .ok()
                .and_then(|d| resolve_dest_page(doc, d, pages))
                .or_else(|| {
                    dict.get(b"A")
                        .ok()
                        .and_then(|o| doc.dereference(o).ok())
                        .and_then(|(_, o)| o.as_dict().ok())
                        .and_then(|ad| ad.get(b"D").ok())
                        .and_then(|d| resolve_dest_page(doc, d, pages))
                })
                .unwrap_or(1);
            if !title.is_empty() {
                out.push(Bookmark { level, title, page });
            }
            if let Ok(child) = dict.get(b"First").and_then(Object::as_reference) {
                walk(doc, child, level + 1, pages, seen, out);
            }
            let Ok(next) = dict.get(b"Next").and_then(Object::as_reference) else {
                break;
            };
            cur = next;
        }
    }

    walk(doc, first_root, 1, &pages, &mut seen, &mut out);
    out
}

pub fn parse_bookmarks(text: &str, max_page: u32) -> Vec<Bookmark> {
    let mut out = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = t.split('|').map(str::trim).collect();
        if parts.len() >= 3 {
            let level = parts[0].parse::<usize>().unwrap_or(1).clamp(1, 6);
            let title = parts[1].to_owned();
            let page = parts[2].parse::<u32>().unwrap_or(1).clamp(1, max_page.max(1));
            if !title.is_empty() {
                out.push(Bookmark { level, title, page });
            }
        } else if parts.len() == 2 {
            let title = parts[0].to_owned();
            let page = parts[1].parse::<u32>().unwrap_or(1).clamp(1, max_page.max(1));
            if !title.is_empty() {
                out.push(Bookmark { level: 1, title, page });
            }
        }
    }
    out
}

pub fn write_bookmarks(doc: &mut Document, items: &[Bookmark]) -> Result<(), String> {
    let pages: BTreeMap<u32, ObjectId> = doc.get_pages();
    if items.is_empty() {
        if let Ok(cat) = doc.catalog_mut() {
            cat.remove(b"Outlines");
        }
        return Ok(());
    }

    let root_id = doc.new_object_id();
    let mut node_ids: Vec<ObjectId> = Vec::with_capacity(items.len());
    for _ in items {
        node_ids.push(doc.new_object_id());
    }

    // Build parent/child links using a stack of (level, index).
    let mut parent_of: Vec<Option<usize>> = vec![None; items.len()];
    let mut children_of: Vec<Vec<usize>> = vec![Vec::new(); items.len()];
    let mut top_children: Vec<usize> = Vec::new();
    let mut stack: Vec<(usize, usize)> = Vec::new();

    for (i, bm) in items.iter().enumerate() {
        while let Some(&(lvl, _)) = stack.last() {
            if lvl >= bm.level {
                stack.pop();
            } else {
                break;
            }
        }
        if let Some(&(_, pidx)) = stack.last() {
            parent_of[i] = Some(pidx);
            children_of[pidx].push(i);
        } else {
            top_children.push(i);
        }
        stack.push((bm.level, i));
    }

    // Count descendants for PDF /Count entries.
    let mut sub_count = vec![0i64; items.len()];
    for i in (0..items.len()).rev() {
        sub_count[i] = children_of[i].iter().map(|&c| 1 + sub_count[c]).sum();
    }

    for (i, bm) in items.iter().enumerate() {
        let page_ref = pages
            .get(&bm.page)
            .or_else(|| pages.values().next())
            .copied()
            .ok_or_else(|| "PDF nemá stránky".to_owned())?;
        let parent_id = parent_of[i].map_or(root_id, |pi| node_ids[pi]);
        let siblings = match parent_of[i] {
            Some(pi) => &children_of[pi],
            None => &top_children,
        };
        let pos = siblings.iter().position(|&x| x == i).unwrap_or(0);
        let mut dict = dictionary! {
            "Title" => encode_pdf_string(&bm.title),
            "Parent" => parent_id,
            "Dest" => vec![Object::Reference(page_ref), Object::Name(b"Fit".to_vec())],
        };
        if pos > 0 {
            dict.set("Prev", node_ids[siblings[pos - 1]]);
        }
        if pos + 1 < siblings.len() {
            dict.set("Next", node_ids[siblings[pos + 1]]);
        }
        if let (Some(&first), Some(&last)) = (children_of[i].first(), children_of[i].last()) {
            dict.set("First", node_ids[first]);
            dict.set("Last", node_ids[last]);
            dict.set("Count", sub_count[i]);
        }
        doc.objects.insert(node_ids[i], Object::Dictionary(dict));
    }

    let mut root_dict = dictionary! {
        "Type" => "Outlines",
        "Count" => items.len() as i64,
    };
    if let (Some(&first), Some(&last)) = (top_children.first(), top_children.last()) {
        root_dict.set("First", node_ids[first]);
        root_dict.set("Last", node_ids[last]);
    }
    doc.objects.insert(root_id, Object::Dictionary(root_dict));
    let cat = doc.catalog_mut().map_err(engine::err)?;
    cat.set("Outlines", root_id);
    Ok(())
}

/// Builds a fresh PDF containing only the requested 1-based page numbers.
pub(crate) fn extract_page_subset(src: &Document, page_nums: &[u32]) -> Result<Document, String> {
    let mut doc = src.clone();
    let all = doc.get_pages();
    let mut out = Document::with_version("1.7");
    let tree = out.new_object_id();
    let mut kids = Vec::new();
    let mut used = BTreeSet::new();
    let mut copies = Vec::new();
    for &n in page_nums {
        let Some(&id) = all.get(&n) else { continue };
        let mut page = doc.get_dictionary(id).map_err(engine::err)?.clone();
        for key in ["Resources", "MediaBox", "CropBox", "Rotate"] {
            if !page.has(key.as_bytes())
                && let Some(val) = crate::pdf_edit::inherited(&doc, id, key.as_bytes())
            {
                page.set(key, val);
            }
        }
        page.set("Parent", tree);
        copies.push((used.insert(id).then_some(id), page));
    }
    if copies.is_empty() {
        return Err("Žádné stránky k uložení.".into());
    }
    let gone: BTreeSet<ObjectId> = all.values().copied().filter(|id| !used.contains(id)).collect();
    out.max_id = doc.max_id.max(out.max_id);
    out.objects.append(&mut doc.objects);
    for (id, page) in copies {
        let id = id.unwrap_or_else(|| out.new_object_id());
        out.objects.insert(id, Object::Dictionary(page));
        kids.push(Object::Reference(id));
    }
    fn scrub(obj: &mut Object, gone: &BTreeSet<ObjectId>) {
        match obj {
            Object::Reference(id) if gone.contains(id) => *obj = Object::Null,
            Object::Array(a) => a.iter_mut().for_each(|x| scrub(x, gone)),
            Object::Dictionary(d) => d.iter_mut().for_each(|(_, v)| scrub(v, gone)),
            Object::Stream(s) => s.dict.iter_mut().for_each(|(_, v)| scrub(v, gone)),
            _ => {}
        }
    }
    for obj in out.objects.values_mut() {
        scrub(obj, &gone);
    }
    let count = kids.len() as i64;
    out.objects.insert(tree, Dictionary::from_iter([
        ("Type", "Pages".into()),
        ("Kids", kids.into()),
        ("Count", count.into()),
    ]).into());
    let root = out.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    out.trailer.set("Root", root);
    out.prune_objects();
    Ok(out)
}

fn free_folder(output: &Path, name: &str) -> Result<std::path::PathBuf, String> {
    fs::create_dir_all(output).map_err(engine::err)?;
    let safe: String = name
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '-' } else { c })
        .take(60)
        .collect();
    for i in 1..10_000 {
        let dir = output.join(if i == 1 { safe.clone() } else { format!("{safe} ({i})") });
        match fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(engine::err(e)),
        }
    }
    Err("Nelze vytvořit výstupní složku.".into())
}

fn sanitize_filename(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() { ' ' } else { c })
        .collect();
    let t = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let clipped: String = t.chars().take(50).collect();
    if clipped.is_empty() { "kapitola".into() } else { clipped }
}

pub fn run(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    check_cancel(cancel, en)?;
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber PDF soubor.", "Select a PDF file."))?;
    let mut doc = open_pdf(path, &plan.password, en)?;
    let total = page_ids(&doc).len() as u32;

    match plan.action {
        Action::BookmarksList => {
            let bms = read_bookmarks(&doc);
            if bms.is_empty() {
                return Ok(Out {
                    text: tr(en, "PDF neobsahuje žádné záložky (osnovu).", "This PDF has no bookmarks (outline)."),
                    note: tr(en, "0 záložek", "0 bookmarks"),
                    ..Default::default()
                });
            }
            let text = bms
                .iter()
                .map(|b| format!("{}|{}|{}", b.level, b.title, b.page))
                .collect::<Vec<_>>()
                .join("\n");
            Ok(Out {
                text,
                note: format!("{} {}", bms.len(), tr(en, "záložek", "bookmarks")),
                ..Default::default()
            })
        }
        Action::BookmarksEdit => {
            let items = parse_bookmarks(&plan.bookmarks_text, total);
            write_bookmarks(&mut doc, &items)?;
            let saved = save_doc(&mut doc, &format!("{} - {}", stem_of(path), tr(en, "záložky", "bookmarks")), output)?;
            Ok(Out {
                text: format!("{}: {}", tr(en, "Uloženo záložek", "Saved bookmarks"), items.len()),
                note: format!("{} {}", items.len(), tr(en, "záložek", "bookmarks")),
                extension: "pdf",
                files: vec![saved],
                ..Default::default()
            })
        }
        Action::SplitByBookmarks => {
            let all_bms = if plan.bookmarks_text.trim().is_empty() {
                read_bookmarks(&doc)
            } else {
                parse_bookmarks(&plan.bookmarks_text, total)
            };
            let lvl = plan.split_level.clamp(1, 6);
            let mut markers: Vec<(u32, String)> = all_bms
                .into_iter()
                .filter(|b| b.level == lvl && b.page >= 1 && b.page <= total)
                .map(|b| (b.page, b.title))
                .collect();
            markers.sort_by_key(|m| m.0);
            markers.dedup_by_key(|m| m.0);
            if markers.is_empty() {
                return Err(tr(
                    en,
                    "Pro zvolenou úroveň nebyly nalezeny žádné záložky.",
                    "No bookmarks found for the selected level.",
                ));
            }
            let folder = free_folder(output, &format!("{} - {}", stem_of(path), tr(en, "kapitoly", "chapters")))?;
            let mut saved = Vec::new();
            for (i, (start, title)) in markers.iter().enumerate() {
                check_cancel(cancel, en)?;
                let end = markers.get(i + 1).map_or(total, |m| m.0.saturating_sub(1)).max(*start);
                let range: Vec<u32> = (*start..=end).collect();
                let mut part = extract_page_subset(&doc, &range)?;
                let fname = format!("{:02} - {}", i + 1, sanitize_filename(title));
                saved.push(save_doc(&mut part, &fname, &folder)?);
            }
            Ok(Out {
                text: format!("{}: {}\n{}", tr(en, "Vytvořeno částí", "Parts created"), saved.len(), folder.display()),
                note: format!("{} {}", saved.len(), tr(en, "souborů", "files")),
                extension: "pdf",
                files: saved,
                ..Default::default()
            })
        }
        Action::SplitBySize => {
            let max_bytes = plan.target_size_kb.max(10).saturating_mul(1024);
            let folder = free_folder(output, &format!("{} - {}", stem_of(path), tr(en, "podle velikosti", "split by size")))?;
            let mut saved = Vec::new();
            let mut oversize = Vec::new();
            let mut start = 1u32;
            let mut part_idx = 1usize;
            while start <= total {
                check_cancel(cancel, en)?;
                let single_bytes = save_doc_bytes(&mut extract_page_subset(&doc, &[start])?)?.len() as u64;
                if single_bytes > max_bytes {
                    oversize.push(start);
                }
                let mut best_end = start;
                if single_bytes <= max_bytes && start < total {
                    let mut lo = start;
                    let mut hi = total;
                    while lo <= hi {
                        let mid = lo + (hi - lo) / 2;
                        let range: Vec<u32> = (start..=mid).collect();
                        let sz = save_doc_bytes(&mut extract_page_subset(&doc, &range)?)?.len() as u64;
                        if sz <= max_bytes {
                            best_end = mid;
                            if mid == total { break; }
                            lo = mid + 1;
                        } else if mid == start {
                            break;
                        } else {
                            hi = mid - 1;
                        }
                    }
                }
                let range: Vec<u32> = (start..=best_end).collect();
                let mut part = extract_page_subset(&doc, &range)?;
                let fname = format!("{part_idx:02} - s{start}-s{best_end}");
                saved.push(save_doc(&mut part, &fname, &folder)?);
                start = best_end + 1;
                part_idx += 1;
            }
            let warning = if oversize.is_empty() {
                None
            } else {
                Some(format!(
                    "{}: {}",
                    tr(en, "Tyto jednotlivé stránky samy překračují cílovou velikost", "These single pages alone exceed the target size"),
                    oversize.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")
                ))
            };
            Ok(Out {
                text: format!("{}: {}\n{}", tr(en, "Vytvořeno částí", "Parts created"), saved.len(), folder.display()),
                note: format!("{} {}", saved.len(), tr(en, "souborů", "files")),
                warning,
                extension: "pdf",
                files: saved,
                ..Default::default()
            })
        }
        Action::LinksComments => {
            let pages = page_ids(&doc);
            let pmap = page_map(&doc);
            let mut links = Vec::new();
            let mut comments = Vec::new();
            for (page_num, page_id) in pages {
                check_cancel(cancel, en)?;
                let Ok(pd) = doc.get_dictionary(page_id) else { continue };
                let Ok(annots) = pd.get(b"Annots").and_then(|o| doc.dereference(o)).map(|(_, o)| o) else { continue };
                let Ok(list) = annots.as_array() else { continue };
                for item in list {
                    let Ok((_, Object::Dictionary(d))) = doc.dereference(item) else { continue };
                    let subtype = d
                        .get(b"Subtype")
                        .and_then(Object::as_name)
                        .map(|n| String::from_utf8_lossy(n).into_owned())
                        .unwrap_or_default();
                    if subtype == "Link" {
                        if let Ok(a_obj) = d.get(b"A").and_then(|o| doc.dereference(o)).map(|(_, o)| o)
                            && let Ok(ad) = a_obj.as_dict()
                        {
                            if let Ok(uri) = ad.get(b"URI").and_then(Object::as_str) {
                                links.push(format!("s. {page_num}: {}", decode_pdf_string(uri)));
                            } else if let Ok(dest) = ad.get(b"D")
                                && let Some(tp) = resolve_dest_page(&doc, dest, &pmap)
                            {
                                links.push(format!("s. {page_num} -> s. {tp}"));
                            }
                        } else if let Ok(dest) = d.get(b"Dest")
                            && let Some(tp) = resolve_dest_page(&doc, dest, &pmap)
                        {
                            links.push(format!("s. {page_num} -> s. {tp}"));
                        }
                    } else if subtype != "Widget" {
                        let author = d
                            .get(b"T")
                            .and_then(Object::as_str)
                            .map(decode_pdf_string)
                            .unwrap_or_default();
                        let body = d
                            .get(b"Contents")
                            .and_then(Object::as_str)
                            .map(decode_pdf_string)
                            .unwrap_or_default();
                        if !body.is_empty() || !author.is_empty() || subtype == "Highlight" || subtype == "Text" {
                            let who = if author.is_empty() { String::new() } else { format!(" ({author})") };
                            comments.push(format!("s. {page_num} [{subtype}]{who}: {body}"));
                        }
                    }
                }
            }
            let mut report = Vec::new();
            report.push(format!("=== {} ({}) ===", tr(en, "Odkazy", "Links"), links.len()));
            report.extend(links.iter().cloned());
            report.push(String::new());
            report.push(format!("=== {} ({}) ===", tr(en, "Komentáře a poznámky", "Comments and annotations"), comments.len()));
            report.extend(comments.iter().cloned());
            Ok(Out {
                text: report.join("\n"),
                note: format!("{} / {}", links.len(), comments.len()),
                ..Default::default()
            })
        }
        _ => Err(tr(en, "Neznámá akce osnovy.", "Unknown outline action.")),
    }
}
