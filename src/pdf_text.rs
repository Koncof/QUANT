//! Reads the text of PDF pages with the real place of every character.
//!
//! Follows the fonts of the document: their encodings, `ToUnicode` maps and
//! widths, spacing, form objects and turned text. Hiding a text in a page
//! depends on these places, so nothing here is guessed from another font.
use lopdf::{Dictionary, Document, Object, ObjectId, content::Content};
use std::{collections::HashMap, rc::Rc};
use unicode_normalization::UnicodeNormalization;

/// One drawn character, sometimes a ligature of more letters.
#[derive(Clone, Debug, PartialEq)]
pub struct Glyph {
    pub text: String,
    /// Left, bottom, right and top edge in the space of the page.
    pub area: [f32; 4],
    /// Height of the letters.
    pub size: f32,
    /// Number of the drawing command, characters of one command belong together.
    pub run: usize,
    /// Direction of the line in degrees.
    pub angle: f32,
    pub bold: bool,
}

type Matrix = [f32; 6];
const ONE: Matrix = [1., 0., 0., 1., 0., 0.];
/// Transforms by `a` first and then by `b`.
fn mul(a: Matrix, b: Matrix) -> Matrix {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}
fn at(m: Matrix, x: f32, y: f32) -> (f32, f32) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

fn follow<'a>(doc: &'a Document, mut object: &'a Object) -> &'a Object {
    for _ in 0..16 {
        match object {
            Object::Reference(id) => match doc.get_object(*id) {
                Ok(next) => object = next,
                Err(_) => return &Object::Null,
            },
            _ => break,
        }
    }
    object
}
fn get<'a>(doc: &'a Document, dict: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    dict.get(key).ok().map(|o| follow(doc, o)).filter(|o| !matches!(o, Object::Null))
}
fn dict<'a>(object: &'a Object) -> Option<&'a Dictionary> {
    match object {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&s.dict),
        _ => None,
    }
}
fn number(object: &Object) -> Option<f32> {
    match object {
        Object::Integer(i) => Some(*i as f32),
        Object::Real(r) => Some(*r as f32),
        _ => None,
    }
    .filter(|n| n.is_finite())
}
fn bytes(object: &Object) -> Option<Vec<u8>> {
    match object {
        Object::Stream(s) => s.decompressed_content().ok().or_else(|| Some(s.content.clone())),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Fonts

#[derive(Default)]
struct Font {
    /// Codes of two bytes with character ids.
    wide: bool,
    /// Lengths of codes from the map of the document, when there is one.
    ranges: Vec<(usize, u32, u32)>,
    unicode: HashMap<u32, String>,
    widths: HashMap<u32, f32>,
    standard: Option<&'static [u16; 95]>,
    default: f32,
    /// From the units of the font to the size 1.
    scale: f32,
    bold: bool,
    up: f32,
    down: f32,
}

const HELVETICA: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556,
    1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556,
    333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];
const TIMES: [u16; 95] = [
    250, 333, 408, 500, 500, 833, 778, 180, 333, 333, 500, 564, 250, 333, 250, 278, 500, 500, 500, 500, 500, 500, 500, 500, 500, 500, 278, 278, 564, 564, 564, 444,
    921, 722, 667, 667, 722, 611, 556, 722, 722, 333, 389, 722, 611, 889, 722, 722, 556, 722, 667, 556, 611, 722, 722, 944, 722, 722, 611, 333, 278, 333, 469, 500,
    333, 444, 500, 444, 500, 444, 333, 500, 500, 278, 278, 500, 278, 778, 500, 500, 500, 500, 333, 389, 278, 500, 500, 722, 500, 500, 444, 480, 200, 480, 541,
];

/// The character of a glyph name from the Adobe list, such as `rcaron` or `uni0159`.
fn named(name: &str) -> Option<String> {
    let name = name.split('.').next().unwrap_or(name);
    if name.chars().count() == 1 {
        return Some(name.into());
    }
    if let Some(hex) = name.strip_prefix("uni").filter(|h| h.len() >= 4 && h.len() % 4 == 0) {
        let units: Option<Vec<u16>> = hex.as_bytes().chunks(4).map(|c| u16::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect();
        return String::from_utf16(&units?).ok();
    }
    if let Some(c) = name.strip_prefix('u').filter(|h| h.len() >= 4).and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32) {
        return Some(c.into());
    }
    let text = match name {
        "space" | "nbspace" | "nonbreakingspace" => " ", "exclam" => "!", "quotedbl" => "\"", "numbersign" => "#", "dollar" => "$", "percent" => "%", "ampersand" => "&",
        "quotesingle" => "'", "parenleft" => "(", "parenright" => ")", "asterisk" => "*", "plus" => "+", "comma" => ",", "hyphen" | "sfthyphen" | "minus" => "-",
        "period" => ".", "slash" => "/", "zero" => "0", "one" => "1", "two" => "2", "three" => "3", "four" => "4", "five" => "5", "six" => "6", "seven" => "7",
        "eight" => "8", "nine" => "9", "colon" => ":", "semicolon" => ";", "less" => "<", "equal" => "=", "greater" => ">", "question" => "?", "at" => "@",
        "bracketleft" => "[", "backslash" => "\\", "bracketright" => "]", "asciicircum" => "^", "underscore" => "_", "grave" => "`", "braceleft" => "{", "bar" => "|",
        "braceright" => "}", "asciitilde" => "~", "quoteleft" => "‘", "quoteright" => "’", "quotedblleft" => "“", "quotedblright" => "”", "quotedblbase" => "„",
        "quotesinglbase" => "‚", "guillemotleft" => "«", "guillemotright" => "»", "guilsinglleft" => "‹", "guilsinglright" => "›", "endash" => "–", "emdash" => "—",
        "bullet" => "•", "ellipsis" => "…", "degree" => "°", "section" => "§", "paragraph" => "¶", "copyright" => "©", "registered" => "®", "trademark" => "™",
        "Euro" | "euro" => "€", "sterling" => "£", "yen" => "¥", "cent" => "¢", "multiply" => "×", "divide" => "÷", "plusminus" => "±", "periodcentered" => "·",
        "germandbls" => "ß", "ae" => "æ", "AE" => "Æ", "oe" => "œ", "OE" => "Œ", "oslash" => "ø", "Oslash" => "Ø", "lslash" => "ł", "Lslash" => "Ł", "dcroat" => "đ",
        "Dcroat" => "Đ", "dotlessi" => "ı", "thorn" => "þ", "Thorn" => "Þ", "eth" => "ð", "Eth" => "Ð", "fi" => "fi", "fl" => "fl", "ff" => "ff", "ffi" => "ffi", "ffl" => "ffl",
        "onehalf" => "½", "onequarter" => "¼", "threequarters" => "¾", "onesuperior" => "¹", "twosuperior" => "²", "threesuperior" => "³", "mu" => "µ", "dagger" => "†",
        "perthousand" => "‰", "arrowright" => "→", "arrowleft" => "←", "checkmark" => "✓", "notequal" => "≠", "lessequal" => "≤", "greaterequal" => "≥", "Omega" => "Ω",
        _ => "",
    };
    if !text.is_empty() {
        return Some(text.into());
    }
    let mut letters = name.chars();
    let base = letters.next()?;
    let mark = match letters.as_str() {
        "acute" => '\u{301}', "grave" => '\u{300}', "circumflex" => '\u{302}', "dieresis" => '\u{308}', "tilde" => '\u{303}', "caron" => '\u{30c}', "ring" => '\u{30a}',
        "ogonek" => '\u{328}', "cedilla" => '\u{327}', "commaaccent" => '\u{326}', "macron" => '\u{304}', "breve" => '\u{306}', "dotaccent" => '\u{307}', "hungarumlaut" => '\u{30b}',
        _ => return None,
    };
    base.is_ascii_alphabetic().then(|| [base, mark].into_iter().nfc().collect())
}

/// Tokens of a character map: `<hex>`, `[`, `]` and words.
fn tokens(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '\0');
        if rest.is_empty() {
            return out;
        }
        let end = if rest.starts_with('%') {
            rest = rest.split_once(['\n', '\r']).map_or("", |r| r.1);
            continue;
        } else if rest.starts_with('<') && !rest.starts_with("<<") {
            rest.find('>').map_or(rest.len(), |i| i + 1)
        } else if rest.starts_with(['[', ']']) {
            1
        } else {
            // The first character always belongs to the word, even `/` or `<<`.
            let first = rest.chars().next().map_or(1, char::len_utf8);
            rest[first..].find(|c: char| c.is_whitespace() || "<>[]%/".contains(c)).map_or(rest.len(), |i| i + first)
        };
        out.push(&rest[..end]);
        rest = &rest[end..];
    }
}
fn hex(token: &str) -> Option<(usize, Vec<u8>)> {
    let digits: String = token.strip_prefix('<')?.trim_end_matches('>').chars().filter(|c| !c.is_whitespace()).collect();
    let digits = if digits.len() % 2 == 1 { digits + "0" } else { digits };
    let bytes: Option<Vec<u8>> = digits.as_bytes().chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect();
    bytes.map(|b| (b.len(), b))
}
fn code(token: &str) -> Option<(usize, u32)> {
    let (n, b) = hex(token)?;
    (1..=4).contains(&n).then(|| (n, b.iter().fold(0, |all, x| all << 8 | u32::from(*x))))
}
fn letters(b: &[u8]) -> String {
    if b.len() == 1 {
        return char::from(b[0]).into();
    }
    let units: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units)
}

