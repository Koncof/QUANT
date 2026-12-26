//! What is inside a PDF: details, text, pictures and attached files.
use super::{Action, Plan, frame, pages, turn};
use crate::engine::{Result, check, err};
use lopdf::{Document, Object, Stream};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    sync::atomic::AtomicBool,
};

const ABOUT: [&str; 4] = ["Title", "Author", "Subject", "Keywords"];

/// PDF text is either UTF-16 with a mark or close to Latin-1.
fn text(o: &Object) -> Option<String> {
    let Object::String(data, _) = o else { return None };
    Some(match data.as_slice() {
        [0xfe, 0xff, rest @ ..] => {
            let units: Vec<u16> = rest.chunks_exact(2).map(|b| u16::from_be_bytes([b[0], b[1]])).collect();
            String::from_utf16_lossy(&units)
        }
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into(),
        data => data
            .iter()
            .map(|b| match b {
                // Where the table of PDF differs from Latin-1.
                0x18..=0x1f => ['˘', 'ˇ', 'ˆ', '˙', '˝', '˛', '˚', '˜'][usize::from(b - 0x18)],
                0x80..=0x9e => {
                    const LETTERS: [char; 31] = ['•', '†', '‡', '…', '—', '–', 'ƒ', '⁄', '‹', '›', '−', '‰', '„', '“', '”', '‘', '’', '‚', '™', 'ﬁ', 'ﬂ', 'Ł', 'Œ', 'Š', 'Ÿ', 'Ž', 'ı', 'ł', 'œ', 'š', 'ž'];
                    LETTERS[usize::from(b - 0x80)]
                }
                0xa0 => '€',
                b => *b as char,
            })
            .collect(),
    })
}
fn string(s: &str) -> Object {
    if s.is_ascii() {
        return Object::string_literal(s);
    }
    let data = [0xfe, 0xff].into_iter().chain(s.encode_utf16().flat_map(u16::to_be_bytes)).collect();
    Object::String(data, lopdf::StringFormat::Hexadecimal)
}

pub fn about(doc: &Document) -> [String; 4] {
    let info = doc.trailer.get(b"Info").ok().and_then(|i| doc.dereference(i).ok()).and_then(|(_, i)| i.as_dict().ok());
    ABOUT.map(|key| {
        let value = info.and_then(|i| i.get(key.as_bytes()).ok()).and_then(|v| doc.dereference(v).ok());
        value.and_then(|(_, v)| text(v)).unwrap_or_default()
    })
}

/// Also removes the second copy of the details and everything programs left
/// there about themselves.
pub fn set_about(doc: &mut Document, about: &[String; 4]) {
    let mut info = lopdf::Dictionary::new();
    for (key, value) in ABOUT.iter().zip(about).filter(|(_, v)| !v.trim().is_empty()) {
        info.set(*key, string(value.trim()));
    }
    if info.is_empty() {
        doc.trailer.remove(b"Info");
    } else {
        let id = doc.add_object(info);
        doc.trailer.set("Info", id);
    }
    for object in doc.objects.values_mut() {
        let dict = match object {
            Object::Dictionary(d) => d,
            Object::Stream(s) => &mut s.dict,
            _ => continue,
        };
        for key in ["Metadata", "PieceInfo", "LastModified"] {
            dict.remove(key.as_bytes());
        }
    }
    doc.prune_objects();
}

