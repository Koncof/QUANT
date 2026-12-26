//! A small writer of PDF pages with an embedded font, so that accents print everywhere.
use super::*;
use ab_glyph::{Font, FontArc, GlyphId};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use std::{collections::BTreeMap, fs, path::Path, sync::atomic::Ordering};

pub const INK: [f32; 3] = [0.10, 0.12, 0.16];
pub const SOFT: [f32; 3] = [0.42, 0.46, 0.53];
pub const BLUE: [f32; 3] = [0.10, 0.30, 0.56];

/// How letters look.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Look {
    pub bold: bool,
    pub italic: bool,
    /// Letters of the same width, for code.
    pub mono: bool,
}

fn embed(doc: &mut Document, font: &FontArc, data: Vec<u8>, glyphs: BTreeMap<u16, char>) -> Option<ObjectId> {
    let file = doc.add_object(Stream::new(dictionary! {"Length1"=>data.len() as i64}, data));
    let descriptor = doc.add_object(dictionary! {
        "Type"=>"FontDescriptor","FontName"=>"Ubuntu-Light","Flags"=>32,
        "FontBBox"=>vec![(-500).into(),(-350).into(),1500.into(),1200.into()],
        "ItalicAngle"=>0,"Ascent"=>930,"Descent"=>-250,"CapHeight"=>700,"StemV"=>80,"FontFile2"=>file
    });
    let mut widths: Vec<Object> = vec![];
    let mut map = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /QuantUnicode def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    let entries: Vec<_> = glyphs.into_iter().collect();
    for group in entries.chunks(100) {
        map += &format!("{} beginbfchar\n", group.len());
        for &(gid, c) in group {
            let width = font.h_advance_unscaled(ab_glyph::GlyphId(gid)) * 1000. / font.units_per_em()?;
            widths.push((gid as i64).into());
            widths.push(Object::Array(vec![width.into()]));
            let utf16 = c
                .encode_utf16(&mut [0; 2])
                .iter()
                .map(|u| format!("{u:04X}"))
                .collect::<String>();
            map += &format!("<{gid:04X}> <{utf16}>\n");
        }
        map += "endbfchar\n";
    }
    map += "endcmap\nCMapName currentdict /CMap defineresource pop\nend end";
    let cmap = doc.add_object(Stream::new(Dictionary::new(), map.into_bytes()));
    let cid=doc.add_object(dictionary!{
        "Type"=>"Font","Subtype"=>"CIDFontType2","BaseFont"=>"Ubuntu-Light",
        "CIDSystemInfo"=>dictionary!{"Registry"=>Object::string_literal("Adobe"),"Ordering"=>Object::string_literal("Identity"),"Supplement"=>0},
        "CIDToGIDMap"=>"Identity","FontDescriptor"=>descriptor,"W"=>widths
    });
    Some(doc.add_object(
        dictionary! {"Type"=>"Font","Subtype"=>"Type0","BaseFont"=>"Ubuntu-Light",
        "Encoding"=>"Identity-H","DescendantFonts"=>vec![cid.into()],"ToUnicode"=>cmap},
    ))
}