impl Font {
    /// Reads a `ToUnicode` map.
    fn unicode_map(&mut self, text: &str) {
        let all = tokens(text);
        let mut i = 0;
        while i < all.len() && self.unicode.len() < 200_000 {
            match all[i] {
                "begincodespacerange" => {
                    i += 1;
                    while i + 1 < all.len() && all[i] != "endcodespacerange" {
                        if let (Some((n, from)), Some((_, to))) = (code(all[i]), code(all[i + 1])) {
                            self.ranges.push((n, from, to));
                        }
                        i += 2;
                    }
                }
                "beginbfchar" => {
                    i += 1;
                    while i + 1 < all.len() && all[i] != "endbfchar" {
                        if let (Some((_, from)), Some((_, to))) = (code(all[i]), hex(all[i + 1])) {
                            self.unicode.insert(from, letters(&to));
                        }
                        i += 2;
                    }
                }
                "beginbfrange" => {
                    i += 1;
                    while i + 2 < all.len() && all[i] != "endbfrange" {
                        let (Some((_, from)), Some((_, to))) = (code(all[i]), code(all[i + 1])) else {
                            i += 1;
                            continue;
                        };
                        let to = to.min(from.saturating_add(65_535));
                        i += 2;
                        if all[i] == "[" {
                            i += 1;
                            let mut at = from;
                            while i < all.len() && all[i] != "]" {
                                if let Some((_, b)) = hex(all[i]).filter(|_| at <= to) {
                                    self.unicode.insert(at, letters(&b));
                                }
                                at = at.saturating_add(1);
                                i += 1;
                            }
                        } else if let Some((_, b)) = hex(all[i]) {
                            for n in 0..=to.saturating_sub(from) {
                                let mut b = b.clone();
                                // Only the last unit grows along the range.
                                let len = b.len();
                                if len >= 2 {
                                    let unit = u16::from_be_bytes([b[len - 2], b[len - 1]]).wrapping_add(n as u16).to_be_bytes();
                                    b[len - 2..].copy_from_slice(&unit);
                                } else if len == 1 {
                                    b[0] = b[0].wrapping_add(n as u8);
                                }
                                self.unicode.insert(from + n, letters(&b));
                            }
                        }
                        i += 1;
                    }
                }
                _ => i += 1,
            }
        }
    }

