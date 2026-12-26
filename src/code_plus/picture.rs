//! Draws code with coloured words into a picture.
use crate::calculate::common::tr;
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use image::{Rgba, RgbaImage};

#[derive(PartialEq, Clone, Copy)]
enum Kind {
    Plain,
    Word,
    Text,
    Number,
    Note,
}
const WORDS: &str = " abstract and as async await bool break case catch char class const continue def default defer delete do double elif else end enum export extends extern false final finally float fn for from func function global go if impl implements import in include int interface is lambda let long loop match mod module mut namespace new nil none None not null or package pass private protected pub public raise ref return self Self static str string struct super switch template then this throw trait true True False try type typedef typeof union unsafe use using var virtual void while with where yield select SELECT FROM WHERE INSERT UPDATE DELETE JOIN ON AND OR NOT NULL CREATE TABLE INTO VALUES SET ORDER BY GROUP LIMIT ";

/// Colours the code well enough for a picture, in any common language.
fn paint(code: &str) -> Vec<Vec<(char, Kind)>> {
    let chars: Vec<char> = code.chars().collect();
    let mut kinds = vec![Kind::Plain; chars.len()];
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let two = |a: char, b: char| c == a && chars.get(i + 1) == Some(&b);
        let line_start = chars[..i].iter().rev().take_while(|c| **c != '\n').all(|c| c.is_whitespace());
        let (end, kind) = if two('/', '*') {
            let end = (i + 2..chars.len()).find(|j| chars[*j - 1] == '*' && chars[*j] == '/' && *j > i + 2);
            (end.map_or(chars.len(), |e| e + 1), Kind::Note)
        } else if two('/', '/') && (i == 0 || chars[i - 1] != ':') || two('-', '-') && line_start || c == '#' && line_start {
            ((i..chars.len()).find(|j| chars[*j] == '\n').unwrap_or(chars.len()), Kind::Note)
        } else if matches!(c, '"' | '\'' | '`') {
            let mut j = i + 1;
            while j < chars.len() && chars[j] != c && (c == '`' || chars[j] != '\n') {
                j += if chars[j] == '\\' { 2 } else { 1 };
            }
            // A lone apostrophe, such as a Rust lifetime, is not a text.
            let closed = chars.get(j) == Some(&c);
            if closed { (j + 1, Kind::Text) } else { (i + 1, Kind::Plain) }
        } else if c.is_ascii_digit() {
            ((i..chars.len()).find(|j| !chars[*j].is_ascii_alphanumeric() && !matches!(chars[*j], '.' | '_')).unwrap_or(chars.len()), Kind::Number)
        } else if c.is_alphabetic() || c == '_' {
            let end = (i..chars.len()).find(|j| !chars[*j].is_alphanumeric() && chars[*j] != '_').unwrap_or(chars.len());
            let word: String = chars[i..end].iter().collect();
            (end, if WORDS.contains(&format!(" {word} ")) { Kind::Word } else { Kind::Plain })
        } else {
            (i + 1, Kind::Plain)
        };
        let end = end.min(chars.len());
        kinds[i..end].fill(kind);
        i = end;
    }
    let mut out = vec![vec![]];
    for (c, k) in chars.into_iter().zip(kinds) {
        match c {
            '\n' => out.push(vec![]),
            '\t' => out.last_mut().into_iter().for_each(|l: &mut Vec<_>| l.extend([(' ', k); 4])),
            '\r' => {}
            c => out.last_mut().into_iter().for_each(|l| l.push((c, k))),
        }
    }
    while out.len() > 1 && out.last().is_some_and(Vec::is_empty) {
        out.pop();
    }
    out
}