/// Pages in the making. Positions are in points from the top left corner.
pub struct Paper {
    /// The main font, one with letters of the same width and two with signs that
    /// the others lack, such as arrows and emoji.
    fonts: Vec<(FontArc, Vec<u8>)>,
    used: Vec<BTreeMap<u16, char>>,
    /// Page, area and address.
    links: Vec<(usize, [f32; 4], String)>,
    doc: Document,
    images: Dictionary,
    /// Pictures by their key: the name in the document and the size in pixels.
    known: std::collections::HashMap<String, Option<(String, f32, f32)>>,
    /// Transparency, in hundredths.
    alphas: std::collections::BTreeSet<u8>,
    /// Bookmarks: level, title, page and distance from the top.
    marks: Vec<(usize, String, usize, f32)>,
    /// The page that is written to, the last one when it is not set.
    pub at: Option<usize>,
    pub pages: Vec<String>,
    pub width: f32,
    pub height: f32,
    en: bool,
}
impl Paper {
    pub fn new(width: f32, height: f32, en: bool) -> Result<Self, String> {
        let fonts = eframe::egui::FontDefinitions::default();
        let load = |name: &str| {
            let data = fonts.font_data.get(name)?.font.to_vec();
            Some((FontArc::try_from_vec(data.clone()).ok()?, data))
        };
        let all: Vec<_> = ["Ubuntu-Light", "Hack", "NotoEmoji-Regular", "emoji-icon-font"].into_iter().filter_map(load).collect();
        if all.len() != 4 {
            return Err("Font".into());
        }
        Ok(Self {
            used: vec![BTreeMap::new(); all.len()],
            fonts: all,
            links: Vec::new(),
            doc: Document::with_version("1.7"),
            images: Dictionary::new(),
            known: Default::default(),
            alphas: Default::default(),
            marks: Vec::new(),
            at: None,
            pages: vec![String::new()],
            width,
            height,
            en,
        })
    }