pub fn describe(doc: &Document, size: u64, en: bool) -> String {
    let t = |cs: &str, text: &str| if en { text.to_string() } else { cs.to_string() };
    let number = |n: f64| if en { format!("{n:.1}") } else { format!("{n:.1}").replace('.', ",") };
    let mut out = vec![
        format!("{}: {}", t("Stránek", "Pages"), doc.get_pages().len()),
        format!("{}: {} MB", t("Velikost", "Size"), number(size as f64 / 1e6)),
        format!("{}: {}", t("Verze PDF", "PDF version"), doc.version),
        format!("{}: {}", t("Heslo", "Password"), if doc.was_encrypted() { t("ano", "yes") } else { t("ne", "no") }),
    ];
    for (name, value) in [t("Název", "Title"), t("Autor", "Author"), t("Předmět", "Subject"), t("Klíčová slova", "Keywords")].iter().zip(about(doc)) {
        if !value.trim().is_empty() {
            out.push(format!("{name}: {value}"));
        }
    }
    let mut sizes: BTreeMap<(i32, i32), usize> = BTreeMap::new();
    for id in doc.get_pages().into_values() {
        let [_, _, w, h] = frame(doc, id);
        let mm = |x: f32| (x * 25.4 / 72.).round() as i32;
        let (w, h) = if turn(doc, id) % 180 == 90 { (h, w) } else { (w, h) };
        *sizes.entry((mm(w), mm(h))).or_default() += 1;
    }
    for ((w, h), n) in sizes {
        out.push(format!("{}: {w} × {h} mm ({n}×)", t("Rozměr stránky", "Page size")));
    }
    let mut fonts = BTreeSet::new();
    let (mut images, mut forms) = (0, false);
    for object in doc.objects.values() {
        match object {
            Object::Dictionary(d) if d.has_type(b"Font") => {
                if let Ok(Object::Name(name)) = d.get(b"BaseFont") {
                    let name = String::from_utf8_lossy(name);
                    // `ABCDEF+Name` is a part of the font.
                    fonts.insert(name.split_once('+').filter(|(a, _)| a.len() == 6).map_or(name.to_string(), |(_, b)| b.into()));
                }
            }
            Object::Stream(s) if s.dict.get(b"Subtype").is_ok_and(|n| n.as_name().is_ok_and(|n| n == b"Image")) => images += 1,
            Object::Dictionary(d) => forms |= d.has(b"AcroForm"),
            _ => {}
        }
    }
    if !fonts.is_empty() {
        out.push(format!("{}: {}", t("Písma", "Fonts"), fonts.into_iter().collect::<Vec<_>>().join(", ")));
    }
    out.push(format!("{}: {images}", t("Obrázků", "Pictures")));
    out.push(format!("{}: {}", t("Příloh", "Attachments"), attached(doc).len()));
    let mut colors: BTreeMap<String, usize> = BTreeMap::new();
    let mut weight = [0_u64; 5];
    let contents: BTreeSet<_> = doc.get_pages().into_values().flat_map(|p| doc.get_page_contents(p)).collect();
    let fonts: BTreeSet<_> = doc.objects.values().filter_map(|o| o.as_dict().ok()).flat_map(|d| ["FontFile", "FontFile2", "FontFile3"].map(|k| d.get(k.as_bytes()).and_then(Object::as_reference))).flatten().collect();
    for (id, object) in &doc.objects {
        let Object::Stream(s) = object else { continue };
        let kind = |k: &[u8]| s.dict.get(k).and_then(Object::as_name).unwrap_or_default();
        let place = if kind(b"Subtype") == b"Image" {
            let space = s.dict.get(b"ColorSpace").ok().and_then(|c| doc.dereference(c).ok()).map(|(_, c)| c);
            if let Some(name) = space.and_then(|c| match c {
                Object::Name(n) => Some(n.as_slice()),
                Object::Array(all) => all.first().and_then(|n| n.as_name().ok()),
                _ => None,
            }) {
                *colors.entry(String::from_utf8_lossy(name).replace("Device", "").replace("ICCBased", "ICC")).or_default() += 1;
            }
            0
        } else if fonts.contains(id) {
            1
        } else if contents.contains(id) || kind(b"Subtype") == b"Form" {
            2
        } else if kind(b"Type") == b"EmbeddedFile" {
            3
        } else {
            4
        };
        weight[place] += s.content.len() as u64;
    }
    if !colors.is_empty() {
        out.push(format!("{}: {}", t("Barvy obrázků", "Colours of pictures"), colors.iter().map(|(k, n)| format!("{k} {n}×")).collect::<Vec<_>>().join(", ")));
    }
    let names = [t("obrázky", "pictures"), t("písma", "fonts"), t("obsah stránek", "page content"), t("přílohy", "attachments"), t("ostatní", "the rest")];
    weight[4] = size.saturating_sub(weight[..4].iter().sum());
    let parts: Vec<_> = names.iter().zip(weight).filter(|(_, w)| *w > 0).map(|(n, w)| format!("{n} {} kB ({} %)", number(w as f64 / 1e3), number(w as f64 * 100. / size.max(1) as f64))).collect();
    out.push(format!("{}: {}", t("Co zabírá místo", "What takes the space"), parts.join(", ")));
    let texts: Vec<String> = doc.get_pages().into_values().take(500).map(|p| crate::pdf_text::text(doc, p)).collect();
    let words: Vec<usize> = texts.iter().map(|p| p.split_whitespace().filter(|w| w.contains(char::is_alphanumeric)).count()).collect();
    let all: usize = words.iter().sum();
    out.push(format!("{}: {all} · {}: {} · {}: {} min", t("Slov", "Words"), t("znaků", "characters"), texts.iter().map(|p| p.chars().filter(|c| !c.is_whitespace()).count()).sum::<usize>(), t("čtení", "reading"), all.div_ceil(200)));
    if words.len() > 1 && all > 0 {
        out.push(format!("{}: {}", t("Slov na stránkách", "Words on pages"), words.iter().map(usize::to_string).collect::<Vec<_>>().join(", ")));
    }
    if forms {
        out.push(t("Obsahuje formulář", "Contains a form"));
    }
    out.join("\n")
}