    fn read(doc: &Document, font: &Dictionary) -> Self {
        let mut out = Font { scale: 0.001, up: 0.95, down: -0.28, ..Default::default() };
        let name = |d: &Dictionary| get(doc, d, b"BaseFont").and_then(|n| n.as_name().ok()).map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_default();
        let base = name(font);
        let kind = get(doc, font, b"Subtype").and_then(|n| n.as_name().ok()).unwrap_or_default().to_vec();
        out.bold = ["bold", "black", "heavy", "semibold"].iter().any(|w| base.to_lowercase().contains(w));
        if let Some(map) = get(doc, font, b"ToUnicode").and_then(bytes) {
            out.unicode_map(&String::from_utf8_lossy(&map));
        }
        if kind == b"Type0" {
            out.wide = true;
            out.default = 1000.;
            let inner = get(doc, font, b"DescendantFonts").and_then(|o| o.as_array().ok()).and_then(|a| a.first()).map(|o| follow(doc, o)).and_then(dict);
            if let Some(inner) = inner {
                out.default = get(doc, inner, b"DW").and_then(number).unwrap_or(1000.);
                if let Some(Object::Array(all)) = get(doc, inner, b"W") {
                    let mut i = 0;
                    while i + 1 < all.len() {
                        let Some(first) = number(follow(doc, &all[i])) else { break };
                        match follow(doc, &all[i + 1]) {
                            Object::Array(list) => {
                                for (k, w) in list.iter().enumerate() {
                                    if let Some(w) = number(follow(doc, w)) {
                                        out.widths.insert(first as u32 + k as u32, w);
                                    }
                                }
                                i += 2;
                            }
                            last => {
                                if let (Some(last), Some(w)) = (number(last), all.get(i + 2).and_then(|w| number(follow(doc, w)))) {
                                    for c in (first as u32..=last as u32).take(65_536) {
                                        out.widths.insert(c, w);
                                    }
                                }
                                i += 3;
                            }
                        }
                    }
                }
            }
            // Codes are character ids only for the identity encoding.
            if let Some(cmap) = get(doc, font, b"Encoding").and_then(bytes) {
                let ids = std::mem::take(&mut out.widths);
                let text = String::from_utf8_lossy(&cmap);
                let all = tokens(&text);
                for t in all.windows(3) {
                    if let (Some((_, from)), Some((_, to)), Ok(id)) = (code(t[0]), code(t[1]), t[2].parse::<u32>()) {
                        for c in 0..=to.saturating_sub(from).min(65_535) {
                            if let Some(w) = ids.get(&(id + c)) {
                                out.widths.insert(from + c, *w);
                            }
                        }
                    }
                }
            }
            return out;
        }
        if kind == b"Type3" {
            if let Some(Object::Array(m)) = get(doc, font, b"FontMatrix") {
                out.scale = m.first().and_then(number).unwrap_or(0.001).abs();
            }
        }
        let low = base.to_lowercase();
        let first = get(doc, font, b"FirstChar").and_then(number).unwrap_or(0.) as u32;
        if let Some(Object::Array(list)) = get(doc, font, b"Widths") {
            for (k, w) in list.iter().enumerate().take(256) {
                if let Some(w) = number(follow(doc, w)) {
                    out.widths.insert(first + k as u32, w);
                }
            }
            out.default = get(doc, font, b"FontDescriptor").and_then(dict).and_then(|d| get(doc, d, b"MissingWidth")).and_then(number).unwrap_or(0.);
        } else if low.contains("courier") {
            out.default = 600.;
        } else {
            out.default = 556.;
            out.standard = Some(if low.contains("times") { &TIMES } else { &HELVETICA });
        }
        // Encoding: a base one with changes by glyph names.
        let encoding = get(doc, font, b"Encoding");
        let start = match encoding {
            Some(Object::Name(n)) => Some(n.as_slice()),
            Some(o) => dict(o).and_then(|d| get(doc, d, b"BaseEncoding")).and_then(|n| n.as_name().ok()),
            None => None,
        };
        let page = if start == Some(b"MacRomanEncoding") { encoding_rs::MACINTOSH } else { encoding_rs::WINDOWS_1252 };
        let mut own: HashMap<u32, String> = (32u8..=255).map(|c| (u32::from(c), page.decode_without_bom_handling(&[c]).0.into_owned())).collect();
        if let Some(Object::Array(list)) = encoding.and_then(dict).and_then(|d| get(doc, d, b"Differences")) {
            let mut at = 0;
            for item in list {
                match follow(doc, item) {
                    Object::Name(n) => {
                        let name = String::from_utf8_lossy(n);
                        // An unknown name must not pass for the letter of its code.
                        own.insert(at, named(&name).unwrap_or_else(|| "\u{fffd}".into()));
                        at += 1;
                    }
                    o => at = number(o).unwrap_or(0.) as u32,
                }
            }
        }
        for (c, text) in own {
            out.unicode.entry(c).or_insert(text);
        }
        out
    }