    /// The font that has the character, its glyph and advance for size 1.
    fn glyph(&self, c: char, mono: bool) -> Option<(usize, GlyphId, f32)> {
        let c = match c {
            '\t' | '\u{a0}' | '\u{202f}' => ' ',
            '\u{2011}' => '-',
            c => c,
        };
        let order = if mono { [1, 0, 2, 3] } else { [0, 1, 2, 3] };
        order.into_iter().find_map(|i| {
            let font = &self.fonts[i].0;
            let id = font.glyph_id(c);
            (id.0 != 0).then(|| Some((i, id, font.h_advance_unscaled(id) / font.units_per_em()?))).flatten()
        })
    }
    pub fn measure(&self, text: &str, size: f32) -> f32 {
        self.measure_look(text, size, Look::default())
    }
    pub fn measure_look(&self, text: &str, size: f32, look: Look) -> f32 {
        text.chars().filter_map(|c| self.glyph(c, look.mono)).map(|g| g.2 * size).sum()
    }
    pub fn has(&self, c: char) -> bool {
        c == '\t' || self.glyph(c, false).is_some()
    }
    pub fn text(&mut self, x: f32, y: f32, size: f32, color: [f32; 3], bold: bool, text: &str) -> Result<(), String> {
        self.run(x, y, size, color, Look { bold, ..Default::default() }, text)
    }
    pub fn run(&mut self, x: f32, y: f32, size: f32, color: [f32; 3], look: Look, text: &str) -> Result<(), String> {
        let mut runs: Vec<(usize, String)> = vec![];
        for c in text.chars().filter(|c| !c.is_control() || *c == '\t') {
            let Some((font, id, _)) = self.glyph(c, look.mono) else {
                return Err(format!("{} {c} (U+{:04X})", tr(self.en, "Tenhle znak písmo v PDF neumí, nahraď ho:", "The PDF font lacks this character, replace it:"), c as u32));
            };
            self.used[font].insert(id.0, c);
            if runs.last().is_none_or(|r| r.0 != font) {
                runs.push((font, String::new()));
            }
            if let Some(run) = runs.last_mut() {
                run.1 += &format!("{:04X}", id.0);
            }
        }
        let [r, g, b] = color;
        // The heavier look of headings is a thin outline.
        let slant = if look.italic { 0.2 } else { 0. };
        let look = if look.bold { format!("2 Tr {r} {g} {b} RG {} w", size * 0.035) } else { "0 Tr".into() };
        let mut out = format!("q {r} {g} {b} rg BT {look} 1 0 {slant} 1 {x:.2} {:.2} Tm ", self.height - y);
        for (font, hex) in runs {
            out += &format!("/F{font} {size} Tf <{hex}> Tj ");
        }
        self.add(&(out + "ET Q\n"));
        Ok(())
    }
    pub fn right(&mut self, x: f32, y: f32, size: f32, color: [f32; 3], bold: bool, text: &str) -> Result<(), String> {
        let x = x - self.measure(text, size);
        self.text(x, y, size, color, bold, text)
    }
    pub fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, [r, g, b]: [f32; 3]) {
        let y = self.height - y - h;
        self.add(&format!("q {r} {g} {b} rg {x:.2} {y:.2} {w:.2} {h:.2} re f Q\n"));
    }
    /// Under everything on a page that is already written.
    pub fn fill_on(&mut self, page: usize, x: f32, y: f32, w: f32, h: f32, [r, g, b]: [f32; 3]) {
        let y = self.height - y - h;
        if let Some(page) = self.pages.get_mut(page) {
            page.insert_str(0, &format!("q {r} {g} {b} rg {x:.2} {y:.2} {w:.2} {h:.2} re f Q\n"));
        }
    }
    pub fn link(&mut self, x: f32, y: f32, w: f32, h: f32, to: &str) {
        let known = ["https://", "http://", "mailto:", "tel:"].iter().any(|s| to.to_ascii_lowercase().starts_with(s));
        if known && to.is_ascii() {
            self.links.push((self.pages.len() - 1, [x, self.height - y - h, x + w, self.height - y], to.into()));
        }
    }
    pub fn add(&mut self, commands: &str) {
        let last = self.pages.len().saturating_sub(1);
        if let Some(page) = self.pages.get_mut(self.at.unwrap_or(last)) {
            page.push_str(commands);
        }
    }
    /// A bookmark to the place where the page is written now.
    pub fn mark(&mut self, level: usize, title: &str, y: f32) {
        let title: String = title.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect();
        if !title.is_empty() && self.marks.len() < 5000 {
            self.marks.push((level, title, self.pages.len() - 1, y));
        }
    }
    /// The start of a drawing that is partly transparent.
    pub fn alpha(&mut self, alpha: f32) -> String {
        let n = (alpha.clamp(0., 1.) * 100.).round() as u8;
        if n == 100 {
            return String::new();
        }
        self.alphas.insert(n);
        format!("/A{n} gs ")
    }
    /// Stores a picture once and gives its name and size in pixels.
    pub fn picture(&mut self, key: &str, bytes: &[u8]) -> Option<(String, f32, f32)> {
        if let Some(done) = self.known.get(key) {
            return done.clone();
        }
        let made = self.embed_picture(bytes);
        self.known.insert(key.into(), made.clone());
        made
    }
    fn embed_picture(&mut self, bytes: &[u8]) -> Option<(String, f32, f32)> {
        let name = format!("P{}", self.known.len());
        let dictionary = |w: u32, h: u32, space: &str| dictionary! {"Type"=>"XObject","Subtype"=>"Image","Width"=>i64::from(w),"Height"=>i64::from(h),"ColorSpace"=>space,"BitsPerComponent"=>8};
        let (stream, w, h) = if let Some((w, h, parts)) = jpeg(bytes) {
            let mut d = dictionary(w, h, if parts == 1 { "DeviceGray" } else { "DeviceRGB" });
            d.set("Filter", "DCTDecode");
            (Stream::new(d, bytes.to_vec()), w, h)
        } else {
            let picture = decode(bytes)?;
            let (w, h) = picture.dimensions();
            let mut d = dictionary(w, h, "DeviceRGB");
            if picture.pixels().any(|p| p[3] < 255) {
                let mask = Stream::new(dictionary(w, h, "DeviceGray"), picture.pixels().map(|p| p[3]).collect());
                d.set("SMask", self.doc.add_object(mask));
            }
            (Stream::new(d, picture.pixels().flat_map(|p| [p[0], p[1], p[2]]).collect()), w, h)
        };
        let id = self.doc.add_object(stream);
        self.images.set(name.as_str(), id);
        Some((name, w as f32, h as f32))
    }
    /// Draws a stored picture.
    pub fn place(&mut self, name: &str, x: f32, y: f32, w: f32, h: f32) {
        let bottom = self.height - y - h;
        self.add(&format!("q {w:.3} 0 0 {h:.3} {x:.3} {bottom:.3} cm /{name} Do Q\n"));
    }
    /// Words that fit the width, a longer word is divided.
    pub fn wrap(&self, text: &str, size: f32, width: f32) -> Vec<String> {
        let mut out = vec![];
        let mut row = String::new();
        let indent: String = text.chars().take_while(|c| *c == ' ').collect();
        for word in text.split_whitespace() {
            let joined = if row.is_empty() { format!("{indent}{word}") } else { format!("{row} {word}") };
            if self.measure(&joined, size) <= width {
                row = joined;
                continue;
            }
            if !row.is_empty() {
                out.push(std::mem::take(&mut row));
            }
            for c in word.chars() {
                row.push(c);
                if self.measure(&row, size) > width && row.chars().count() > 1 {
                    row.pop();
                    out.push(std::mem::replace(&mut row, c.into()));
                }
            }
        }
        out.push(row);
        out
    }
    pub fn qr(&mut self, x: f32, y: f32, size: f32, text: &str) -> Result<(), String> {
        let qr = qrcode::QrCode::new(text.as_bytes()).map_err(|e| e.to_string())?;
        let n = qr.width();
        let unit = size / (n + 8) as f32;
        let mut out = format!("q 0 g {unit} 0 0 {unit} {x} {} cm\n", self.height - y - size);
        for row in 0..n {
            for col in 0..n {
                if qr[(col, row)] == qrcode::Color::Dark {
                    out += &format!("{} {} 1 1 re\n", col + 4, n - row + 3);
                }
            }
        }
        self.add(&(out + "f Q\n"));
        Ok(())
    }
    /// Puts a picture in the box with its right top corner at `x`, `y`.
    pub fn logo(&mut self, path: &Path, x: f32, y: f32, w: f32, h: f32) -> Result<(), String> {
        let fail = || tr(self.en, "Logo nejde načíst. Vyber obrázek PNG nebo JPG do 5 MB.", "Cannot read the logo. Choose a PNG or JPG picture up to 5 MB.").to_string();
        let meta = fs::metadata(path).map_err(|_| fail())?;
        if !meta.is_file() || meta.len() > 5_000_000 {
            return Err(fail());
        }
        let image = crate::pictures::read(path, |size, _, _| 4. * size).map_err(|_| fail())?.thumbnail(900, 450).to_rgba8();
        let mut pixels = Vec::with_capacity(image.len());
        for px in image.pixels() {
            let [r, g, b, a] = px.0.map(u32::from);
            pixels.extend([r, g, b].map(|v| ((v * a + (255 - a) * 255) / 255) as u8));
        }
        let id = self.doc.add_object(Stream::new(
            dictionary! {"Type"=>"XObject","Subtype"=>"Image","Width"=>image.width() as i64,
            "Height"=>image.height() as i64,"ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8},
            pixels,
        ));
        self.images.set("Logo", id);
        let scale = (w / image.width() as f32).min(h / image.height() as f32);
        let (w, h) = (image.width() as f32 * scale, image.height() as f32 * scale);
        let bottom = self.height - y - h;
        self.add(&format!("q {w:.2} 0 0 {h:.2} {:.2} {bottom:.2} cm /Logo Do Q\n", x - w));
        Ok(())
    }

    pub fn finish(mut self) -> Result<Vec<u8>, String> {
        let mut fonts = Dictionary::new();
        for (i, ((font, data), used)) in self.fonts.into_iter().zip(self.used).enumerate() {
            if i == 0 || !used.is_empty() {
                fonts.set(format!("F{i}"), embed(&mut self.doc, &font, data, used).ok_or("Font")?);
            }
        }
        let mut resources = dictionary! {"Font"=>fonts};
        if !self.images.is_empty() {
            resources.set("XObject", self.images);
        }
        if !self.alphas.is_empty() {
            let mut states = Dictionary::new();
            for n in &self.alphas {
                let a = f32::from(*n) / 100.;
                states.set(format!("A{n}"), dictionary! {"Type"=>"ExtGState","ca"=>a,"CA"=>a});
            }
            resources.set("ExtGState", states);
        }
        let res = self.doc.add_object(resources);
        let tree = self.doc.new_object_id();
        let mut kids: Vec<Object> = vec![];
        for (n, page) in self.pages.into_iter().enumerate() {
            let content = self.doc.add_object(Stream::new(Dictionary::new(), page.into_bytes()));
            let mut page = dictionary! {"Type"=>"Page","Parent"=>tree,"Resources"=>res,
            "MediaBox"=>vec![0.into(),0.into(),self.width.into(),self.height.into()],"Contents"=>content};
            let notes: Vec<Object> = self.links.iter().filter(|l| l.0 == n).map(|(_, r, to)| dictionary! {
                "Type"=>"Annot","Subtype"=>"Link","Rect"=>r.map(Object::from).to_vec(),"Border"=>vec![0.into(),0.into(),0.into()],
                "A"=>dictionary!{"S"=>"URI","URI"=>Object::string_literal(to.as_str())}
            }.into()).collect();
            if !notes.is_empty() {
                page.set("Annots", notes);
            }
            let id = self.doc.add_object(page);
            kids.push(id.into());
        }
        let places: Vec<ObjectId> = kids.iter().filter_map(|k| k.as_reference().ok()).collect();
        self.doc.objects.insert(tree, dictionary! {"Type"=>"Pages","Count"=>kids.len() as i64,"Kids"=>kids}.into());
        let mut root = dictionary! {"Type"=>"Catalog","Pages"=>tree};
        if let Some(outline) = bookmarks(&mut self.doc, &self.marks, &places, self.height) {
            root.set("Outlines", outline);
            root.set("PageMode", "UseOutlines");
        }
        let root = self.doc.add_object(root);
        self.doc.trailer.set("Root", root);
        self.doc.compress();
        let mut out = vec![];
        self.doc.save_to(&mut out).map_err(|e| e.to_string())?;
        Ok(out)
    }
}