pub fn draw(code: &str, title: &str, size: f32, dark: bool, numbers: bool, en: bool) -> Result<RgbaImage, String> {
    let fonts = eframe::egui::FontDefinitions::default();
    let load = |name: &str| fonts.font_data.get(name).and_then(|d| FontArc::try_from_vec(d.font.to_vec()).ok());
    let faces: Vec<FontArc> = ["Hack", "Ubuntu-Light", "NotoEmoji-Regular", "emoji-icon-font"].into_iter().filter_map(load).collect();
    let main = faces.first().ok_or("Font")?;
    let lines = paint(code);
    let longest = lines.iter().map(Vec::len).max().unwrap_or(0).max(1);
    if lines.len() > 300 || longest > 300 {
        return Err(tr(en, "Obrázek má místo na 300 řádků po 300 znacích.", "The picture has room for 300 lines of 300 characters.").into());
    }
    // Twice the size, so that it stays sharp on fine screens.
    let px = size.clamp(8., 40.) * 2.;
    let step = main.as_scaled(PxScale::from(px)).h_advance(main.glyph_id('M'));
    let row = (px * 1.4).round();
    let pad = px * 1.6;
    let gutter = if numbers { (lines.len().to_string().len() + 2) as f32 * step } else { 0. };
    let head = px * 2.4;
    let name = title.trim();
    let text = longest.max(name.chars().count() + 8) as f32 * step;
    let (w, h) = ((text + gutter + 2. * pad) as u32, (lines.len() as f32 * row + head + 1.4 * pad) as u32);
    let colors: [[u8; 3]; 7] = if dark {
        [[24, 26, 31], [220, 223, 228], [198, 146, 240], [152, 206, 128], [226, 178, 108], [118, 126, 142], [90, 96, 110]]
    } else {
        [[252, 252, 253], [36, 41, 47], [160, 40, 170], [30, 120, 60], [176, 88, 0], [120, 128, 138], [170, 176, 184]]
    };
    let paper = |c: [u8; 3]| Rgba([c[0], c[1], c[2], 255]);
    let mut img = RgbaImage::from_pixel(w, h, paper(colors[0]));
    for (i, c) in [[255u8, 95, 87], [254, 188, 46], [40, 200, 64]].into_iter().enumerate() {
        let (cx, cy, r) = (pad + i as f32 * px * 1.25, head * 0.6, px * 0.36);
        for y in (cy - r) as u32..=(cy + r) as u32 + 1 {
            for x in (cx - r) as u32..=(cx + r) as u32 + 1 {
                let cover = (r + 0.5 - (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy)).clamp(0., 1.);
                if x < w && y < h {
                    blend(&mut img, x, y, c, cover);
                }
            }
        }
    }
    let mut put = |c: char, x: f32, base: f32, color: [u8; 3]| {
        let Some(face) = faces.iter().find(|f| f.glyph_id(c).0 != 0) else { return };
        let glyph = face.glyph_id(c).with_scale_and_position(PxScale::from(px), ab_glyph::point(x, base));
        if let Some(shape) = face.outline_glyph(glyph) {
            let b = shape.px_bounds();
            shape.draw(|gx, gy, cover| {
                let (x, y) = (b.min.x + gx as f32, b.min.y + gy as f32);
                if x >= 0. && y >= 0. && x < w as f32 && y < h as f32 {
                    blend(&mut img, x as u32, y as u32, color, cover);
                }
            });
        }
    };
    let middle = (w as f32 - name.chars().count() as f32 * step) / 2.;
    for (i, c) in name.chars().enumerate() {
        put(c, middle + i as f32 * step, head * 0.6 + px * 0.33, colors[5]);
    }
    for (n, line) in lines.iter().enumerate() {
        let base = head + pad * 0.35 + (n as f32 + 0.75) * row;
        if numbers {
            let label = (n + 1).to_string();
            let start = pad + gutter - (label.len() as f32 + 1.6) * step;
            for (i, c) in label.chars().enumerate() {
                put(c, start + i as f32 * step, base, colors[6]);
            }
        }
        for (i, (c, kind)) in line.iter().enumerate() {
            let color = colors[match kind { Kind::Plain => 1, Kind::Word => 2, Kind::Text => 3, Kind::Number => 4, Kind::Note => 5 }];
            put(*c, pad + gutter + i as f32 * step, base, color);
        }
    }
    Ok(img)
}
fn blend(img: &mut RgbaImage, x: u32, y: u32, c: [u8; 3], cover: f32) {
    let old = img.get_pixel_mut(x, y);
    for (i, c) in c.into_iter().enumerate() {
        old[i] = (old[i] as f32 + (c as f32 - old[i] as f32) * cover.clamp(0., 1.)).round() as u8;
    }
}
