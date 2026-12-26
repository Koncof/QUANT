//! Page tools for PDF files: merge, pick, reorder, rotate, split, page numbers,
//! watermark and password. Everything runs here, without other programs.
use crate::engine::{self, Result, check, err};
use ab_glyph::{Font, FontArc, OutlineCurve};
use lopdf::{
    Dictionary, Document, EncryptionState, EncryptionVersion, LoadOptions, Object, ObjectId, Permissions,
    Stream, dictionary,
    encryption::crypt_filters::{Aes256CryptFilter, CryptFilter},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

pub(crate) mod layout;
mod panel;
mod parts;
pub use panel::{Panel, actions};

const PICTURES: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif"];

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Action {
    #[default]
    Merge,
    Extract,
    Delete,
    Order,
    Rotate,
    Split,
    Number,
    Mark,
    Lock,
    Unlock,
    Header,
    Picture,
    Sheets,
    Booklet,
    Resize,
    Crop,
    Blank,
    Info,
    About,
    Text,
    Images,
    Attached,
}

/// Size of the pages made from pictures.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Paper {
    #[default]
    Picture,
    A4,
    Letter,
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub action: Action,
    pub files: Vec<PathBuf>,
    /// Pages as people write them, for example `1-3, 5, 8-`.
    pub pages: String,
    pub angle: i64,
    /// Pages in each part when splitting.
    pub every: usize,
    pub text: String,
    /// 0 left, 1 middle, 2 right.
    pub side: usize,
    pub paper: Paper,
    /// Merge two scans page by page. The second one can be back to front.
    pub mixed: bool,
    pub backwards: bool,
    pub picture: Option<PathBuf>,
    /// Place on the page: column 0 to 2 and row 0 to 2 from the top.
    pub place: (usize, usize),
    /// Width of the picture in percent of the page.
    pub size: f32,
    /// Millimetres cut from the left, top, right and bottom. Negative adds space.
    pub edges: [f32; 4],
    /// Title, author, subject and keywords.
    pub about: [String; 4],
    /// Password that opens the source.
    pub password: String,
    pub new_password: String,
}

/// The text for errors which start with "pdf-".
pub fn explain(en: bool, e: &str) -> String {
    let (cs, text) = match e {
        "pdf-open" => ("PDF nejde otevřít. Může být poškozené.", "This PDF can't be opened. It may be damaged."),
        "pdf-locked" => ("PDF je zamčené. Zadej správné heslo.", "This PDF is locked. Enter the right password."),
        "pdf-unlocked" => ("Tohle PDF heslo nemá.", "This PDF has no password."),
        "pdf-pages" => ("Stránky zadej třeba jako 1-3, 5. Musí v souboru být.", "Enter pages like 1-3, 5. They must exist in the file."),
        "pdf-empty" => ("Nezbyla by žádná stránka.", "No page would be left."),
        "pdf-two" => ("Vyber aspoň dva soubory.", "Select at least two files."),
        "pdf-text" => ("Napiš text vodoznaku.", "Enter the watermark text."),
        "pdf-letters" => ("Některé znaky písmo nemá, třeba čínské nebo emoji.", "The font lacks some of the characters, for example Chinese ones or emoji."),
        "pdf-picture" => ("Vyber obrázek, třeba podpis nebo logo.", "Select a picture, for example a signature or a logo."),
        "pdf-crop" => ("Po oříznutí by ze stránky nic nezbylo.", "Nothing would be left of the page."),
        "pdf-none" => ("Nic takového v PDF není.", "There is nothing like that in the PDF."),
        "pdf-password" => ("Zadej nové heslo.", "Enter a new password."),
        _ => return e.into(),
    };
    if en { text } else { cs }.into()
}

/// Reads `1-3, 5, 8-` in the written order. An empty text means every page.
pub fn pages(text: &str, count: u32) -> Result<Vec<u32>> {
    let bad = || "pdf-pages".to_string();
    let text = text.replace(['–', '—'], "-");
    if text.trim().is_empty() {
        return Ok((1..=count).collect());
    }
    let mut out = Vec::new();
    for part in text.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
        let number = |s: &str, open: u32| match s.trim() {
            "" => Ok(open),
            s => s.parse::<u32>().map_err(|_| bad()),
        };
        let (from, to) = match part.split_once('-') {
            Some((a, b)) if !(a.trim().is_empty() && b.trim().is_empty()) => (number(a, 1)?, number(b, count)?),
            Some(_) => return Err(bad()),
            None => (number(part, 0)?, number(part, 0)?),
        };
        if from == 0 || to == 0 || from > count || to > count {
            return Err(bad());
        }
        if from <= to {
            out.extend(from..=to);
        } else {
            out.extend((to..=from).rev());
        }
    }
    if out.is_empty() { Err(bad()) } else { Ok(out) }
}