    fn width(&self, c: u32, text: &str) -> f32 {
        if let Some(w) = self.widths.get(&c) {
            return w * self.scale;
        }
        if let Some(table) = self.standard {
            // Letters with accents are as wide as those without.
            let plain = text.nfd().next().map_or(0, |c| c as usize);
            let w = plain.checked_sub(32).and_then(|i| table.get(i)).map_or(556., |w| f32::from(*w));
            return w * self.scale * if self.bold { 1.08 } else { 1. };
        }
        self.default * self.scale
    }

    /// Divides a string into codes with their length.
    fn codes(&self, s: &[u8]) -> Vec<(u32, usize)> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < s.len() {
            let value = |n: usize| s[i..i + n].iter().fold(0u32, |all, b| all << 8 | u32::from(*b));
            let known = (1..=4usize).filter(|n| i + n <= s.len()).find(|n| self.wide && self.ranges.iter().any(|r| r.0 == *n && (r.1..=r.2).contains(&value(*n))));
            let n = known.unwrap_or(if self.wide { 2 } else { 1 }).min(s.len() - i);
            out.push((value(n), n));
            i += n;
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Pages

#[derive(Clone)]
struct State {
    ctm: Matrix,
    font: Option<Rc<Font>>,
    size: f32,
    gap: f32,
    word: f32,
    stretch: f32,
    leading: f32,
    rise: f32,
}

struct Reader<'a> {
    doc: &'a Document,
    fonts: HashMap<usize, Rc<Font>>,
    out: Vec<Glyph>,
    run: usize,
    steps: usize,
}

/// The most glyphs read from one page, more is not a page for people.
const MOST: usize = 400_000;

impl<'a> Reader<'a> {
    fn show(&mut self, s: &State, tm: &mut Matrix, string: &[u8]) {
        let Some(font) = s.font.clone() else { return };
        self.run += 1;
        for (c, len) in font.codes(string) {
            if self.out.len() >= MOST {
                return;
            }
            let text = font.unicode.get(&c).cloned().unwrap_or_else(|| "\u{fffd}".into());
            let wide = font.width(c, &text);
            let m = mul(mul([s.size * s.stretch, 0., 0., s.size, 0., s.rise], *tm), s.ctm);
            let corners = [at(m, 0., font.down), at(m, wide, font.down), at(m, 0., font.up), at(m, wide, font.up)];
            let edge = |pick: fn(&(f32, f32)) -> f32, most: bool| corners.iter().map(pick).fold(if most { f32::MIN } else { f32::MAX }, |a, b| if most { a.max(b) } else { a.min(b) });
            let area = [edge(|p| p.0, false), edge(|p| p.1, false), edge(|p| p.0, true), edge(|p| p.1, true)];
            if area.iter().all(|v| v.is_finite()) {
                self.out.push(Glyph { text, area, size: m[2].hypot(m[3]), run: self.run, angle: m[1].atan2(m[0]).to_degrees(), bold: font.bold });
            }
            let space = if len == 1 && c == 32 { s.word } else { 0. };
            *tm = mul([1., 0., 0., 1., (wide * s.size + s.gap + space) * s.stretch, 0.], *tm);
        }
    }