fn attached(doc: &Document) -> Vec<(String, &Stream)> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let mut visit = |d: &lopdf::Dictionary| {
        let Some((_, files)) = d.get(b"EF").ok().and_then(|e| doc.dereference(e).ok()) else { return };
        let Ok(files) = files.as_dict() else { return };
        let Some(id) = files.get(b"UF").or_else(|_| files.get(b"F")).ok().and_then(|f| f.as_reference().ok()) else { return };
        if let Ok(stream) = doc.get_object(id).and_then(Object::as_stream)
            && seen.insert(id)
        {
            let name = d.get(b"UF").or_else(|_| d.get(b"F")).ok().and_then(|n| text(doc.dereference(n).ok()?.1));
            out.push((name.unwrap_or_default(), stream));
        }
    };
    fn walk(o: &Object, visit: &mut impl FnMut(&lopdf::Dictionary)) {
        match o {
            Object::Dictionary(d) => {
                visit(d);
                d.iter().for_each(|(_, o)| walk(o, visit));
            }
            Object::Array(all) => all.iter().for_each(|o| walk(o, visit)),
            _ => {}
        }
    }
    doc.objects.values().for_each(|o| walk(o, &mut visit));
    out
}

/// A name from the file can't lead to another folder or hide what it is.
fn file_name(name: &str, number: usize) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = last.chars().map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c }).take(100).collect();
    let clean = clean.trim().trim_matches('.').to_string();
    let clean = if clean.contains('.') { clean } else { format!("{clean}.bin") };
    format!("{number:02} {clean}")
}