/// Size and the count of colours of a JPEG that a PDF can hold as it is.
fn jpeg(data: &[u8]) -> Option<(u32, u32, u8)> {
    if !data.starts_with(&[0xff, 0xd8]) || data.windows(6).take(400).any(|w| w == b"Exif\0\0") {
        return None;
    }
    let mut at = 2;
    loop {
        let [255, kind, a, b] = *data.get(at..at + 4)? else { return None };
        if matches!(kind, 0xc0..=0xc2) {
            let s = data.get(at + 4..at + 10)?;
            let size = |i: usize| u32::from(u16::from_be_bytes([s[i], s[i + 1]]));
            return (s[0] == 8 && matches!(s[5], 1 | 3) && size(1) > 0 && size(3) > 0).then_some((size(3), size(1), s[5]));
        }
        if matches!(kind, 0xc3..=0xcf | 0xd8..=0xda) && kind != 0xc4 && kind != 0xcc {
            return None;
        }
        at += 2 + usize::from(u16::from_be_bytes([a, b]));
    }
}
/// Any other picture, a drawing in SVG too. Huge ones are made smaller.
fn decode(bytes: &[u8]) -> Option<image::RgbaImage> {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(2000)]);
    if head.trim_start().starts_with('<') && head.contains("<svg") {
        let tree = resvg::usvg::Tree::from_data(bytes, &Default::default()).ok()?;
        let scale = (1600. / tree.size().width().max(tree.size().height())).clamp(0.05, 8.);
        let (w, h) = ((tree.size().width() * scale).ceil() as u32, (tree.size().height() * scale).ceil() as u32);
        let mut map = resvg::tiny_skia::Pixmap::new(w.max(1), h.max(1))?;
        resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut map.as_mut());
        let pixels = map.pixels().iter().flat_map(|p| { let p = p.demultiply(); [p.red(), p.green(), p.blue(), p.alpha()] }).collect();
        return image::RgbaImage::from_raw(map.width(), map.height(), pixels);
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(20_000);
    limits.max_image_height = Some(20_000);
    limits.max_alloc = Some(400_000_000);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let turned = image::ImageDecoder::orientation(&mut decoder).ok();
    let mut picture = image::DynamicImage::from_decoder(decoder).ok()?;
    if let Some(turned) = turned {
        picture.apply_orientation(turned);
    }
    if picture.width().max(picture.height()) > 3000 {
        picture = picture.thumbnail(3000, 3000);
    }
    Some(picture.into_rgba8())
}