fn extension(path: &Path) -> String {
    path.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase()
}

pub fn open(path: &Path, password: &str) -> Result<Document> {
    let data = fs::read(path).map_err(err)?;
    // An empty password opens files that only restrict printing or copying.
    let options = LoadOptions { password: Some(password.into()), ..Default::default() };
    let doc = Document::load_mem_with_options(&data, options).or_else(|_| Document::load_mem(&data));
    let doc = doc.map(|mut doc| {
        mend(&mut doc);
        doc
    });
    match doc {
        Ok(doc) if doc.is_encrypted() => Err("pdf-locked".into()),
        Ok(doc) if doc.get_pages().is_empty() => Err("pdf-open".into()),
        Ok(doc) => Ok(doc),
        Err(_) if data.windows(8).any(|w| w == b"/Encrypt") => Err("pdf-locked".into()),
        Err(_) => Err("pdf-open".into()),
    }
}

/// Pages without their kind, written right in the list or without the way to
/// their parent would be left out, although other programs show them.
fn mend(doc: &mut Document) {
    let Ok(root) = doc.catalog().and_then(|c| c.get(b"Pages")).and_then(Object::as_reference) else { return };
    let mut seen = BTreeSet::from([root]);
    let mut open = vec![(root, None)];
    while let Some((id, parent)) = open.pop() {
        let Ok(node) = doc.get_dictionary(id) else { continue };
        let kids = node.get(b"Kids").ok().and_then(|k| doc.dereference(k).ok()).and_then(|(_, k)| k.as_array().ok().cloned());
        let kind: &[u8] = if kids.is_some() { b"Pages" } else { b"Page" };
        let kids = kids.map(|list| {
            let mut list = list;
            for kid in &mut list {
                if let Object::Dictionary(page) = kid {
                    *kid = doc.add_object(std::mem::take(page)).into();
                }
            }
            open.extend(list.iter().filter_map(|k| k.as_reference().ok()).filter(|k| seen.insert(*k)).map(|k| (k, Some(id))));
            list
        });
        let Ok(node) = doc.get_dictionary_mut(id) else { continue };
        if !node.has_type(kind) {
            node.set("Type", Object::Name(kind.to_vec()));
        }
        if let Some(kids) = kids {
            node.set("Kids", kids);
        }
        if let Some(parent) = parent
            && node.get(b"Parent").and_then(Object::as_reference).is_err()
        {
            node.set("Parent", parent);
        }
    }
}

/// A page value that may come from a parent in the page tree.
pub(crate) fn inherited(doc: &Document, page: ObjectId, key: &[u8]) -> Option<Object> {
    let mut id = page;
    for _ in 0..64 {
        let node = doc.get_dictionary(id).ok()?;
        if let Ok(value) = node.get(key) {
            return doc.dereference(value).ok().map(|(_, v)| v.clone());
        }
        id = node.get(b"Parent").and_then(Object::as_reference).ok()?;
    }
    None
}

/// Left, bottom, width and height of the visible part of the page.
pub(crate) fn frame(doc: &Document, page: ObjectId) -> [f32; 4] {
    let read = |key: &[u8]| {
        let list = inherited(doc, page, key)?;
        let n: Vec<f32> = list
            .as_array()
            .ok()?
            .iter()
            .filter_map(|v| doc.dereference(v).ok()?.1.as_float().ok())
            .collect();
        let [a, b, c, d] = n[..] else { return None };
        let frame = [a.min(c), b.min(d), (a - c).abs(), (b - d).abs()];
        (frame[2] > 0. && frame[3] > 0.).then_some(frame)
    };
    let paper = read(b"MediaBox").unwrap_or([0., 0., 595., 842.]);
    let Some(seen) = read(b"CropBox") else { return paper };
    // Only the part on the paper is visible.
    let (l, b) = (seen[0].max(paper[0]), seen[1].max(paper[1]));
    let (r, t) = ((seen[0] + seen[2]).min(paper[0] + paper[2]), (seen[1] + seen[3]).min(paper[1] + paper[3]));
    if r > l && t > b { [l, b, r - l, t - b] } else { paper }
}

