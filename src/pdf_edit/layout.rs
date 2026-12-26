//! Placing whole pages and pictures: several pages on a sheet, booklets,
//! paper size, margins and blank pages.
use super::{Paper, frame, inherited, turn};
use crate::engine::Result;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use std::path::Path;

/// Puts numbers and names into the text: `{n}`, `{total}`, `{date}`, `{file}`
/// and a counter such as `{0001}`, which starts there and keeps its length.
pub fn fill(text: &str, index: u64, total: usize, file: &str, date: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('{') {
        out += &rest[..at];
        rest = &rest[at..];
        let Some(end) = rest.find('}') else { break };
        let name = &rest[1..end];
        match name {
            "n" => out += &(index + 1).to_string(),
            "total" | "celkem" => out += &total.to_string(),
            "date" | "datum" => out += date,
            "file" | "soubor" => out += file,
            _ if (1..=15).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_digit()) => {
                let first: u64 = name.parse().unwrap_or(0);
                out += &format!("{:0wide$}", first + index, wide = name.len());
            }
            _ => out += &rest[..=end],
        }
        rest = &rest[end + 1..];
    }
    out + rest
}

/// Adds a picture with its transparency. The second value is height by width.
pub fn image(doc: &mut Document, path: &Path) -> Result<(ObjectId, f32)> {
    let img = crate::pictures::read(path, |size, _, _| 5. * size).map_err(|_| "pdf-picture")?.into_rgba8();
    let (w, h) = img.dimensions();
    let part = |space: &str, data: Vec<u8>| {
        let dict = dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64,
            "ColorSpace" => space, "BitsPerComponent" => 8,
        };
        let mut stream = Stream::new(dict, data);
        let _ = stream.compress();
        stream
    };
    let alpha: Vec<u8> = img.pixels().map(|p| p.0[3]).collect();
    let mut color = part("DeviceRGB", img.pixels().flat_map(|p| [p.0[0], p.0[1], p.0[2]]).collect());
    if alpha.iter().any(|a| *a < 255) {
        color.dict.set("SMask", doc.add_object(part("DeviceGray", alpha)));
    }
    Ok((doc.add_object(color), h as f32 / w.max(1) as f32))
}

/// What a field, note or stamp shows and where. `None` when it has no picture of
/// its own, `Some(None)` when there is nothing to see.
pub(crate) fn look(doc: &Document, note: &Dictionary) -> Option<Option<(ObjectId, [f32; 6])>> {
    let follow = |o: &Object| doc.dereference(o).ok().map(|(id, o)| (id, o.clone()));
    let numbers = |d: &Dictionary, key: &[u8]| -> Option<Vec<f32>> {
        let list = follow(d.get(key).ok()?)?.1;
        list.as_array().ok()?.iter().map(|n| follow(n)?.1.as_float().ok()).collect()
    };
    let flags = note.get(b"F").and_then(Object::as_i64).unwrap_or(0);
    let kind = note.get(b"Subtype").and_then(Object::as_name).unwrap_or_default();
    // Hidden or only for printing.
    if flags & 0b10_0010 != 0 || kind == b"Popup" {
        return Some(None);
    }
    let all = follow(note.get(b"AP").ok()?)?.1;
    let normal = all.as_dict().ok()?.get(b"N").ok()?;
    let (mut id, mut now) = (normal.as_reference().ok(), follow(normal)?.1);
    if let Object::Dictionary(states) = &now {
        let state = note.get(b"AS").and_then(Object::as_name).ok()?;
        let Ok(state) = states.get(state) else { return Some(None) };
        (id, now) = (state.as_reference().ok(), follow(state)?.1);
    }
    let area = numbers(note, b"Rect")?;
    let (Object::Stream(s), Some(id), &[x0, y0, x1, y1]) = (now, id, area.as_slice()) else { return Some(None) };
    let m = numbers(&s.dict, b"Matrix").filter(|m| m.len() == 6).unwrap_or(vec![1., 0., 0., 1., 0., 0.]);
    let b = numbers(&s.dict, b"BBox").filter(|b| b.len() == 4)?;
    let corners = [(b[0], b[1]), (b[2], b[1]), (b[0], b[3]), (b[2], b[3])].map(|(x, y)| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]));
    let edge = |side: fn(&(f32, f32)) -> f32, pick: fn(f32, f32) -> f32| corners.iter().map(side).reduce(pick).unwrap_or(0.);
    let (l, r) = (edge(|c| c.0, f32::min), edge(|c| c.0, f32::max));
    let (bottom, top) = (edge(|c| c.1, f32::min), edge(|c| c.1, f32::max));
    if !(r - l > 0. && top - bottom > 0.) {
        return Some(None);
    }
    let (kx, ky) = ((x1 - x0).abs() / (r - l), (y1 - y0).abs() / (top - bottom));
    Some(Some((id, [kx, 0., 0., ky, x0.min(x1) - l * kx, y0.min(y1) - bottom * ky])))
}