/// The tree of bookmarks from a plain list with levels.
fn bookmarks(doc: &mut Document, marks: &[(usize, String, usize, f32)], pages: &[ObjectId], height: f32) -> Option<ObjectId> {
    if marks.is_empty() {
        return None;
    }
    let root = doc.new_object_id();
    let ids: Vec<ObjectId> = marks.iter().map(|_| doc.new_object_id()).collect();
    // The nearest mark before with a lower level holds this one.
    let mut open: Vec<usize> = Vec::new();
    let mut parents = Vec::new();
    for (i, mark) in marks.iter().enumerate() {
        while open.last().is_some_and(|o| marks[*o].0 >= mark.0) {
            open.pop();
        }
        parents.push(open.last().copied());
        open.push(i);
    }
    let mut inside: std::collections::HashMap<Option<usize>, Vec<usize>> = Default::default();
    for (i, parent) in parents.iter().enumerate() {
        inside.entry(*parent).or_default().push(i);
    }
    for (i, (_, title, page, y)) in marks.iter().enumerate() {
        let family = &inside[&parents[i]];
        let place = family.binary_search(&i).ok()?;
        let title: Vec<u8> = [0xfe, 0xff].into_iter().chain(title.encode_utf16().flat_map(u16::to_be_bytes)).collect();
        let mut d = dictionary! {"Title"=>Object::String(title, lopdf::StringFormat::Hexadecimal),"Parent"=>parents[i].map_or(root, |p| ids[p]),
            "Dest"=>vec![(*pages.get(*page)?).into(),"XYZ".into(),0.into(),(height - y).into(),Object::Null]};
        if place > 0 {
            d.set("Prev", ids[family[place - 1]]);
        }
        if let Some(next) = family.get(place + 1) {
            d.set("Next", ids[*next]);
        }
        if let Some(own) = inside.get(&Some(i)) {
            d.set("First", ids[own[0]]);
            d.set("Last", ids[own[own.len() - 1]]);
            d.set("Count", own.len() as i64);
        }
        doc.objects.insert(ids[i], d.into());
    }
    let top = &inside[&None];
    doc.objects.insert(root, dictionary! {"Type"=>"Outlines","First"=>ids[top[0]],"Last"=>ids[top[top.len() - 1]],"Count"=>marks.len() as i64}.into());
    Some(root)
}