pub(crate) fn turn(doc: &Document, page: ObjectId) -> i64 {
    let angle = inherited(doc, page, b"Rotate").and_then(|v| v.as_i64().ok()).unwrap_or(0);
    angle.rem_euclid(360) / 90 * 90
}

/// Replaces links to pages that are not in the result, or their whole content
/// would stay hidden in the file.
fn forget(object: &mut Object, gone: &BTreeSet<ObjectId>) {
    match object {
        Object::Reference(id) if gone.contains(id) => *object = Object::Null,
        Object::Array(list) => list.iter_mut().for_each(|o| forget(o, gone)),
        Object::Dictionary(d) => d.iter_mut().for_each(|(_, o)| forget(o, gone)),
        Object::Stream(s) => s.dict.iter_mut().for_each(|(_, o)| forget(o, gone)),
        _ => {}
    }
}

/// Pages often share one list of pictures. Those that this page does not draw
/// belong to pages that will not be in the new file.
fn trim(doc: &Document, id: ObjectId, page: &mut Dictionary) {
    let get = |d: &Dictionary, key: &[u8]| d.get(key).ok().and_then(|o| doc.dereference(o).ok()).and_then(|(_, o)| o.as_dict().ok().cloned());
    let Some(mut resources) = get(page, b"Resources") else { return };
    let Some(mut pictures) = get(&resources, b"XObject") else { return };
    // A drawing without its own list takes everything from the page.
    let whole = |o: &Object| {
        let d = doc.dereference(o).ok().and_then(|(_, o)| o.as_dict().or_else(|_| o.as_stream().map(|s| &s.dict)).ok());
        d.is_none_or(|d| !d.has(b"Resources") && d.get(b"Subtype").and_then(Object::as_name).is_ok_and(|n| n == b"Form" || n == b"Type3"))
    };
    let fonts = get(&resources, b"Font").unwrap_or_default();
    if fonts.iter().any(|(_, f)| whole(f)) {
        return;
    }
    let mut content = Vec::new();
    for part in doc.get_page_contents(id) {
        let Ok(part) = doc.get_object(part).and_then(Object::as_stream) else { return };
        if part.filters().is_ok_and(|f| !f.is_empty()) {
            let Ok(data) = part.decompressed_content() else { return };
            content.extend(data);
        } else {
            content.extend_from_slice(&part.content);
        }
        content.push(b' ');
    }
    let used = |name: &[u8]| {
        let ends = |at: usize| content.get(at).is_none_or(|b| b.is_ascii_whitespace() || b"/[]<>()%{}\0".contains(b));
        !name.iter().all(u8::is_ascii_alphanumeric) || content.windows(name.len() + 1).enumerate().any(|(i, w)| w[0] == b'/' && w[1..] == *name && ends(i + w.len()))
    };
    let (kept, rest): (Vec<_>, Vec<_>) = pictures.iter().map(|(n, o)| (n.clone(), o.clone())).partition(|(n, _)| used(n));
    if rest.is_empty() || kept.iter().any(|(_, o)| whole(o)) {
        return;
    }
    for (name, _) in rest {
        pictures.remove(&name);
    }
    resources.set("XObject", pictures);
    page.set("Resources", resources);
}

/// Builds a new file from the chosen pages of the sources, in this order.
fn collect(sources: Vec<(Document, Vec<u32>)>) -> Result<Document> {
    let mut out = Document::with_version("1.7");
    let tree = out.new_object_id();
    let mut kids = Vec::new();
    let mut gone = BTreeSet::new();
    for (mut doc, chosen) in sources {
        doc.renumber_objects_with(out.max_id + 1);
        let all = doc.get_pages();
        let mut used = BTreeSet::new();
        let mut copies = Vec::new();
        let part = chosen.iter().collect::<BTreeSet<_>>().len() < all.len();
        for n in chosen {
            let id = *all.get(&n).ok_or("pdf-pages")?;
            let mut page = doc.get_dictionary(id).map_err(|_| "pdf-open")?.clone();
            for key in ["Resources", "MediaBox", "CropBox", "Rotate"] {
                if !page.has(key.as_bytes())
                    && let Some(value) = inherited(&doc, id, key.as_bytes())
                {
                    page.set(key, value);
                }
            }
            page.set("Parent", tree);
            if part {
                trim(&doc, id, &mut page);
            }
            // The same page can be chosen more than once.
            copies.push((used.insert(id).then_some(id), page));
        }
        gone.extend(all.values().filter(|id| !used.contains(id)));
        out.max_id = doc.max_id;
        out.objects.append(&mut doc.objects);
        for (id, page) in copies {
            let id = id.unwrap_or_else(|| out.new_object_id());
            out.objects.insert(id, Object::Dictionary(page));
            kids.push(Object::Reference(id));
        }
    }
    if kids.is_empty() {
        return Err("pdf-empty".into());
    }
    for object in out.objects.values_mut() {
        forget(object, &gone);
    }
    let count = kids.len() as i64;
    out.objects.insert(tree, dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }.into());
    let root = out.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    out.trailer.set("Root", root);
    out.prune_objects();
    Ok(out)
}