/// Adds drawings to the resources and returns the text that draws them.
pub(crate) fn place(doc: &mut Document, resources: &mut Dictionary, all: &[(ObjectId, [f32; 6])]) -> String {
    let old = resources.get(b"XObject").ok().and_then(|o| doc.dereference(o).ok()).and_then(|(_, o)| o.as_dict().ok().cloned());
    let mut names = old.unwrap_or_default();
    let mut out = String::new();
    for (id, m) in all {
        let Some(name) = (1..).map(|n| format!("QuantLook{n}")).find(|n| !names.has(n.as_bytes())) else { continue };
        let m = m.map(|n| if n == n.round() { format!("{n:.0}") } else { format!("{n:.4}") }).join(" ");
        out += &format!("q {m} cm /{name} Do Q\n");
        names.set(name, *id);
        if let Ok(Object::Stream(s)) = doc.get_object_mut(*id) {
            s.dict.set("Type", "XObject");
            s.dict.set("Subtype", "Form");
        }
    }
    if !all.is_empty() {
        resources.set("XObject", names);
    }
    out
}

/// The page as one drawing that stands upright with its corner at zero.
fn form(doc: &mut Document, page: ObjectId) -> (ObjectId, f32, f32) {
    let [l, b, w, h] = frame(doc, page);
    let (matrix, size) = match turn(doc, page) {
        90 => ([0., -1., 1., 0., -b, l + w], (h, w)),
        180 => ([-1., 0., 0., -1., l + w, b + h], (w, h)),
        270 => ([0., 1., -1., 0., b + h, -l], (h, w)),
        _ => ([1., 0., 0., 1., -l, -b], (w, h)),
    };
    let numbers = |all: &[f32]| Object::Array(all.iter().map(|n| Object::from(*n)).collect());
    let resources = inherited(doc, page, b"Resources").unwrap_or_else(|| Dictionary::new().into());
    // Filled fields, stamps and notes are drawn on their own, over the page.
    let notes = inherited(doc, page, b"Annots").and_then(|a| a.as_array().ok().cloned()).unwrap_or_default();
    let looks: Vec<_> = notes.iter().filter_map(|n| look(doc, doc.dereference(n).ok()?.1.as_dict().ok()?)?).collect();
    let mut resources = doc.dereference(&resources).ok().and_then(|(_, r)| r.as_dict().ok().cloned()).unwrap_or_default();
    let mut content = doc.get_page_content(page);
    if !looks.is_empty() {
        let (before, after) = super::balance(&content);
        let draw = place(doc, &mut resources, &looks);
        content.splice(0..0, "q ".repeat(before).into_bytes());
        content.extend(format!("\n{}\n{draw}", "Q ".repeat(after)).bytes());
    }
    let mut stream = Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form", "BBox" => numbers(&[l, b, l + w, b + h]),
            "Matrix" => numbers(&matrix), "Resources" => resources,
        },
        content,
    );
    let _ = stream.compress();
    (doc.add_object(stream), size.0, size.1)
}

/// Replaces all pages with these.
fn retree(mut doc: Document, pages: Vec<Dictionary>) -> Result<Document> {
    if pages.is_empty() {
        return Err("pdf-empty".into());
    }
    let tree = doc.new_object_id();
    let count = pages.len() as i64;
    let kids: Vec<Object> = pages
        .into_iter()
        .map(|mut p| {
            p.set("Parent", tree);
            doc.add_object(p).into()
        })
        .collect();
    doc.objects.insert(tree, dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }.into());
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    doc.trailer.set("Root", root);
    doc.prune_objects();
    Ok(doc)
}

/// The order for sheets that are printed on both sides and folded.
pub fn booklet(pages: &[ObjectId]) -> Vec<Vec<Option<ObjectId>>> {
    let n = pages.len().next_multiple_of(4);
    let at = |i: usize| pages.get(i).copied();
    (0..n / 2).map(|i| if i % 2 == 0 { vec![at(n - 1 - i), at(i)] } else { vec![at(i), at(n - 1 - i)] }).collect()
}

