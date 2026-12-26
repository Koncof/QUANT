//! Reads CSS and decides which values belong to an element.
use std::collections::HashMap;

/// An element of the sample page.
#[derive(Debug, Default)]
pub struct Element {
    pub tag: String,
    pub id: String,
    pub classes: Vec<String>,
    pub attributes: Vec<(String, String)>,
    pub parent: Option<usize>,
    pub children: Vec<Child>,
}
#[derive(Debug)]
pub enum Child {
    Text(String),
    Element(usize),
}
impl Element {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|a| a.0 == name).map(|a| a.1.as_str())
    }
}
/// Elements in the order of the page, the first one is `html`.
pub fn page(body: &str) -> Option<Vec<Element>> {
    let text = format!("<html><body>{body}</body></html>");
    let doc = roxmltree::Document::parse(&text).ok()?;
    let mut out = Vec::new();
    fn add(n: roxmltree::Node, parent: Option<usize>, out: &mut Vec<Element>) -> usize {
        let at = out.len();
        out.push(Element {
            tag: n.tag_name().name().into(),
            id: n.attribute("id").unwrap_or_default().into(),
            classes: n.attribute("class").unwrap_or_default().split_whitespace().map(str::to_owned).collect(),
            attributes: n.attributes().map(|a| (a.name().to_owned(), a.value().to_owned())).collect(),
            parent,
            children: Vec::new(),
        });
        for c in n.children() {
            let child = if c.is_text() { Child::Text(c.text().unwrap_or_default().into()) } else if c.is_element() { Child::Element(add(c, Some(at), out)) } else { continue };
            out[at].children.push(child);
        }
        at
    }
    add(doc.root_element(), None, &mut out);
    Some(out)
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Simple {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
    /// Name, kind of comparison and value.
    attributes: Vec<(String, char, String)>,
    pseudo: Vec<Pseudo>,
}
#[derive(Clone, Debug, PartialEq)]
enum Pseudo {
    Root,
    /// `an+b`, from the end, only elements of the same name.
    Nth(i32, i32, bool, bool),
    Not(Vec<Selector>),
    Is(Vec<Selector>, bool),
    Empty,
    Checked,
    Link,
    /// `hover` and others that a still picture never has.
    Never,
}
/// Parts from the last to the first with what joins them to the next one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selector {
    parts: Vec<(Simple, char)>,
    pub weight: (u32, u32, u32),
    /// `before` or `after`.
    pub made: Option<&'static str>,
}
#[derive(Debug)]
pub struct Rule {
    pub selectors: Vec<Selector>,
    pub values: Vec<(String, String, bool)>,
    /// Conditions of `@media` around it.
    media: Vec<String>,
}