/// A document with one page that shows the picture.
fn picture(path: &Path, paper: Paper) -> Result<Document> {
    let img = crate::pictures::read(path, |size, _, _| 4. * size)?;
    let (w, h) = (img.width(), img.height());
    let mut dict = dictionary! {
        "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64,
        "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
    };
    // Transparent places are white, as in the other tools.
    let mut rgb = image::RgbImage::new(w, h);
    for (to, from) in rgb.pixels_mut().zip(img.into_rgba8().pixels()) {
        let [r, g, b, a] = from.0.map(u32::from);
        to.0 = [r, g, b].map(|c| ((c * a + 255 * (255 - a)) / 255) as u8);
    }
    let stream = if matches!(extension(path).as_str(), "jpg" | "jpeg") {
        let mut data = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut data, 92).encode_image(&rgb).map_err(err)?;
        dict.set("Filter", "DCTDecode");
        Stream::new(dict, data).with_compression(false)
    } else {
        let mut stream = Stream::new(dict, rgb.into_raw());
        stream.compress().map_err(err)?;
        stream
    };
    let (iw, ih) = (w as f32, h as f32);
    let (pw, ph) = match paper {
        // 96 pixels per inch, but never more than the 200 inches a PDF allows.
        Paper::Picture => {
            let k = 0.75_f32.min(14400. / iw.max(ih));
            (iw * k, ih * k)
        }
        Paper::A4 if iw > ih => (842., 595.),
        Paper::A4 => (595., 842.),
        Paper::Letter if iw > ih => (792., 612.),
        Paper::Letter => (612., 792.),
    };
    let edge = if paper == Paper::Picture { 0. } else { 24. };
    let k = ((pw - 2. * edge) / iw).min((ph - 2. * edge) / ih);
    let (dw, dh) = (iw * k, ih * k);
    let draw = format!("q {dw:.3} 0 0 {dh:.3} {:.3} {:.3} cm /Im Do Q", (pw - dw) / 2., (ph - dh) / 2.);
    let mut doc = Document::with_version("1.7");
    let tree = doc.new_object_id();
    let image = doc.add_object(stream);
    let content = doc.add_object(Stream::new(Dictionary::new(), draw.into_bytes()));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => tree, "Contents" => content,
        "MediaBox" => vec![0.into(), 0.into(), pw.into(), ph.into()],
        "Resources" => dictionary! { "XObject" => dictionary! { "Im" => image } },
    });
    doc.objects.insert(tree, dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }.into());
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    doc.trailer.set("Root", root);
    Ok(doc)
}

/// The interface font, which has every letter that the app can show.
pub(crate) fn font() -> Result<FontArc> {
    let fonts = eframe::egui::FontDefinitions::default();
    let data = fonts.font_data.get("Ubuntu-Light").ok_or("pdf-text")?;
    FontArc::try_from_vec(data.font.to_vec()).map_err(err)
}