/// Paragraphs one under another on A4. The first line is the title and lines
/// starting with `# ` are headings.
pub(crate) fn plain(s: &str, en: bool, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
    if s.trim().is_empty() || s.len() > 2_000_000 {
        return Err(tr(en, "Text je prázdný nebo příliš dlouhý.", "The text is empty or too long.").into());
    }
    let mut paper = Paper::new(595., 842., en)?;
    let mut y = 62.;
    for (i, line) in s.lines().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("×".into());
        }
        let heading = line.strip_prefix("# ");
        let (size, color, bold) = match (i, heading) {
            (0, _) => (21., BLUE, true),
            (_, Some(_)) => (14., BLUE, true),
            _ => (11., INK, false),
        };
        if i > 0 && heading.is_some() {
            y += 8.;
        }
        for row in paper.wrap(heading.unwrap_or(line), size, 503.) {
            if y > 790. {
                if paper.pages.len() >= 500 {
                    return Err(tr(en, "Text má přes 500 stránek.", "The text takes over 500 pages.").into());
                }
                paper.pages.push(String::new());
                y = 56.;
            }
            paper.text(46., y, size, color, bold, &row)?;
            y += size * 1.45;
        }
        if i == 0 {
            y += 8.;
        }
    }
    paper.finish()
}