    fn content(&mut self, data: &[u8], resources: Option<&'a Dictionary>, start: Matrix, depth: usize) {
        let Ok(content) = Content::decode(data) else { return };
        let doc = self.doc;
        let mut s = State { ctm: start, font: None, size: 1., gap: 0., word: 0., stretch: 1., leading: 0., rise: 0. };
        let mut stack: Vec<State> = Vec::new();
        let (mut tm, mut line) = (ONE, ONE);
        let part = |name: &[u8], key: &[u8]| resources.and_then(|r| get(doc, r, name)).and_then(dict).and_then(|d| get(doc, d, key));
        for op in &content.operations {
            self.steps += 1;
            if self.steps > 5_000_000 || self.out.len() >= MOST {
                return;
            }
            let n = |i: usize| op.operands.get(i).and_then(number);
            let matrix = || Some([n(0)?, n(1)?, n(2)?, n(3)?, n(4)?, n(5)?]);
            let mut down = |s: &State, x: f32, y: f32, tm: &mut Matrix| {
                let _ = s;
                line = mul([1., 0., 0., 1., x, y], line);
                *tm = line;
            };
            match op.operator.as_str() {
                "q" if stack.len() < 256 => stack.push(s.clone()),
                "Q" => s = stack.pop().unwrap_or(s),
                "cm" => {
                    if let Some(m) = matrix() {
                        s.ctm = mul(m, s.ctm);
                    }
                }
                "BT" => (tm, line) = (ONE, ONE),
                "Tf" => {
                    s.size = n(1).unwrap_or(s.size);
                    let name = op.operands.first().and_then(|o| o.as_name().ok()).unwrap_or_default();
                    s.font = part(b"Font", name).and_then(dict).map(|d| {
                        let key = std::ptr::from_ref(d) as usize;
                        self.fonts.entry(key).or_insert_with(|| Rc::new(Font::read(doc, d))).clone()
                    });
                }
                "Tc" => s.gap = n(0).unwrap_or(0.),
                "Tw" => s.word = n(0).unwrap_or(0.),
                "Tz" => s.stretch = n(0).unwrap_or(100.) / 100.,
                "TL" => s.leading = n(0).unwrap_or(0.),
                "Ts" => s.rise = n(0).unwrap_or(0.),
                "Tm" => {
                    if let Some(m) = matrix() {
                        (tm, line) = (m, m);
                    }
                }
                "Td" => down(&s, n(0).unwrap_or(0.), n(1).unwrap_or(0.), &mut tm),
                "TD" => {
                    s.leading = -n(1).unwrap_or(0.);
                    down(&s, n(0).unwrap_or(0.), n(1).unwrap_or(0.), &mut tm);
                }
                "T*" => down(&s, 0., -s.leading, &mut tm),
                "Tj" | "'" | "\"" => {
                    if op.operator == "\"" {
                        s.word = n(0).unwrap_or(0.);
                        s.gap = n(1).unwrap_or(0.);
                    }
                    if op.operator != "Tj" {
                        down(&s, 0., -s.leading, &mut tm);
                    }
                    if let Some(Object::String(b, _)) = op.operands.last() {
                        self.show(&s, &mut tm, b);
                    }
                }
                "TJ" => {
                    for item in op.operands.first().and_then(|o| o.as_array().ok()).into_iter().flatten() {
                        match item {
                            Object::String(b, _) => {
                                self.show(&s, &mut tm, b);
                                // Pieces of one command are one run.
                                self.run -= 1;
                            }
                            o => {
                                if let Some(k) = number(o) {
                                    tm = mul([1., 0., 0., 1., -k / 1000. * s.size * s.stretch, 0.], tm);
                                }
                            }
                        }
                    }
                    self.run += 1;
                }
                "Do" if depth < 8 => {
                    let name = op.operands.first().and_then(|o| o.as_name().ok()).unwrap_or_default();
                    let Some(form @ Object::Stream(stream)) = part(b"XObject", name) else { continue };
                    if get(doc, &stream.dict, b"Subtype").and_then(|n| n.as_name().ok()) != Some(b"Form") {
                        continue;
                    }
                    let own = get(doc, &stream.dict, b"Matrix").and_then(|m| m.as_array().ok()).and_then(|m| {
                        let v: Vec<f32> = m.iter().filter_map(|x| number(follow(doc, x))).collect();
                        v.try_into().ok()
                    });
                    let inner = get(doc, &stream.dict, b"Resources").and_then(dict).or(resources);
                    if let Some(data) = bytes(form) {
                        self.content(&data, inner, mul(own.unwrap_or(ONE), s.ctm), depth + 1);
                    }
                }
                _ => {}
            }
        }
    }
}

/// All characters of a page in the order in which they are drawn.
pub fn glyphs(doc: &Document, page: ObjectId) -> Vec<Glyph> {
    let resources = page_resources(doc, page);
    let mut reader = Reader { doc, fonts: HashMap::new(), out: Vec::new(), run: 0, steps: 0 };
    reader.content(&doc.get_page_content(page), resources, ONE, 0);
    reader.out
}
/// Resources may be written in a parent of the page.
fn page_resources(doc: &Document, page: ObjectId) -> Option<&Dictionary> {
    let mut node = doc.get_dictionary(page).ok()?;
    for _ in 0..64 {
        if let Some(found) = get(doc, node, b"Resources").and_then(dict) {
            return Some(found);
        }
        node = get(doc, node, b"Parent").and_then(dict)?;
    }
    None
}

/// Characters that stand next to each other on one line.
#[derive(Clone, Debug)]
pub struct Line {
    pub glyphs: Vec<Glyph>,
    /// Spaces that no font drew, put before these glyphs.
    pub spaces: Vec<bool>,
}
impl Line {
    pub fn text(&self) -> String {
        let mut out = String::new();
        for (g, space) in self.glyphs.iter().zip(&self.spaces) {
            if *space && !out.ends_with(' ') {
                out.push(' ');
            }
            out += &g.text;
        }
        out
    }
}

/// How far along its line and across the lines a character is.
pub fn place(g: &Glyph) -> (f32, f32) {
    let (x, y) = ((g.area[0] + g.area[2]) / 2., (g.area[1] + g.area[3]) / 2.);
    let (sin, cos) = g.angle.to_radians().sin_cos();
    (x * cos + y * sin, y * cos - x * sin)
}
/// Length of the character along its line.
pub fn length(g: &Glyph) -> f32 {
    if g.angle.to_radians().cos().abs() > 0.7 { g.area[2] - g.area[0] } else { g.area[3] - g.area[1] }
}

/// Puts the characters in lines from the top down. The text may be turned, each
/// direction has its own lines.
pub fn lines(all: &[Glyph]) -> Vec<Line> {
    struct Row {
        angle: f32,
        across: f32,
        size: f32,
        glyphs: Vec<(f32, Glyph)>,
    }
    let mut rows: Vec<Row> = Vec::new();
    for g in all {
        let (along, across) = place(g);
        let near = |r: &Row| (r.angle - g.angle).abs() < 3. && (r.across - across).abs() < r.size.min(g.size) * 0.45;
        // The last rows are the likely ones, older ones only in short pages.
        match rows.iter_mut().rev().take(400).find(|r| near(r)) {
            Some(row) => row.glyphs.push((along, g.clone())),
            None => rows.push(Row { angle: g.angle, across, size: g.size, glyphs: vec![(along, g.clone())] }),
        }
    }
    rows.sort_by(|a, b| a.angle.round().total_cmp(&b.angle.round()).then(b.across.total_cmp(&a.across)));
    rows.into_iter()
        .map(|mut row| {
            row.glyphs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut spaces = Vec::with_capacity(row.glyphs.len());
            let mut end: Option<f32> = None;
            for (along, g) in &row.glyphs {
                let half = length(g) / 2.;
                spaces.push(end.is_some_and(|e| along - half - e > g.size * 0.17));
                end = Some(along + half);
            }
            Line { glyphs: row.glyphs.into_iter().map(|g| g.1).collect(), spaces }
        })
        .collect()
}

/// Text of the page in reading order.
pub fn text(doc: &Document, page: ObjectId) -> String {
    let mut out = String::new();
    let mut last: Option<f32> = None;
    for line in lines(&glyphs(doc, page)) {
        let Some(first) = line.glyphs.first() else { continue };
        // A wider gap starts a new paragraph.
        if last.is_some_and(|y| y - first.area[1] > first.size * 1.9) {
            out.push('\n');
        }
        last = Some(first.area[1]);
        out += line.text().trim_end();
        out.push('\n');
    }
    out.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_names_and_maps() {
        for (name, text) in [("rcaron", "ř"), ("Scaron", "Š"), ("uring", "ů"), ("uni0159", "ř"), ("u1F642", "🙂"), ("fi", "fi"), ("A", "A"), ("eacute.alt", "é"), ("Euro", "€")] {
            assert_eq!(named(name).as_deref(), Some(text), "{name}");
        }
        assert_eq!(named("g123"), None);
        let mut font = Font::default();
        font.unicode_map("1 begincodespacerange <0000><FFFF> endcodespacerange 2 beginbfchar\n<0003> <0020>\n<0004><00660069> endbfchar 2 beginbfrange <0010> <0012> <0041> <0020><0021>[<0159> <D83DDE42>] endbfrange");
        let of = |c| font.unicode.get(&c).map(String::as_str);
        assert_eq!([of(3), of(4), of(0x10), of(0x12), of(0x20), of(0x21), of(0x30)], [Some(" "), Some("fi"), Some("A"), Some("C"), Some("ř"), Some("🙂"), None]);
    }

    /// Text made by our own writer with an embedded font comes back whole and in place.
    #[test]
    fn reads_embedded_fonts() {
        let mut p = crate::paperwork::pdf::Paper::new(595., 842., false).unwrap();
        let line = "Smlouva s panem Janem Novákem, r. č. 850101/0012, bydliště Žďár";
        p.text(50., 100., 12., [0.; 3], false, line).unwrap();
        p.text(50., 130., 12., [0.; 3], true, "Druhý řádek").unwrap();
        let end = 50. + p.measure(line, 12.);
        let doc = Document::load_mem(&p.finish().unwrap()).unwrap();
        let page = *doc.get_pages().values().next().unwrap();
        assert_eq!(text(&doc, page), format!("{line}\n\nDruhý řádek"));
        let all = glyphs(&doc, page);
        let last = &all[line.chars().count() - 1];
        assert!((last.area[2] - end).abs() < 0.1 && (last.size - 12.).abs() < 0.01, "{last:?} {end}");
    }

    #[test]
    fn broken_input_does_not_panic() {
        use rand::{Rng, SeedableRng};
        let mut rng = rand::rngs::StdRng::seed_from_u64(77);
        let mut p = crate::paperwork::pdf::Paper::new(595., 842., false).unwrap();
        p.text(50., 100., 12., [0.; 3], false, "Příliš žluťoučký kůň").unwrap();
        let good = p.finish().unwrap();
        for _ in 0..400 {
            let mut bad = good.clone();
            for _ in 0..rng.gen_range(1..12) {
                let i = rng.gen_range(0..bad.len());
                bad[i] = rng.r#gen();
            }
            if let Ok(doc) = Document::load_mem(&bad) {
                for page in doc.get_pages().values() {
                    let _ = text(&doc, *page);
                }
            }
            let junk: String = (0..200).map(|_| *["<", ">", "[", "]", "beginbfrange", "endbfrange", "beginbfchar", "<0", "ž", "00ff", " ", "%", "\n"].get(rng.gen_range(0..13)).unwrap()).collect();
            Font::default().unicode_map(&junk);
        }
    }
}