/// Text as filled shapes, one unit high. Returns the drawing and its width.
/// Shapes need no embedded font and keep letters that PDF's own fonts lack.
pub(crate) fn shapes(font: &FontArc, text: &str) -> (String, f32) {
    let unit = font.units_per_em().unwrap_or(1000.);
    let (mut out, mut x) = (String::new(), 0.);
    for c in text.chars() {
        let id = font.glyph_id(c);
        if let Some(outline) = font.outline(id) {
            let at = |p: ab_glyph::Point| (x + p.x / unit, p.y / unit);
            let mut last = None;
            for curve in &outline.curves {
                let (from, to, bend) = match curve {
                    OutlineCurve::Line(a, b) => (at(*a), at(*b), None),
                    OutlineCurve::Quad(a, b, c) => {
                        let (a, b, c) = (at(*a), at(*b), at(*c));
                        let near = |p: (f32, f32)| (p.0 + (b.0 - p.0) * 2. / 3., p.1 + (b.1 - p.1) * 2. / 3.);
                        (a, c, Some((near(a), near(c))))
                    }
                    OutlineCurve::Cubic(a, b, c, d) => (at(*a), at(*d), Some((at(*b), at(*c)))),
                };
                if last != Some(from) {
                    out += &format!("{:.4} {:.4} m ", from.0, from.1);
                }
                match bend {
                    Some((b, c)) => out += &format!("{:.4} {:.4} {:.4} {:.4} {:.4} {:.4} c\n", b.0, b.1, c.0, c.1, to.0, to.1),
                    None => out += &format!("{:.4} {:.4} l\n", to.0, to.1),
                }
                last = Some(to);
            }
        }
        x += font.h_advance_unscaled(id) / unit;
    }
    (out + "f", x)
}

/// Text as shapes, or an error when the font lacks a letter.
fn written(font: &FontArc, text: &str) -> Result<(String, f32)> {
    if text.chars().any(|c| !c.is_whitespace() && font.glyph_id(c).0 == 0) {
        return Err("pdf-letters".into());
    }
    Ok(shapes(font, text))
}

/// How many `q` have to stand before a drawing and how many `Q` after it, so
/// that nothing it leaves behind changes what comes next.
pub(crate) fn balance(content: &[u8]) -> (usize, usize) {
    let (mut now, mut low) = (0_i64, 0_i64);
    for op in lopdf::content::Content::decode(content).map(|c| c.operations).unwrap_or_default() {
        match op.operator.as_str() {
            "q" => now += 1,
            "Q" => now -= 1,
            _ => {}
        }
        low = low.min(now);
    }
    ((1 - low) as usize, (1 - low + now) as usize)
}

/// Draws over the page as the reader sees it: `place` gets the visible width
/// and height and returns the matrix for the shapes.
fn stamp(doc: &mut Document, page: ObjectId, shapes: &str, image: Option<ObjectId>, (gray, alpha): (f32, f32), place: impl Fn(f32, f32) -> [f32; 6]) -> Result<()> {
    let bad = |_| "pdf-open".to_string();
    let [left, bottom, w, h] = frame(doc, page);
    let (seen, view) = match turn(doc, page) {
        90 => ((h, w), [0., 1., -1., 0., left + w, bottom]),
        180 => ((w, h), [-1., 0., 0., -1., left + w, bottom + h]),
        270 => ((h, w), [0., -1., 1., 0., left, bottom + h]),
        _ => ((w, h), [1., 0., 0., 1., left, bottom]),
    };
    let matrix = |m: [f32; 6]| m.map(|v| format!("{v:.4}")).join(" ") + " cm";
    // Both parts of the page may come from one shared object, so the additions
    // go into the page's own copy.
    let resources = inherited(doc, page, b"Resources");
    let mut resources = resources.and_then(|r| r.as_dict().ok().cloned()).unwrap_or_default();
    // An earlier stamp keeps its own names.
    let mut add = |kind: &str, value: Object| {
        let old = resources.get(kind.as_bytes()).ok().and_then(|s| doc.dereference(s).ok());
        let mut all = old.and_then(|(_, s)| s.as_dict().ok().cloned()).unwrap_or_default();
        let name = (1..).map(|n| format!("Quant{n}")).find(|n| !all.has(n.as_bytes())).unwrap_or_default();
        all.set(name.clone(), value);
        resources.set(kind, all);
        name
    };
    let see = add("ExtGState", dictionary! { "Type" => "ExtGState", "ca" => alpha, "CA" => alpha }.into());
    let shapes = image.map_or_else(|| shapes.to_string(), |id| format!("/{} Do", add("XObject", id.into())));
    let (before, after) = balance(&doc.get_page_content(page));
    let draw = format!(
        "{} q {} {} /{see} gs {gray:.2} g\n{shapes}\nQ",
        "Q ".repeat(after),
        matrix(view),
        matrix(place(seen.0, seen.1)),
    );
    // The original drawing is closed between q and Q, whatever it leaves behind.
    let start = doc.add_object(Stream::new(Dictionary::new(), "q\n".repeat(before).into_bytes()));
    let mut end = Stream::new(Dictionary::new(), format!("\n{draw}").into_bytes());
    let _ = end.compress();
    let end = doc.add_object(end);
    let old = match doc.get_dictionary(page).map_err(bad)?.get(b"Contents") {
        Ok(Object::Reference(id)) => match doc.get_object(*id) {
            Ok(Object::Array(list)) => list.clone(),
            _ => vec![Object::Reference(*id)],
        },
        Ok(Object::Array(list)) => list.clone(),
        _ => Vec::new(),
    };
    let mut contents = vec![Object::Reference(start)];
    contents.extend(old);
    contents.push(Object::Reference(end));
    let dict = doc.get_dictionary_mut(page).map_err(bad)?;
    dict.set("Resources", resources);
    dict.set("Contents", contents);
    Ok(())
}