/// Business card 90 × 50 mm: the name and lines under it.
fn card(s: &str, en: bool) -> Result<Vec<u8>, String> {
    let mut paper = Paper::new(255., 142., en)?;
    paper.fill(0., 0., 255., 5., BLUE);
    // The text shrinks until it fits.
    let rows = [1., 0.9, 0.8, 0.7, 0.6].into_iter().find_map(|k| {
        let rows: Vec<(bool, f32, String)> = s
            .lines()
            .enumerate()
            .flat_map(|(i, line)| {
                let size = k * if i == 0 { 16. } else { 10.5 };
                paper.wrap(line, size, 223.).into_iter().map(move |row| (i == 0, size, row))
            })
            .collect();
        (rows.iter().map(|r| r.1 * 1.35).sum::<f32>() <= 108.).then_some(rows)
    });
    let Some(rows) = rows else {
        return Err(tr(en, "Na vizitku se tolik textu nevejde.", "That much text does not fit a card.").into());
    };
    let mut y = 18.;
    for (name, size, row) in rows {
        y += size * 1.35;
        paper.text(16., y, size, if name { BLUE } else { INK }, name, &row)?;
    }
    paper.finish()
}

/// Labels 63 × 34 mm, three in a row and eight rows on A4. An empty line divides them.
fn labels(s: &str, en: bool, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
    let mut paper = Paper::new(595., 842., en)?;
    let text = s.replace("\r\n", "\n");
    let all: Vec<&str> = text.split("\n\n").map(|l| l.trim_matches('\n')).filter(|l| !l.trim().is_empty()).collect();
    if all.len() > 2400 {
        return Err(tr(en, "Najednou jde nejvíc 2 400 štítků.", "At most 2,400 labels at once.").into());
    }
    for (i, label) in all.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("×".into());
        }
        if i > 0 && i % 24 == 0 {
            paper.pages.push(String::new());
        }
        let (x, y) = (29. + (i % 3) as f32 * 179., 37. + (i % 24 / 3) as f32 * 96.);
        paper.add(&format!("q 0.8 G 0.4 w {x} {} 179 96 re S Q\n", 842. - y - 96.));
        // The text shrinks until the whole label fits.
        let fitted = [11., 10., 9., 8., 7., 6.].into_iter().find_map(|size| {
            let rows: Vec<String> = label.lines().flat_map(|l| paper.wrap(l, size, 157.)).collect();
            (rows.len() as f32 * size * 1.3 <= 82.).then_some((size, rows))
        });
        let Some((size, rows)) = fitted else {
            return Err(format!("{} {}", tr(en, "Text se nevejde na štítek číslo", "The text does not fit label number"), i + 1));
        };
        let mut at = y + (96. - rows.len() as f32 * size * 1.3) / 2. + size;
        for row in rows {
            paper.text(x + 11., at, size, INK, false, &row)?;
            at += size * 1.3;
        }
    }
    paper.finish()
}

pub fn save(plan: &Plan, en: bool, cancel: &AtomicBool, output: &Path) -> Result<String, String> {
    let text = run(plan, en, cancel)?;
    let bytes = match plan.action {
        Action::Card => card(&text, en)?,
        Action::Labels => labels(&text, en, cancel)?,
        _ => plain(&text, en, cancel)?,
    };
    let name = match plan.action {
        Action::Cv => tr(en, "Zivotopis.pdf", "CV.pdf"),
        Action::Letter => tr(en, "Motivacni dopis.pdf", "Cover letter.pdf"),
        Action::Card => tr(en, "Vizitka.pdf", "Business card.pdf"),
        Action::Labels => tr(en, "Stitky.pdf", "Labels.pdf"),
        _ => "QUANT.pdf",
    };
    publish(output, name, &bytes, cancel)
}