/// Divides at a mark that is not in brackets or quotes.
pub fn divide(text: &str, mark: impl Fn(char) -> bool) -> Vec<&str> {
    let (mut out, mut from, mut depth, mut quote) = (Vec::new(), 0, 0_i32, None);
    let mut escaped = false;
    for (i, c) in text.char_indices() {
        if std::mem::take(&mut escaped) {
            continue;
        }
        match (quote, c) {
            (_, '\\') => escaped = true,
            (Some(q), _) => if c == q { quote = None },
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[' | '{') => depth += 1,
            (None, ')' | ']' | '}') => depth -= 1,
            _ if depth <= 0 && mark(c) => {
                out.push(&text[from..i]);
                from = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&text[from..]);
    out
}
fn uncomment(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    let mut quote: Option<char> = None;
    while let Some(c) = rest.chars().next() {
        if quote.is_none() && rest.starts_with("/*") {
            rest = rest[2..].find("*/").map_or("", |e| &rest[e + 4..]);
            out.push(' ');
            continue;
        }
        match quote {
            Some(q) if c == q || c == '\n' => quote = None,
            None if c == '"' || c == '\'' => quote = Some(c),
            _ => {}
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}
pub fn rules(css: &str) -> Vec<Rule> {
    let mut out = Vec::new();
    block(&uncomment(css), &[], &[], 0, &mut out);
    out
}
fn block(css: &str, media: &[String], parents: &[Selector], depth: usize, out: &mut Vec<Rule>) {
    if depth > 12 || out.len() > 5000 {
        return;
    }
    let mut own: Vec<(String, String, bool)> = Vec::new();
    let at = out.len();
    let mut rest = css;
    while !rest.trim().is_empty() && out.len() < 5000 {
        // A declaration ends with a semicolon, a rule has its block first.
        let mut end = None;
        let (mut depth_in, mut quote, mut escaped) = (0_i32, None, false);
        for (i, c) in rest.char_indices() {
            if std::mem::take(&mut escaped) { continue; }
            match (quote, c) {
                (_, '\\') => escaped = true,
                (Some(q), _) => if c == q || c == '\n' { quote = None },
                (None, '"' | '\'') => quote = Some(c),
                (None, '(' | '[') => depth_in += 1,
                (None, ')' | ']') => depth_in -= 1,
                (None, ';' | '{' | '}') if depth_in <= 0 || c != ';' => { end = Some((i, c)); break }
                _ => {}
            }
        }
        let Some((i, c)) = end else { declaration(rest, &mut own); break };
        let head = rest[..i].trim();
        if c != '{' {
            declaration(head, &mut own);
            rest = &rest[i + 1..];
            continue;
        }
        let body = &rest[i + 1..];
        let (mut level, mut close, mut quote, mut escaped) = (1, body.len(), None, false);
        for (j, c) in body.char_indices() {
            if std::mem::take(&mut escaped) { continue; }
            match (quote, c) {
                (_, '\\') => escaped = true,
                (Some(q), _) => if c == q || c == '\n' { quote = None },
                (None, '"' | '\'') => quote = Some(c),
                (None, '{') => level += 1,
                (None, '}') => { level -= 1; if level == 0 { close = j; break } }
                _ => {}
            }
        }
        let inner = &body[..close];
        rest = body.get(close + 1..).unwrap_or("");
        if let Some(name) = head.strip_prefix('@') {
            let (name, condition) = name.split_once(|c: char| c.is_whitespace() || c == '(').map_or((name, ""), |(n, _)| (n, name[n.len()..].trim()));
            let mut media = media.to_vec();
            match name.to_ascii_lowercase().as_str() {
                "media" => media.push(condition.to_ascii_lowercase()),
                "supports" | "layer" | "container" | "scope" => {}
                _ => continue,
            }
            block(inner, &media, parents, depth + 1, out);
            continue;
        }
        let selectors: Vec<Selector> = divide(head, |c| c == ',').into_iter().filter_map(|s| selector(s.trim(), parents, 0)).collect();
        if !selectors.is_empty() {
            block(inner, media, &selectors, depth + 1, out);
        }
    }
    if !own.is_empty() && !parents.is_empty() {
        out.insert(at.min(out.len()), Rule { selectors: parents.to_vec(), values: own, media: media.to_vec() });
    }
}
fn declaration(text: &str, out: &mut Vec<(String, String, bool)>) {
    let Some((name, value)) = text.split_once(':') else { return };
    let name = name.trim();
    let mut value = value.trim();
    let important = value.to_ascii_lowercase().ends_with("important") && value.contains('!');
    if important {
        value = value[..value.rfind('!').unwrap_or(value.len())].trim();
    }
    if !name.is_empty() && value.len() < 20_000 && name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') {
        out.push((if name.starts_with("--") { name.into() } else { name.to_ascii_lowercase() }, value.into(), important));
    }
}

fn selector(text: &str, parents: &[Selector], depth: usize) -> Option<Selector> {
    if depth > 6 || text.is_empty() {
        return None;
    }
    // A nested rule belongs under its parent, `&` says where exactly.
    if text.contains('&') || !parents.is_empty() {
        let inner = if text.contains('&') { text.to_owned() } else { format!("& {text}") };
        let mut whole = simple_list(&inner.replace('&', ":-parent"), depth)?;
        for (s, _) in &mut whole.parts {
            if s.classes.iter().any(|c| c == "\u{1}") {
                s.classes.retain(|c| c != "\u{1}");
                if !parents.is_empty() {
                    s.pseudo.push(Pseudo::Is(parents.to_vec(), true));
                }
            }
        }
        let add = parents.iter().map(|p| p.weight).max().unwrap_or_default();
        whole.weight = (whole.weight.0 + add.0, whole.weight.1.saturating_sub(1) + add.1, whole.weight.2 + add.2);
        return Some(whole);
    }
    simple_list(text, depth)
}
fn simple_list(text: &str, depth: usize) -> Option<Selector> {
    let mut out = Selector::default();
    let mut chars = text.trim().chars().peekable();
    let mut now = Simple::default();
    let mut any = false;
    let word = |chars: &mut std::iter::Peekable<std::str::Chars>| {
        let mut w = String::new();
        while let Some(c) = chars.peek().copied() {
            if c == '\\' { chars.next(); w.extend(chars.next()); } else if c.is_alphanumeric() || matches!(c, '-' | '_') || c > '\u{7f}' { w.push(c); chars.next(); } else { break }
        }
        w
    };
    while let Some(c) = chars.next() {
        match c {
            '*' => any = true,
            '.' => { now.classes.push(word(&mut chars)); out.weight.1 += 1; any = true }
            '#' => { now.id = Some(word(&mut chars)); out.weight.0 += 1; any = true }
            '[' => {
                let mut inner = String::new();
                for c in chars.by_ref() { if c == ']' { break } inner.push(c); }
                let at = inner.find('=');
                let (name, kind, value) = match at {
                    None => (inner.as_str(), ' ', ""),
                    Some(i) => { let k = inner[..i].chars().last().filter(|c| "~|^$*".contains(*c)); (inner[..i - k.map_or(0, char::len_utf8)].trim(), k.unwrap_or('='), &inner[i + 1..]) }
                };
                let value = value.trim().trim_end_matches(" i").trim_matches(['"', '\'']);
                now.attributes.push((name.trim().to_ascii_lowercase(), kind, value.into()));
                out.weight.1 += 1;
                any = true;
            }
            ':' => {
                let twice = chars.next_if_eq(&':').is_some();
                let name = word(&mut chars).to_ascii_lowercase();
                let mut inner = String::new();
                if chars.next_if_eq(&'(').is_some() {
                    let mut level = 1;
                    for c in chars.by_ref() {
                        if c == '(' { level += 1 } else if c == ')' { level -= 1; if level == 0 { break } }
                        inner.push(c);
                    }
                }
                any = true;
                if name == "-parent" { now.classes.push("\u{1}".into()); out.weight.1 += 1; continue }
                if let Some(made) = ["before", "after"].into_iter().find(|m| *m == name) { out.made = Some(made); out.weight.2 += 1; continue }
                if twice { return None }
                let list = |s: &str| divide(s, |c| c == ',').into_iter().filter_map(|s| selector(s.trim(), &[], depth + 1)).collect::<Vec<_>>();
                let heavy = |l: &[Selector]| l.iter().map(|s| s.weight).max().unwrap_or_default();
                let mut weight = (0, 1, 0);
                let own = match name.as_str() {
                    "root" => Pseudo::Root,
                    "first-child" => Pseudo::Nth(0, 1, false, false),
                    "last-child" => Pseudo::Nth(0, 1, true, false),
                    "first-of-type" => Pseudo::Nth(0, 1, false, true),
                    "last-of-type" => Pseudo::Nth(0, 1, true, true),
                    "only-child" => { now.pseudo.push(Pseudo::Nth(0, 1, false, false)); Pseudo::Nth(0, 1, true, false) }
                    "nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type" => { let (a, b) = nth(&inner)?; Pseudo::Nth(a, b, name.contains("last"), name.contains("type")) }
                    "not" => { let l = list(&inner); weight = heavy(&l); Pseudo::Not(l) }
                    "is" | "matches" => { let l = list(&inner); weight = heavy(&l); Pseudo::Is(l, true) }
                    "where" => { weight = (0, 0, 0); Pseudo::Is(list(&inner), false) }
                    "empty" => Pseudo::Empty,
                    "checked" => Pseudo::Checked,
                    "link" | "any-link" => Pseudo::Link,
                    _ => Pseudo::Never,
                };
                now.pseudo.push(own);
                out.weight = (out.weight.0 + weight.0, out.weight.1 + weight.1, out.weight.2 + weight.2);
            }
            c if c.is_whitespace() || matches!(c, '>' | '+' | '~') => {
                let mut join = if c.is_whitespace() { ' ' } else { c };
                while let Some(c) = chars.next_if(|c| c.is_whitespace() || matches!(c, '>' | '+' | '~')) {
                    if !c.is_whitespace() { join = c; }
                }
                if !any { return None }
                out.parts.push((std::mem::take(&mut now), join));
                any = false;
            }
            c if c.is_alphabetic() => {
                now.tag = Some((c.to_string() + &word(&mut chars)).to_ascii_lowercase());
                out.weight.2 += 1;
                any = true;
            }
            _ => return None,
        }
    }
    if !any || out.parts.len() > 40 {
        return None;
    }
    out.parts.push((now, ' '));
    out.parts.reverse();
    // Each join now stands with the part on its left.
    Some(out)
}
fn nth(text: &str) -> Option<(i32, i32)> {
    let t: String = text.to_ascii_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    match t.as_str() { "odd" => return Some((2, 1)), "even" => return Some((2, 0)), _ => {} }
    let Some((a, b)) = t.split_once('n') else { return Some((0, t.parse().ok()?)) };
    let a = match a { "" | "+" => 1, "-" => -1, a => a.parse().ok()? };
    Some((a, if b.is_empty() { 0 } else { b.parse().ok()? }))
}

impl Selector {
    pub fn matches(&self, all: &[Element], at: usize) -> bool {
        self.from(all, at, 0)
    }
    fn from(&self, all: &[Element], at: usize, part: usize) -> bool {
        let Some((simple, _)) = self.parts.get(part) else { return true };
        if !simple.matches(all, at) {
            return false;
        }
        let Some((_, join)) = self.parts.get(part + 1) else { return true };
        let before = |at: usize| -> Option<usize> {
            let family = family(all, at);
            family.iter().position(|f| *f == at)?.checked_sub(1).map(|i| family[i])
        };
        match join {
            '>' => all[at].parent.is_some_and(|p| self.from(all, p, part + 1)),
            '+' => before(at).is_some_and(|b| self.from(all, b, part + 1)),
            '~' => { let mut b = before(at); while let Some(x) = b { if self.from(all, x, part + 1) { return true } b = before(x); } false }
            _ => { let mut p = all[at].parent; while let Some(x) = p { if self.from(all, x, part + 1) { return true } p = all[x].parent; } false }
        }
    }
}
fn family(all: &[Element], at: usize) -> Vec<usize> {
    all[at].parent.map_or(vec![at], |p| all[p].children.iter().filter_map(|c| if let Child::Element(e) = c { Some(*e) } else { None }).collect())
}
impl Simple {
    fn matches(&self, all: &[Element], at: usize) -> bool {
        let e = &all[at];
        self.tag.as_ref().is_none_or(|t| *t == e.tag)
            && self.id.as_ref().is_none_or(|i| *i == e.id)
            && self.classes.iter().all(|c| e.classes.contains(c))
            && self.attributes.iter().all(|(name, kind, value)| e.attribute(name).is_some_and(|a| match kind {
                ' ' => true,
                '=' => a == value,
                '~' => a.split_whitespace().any(|w| w == value),
                '|' => a == value || a.starts_with(&format!("{value}-")),
                '^' => !value.is_empty() && a.starts_with(value.as_str()),
                '$' => !value.is_empty() && a.ends_with(value.as_str()),
                _ => !value.is_empty() && a.contains(value.as_str()),
            }))
            && self.pseudo.iter().all(|p| match p {
                Pseudo::Root => e.parent.is_none(),
                Pseudo::Nth(a, b, end, alike) => {
                    let mut f = family(all, at);
                    if *alike { f.retain(|x| all[*x].tag == e.tag); }
                    if *end { f.reverse(); }
                    let n = f.iter().position(|x| *x == at).map_or(0, |i| i as i32 + 1);
                    if *a == 0 { n == *b } else { (n - b) % a == 0 && (n - b) / a >= 0 }
                }
                Pseudo::Not(l) => !l.iter().any(|s| s.matches(all, at)),
                Pseudo::Is(l, _) => l.iter().any(|s| s.matches(all, at)),
                Pseudo::Empty => e.children.is_empty(),
                Pseudo::Checked => e.attribute("checked").is_some(),
                Pseudo::Link => e.tag == "a" && e.attribute("href").is_some(),
                Pseudo::Never => false,
            })
    }
}

/// Whether a list of conditions holds for a window this wide. The preview is light.
fn holds(media: &str, width: f32) -> bool {
    divide(media, |c| c == ',').into_iter().any(|query| {
        let query = query.trim();
        let (not, query) = query.strip_prefix("not ").map_or((false, query), |q| (true, q));
        let ok = query.split(" and ").all(|part| {
            let part = part.trim().trim_start_matches("only ").trim();
            let Some(inner) = part.strip_prefix('(').and_then(|p| p.strip_suffix(')')) else { return matches!(part, "screen" | "all" | "") };
            let size = |s: &str| length(s, &Units { em: 16., rem: 16., wide: width, high: 700. }).map(|v| v.px);
            if let Some((name, value)) = inner.split_once(':') {
                let value = value.trim();
                return match name.trim() {
                    "min-width" => size(value).is_some_and(|v| width >= v),
                    "max-width" => size(value).is_some_and(|v| width <= v),
                    "orientation" => (value == "landscape") == (width > 700.),
                    "prefers-color-scheme" => value == "light",
                    "prefers-reduced-motion" | "prefers-contrast" => value == "no-preference",
                    "hover" | "any-hover" => value == "hover",
                    "pointer" | "any-pointer" => value == "fine",
                    _ => false,
                };
            }
            for (mark, test) in [("<=", (|a, b| a <= b) as fn(f32, f32) -> bool), (">=", |a, b| a >= b), ("<", |a, b| a < b), (">", |a, b| a > b)] {
                if let Some((a, b)) = inner.split_once(mark) {
                    let value = |s: &str| if s.trim() == "width" { Some(width) } else { size(s.trim()) };
                    // `400px <= width <= 700px`
                    if let Some((b, c)) = b.split_once(mark) {
                        return matches!((value(a), value(b), value(c)), (Some(a), Some(b), Some(c)) if test(a, b) && test(b, c));
                    }
                    return matches!((value(a), value(b)), (Some(a), Some(b)) if test(a, b));
                }
            }
            matches!(inner.trim(), "hover" | "pointer" | "color" | "width")
        });
        ok != not
    })
}

/// Sizes that other units are counted from.
#[derive(Clone, Copy, Debug)]
pub struct Units {
    pub em: f32,
    pub rem: f32,
    pub wide: f32,
    pub high: f32,
}
/// Points and a part of the surrounding box.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub px: f32,
    pub part: f32,
}
pub fn length(text: &str, u: &Units) -> Option<Size> {
    let v = sum(text.trim(), u, 0)?;
    // A plain number is a length only when it is zero.
    (!v.1 || v.0 == Size::default()).then_some(v.0).filter(|v| v.px.is_finite() && v.part.is_finite())
}
/// The value and whether it is a number without a unit.
fn sum(text: &str, u: &Units, depth: usize) -> Option<(Size, bool)> {
    if depth > 12 {
        return None;
    }
    let text = text.trim();
    // Plus and minus have spaces around them in CSS.
    let bytes = text.as_bytes();
    let mut level = 0;
    for i in (1..text.len()).rev() {
        match bytes[i] {
            b')' => level += 1,
            b'(' => level -= 1,
            b'+' | b'-' if level == 0 && bytes[i - 1] == b' ' && bytes.get(i + 1) == Some(&b' ') => {
                let (a, b) = (sum(&text[..i], u, depth + 1)?, sum(&text[i + 1..], u, depth + 1)?);
                let k = if bytes[i] == b'+' { 1. } else { -1. };
                return (a.1 == b.1).then_some((Size { px: a.0.px + k * b.0.px, part: a.0.part + k * b.0.part }, a.1));
            }
            _ => {}
        }
    }
    level = 0;
    for i in (1..text.len()).rev() {
        match bytes[i] {
            b')' => level += 1,
            b'(' => level -= 1,
            b'*' | b'/' if level == 0 => {
                let (a, b) = (sum(&text[..i], u, depth + 1)?, sum(&text[i + 1..], u, depth + 1)?);
                let by = |s: Size, k: f32| Size { px: s.px * k, part: s.part * k };
                return if bytes[i] == b'/' { (b.1 && b.0.px != 0.).then(|| (by(a.0, 1. / b.0.px), a.1)) } else if b.1 { Some((by(a.0, b.0.px), a.1)) } else { a.1.then(|| (by(b.0, a.0.px), false)) };
            }
            _ => {}
        }
    }
    if let Some((name, inner)) = text.strip_suffix(')').and_then(|t| t.split_once('(')) {
        let list: Option<Vec<(Size, bool)>> = divide(inner, |c| c == ',').into_iter().map(|p| sum(p, u, depth + 1)).collect();
        let list = list?;
        // Parts of a box are compared as parts of the window.
        let real = |s: &(Size, bool)| s.0.px + s.0.part * u.wide;
        let pick = |more: bool, l: &[(Size, bool)]| l.iter().copied().reduce(|a, b| if (real(&a) < real(&b)) == more { b } else { a });
        return match name.to_ascii_lowercase().as_str() {
            "" | "calc" => list.first().copied(),
            "min" => pick(false, &list),
            "max" => pick(true, &list),
            "clamp" if list.len() == 3 => pick(true, &[list[0], pick(false, &[list[1], list[2]])?]),
            _ => None,
        };
    }
    let at = text.char_indices().find(|(i, c)| c.is_ascii_alphabetic() && !(matches!(c, 'e' | 'E') && text[i + 1..].starts_with(|d: char| d.is_ascii_digit() || d == '-')) || *c == '%').map_or(text.len(), |c| c.0);
    let n: f32 = text[..at].trim().parse().ok()?;
    let px = |k: f32| Some((Size { px: n * k, part: 0. }, false));
    match text[at..].to_ascii_lowercase().as_str() {
        "" => Some((Size { px: n, part: 0. }, true)),
        "%" => Some((Size { px: 0., part: n / 100. }, false)),
        "px" => px(1.),
        "rem" => px(u.rem),
        "em" => px(u.em),
        "ex" | "ch" => px(u.em * 0.5),
        "lh" => px(u.em * 1.4),
        "vw" | "dvw" | "svw" | "lvw" | "vi" => px(u.wide / 100.),
        "vh" | "dvh" | "svh" | "lvh" | "vb" => px(u.high / 100.),
        "vmin" => px(u.wide.min(u.high) / 100.),
        "vmax" => px(u.wide.max(u.high) / 100.),
        "pt" => px(4. / 3.),
        "pc" => px(16.),
        "in" => px(96.),
        "cm" => px(96. / 2.54),
        "mm" => px(96. / 25.4),
        "q" => px(96. / 101.6),
        _ => None,
    }
}

pub type Values = HashMap<String, String>;
/// Puts variables in the text, `None` when one is missing.
fn substitute(text: &str, own: &Values, depth: usize) -> Option<String> {
    let Some(at) = text.find("var(") else { return Some(text.into()) };
    if depth > 20 || text.len() > 20_000 {
        return None;
    }
    let inner = &text[at + 4..];
    let mut level = 1;
    let end = inner.char_indices().find(|(_, c)| { if *c == '(' { level += 1 } else if *c == ')' { level -= 1 } level == 0 }).map(|c| c.0)?;
    let (name, or) = inner[..end].split_once(',').map_or((&inner[..end], None), |(n, o)| (n, Some(o)));
    let value = own.get(name.trim()).cloned().or_else(|| or.map(str::to_owned))?;
    substitute(&format!("{}{}{}", &text[..at], value.trim(), &inner[end + 1..]), own, depth + 1)
}

const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];
/// Writes a value, a shorthand to all that it stands for.
fn put(out: &mut Values, name: &str, value: &str) {
    let words: Vec<&str> = divide(value, char::is_whitespace).into_iter().filter(|w| !w.is_empty()).collect();
    let mut set = |name: &str, value: &str| _ = out.insert(name.into(), value.into());
    let four = |w: &[&str]| -> Option<[String; 4]> { let g = |i: usize| w.get(i).copied(); Some([g(0)?, g(1).or(g(0))?, g(2).or(g(0))?, g(3).or(g(1)).or(g(0))?].map(str::to_owned)) };
    let line = |w: &[&str]| -> [String; 3] {
        let (mut wide, mut kind, mut color) = ("medium", "none", "currentcolor".to_owned());
        for part in w {
            if ["none", "hidden", "solid", "dashed", "dotted", "double", "groove", "ridge", "inset", "outset"].contains(part) { kind = part } else if part.starts_with(|c: char| c.is_ascii_digit() || c == '.') || ["thin", "medium", "thick"].contains(part) || part.starts_with("calc(") || part.starts_with("max(") || part.starts_with("min(") { wide = part } else { color = (*part).into() }
        }
        [wide.into(), kind.into(), color]
    };
    match name {
        "margin" | "padding" | "inset" => if let Some(v) = four(&words) {
            for (s, v) in SIDES.iter().zip(v) { set(&if name == "inset" { (*s).to_owned() } else { format!("{name}-{s}") }, &v); }
        },
        "margin-inline" | "padding-inline" | "margin-block" | "padding-block" | "inset-inline" | "inset-block" => {
            let (base, axis) = name.split_once('-').unwrap_or_default();
            let sides = if axis == "inline" { ["left", "right"] } else { ["top", "bottom"] };
            for (i, s) in sides.iter().enumerate() {
                if let Some(v) = words.get(i).or(words.first()) { set(&if base == "inset" { (*s).to_owned() } else { format!("{base}-{s}") }, v); }
            }
        }
        "margin-inline-start" | "padding-inline-start" | "margin-block-start" | "padding-block-start" | "margin-inline-end" | "padding-inline-end" | "margin-block-end" | "padding-block-end" => {
            let base = name.split('-').next().unwrap_or_default();
            let side = match (name.contains("inline"), name.ends_with("start")) { (true, true) => "left", (true, false) => "right", (false, true) => "top", _ => "bottom" };
            set(&format!("{base}-{side}"), value);
        }
        "border" => { let v = line(&words); for s in SIDES { for (k, v) in ["width", "style", "color"].iter().zip(&v) { set(&format!("border-{s}-{k}"), v); } } }
        "border-width" | "border-style" | "border-color" => if let Some(v) = four(&words) { for (s, v) in SIDES.iter().zip(v) { set(&format!("border-{s}-{}", &name[7..]), &v); } },
        "border-top" | "border-right" | "border-bottom" | "border-left" => { let v = line(&words); for (k, v) in ["width", "style", "color"].iter().zip(&v) { set(&format!("{name}-{k}"), v); } }
        "border-inline-start" => put(out, "border-left", value),
        "border-inline-end" => put(out, "border-right", value),
        "border-block-start" => put(out, "border-top", value),
        "border-block-end" => put(out, "border-bottom", value),
        "border-radius" => {
            let first = divide(value, |c| c == '/')[0];
            let words: Vec<&str> = first.split_whitespace().collect();
            if let Some(v) = four(&words) { for (s, v) in ["top-left", "top-right", "bottom-right", "bottom-left"].iter().zip(v) { set(&format!("border-{s}-radius"), &v); } }
        }
        "background" => { set("background-color", "transparent"); set("background-image", "none"); 
            for w in &words { if w.contains("gradient(") { set("background-image", w) } else if w.starts_with("url(") || ["no-repeat", "repeat", "center", "top", "bottom", "left", "right", "fixed", "scroll", "cover", "contain", "/", "none"].contains(w) || w.starts_with(|c: char| c.is_ascii_digit()) {} else { set("background-color", w) } } }
        "font" => {
            let Some(size) = words.iter().position(|w| w.starts_with(|c: char| c.is_ascii_digit() || c == '.') && !w.chars().all(|c| c.is_ascii_digit()) || w.contains("clamp(") || w.contains("calc(")) else { if value == "inherit" { for k in ["font-size", "font-weight", "font-style", "font-family", "line-height"] { set(k, "inherit"); } } return };
            set("font-weight", "normal"); set("font-style", "normal"); set("line-height", "normal");
            for w in &words[..size] { if ["italic", "oblique"].contains(w) { set("font-style", "italic") } else if ["bold", "bolder", "lighter"].contains(w) || w.parse::<u32>().is_ok() { set("font-weight", w) } }
            let (s, l) = words[size].rsplit_once('/').map_or((words[size], None), |(s, l)| (s, Some(l)));
            set("font-size", s);
            if let Some(l) = l { set("line-height", l); }
            set("font-family", &words[size + 1..].join(" "));
        }
        "flex" => {
            let (mut grow, mut shrink, mut basis) = ("1", "1", "0%");
            match value { "none" => (grow, shrink, basis) = ("0", "0", "auto"), "auto" => basis = "auto", "initial" => (grow, basis) = ("0", "auto"), _ => {
                let mut n = 0;
                for w in &words { if w.parse::<f32>().is_ok() && n < 2 { if n == 0 { grow = w } else { shrink = w } n += 1; } else { basis = w; } }
                if n == 0 { grow = "1"; }
            } }
            set("flex-grow", grow); set("flex-shrink", shrink); set("flex-basis", basis);
        }
        "flex-flow" => for w in &words { set(if w.contains("wrap") { "flex-wrap" } else { "flex-direction" }, w); },
        "gap" | "grid-gap" => { if let Some(a) = words.first() { set("row-gap", a); set("column-gap", words.get(1).unwrap_or(a)); } }
        "place-items" | "place-content" | "place-self" => if let Some(a) = words.first() { let k = &name[6..]; set(&format!("align-{k}"), a); set(&format!("justify-{k}"), words.get(1).unwrap_or(a)); },
        "text-decoration" => set("text-decoration-line", if value.contains("underline") { "underline" } else if value.contains("line-through") { "line-through" } else { "none" }),
        "list-style" => set("list-style-type", if value.contains("none") { "none" } else { words.first().copied().unwrap_or("disc") }),
        "overflow-x" | "overflow-y" => set("overflow", value),
        "inline-size" => set("width", value),
        "block-size" => set("height", value),
        "max-inline-size" => set("max-width", value),
        "min-inline-size" => set("min-width", value),
        _ => set(name, value),
    }
}

pub const INHERITED: [&str; 14] = ["color", "font-size", "font-weight", "font-style", "font-family", "line-height", "letter-spacing", "text-align", "text-transform", "white-space", "list-style-type", "visibility", "text-indent", "text-wrap"];

/// Values of an element or of what is made before and after it.
pub fn cascade(sheets: &[Vec<Rule>], all: &[Element], at: usize, made: Option<&str>, parent: Option<&Values>, width: f32) -> Values {
    let mut found: Vec<((bool, usize, (u32, u32, u32), usize), &str, &str)> = Vec::new();
    for (sheet, rules) in sheets.iter().enumerate() {
        for (n, rule) in rules.iter().enumerate() {
            let best = rule.selectors.iter().filter(|s| s.made == made && s.matches(all, at)).map(|s| s.weight).max();
            let Some(weight) = best else { continue };
            if !rule.media.iter().all(|m| holds(m, width)) { continue; }
            found.extend(rule.values.iter().enumerate().map(|(i, (name, value, important))| ((*important, sheet, weight, n * 10_000 + i), name.as_str(), value.as_str())));
        }
    }
    found.sort_by_key(|f| f.0);
    let mut out = Values::new();
    if let Some(p) = parent {
        out.extend(p.iter().filter(|(k, _)| k.starts_with("--") || INHERITED.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())));
    }
    for (_, name, value) in found.iter().filter(|f| f.1.starts_with("--")) {
        out.insert((*name).into(), (*value).into());
    }
    let own = out.clone();
    for (_, name, value) in found.iter().filter(|f| !f.1.starts_with("--")) {
        let Some(value) = substitute(value, &own, 0) else { continue };
        match value.to_ascii_lowercase().as_str() {
            v @ ("inherit" | "unset" | "revert" | "initial") => {
                let mut names = Values::new();
                put(&mut names, name, "x");
                if *name == "font" { names = INHERITED[1..6].iter().map(|k| ((*k).to_owned(), String::new())).collect(); }
                for k in names.keys() {
                    let from = parent.and_then(|p| p.get(k)).filter(|_| v == "inherit" || v == "unset" && INHERITED.contains(&k.as_str()));
                    match from { Some(value) => _ = out.insert(k.clone(), value.clone()), None => _ = out.remove(k) }
                }
            }
            _ => put(&mut out, name, &value),
        }
    }
    out
}

/// Slips that make a browser drop the rest of a stylesheet: the line and what is wrong.
pub fn check(css: &str) -> (usize, Vec<(usize, &'static str)>) {
    let css = css.replace("\r\n", "\n").replace(['\r', '\u{c}'], "\n");
    let c: Vec<char> = css.chars().collect();
    let (mut found, mut open, mut blocks, mut line, mut i) = (Vec::new(), Vec::new(), 0, 1, 0);
    while i < c.len() {
        match c[i] {
            '\n' => { line += 1; i += 1 }
            '/' if c.get(i + 1) == Some(&'*') => {
                let start = line;
                i += 2;
                loop {
                    if i >= c.len() { found.push((start, "Komentář tu začíná a nikde nekončí.|A comment starts here and is never closed.")); break }
                    if c[i] == '*' && c.get(i + 1) == Some(&'/') { i += 2; break }
                    if c[i] == '\n' { line += 1; }
                    i += 1;
                }
            }
            q @ ('"' | '\'') => {
                i += 1;
                loop {
                    match c.get(i) {
                        Some(x) if *x == q => { i += 1; break }
                        Some('\\') => { if c.get(i + 1) == Some(&'\n') { line += 1; } i += 2 }
                        Some('\n') | None => { found.push((line, "Uvozovky na tomhle řádku nekončí.|A quoted string is not closed on its line.")); break }
                        _ => i += 1,
                    }
                }
            }
            '\\' => { if c.get(i + 1) == Some(&'\n') { line += 1; } i += 2 }
            'u' | 'U' if c[i..].iter().take(4).collect::<String>().eq_ignore_ascii_case("url(") && !i.checked_sub(1).is_some_and(|b| c[b].is_alphanumeric() || "-_".contains(c[b])) => {
                i += 4;
                while c.get(i).is_some_and(|x| matches!(x, ' ' | '\t')) { i += 1; }
                if !matches!(c.get(i), Some('"' | '\'')) {
                    while c.get(i).is_some_and(|x| *x != ')') { if c[i] == '\n' { line += 1; } i += if c[i] == '\\' { 2 } else { 1 }; }
                    i += 1;
                }
            }
            '{' => { blocks += 1; open.push(line); i += 1 }
            '}' => { if open.pop().is_none() { found.push((line, "Závorka } je tu navíc.|A “}” here has nothing to close.")); } i += 1 }
            _ => i += 1,
        }
    }
    found.extend(open.into_iter().map(|l| (l, "Závorka { tu začíná a nikde nekončí.|A “{” opened here is never closed.")));
    found.sort();
    (blocks, found)
}