/// Draws in points from the bottom left corner of the page as the reader sees it.
pub(crate) fn sketch(doc: &mut Document, page: ObjectId, alpha: f32, draw: impl Fn(f32, f32) -> String) -> Result<()> {
    let [_, _, w, h] = frame(doc, page);
    let (w, h) = if turn(doc, page) % 180 == 90 { (h, w) } else { (w, h) };
    // The outlines also need the transparency of lines.
    let drawing = draw(w, h);
    stamp(doc, page, &drawing, None, (0., alpha), |_, _| [1., 0., 0., 1., 0., 0.])
}

fn lock(doc: &mut Document, password: &str) -> Result<()> {
    if password.is_empty() {
        return Err("pdf-password".into());
    }
    let mut key = [0_u8; 32];
    rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut key);
    let filter: Arc<dyn CryptFilter> = Arc::new(Aes256CryptFilter);
    let state = EncryptionState::try_from(EncryptionVersion::V5 {
        encrypt_metadata: true,
        crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), filter)]),
        file_encryption_key: &key,
        stream_filter: b"StdCF".to_vec(),
        string_filter: b"StdCF".to_vec(),
        owner_password: password,
        user_password: password,
        permissions: Permissions::all(),
    })
    .map_err(err)?;
    doc.version = "2.0".into();
    doc.encrypt(&state).map_err(err)
}

/// A new folder, so files from an earlier run never mix with the new ones.
fn free_folder(output: &Path, name: &str) -> Result<PathBuf> {
    for i in 1..10000 {
        let folder = output.join(if i == 1 { name.to_string() } else { format!("{name} ({i})") });
        match fs::create_dir(&folder) {
            Ok(()) => return Ok(folder),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(err(e)),
        }
    }
    Err("pdf-open".into())
}