enum Found {
    Ready(&'static str, Vec<u8>),
    Pixels(image::DynamicImage),
}
fn picture(doc: &Document, s: &Stream) -> Option<Found> {
    let get = |s: &Stream, key: &[u8]| Some(doc.dereference(s.dict.get(key).ok()?).ok()?.1.clone());
    let side = |s: &Stream, key: &[u8]| get(s, key)?.as_i64().ok().and_then(|n| u32::try_from(n).ok()).filter(|n| (1..=30_000).contains(n));
    match s.filters().unwrap_or_default().as_slice() {
        [b"DCTDecode"] => return Some(Found::Ready("jpg", s.content.clone())),
        [b"JPXDecode"] => return Some(Found::Ready("jp2", s.content.clone())),
        [] | [b"FlateDecode"] | [b"LZWDecode"] => {}
        _ => return None,
    }
    let (w, h) = (side(s, b"Width")?, side(s, b"Height")?);
    let stencil = get(s, b"ImageMask").is_some_and(|m| m.as_bool().unwrap_or(false));
    let bits = if stencil { 1 } else { get(s, b"BitsPerComponent")?.as_i64().ok()? as usize };
    if !matches!(bits, 1 | 2 | 4 | 8 | 16) {
        return None;
    }
    let data = if s.filters().is_ok_and(|f| !f.is_empty()) { s.decompressed_content().ok()? } else { s.content.clone() };
    // The number of values for a pixel and the colours they stand for.
    let space = if stencil { Object::Name(b"DeviceGray".to_vec()) } else { get(s, b"ColorSpace")? };
    let (parts, table) = match &space {
        Object::Array(all) if all.first().is_some_and(|n| n.as_name().is_ok_and(|n| n == b"Indexed" || n == b"I")) => {
            let base = values(doc, doc.dereference(all.get(1)?).ok()?.1)?;
            let table = match doc.dereference(all.get(3)?).ok()?.1 {
                Object::String(data, _) => data.clone(),
                Object::Stream(s) if s.filters().is_ok_and(|f| !f.is_empty()) => s.decompressed_content().ok()?,
                Object::Stream(s) => s.content.clone(),
                _ => return None,
            };
            (1, Some(table.chunks_exact(base).map(rgb).collect::<Vec<_>>()))
        }
        space => (values(doc, space)?, None),
    };
    let line = (w as usize * parts * bits).div_ceil(8);
    let data = data.get(..line * h as usize)?;
    let most = (1_u32 << bits.min(8)) - 1;
    let turned = get(s, b"Decode").and_then(|d| Some(d.as_array().ok()?.first()?.as_float().ok()? > 0.5)).unwrap_or(false);
    let mut out = image::RgbImage::new(w, h);
    let mut pixel = vec![0_u8; parts];
    for (y, row) in data.chunks_exact(line).enumerate() {
        for x in 0..w as usize {
            for (i, to) in pixel.iter_mut().enumerate() {
                let at = (x * parts + i) * bits;
                let value = match bits {
                    8 | 16 => row[at / 8],
                    _ => row[at / 8] >> (8 - bits - at % 8) & most as u8,
                };
                *to = if table.is_some() { value } else { (u32::from(value) * 255 / most) as u8 };
                if turned && table.is_none() {
                    *to = 255 - *to;
                }
            }
            let color = match &table {
                Some(table) => *table.get(usize::from(pixel[0]))?,
                None => rgb(&pixel),
            };
            out.put_pixel(x as u32, y as u32, image::Rgb(color));
        }
    }
    Some(Found::Pixels(out.into()))
}
/// How many numbers make one colour.
fn values(doc: &Document, space: &Object) -> Option<usize> {
    let kind = |n: &[u8]| match n {
        b"DeviceGray" | b"CalGray" | b"G" => Some(1),
        b"DeviceRGB" | b"CalRGB" | b"RGB" => Some(3),
        b"DeviceCMYK" | b"CMYK" => Some(4),
        _ => None,
    };
    match space {
        Object::Name(n) => kind(n),
        Object::Array(all) => match all.first()?.as_name().ok()? {
            b"ICCBased" => {
                let n = doc.dereference(all.get(1)?).ok()?.1.as_stream().ok()?.dict.get(b"N").ok()?.as_i64().ok()?;
                matches!(n, 1 | 3 | 4).then_some(n as usize)
            }
            n => kind(n),
        },
        _ => None,
    }
}
fn rgb(p: &[u8]) -> [u8; 3] {
    match p {
        [c, m, y, k] => [c, m, y].map(|v| ((255 - u32::from(*v)) * (255 - u32::from(*k)) / 255) as u8),
        [r, g, b] => [*r, *g, *b],
        [g, ..] => [*g; 3],
        [] => [0; 3],
    }
}

/// Writes text, pictures or attached files into the folder.
pub fn take(doc: &Document, plan: &Plan, stem: &str, folder: &Path, cancel: &AtomicBool) -> Result<()> {
    match plan.action {
        Action::Attached => {
            for (i, (name, stream)) in attached(doc).into_iter().enumerate() {
                check(cancel)?;
                let data = if stream.filters().is_ok_and(|f| !f.is_empty()) { stream.decompressed_content().map_err(err)? } else { stream.content.clone() };
                fs::write(folder.join(file_name(&name, i + 1)), data).map_err(err)?;
            }
        }
        Action::Images => {
            // A mask belongs to its picture.
            let masks: BTreeSet<_> = doc.objects.values().filter_map(|o| o.as_stream().ok()?.dict.get(b"SMask").ok()?.as_reference().ok()).collect();
            let mut number = 0;
            let mut left = Vec::new();
            for (id, object) in &doc.objects {
                check(cancel)?;
                let Ok(s) = object.as_stream() else { continue };
                let image = s.dict.get(b"Subtype").is_ok_and(|n| n.as_name().is_ok_and(|n| n == b"Image"));
                if !image || masks.contains(id) {
                    continue;
                }
                let Some(found) = picture(doc, s) else {
                    let size = |key: &[u8]| s.dict.get(key).and_then(Object::as_i64).unwrap_or(0);
                    let kind = s.filters().unwrap_or_default().iter().map(|f| String::from_utf8_lossy(f).into_owned()).collect::<Vec<_>>().join(", ");
                    left.push(format!("{} × {}  {kind}", size(b"Width"), size(b"Height")));
                    continue;
                };
                number += 1;
                let path = |ext: &str| folder.join(format!("{stem} - {number:03}.{ext}"));
                match found {
                    Found::Ready(ext, data) => fs::write(path(ext), data).map_err(err)?,
                    Found::Pixels(img) => {
                        let mask = s.dict.get(b"SMask").and_then(Object::as_reference).ok().and_then(|id| doc.get_object(id).ok()?.as_stream().ok());
                        let mask = mask.and_then(|m| if let Some(Found::Pixels(m)) = picture(doc, m) { Some(m.into_luma8()) } else { None });
                        let mut img = img.into_rgba8();
                        if let Some(mask) = mask.filter(|m| m.dimensions() == img.dimensions()) {
                            img.pixels_mut().zip(mask.pixels()).for_each(|(p, m)| p.0[3] = m.0[0]);
                        }
                        img.save(path("png")).map_err(err)?;
                    }
                }
            }
            // Fax and scanner pictures are named, so nobody thinks that they were never there.
            if number > 0 && !left.is_empty() {
                fs::write(folder.join(format!("{stem} - !.txt")), left.join("\n")).map_err(err)?;
            }
        }
        _ => {
            let count = doc.get_pages().len() as u32;
            let mut out = Vec::new();
            for n in pages(&plan.pages, count)? {
                check(cancel)?;
                out.push(doc.get_pages().get(&n).map(|p| crate::pdf_text::text(&doc, *p)).unwrap_or_default());
            }
            if out.iter().any(|p| !p.is_empty()) {
                fs::write(folder.join(format!("{stem}.txt")), out.join("\n\n")).map_err(err)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
pub fn attach(doc: &mut Document, name: &str, data: &[u8]) {
    use lopdf::dictionary;
    let file = doc.add_object(Stream::new(dictionary! { "Type" => "EmbeddedFile" }, data.to_vec()));
    let spec = doc.add_object(dictionary! { "Type" => "Filespec", "UF" => string(name), "EF" => dictionary! { "F" => file } });
    let root = doc.trailer.get(b"Root").and_then(Object::as_reference).unwrap();
    let names = dictionary! { "EmbeddedFiles" => dictionary! { "Names" => vec![string(name), spec.into()] } };
    doc.get_dictionary_mut(root).unwrap().set("Names", names);
}
