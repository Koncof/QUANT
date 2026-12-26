//! Readable text from HTML, without running or loading anything from it.
use unicode_normalization::UnicodeNormalization;

/// Elements whose content is not text for people.
pub(crate) const SKIP: &[&str] = &[
    "script", "style", "noscript", "template", "head", "title", "iframe", "object", "svg", "math", "canvas", "audio", "video",
];
const PARAGRAPH: &[&str] = &[
    "p", "h1", "h2", "h3", "h4", "h5", "h6", "pre", "table", "ul", "ol", "dl", "blockquote", "figure", "hr",
];
const BLOCK: &[&str] = &[
    "address", "article", "aside", "caption", "dd", "details", "div", "dt", "fieldset", "figcaption", "footer", "form", "header",
    "legend", "li", "main", "nav", "section", "summary", "tr", "br",
];

fn entity(name: &str) -> Option<String> {
    if let Some(code) = name.strip_prefix('#') {
        let code = match code.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => code.parse().ok()?,
        };
        return char::from_u32(code).filter(|c| *c != '\0').map(String::from);
    }
    let one = match name {
        "amp" => '&', "lt" => '<', "gt" => '>', "quot" => '"', "apos" => '\'', "nbsp" => '\u{a0}',
        "copy" => '©', "reg" => '®', "trade" => '™', "hellip" => '…', "ndash" => '–', "mdash" => '—',
        "bdquo" => '„', "ldquo" => '“', "rdquo" => '”', "sbquo" => '‚', "lsquo" => '‘', "rsquo" => '’',
        "laquo" => '«', "raquo" => '»', "euro" => '€', "pound" => '£', "sect" => '§', "deg" => '°',
        "times" => '×', "divide" => '÷', "plusmn" => '±', "middot" => '·', "bull" => '•', "rarr" => '→',
        "larr" => '←', "frac12" => '½', "frac14" => '¼', "szlig" => 'ß', "aelig" => 'æ', "AElig" => 'Æ',
        "oslash" => 'ø', "Oslash" => 'Ø', "shy" => '\u{ad}',
        _ => {
            // `&eacute;` is e with an acute accent.
            let letter = name.chars().next().filter(char::is_ascii_alphabetic)?;
            let mark = match &name[1..] {
                "acute" => '\u{301}', "grave" => '\u{300}', "circ" => '\u{302}', "uml" => '\u{308}',
                "tilde" => '\u{303}', "ring" => '\u{30a}', "cedil" => '\u{327}', "caron" => '\u{30c}',
                _ => return None,
            };
            return Some([letter, mark].into_iter().nfc().collect());
        }
    };
    Some(one.into())
}

pub(crate) fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out += &rest[..at];
        rest = &rest[at..];
        let end = rest.char_indices().take(12).find(|(_, c)| *c == ';').map(|(i, _)| i);
        match end.and_then(|end| Some((end, entity(&rest[1..end])?))) {
            Some((end, value)) => {
                out += &value;
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

#[derive(Default)]
struct Writer {
    out: String,
    breaks: usize,
    space: bool,
}
impl Writer {
    fn gap(&mut self, breaks: usize) {
        self.breaks = self.breaks.max(breaks);
    }
    fn flush(&mut self) {
        if !self.out.is_empty() {
            if self.breaks > 0 {
                self.out.push_str(&"\n".repeat(self.breaks));
            } else if self.space && !self.out.ends_with(char::is_whitespace) {
                self.out.push(' ');
            }
        }
        (self.breaks, self.space) = (0, false);
    }
    /// White space collapses like in a browser.
    fn text(&mut self, text: &str) {
        const SPACE: [char; 5] = [' ', '\t', '\n', '\r', '\u{c}'];
        for (i, word) in text.split(SPACE).enumerate() {
            self.space |= i > 0;
            if !word.is_empty() {
                self.flush();
                self.out += word;
            }
        }
    }
    fn raw(&mut self, text: &str) {
        if !text.is_empty() {
            self.flush();
            self.out += text;
        }
    }
}

/// The end of a tag that starts at 0. A `>` inside quotes does not end it.
pub(crate) fn tag_end(text: &str) -> usize {
    let mut quote = None;
    for (i, c) in text.char_indices() {
        match (quote, c) {
            (None, '>') => return i + 1,
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if q == c => quote = None,
            _ => {}
        }
    }
    text.len()
}

pub fn text(source: &str) -> String {
    let mut w = Writer::default();
    let mut lists: Vec<Option<i64>> = Vec::new();
    let (mut pre, mut cells) = (0_usize, 0_usize);
    let mut rest = source;
    while !rest.is_empty() {
        let next = rest.find('<').unwrap_or(rest.len());
        if next > 0 {
            let shown = decode(&rest[..next]);
            if pre > 0 { w.raw(&shown) } else { w.text(&shown) }
            rest = &rest[next..];
            continue;
        }
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
            continue;
        }
        let closing = rest.starts_with("</");
        let body = &rest[1 + usize::from(closing)..];
        if !body.starts_with(|c: char| c.is_ascii_alphabetic() || c == '!' || c == '?') {
            // A lone `<`, for example in `a < b`.
            if pre > 0 { w.raw("<") } else { w.text("<") }
            rest = &rest[1..];
            continue;
        }
        let end = tag_end(rest);
        let tag = &rest[..end];
        let name: String = body.chars().take_while(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
        rest = &rest[end..];
        let name = name.as_str();
        if SKIP.contains(&name) && !closing && !tag.ends_with("/>") {
            let ends = |at: usize| rest[at + 2..].get(..name.len()).is_some_and(|n| n.eq_ignore_ascii_case(name));
            rest = rest.match_indices("</").find(|(at, _)| ends(*at)).map_or("", |(at, _)| &rest[at..]);
            rest = &rest[tag_end(rest)..];
            continue;
        }
        if PARAGRAPH.contains(&name) {
            let nested = matches!(name, "ul" | "ol") && lists.len() > usize::from(closing);
            w.gap(if nested { 1 } else { 2 });
        } else if BLOCK.contains(&name) {
            w.gap(1);
        }
        match (name, closing) {
            ("pre", false) => pre += 1,
            ("pre", true) => pre = pre.saturating_sub(1),
            ("ul", false) => lists.push(None),
            ("ol", false) => {
                let lower = tag.to_ascii_lowercase();
                let start = lower.split("start=").nth(1).map(|s| s.trim_start_matches(['"', '\'']));
                let digits = start.map(|s| s.chars().take_while(|c| c.is_ascii_digit() || *c == '-').collect::<String>());
                lists.push(Some(digits.and_then(|d| d.parse().ok()).unwrap_or(1)));
            }
            ("ul" | "ol", true) => {
                lists.pop();
            }
            ("li", false) => {
                let deep = "  ".repeat(lists.len().saturating_sub(1).min(40));
                let mark = match lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{deep}{}. ", *n - 1)
                    }
                    _ => format!("{deep}- "),
                };
                w.raw(&mark);
            }
            ("tr", _) => cells = 0,
            ("td" | "th", false) => {
                if cells > 0 {
                    w.space = false;
                    w.raw("\t");
                }
                cells += 1;
            }
            _ => {}
        }
    }
    w.out.trim().into()
}