/// Does the work and returns the new files. The sources are never changed.
pub fn run(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Vec<PathBuf>> {
    let first = plan.files.first().ok_or("pdf-open")?;
    let stem: String = first.file_stem().unwrap_or_default().to_string_lossy().chars().take(80).collect();
    fs::create_dir_all(output).map_err(err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(err)?;
    let save = |mut doc: Document, name: &str, to: &Path| -> Result<PathBuf> {
        check(cancel)?;
        let path = temp.path().join(format!("{name}.pdf"));
        let mut file = std::io::BufWriter::new(fs::File::create(&path).map_err(err)?);
        doc.save_to(&mut file).map_err(err)?;
        drop(file);
        let done = engine::publish(&path, to)?;
        let _ = fs::remove_file(path);
        Ok(done)
    };
    let word = |cs: &str, text: &str| format!("{stem} - {}", if en { text } else { cs });
    if plan.action == Action::Merge {
        if plan.files.len() < 2 && !PICTURES.contains(&extension(first).as_str()) {
            return Err("pdf-two".into());
        }
        let mut sources = Vec::new();
        for path in &plan.files {
            check(cancel)?;
            let doc = if PICTURES.contains(&extension(path).as_str()) {
                picture(path, plan.paper)?
            } else {
                open(path, &plan.password)?
            };
            let count = doc.get_pages().len() as u32;
            sources.push((doc, (1..=count).collect()));
        }
        let counts: Vec<u32> = sources.iter().map(|s: &(Document, Vec<u32>)| s.1.len() as u32).collect();
        let mut merged = collect(sources)?;
        if plan.mixed && counts.len() == 2 {
            let (a, b) = (counts[0], counts[1]);
            let mut order = Vec::new();
            for i in 0..a.max(b) {
                order.extend((i < a).then_some(i + 1));
                order.extend((i < b).then(|| a + if plan.backwards { b - i } else { i + 1 }));
            }
            merged = collect(vec![(merged, order)])?;
        }
        return Ok(vec![save(merged, &word("spojené", "merged"), output)?]);
    }
    let mut doc = open(first, &plan.password)?;
    if matches!(plan.action, Action::Text | Action::Images | Action::Attached) {
        let folder = temp.path().join("parts");
        fs::create_dir(&folder).map_err(err)?;
        parts::take(&doc, plan, &stem, &folder, cancel)?;
        let mut made: Vec<_> = fs::read_dir(&folder).map_err(err)?.flatten().map(|e| e.path()).collect();
        made.sort();
        return match made.as_slice() {
            [] => Err("pdf-none".into()),
            [one] => Ok(vec![engine::publish(one, output)?]),
            _ => {
                let to = free_folder(output, &word("obsah", "content"))?;
                made.iter().map(|p| engine::publish(p, &to)).collect()
            }
        };
    }
    let all = doc.get_pages();
    let count = all.len() as u32;
    let chosen = pages(&plan.pages, count)?;
    let (doc, name) = match plan.action {
        Action::Merge => unreachable!(),
        Action::Extract | Action::Order => {
            let mut order = chosen;
            if plan.action == Action::Order {
                // Pages that were not mentioned stay at the end.
                let mut seen = BTreeSet::new();
                order.retain(|n| seen.insert(*n));
                order.extend((1..=count).filter(|n| !seen.contains(n)));
            }
            let name = if plan.action == Action::Order { word("pořadí", "reordered") } else { word("výběr", "pages") };
            (collect(vec![(doc, order)])?, name)
        }
        Action::Delete => {
            if plan.pages.trim().is_empty() {
                return Err("pdf-pages".into());
            }
            let left = (1..=count).filter(|n| !chosen.contains(n)).collect();
            (collect(vec![(doc, left)])?, word("bez stránek", "without pages"))
        }
        Action::Split => {
            let list: Vec<u32> = (1..=count).collect();
            let mut parts = Vec::new();
            for part in list.chunks(plan.every.max(1)) {
                check(cancel)?;
                parts.push((part.to_vec(), collect(vec![(doc.clone(), part.to_vec())])?));
            }
            let folder = free_folder(output, &word("části", "parts"))?;
            let digits = count.to_string().len();
            let mut made = Vec::new();
            for (part, piece) in parts {
                let (a, b) = (part[0], part[part.len() - 1]);
                let name = if a == b { format!("{stem} - {a:0digits$}") } else { format!("{stem} - {a:0digits$}-{b:0digits$}") };
                made.push(save(piece, &name, &folder)?);
            }
            return Ok(made);
        }
        Action::Rotate => {
            for n in chosen.into_iter().collect::<BTreeSet<_>>() {
                let angle = (turn(&doc, all[&n]) + plan.angle).rem_euclid(360);
                doc.get_dictionary_mut(all[&n]).map_err(|_| "pdf-open")?.set("Rotate", angle);
            }
            (doc, word("otočené", "rotated"))
        }
        Action::Number => {
            let font = font()?;
            let chosen: BTreeSet<u32> = chosen.into_iter().collect();
            for (i, n) in chosen.iter().enumerate() {
                check(cancel)?;
                let (drawing, width) = shapes(&font, &format!("{} / {}", i + 1, chosen.len()));
                stamp(&mut doc, all[n], &drawing, None, (0.2, 1.), |w, h| {
                    let size = (w.min(h) / 55.).clamp(7., 40.);
                    let edge = size * 3.;
                    let x = match plan.side {
                        0 => edge,
                        1 => (w - width * size) / 2.,
                        _ => w - edge - width * size,
                    };
                    [size, 0., 0., size, x, size * 2.]
                })?;
            }
            (doc, word("číslované", "numbered"))
        }
        Action::Mark => {
            if plan.text.trim().is_empty() {
                return Err("pdf-text".into());
            }
            let (drawing, width) = written(&font()?, plan.text.trim())?;
            for n in chosen.into_iter().collect::<BTreeSet<_>>() {
                check(cancel)?;
                stamp(&mut doc, all[&n], &drawing, None, (0.45, 0.28), |w, h| {
                    // Along the diagonal, at most a quarter of the page high.
                    let long = w.hypot(h);
                    let size = (long * 0.7 / width.max(0.1)).min(w.min(h) / 4.);
                    let (sin, cos) = (h / long, w / long);
                    let (x, y) = (width * size / 2., size * 0.35);
                    [cos * size, sin * size, -sin * size, cos * size, w / 2. - x * cos + y * sin, h / 2. - x * sin - y * cos]
                })?;
            }
            (doc, word("vodoznak", "watermark"))
        }
        Action::Header => {
            if plan.text.trim().is_empty() {
                return Err("pdf-text".into());
            }
            let font = font()?;
            let date = chrono::Local::now().format(if en { "%Y-%m-%d" } else { "%-d. %-m. %Y" }).to_string();
            let chosen: BTreeSet<u32> = chosen.into_iter().collect();
            for (i, n) in chosen.iter().enumerate() {
                check(cancel)?;
                let text = layout::fill(plan.text.trim(), i as u64, chosen.len(), &stem, &date);
                let (drawing, width) = written(&font, &text)?;
                stamp(&mut doc, all[n], &drawing, None, (0.2, 1.), |w, h| {
                    let edge = (w.min(h) / 55.).clamp(7., 40.) * 3.;
                    // A long text gets smaller instead of leaving the page.
                    let size = (edge / 3.).min((w - 2. * edge).max(10.) / width.max(0.1));
                    let x = [edge, (w - width * size) / 2., w - edge - width * size][plan.place.0.min(2)];
                    let y = if plan.place.1 == 0 { h - size * 2.7 } else { size * 2. };
                    [size, 0., 0., size, x, y]
                })?;
            }
            (doc, word("s textem", "with text"))
        }
        Action::Picture => {
            let path = plan.picture.as_ref().ok_or("pdf-picture")?;
            let (image, ratio) = layout::image(&mut doc, path)?;
            for n in chosen.into_iter().collect::<BTreeSet<_>>() {
                check(cancel)?;
                stamp(&mut doc, all[&n], "", Some(image), (0., 1.), |w, h| {
                    let edge = w.min(h) * 0.04;
                    let iw = (w * plan.size.clamp(1., 100.) / 100.).min(w).min(h / ratio);
                    let ih = iw * ratio;
                    let at = |place: usize, page: f32, size: f32| [edge.min(page - size), (page - size) / 2., (page - size - edge).max(0.)][place.min(2)];
                    [iw, 0., 0., ih, at(plan.place.0, w, iw), at(2 - plan.place.1.min(2), h, ih)]
                })?;
            }
            (doc, word("s obrázkem", "with picture"))
        }
        Action::Sheets => {
            let n = if plan.every == 4 { 4 } else { 2 };
            let list: Vec<_> = chosen.iter().map(|n| Some(all[n])).collect();
            (layout::sheets(doc, list.chunks(n).map(<[_]>::to_vec).collect(), n, plan.paper)?, word("na list", "per sheet"))
        }
        Action::Booklet => {
            let list: Vec<_> = chosen.iter().map(|n| all[n]).collect();
            (layout::sheets(doc, layout::booklet(&list), 2, plan.paper)?, word("brožura", "booklet"))
        }
        Action::Resize => {
            let list = chosen.iter().map(|n| vec![Some(all[n])]).collect();
            let paper = if plan.paper == Paper::Letter { Paper::Letter } else { Paper::A4 };
            (layout::sheets(doc, list, 1, paper)?, word("velikost", "resized"))
        }
        Action::Crop => {
            for n in chosen.into_iter().collect::<BTreeSet<_>>() {
                layout::crop(&mut doc, all[&n], plan.edges)?;
            }
            (doc, word("okraje", "margins"))
        }
        Action::Blank => (layout::blank(doc, &chosen)?, word("prázdné stránky", "blank pages")),
        Action::About => {
            parts::set_about(&mut doc, &plan.about);
            (doc, word("údaje", "details"))
        }
        Action::Text | Action::Images | Action::Attached | Action::Info => return Err("pdf-none".into()),
        Action::Lock => {
            lock(&mut doc, &plan.new_password)?;
            (doc, word("zamčené", "locked"))
        }
        Action::Unlock => {
            if !doc.was_encrypted() {
                return Err("pdf-unlocked".into());
            }
            doc.trailer.remove(b"Encrypt");
            (doc, word("odemčené", "unlocked"))
        }
    };
    Ok(vec![save(doc, &name, output)?])
}

#[cfg(test)]
mod tests;