/// Draws pages next to each other, each as large as its place allows.
pub fn sheets(mut doc: Document, all: Vec<Vec<Option<ObjectId>>>, per: usize, paper: Paper) -> Result<Document> {
    let mut out = Vec::new();
    for places in all {
        let forms: Vec<_> = places.iter().map(|p| p.map(|p| form(&mut doc, p))).collect();
        let Some((_, w, h)) = forms.iter().flatten().next().copied() else { continue };
        let tall = h >= w;
        let (long, short) = if paper == Paper::Letter { (792., 612.) } else { (842., 595.) };
        // Two pages side by side need the sheet turned.
        let wide = if per == 2 { tall } else { !tall };
        let (pw, ph) = match (paper, per) {
            (Paper::Picture, 2) if tall => (w * 2., h),
            (Paper::Picture, 2) => (w, h * 2.),
            (Paper::Picture, 4) => (w * 2., h * 2.),
            _ if wide => (long, short),
            _ => (short, long),
        };
        let (columns, rows) = match per {
            4 => (2, 2),
            2 if pw >= ph => (2, 1),
            2 => (1, 2),
            _ => (1, 1),
        };
        let (cw, ch) = (pw / columns as f32, ph / rows as f32);
        let mut draw = String::new();
        let mut names = Dictionary::new();
        for (i, (id, w, h)) in forms.iter().enumerate().filter_map(|(i, f)| Some((i, (*f)?))) {
            let k = (cw / w).min(ch / h);
            let x = (i % columns) as f32 * cw + (cw - w * k) / 2.;
            let y = ph - ((i / columns) as f32 + 1.) * ch + (ch - h * k) / 2.;
            draw += &format!("q {k:.5} 0 0 {k:.5} {x:.3} {y:.3} cm /P{i} Do Q\n");
            names.set(format!("P{i}"), id);
        }
        let content = doc.add_object(Stream::new(Dictionary::new(), draw.into_bytes()));
        out.push(dictionary! {
            "Type" => "Page", "Contents" => content, "MediaBox" => vec![0.into(), 0.into(), pw.into(), ph.into()],
            "Resources" => dictionary! { "XObject" => names },
        });
    }
    retree(doc, out)
}

/// The cut part is hidden, not deleted.
pub fn crop(doc: &mut Document, page: ObjectId, edges: [f32; 4]) -> Result<()> {
    let [l, b, w, h] = frame(doc, page);
    // Millimetres as the reader sees the page, turned with it.
    let e = edges.map(|mm| mm * 72. / 25.4);
    let [left, top, right, bottom] = match turn(doc, page) {
        90 => [e[1], e[2], e[3], e[0]],
        180 => [e[2], e[3], e[0], e[1]],
        270 => [e[3], e[0], e[1], e[2]],
        _ => e,
    };
    let (x0, y0, x1, y1) = (l + left, b + bottom, l + w - right, b + h - top);
    if !(x1 - x0 >= 10. && y1 - y0 >= 10. && x1 - x0 <= 14400. && y1 - y0 <= 14400.) {
        return Err("pdf-crop".into());
    }
    let area: Object = vec![x0.into(), y0.into(), x1.into(), y1.into()].into();
    let dict = doc.get_dictionary_mut(page).map_err(|_| "pdf-open")?;
    dict.set("MediaBox", area.clone());
    dict.set("CropBox", area);
    Ok(())
}

/// Adds an empty page of the same size after each chosen one.
pub fn blank(mut doc: Document, after: &[u32]) -> Result<Document> {
    let all = doc.get_pages();
    let count = all.len() as u32;
    for n in after {
        let [_, _, w, h] = frame(&doc, all[n]);
        let turned = turn(&doc, all[n]);
        // The end of the file is the simplest place. They move right below.
        let root = doc.catalog().and_then(|c| c.get(b"Pages")).and_then(Object::as_reference).map_err(|_| "pdf-open")?;
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => root, "Rotate" => turned, "Resources" => Dictionary::new(),
            "MediaBox" => vec![0.into(), 0.into(), w.into(), h.into()],
        });
        let tree = doc.get_dictionary_mut(root).map_err(|_| "pdf-open")?;
        let total = tree.get(b"Count").and_then(Object::as_i64).unwrap_or(0) + 1;
        tree.set("Count", total);
        tree.get_mut(b"Kids").and_then(Object::as_array_mut).map_err(|_| "pdf-open")?.push(page.into());
    }
    let mut order = Vec::new();
    for n in 1..=count {
        order.push(n);
        order.extend(after.iter().enumerate().filter(|(_, a)| **a == n).map(|(i, _)| count + 1 + i as u32));
    }
    super::collect(vec![(doc, order)])
}
