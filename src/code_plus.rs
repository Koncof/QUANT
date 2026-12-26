//! More tools for people who write code.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::calculate::common::*;
use crate::form::unpack;
use rand::Rng;
use std::{path::Path, sync::atomic::AtomicBool};

mod tokens;
mod items;
mod js;
mod markup;
mod panel;
mod picture;
#[cfg(test)]
mod tests;
pub use items::ITEMS;
pub use panel::Panel;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    Picture,
    Format,
    Minify,
    Strip,
    Graphql,
    Jsx,
    Check,
    Weight,
    Explain,
    Redirect,
    Readme,
    Quote,
    Nano,
    Address,
    Clause,
    Tokens,
}
pub type Plan = Input<Action>;
pub const ENGINE: crate::form::Engine<Action> = crate::form::Engine { items: ITEMS, run, draw: |_, _, _| {}, save: Some(save) };

pub fn apply(plan: &Plan, en: bool) -> Result<String, String> {
    run(plan, en, &AtomicBool::new(false))
}
fn run(plan: &Plan, en: bool, _: &AtomicBool) -> Result<String, String> {
    use Action::*;
    let t = |cs: &str, text: &str| if en { text.to_owned() } else { cs.to_owned() };
    if plan.text.len() > 2_000_000 || plan.text.contains('\0') {
        return Err(t("Text je příliš dlouhý.", "The text is too long."));
    }
    let v = unpack(&plan.text);
    let at = |i: usize| v.get(i).copied().unwrap_or_default();
    let count = |i: usize, most: usize| at(i).trim().parse::<usize>().ok().filter(|n| (1..=most).contains(n)).ok_or_else(|| format!("{} 1–{most}.", t("Počet může být", "The count can be")));
    let source = plan.text.as_str();
    if matches!(plan.action, Format | Minify | Strip | Graphql | Jsx | Check | Weight | Explain) && source.trim().is_empty() {
        return Err(t("Vlož text.", "Enter some text."));
    }
    let mut rng = rand::thread_rng();
    Ok(match plan.action {
        Picture => t("Hotovo", "Done"),
        Format => js::run(source, js::Work::Format, en)?,
        Minify => js::run(source, js::Work::Minify, en)?,
        Strip => js::run(source, js::Work::Strip, en)?,
        Graphql => graphql(source).ok_or_else(|| t("Závorky nebo uvozovky nesedí.", "Brackets or quotes do not match."))?,
        Jsx => markup::jsx(source),
        Check => markup::check(source, en),
        Weight => {
            let mut rows = Vec::new();
            for line in source.lines().map(str::trim).filter(|l| !l.is_empty()) {
                for selector in divide(line.trim_end_matches('{').trim(), ',') {
                    let w = weight(selector.trim(), 0).ok_or_else(|| format!("{} {selector}", t("Tenhle selektor nejde přečíst:", "Cannot read this selector:")))?;
                    rows.push((w, selector.trim().to_owned()));
                }
            }
            rows.sort_by(|a, b| b.0.cmp(&a.0));
            let head = t("ID  třídy a atributy  značky  selektor", "IDs  classes and attributes  tags  selector");
            std::iter::once(head).chain(rows.into_iter().map(|((a, b, c), s)| format!("{a}  {b}  {c}  {s}"))).collect::<Vec<_>>().join("\n")
        }
        Explain => explain(source.trim(), en),
        Redirect => {
            let (server, code) = (at(0), at(1));
            let mut out = Vec::new();
            for row in at(2).lines() {
                let (from, to) = row.split_once(';').unwrap_or((row, ""));
                let (from, to) = (from.trim(), to.trim());
                if !from.starts_with('/') || to.is_empty() || from.contains(char::is_whitespace) || to.contains(char::is_whitespace) {
                    return Err(t("Stará adresa začíná lomítkem a žádná z adres nemá mezery.", "The old address starts with a slash and neither has spaces."));
                }
                out.push(match server {
                    "nginx" => format!("location = {from} {{ return {code} {to}; }}"),
                    "apache" => format!("RedirectMatch {code} \"^{}$\" \"{to}\"", regex::escape(from).replace('"', "\\\"")),
                    "caddy" => format!("redir {from} {to} {code}"),
                    _ => format!("{from} {to} {code}"),
                });
            }
            out.join("\n")
        }
        Readme => {
            let part = |cs: &str, text: &str, i: usize, code: bool| {
                let body = at(i).trim();
                if body.is_empty() {
                    String::new()
                } else if code {
                    format!("\n## {}\n\n```sh\n{body}\n```\n", t(cs, text))
                } else {
                    format!("\n## {}\n\n{body}\n", t(cs, text))
                }
            };
            let features: Vec<String> = at(2).lines().filter(|l| !l.trim().is_empty()).map(|l| format!("- {}", l.trim().trim_start_matches("- "))).collect();
            let list = if features.is_empty() { String::new() } else { format!("\n## {}\n\n{}\n", t("Co umí", "Features"), features.join("\n")) };
            format!("# {}\n\n{}\n{list}{}{}{}", at(0).trim(), at(1).trim(), part("Instalace", "Installation", 3, true), part("Použití", "Usage", 4, true), part("Licence", "License", 5, false))
        }
        Quote => {
            let (kind, back, text) = (at(0), at(1) == "-", at(2));
            quote(kind, back, text).ok_or_else(|| t("Tenhle zápis nejde převést zpět.", "This cannot be converted back."))?
        }
        Nano => {
            let (length, many) = (count(0, 256)?, count(1, 1000)?);
            let mut letters: Vec<char> = at(2).chars().filter(|c| !c.is_whitespace()).collect();
            letters.sort_unstable();
            letters.dedup();
            if letters.len() < 2 {
                return Err(t("Zadej aspoň dva různé znaky.", "Enter at least two different characters."));
            }
            (0..many).map(|_| (0..length).map(|_| letters[rand::rngs::OsRng.gen_range(0..letters.len())]).collect::<String>()).collect::<Vec<_>>().join("\n")
        }
        Address => {
            let many = count(1, 1000)?;
            let one = |rng: &mut rand::rngs::ThreadRng| match at(0) {
                "private" => std::net::Ipv4Addr::from(0x0a00_0000 | rng.gen_range(1..0x00ff_ffffu32)).to_string(),
                "example" => {
                    let net = [[192, 0, 2], [198, 51, 100], [203, 0, 113]][rng.gen_range(0..3)];
                    format!("{}.{}.{}.{}", net[0], net[1], net[2], rng.gen_range(1..255))
                }
                "public" => loop {
                    let ip = std::net::Ipv4Addr::from(rng.r#gen::<u32>());
                    let o = ip.octets();
                    let special = ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_multicast() || ip.is_documentation() || ip.is_broadcast() || o[0] == 0 || o[0] >= 224 || o[0] == 100 && (64..128).contains(&o[1]) || o[0] == 198 && (18..20).contains(&o[1]) || o[..3] == [192, 0, 0];
                    if !special {
                        break ip.to_string();
                    }
                },
                "ipv6" => {
                    let mut b: [u8; 16] = rng.r#gen();
                    b[0] = 0xfd;
                    std::net::Ipv6Addr::from(b).to_string()
                }
                _ => {
                    // Locally administered, so it never meets a real card.
                    let mut b: [u8; 6] = rng.r#gen();
                    b[0] = b[0] & 0xfc | 2;
                    b.map(|b| format!("{b:02x}")).join(":")
                }
            };
            (0..many).map(|_| one(&mut rng)).collect::<Vec<_>>().join("\n")
        }
        Clause => {
            let (column, kind, size) = (at(0).trim(), at(1), at(2).trim());
            let mut seen = std::collections::HashSet::new();
            let values: Vec<&str> = at(3).split(['\n', ',', ';']).map(|s| s.trim().trim_matches(['\'', '"'])).filter(|s| !s.is_empty() && seen.insert(*s)).collect();
            if column.is_empty() || values.is_empty() {
                return Err(t("Zadej název sloupce a hodnoty.", "Enter the column and the values."));
            }
            let mut list = Vec::new();
            for v in &values {
                if kind == "number" {
                    if v.parse::<f64>().is_err() || v.chars().any(char::is_alphabetic) {
                        return Err(format!("{} {v}", t("Tohle není číslo:", "This is not a number:")));
                    }
                    list.push((*v).to_owned());
                } else {
                    list.push(format!("'{}'", v.replace('\'', "''")));
                }
            }
            let size = if size.is_empty() { list.len() } else { size.parse::<usize>().ok().filter(|n| *n > 0).ok_or_else(|| t("Zkontroluj velikost skupiny.", "Check the group size."))? };
            let parts: Vec<String> = list.chunks(size).map(|c| format!("{column} IN ({})", c.join(", "))).collect();
            if parts.len() == 1 { parts.concat() } else { format!("({})", parts.join("\n OR ")) }
        }
        Tokens => tokens::estimate(&v, en).ok_or_else(|| t("Zkontroluj čísla.", "Check the numbers."))?,
    })
}

/// Code as a picture, drawn from the values of the screen.
fn code_picture(text: &str, en: bool) -> Result<image::RgbaImage, String> {
    let v = unpack(text);
    let at = |i: usize| v.get(i).copied().unwrap_or_default();
    let size = number(at(3)).unwrap_or(16.) as f32;
    picture::draw(at(0), at(1), size, at(2) != "light", at(4) == "yes", en)
}

fn save(plan: &Plan, en: bool, cancel: &AtomicBool, dir: &Path, shown: &str) -> Result<String, String> {
    use Action::*;
    if plan.action == Picture {
        let mut data = std::io::Cursor::new(Vec::new());
        code_picture(&plan.text, en)?.write_to(&mut data, image::ImageFormat::Png).map_err(crate::engine::err)?;
        return publish(dir, "code.png", data.get_ref(), cancel);
    }
    let name = match plan.action {
        Format | Strip => "script.js",
        Minify => "script.min.js",
        Graphql => "query.graphql",
        Jsx => "Component.jsx",
        Readme => "README.md",
        Clause => "query.sql",
        Redirect => "redirects.txt",
        _ => "text.txt",
    };
    publish(dir, name, shown.as_bytes(), cancel)
}

/// Divides by a separator that is not in brackets or quotes.
fn divide(text: &str, separator: char) -> Vec<&str> {
    let (mut depth, mut quote, mut start, mut skip) = (0i32, None, 0, false);
    let mut out = Vec::new();
    for (i, c) in text.char_indices() {
        if std::mem::take(&mut skip) {
            continue;
        }
        match c {
            '\\' => skip = true,
            c if quote == Some(c) => quote = None,
            '"' | '\'' if quote.is_none() => quote = Some(c),
            '(' | '[' if quote.is_none() => depth += 1,
            ')' | ']' if quote.is_none() => depth -= 1,
            c if c == separator && depth == 0 && quote.is_none() => {
                out.push(&text[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&text[start..]);
    out
}

type Weight = (u32, u32, u32);
/// Specificity of one selector by the rules of Selectors 4.
fn weight(selector: &str, depth: usize) -> Option<Weight> {
    let c: Vec<char> = selector.chars().collect();
    let mut sum = (0, 0, 0);
    let mut i = 0;
    let mut fresh = true;
    let name = |mut i: usize| {
        let from = i;
        while i < c.len() && (c[i].is_alphanumeric() || matches!(c[i], '-' | '_' | '\\') || !c[i].is_ascii()) {
            i += if c[i] == '\\' { 2 } else { 1 };
        }
        (i > from).then(|| (i.min(c.len()), c[from..i.min(c.len())].iter().collect::<String>().to_lowercase()))
    };
    if c.is_empty() || depth > 16 {
        return None;
    }
    while i < c.len() {
        match c[i] {
            '#' => {
                i = name(i + 1)?.0;
                sum.0 += 1;
            }
            '.' => {
                i = name(i + 1)?.0;
                sum.1 += 1;
            }
            '[' => {
                let mut quote = None;
                loop {
                    i += 1;
                    match *c.get(i)? {
                        x if quote == Some(x) => quote = None,
                        x @ ('"' | '\'') if quote.is_none() => quote = Some(x),
                        ']' if quote.is_none() => break,
                        _ => {}
                    }
                }
                i += 1;
                sum.1 += 1;
            }
            ':' => {
                let element = c.get(i + 1) == Some(&':');
                let (end, word) = name(i + 1 + usize::from(element))?;
                i = end;
                let mut inner = None;
                if c.get(i) == Some(&'(') {
                    let mut level = 0;
                    let from = i + 1;
                    loop {
                        match *c.get(i)? {
                            '(' => level += 1,
                            ')' => level -= 1,
                            _ => {}
                        }
                        i += 1;
                        if level == 0 {
                            break;
                        }
                    }
                    inner = Some(c[from..i - 1].iter().collect::<String>());
                }
                let best = |list: &str| divide(list, ',').into_iter().map(|s| weight(s.trim(), depth + 1)).collect::<Option<Vec<_>>>()?.into_iter().max();
                if element || matches!(word.as_str(), "before" | "after" | "first-line" | "first-letter") {
                    sum.2 += 1;
                } else {
                    let extra = match (word.as_str(), &inner) {
                        ("where", Some(_)) => (0, 0, 0),
                        ("is" | "not" | "has", Some(list)) => best(list)?,
                        ("nth-child" | "nth-last-child", Some(list)) => {
                            let of = list.split_once(" of ").map(|x| best(x.1)).unwrap_or(Some((0, 0, 0)))?;
                            (of.0, of.1 + 1, of.2)
                        }
                        _ => (0, 1, 0),
                    };
                    sum = (sum.0 + extra.0, sum.1 + extra.1, sum.2 + extra.2);
                }
            }
            '*' | '&' => i += 1,
            x if x.is_whitespace() || matches!(x, '>' | '+' | '~' | '|') => {
                fresh = true;
                i += 1;
                continue;
            }
            _ if fresh => {
                i = name(i)?.0;
                sum.2 += 1;
            }
            _ => return None,
        }
        fresh = false;
    }
    Some(sum)
}

fn graphql(source: &str) -> Option<String> {
    let mut out = String::new();
    let mut depth = 0usize;
    let mut round = 0usize;
    let c: Vec<char> = source.chars().collect();
    let mut i = 0;
    let line = |out: &mut String, depth: usize| {
        out.truncate(out.trim_end_matches(' ').len());
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        *out += &"  ".repeat(depth);
    };
    while i < c.len() {
        match c[i] {
            '#' => {
                let end = (i..c.len()).find(|j| c[*j] == '\n').unwrap_or(c.len());
                out.extend(&c[i..end]);
                line(&mut out, depth);
                i = end;
            }
            '"' => {
                let long = c[i..].starts_with(&['"'; 3]);
                let mut j = i + if long { 3 } else { 1 };
                loop {
                    if j >= c.len() {
                        return None;
                    }
                    if c[j] == '\\' {
                        j += 2;
                    } else if long && c[j..].starts_with(&['"'; 3]) {
                        j += 3;
                        break;
                    } else if !long && c[j] == '"' {
                        j += 1;
                        break;
                    } else {
                        j += 1;
                    }
                }
                out.extend(&c[i..j.min(c.len())]);
                if long {
                    line(&mut out, depth);
                }
                i = j;
            }
            '{' if round == 0 => {
                if !out.is_empty() && !out.ends_with([' ', '\n']) {
                    out.push(' ');
                }
                out.push('{');
                depth += 1;
                line(&mut out, depth);
                i += 1;
            }
            '}' if round == 0 => {
                depth = depth.checked_sub(1)?;
                line(&mut out, depth);
                out.push('}');
                if depth == 0 {
                    out.push('\n');
                }
                line(&mut out, depth);
                i += 1;
            }
            x if x.is_whitespace() => {
                let end = (i..c.len()).find(|j| !c[*j].is_whitespace()).unwrap_or(c.len());
                // In a selection each field has its own line.
                let field = depth > 0 && c.get(end).is_some_and(|n| n.is_alphabetic() || matches!(n, '_' | '.')) && ![":", "...", " on", "...on", "|", "=", "&"].iter().any(|e| out.ends_with(e));
                let broke = c[i..end].contains(&'\n') || field;
                if broke && round == 0 && c.get(end) != Some(&'{') {
                    line(&mut out, depth);
                } else if !out.ends_with([' ', '\n', '(', '[']) && !matches!(c.get(end), Some(')' | ']' | ':' | ',')) {
                    out.push(' ');
                }
                i = end;
            }
            x => {
                match x {
                    '(' | '[' | '{' => round += 1,
                    ')' | ']' | '}' => round = round.checked_sub(1)?,
                    _ => {}
                }
                out.push(x);
                if matches!(x, ':' | ',') && c.get(i + 1).is_some_and(|n| !n.is_whitespace()) {
                    out.push(' ');
                }
                i += 1;
            }
        }
    }
    (depth == 0 && round == 0).then(|| out.trim().to_owned())
}

/// Describes a regular expression piece by piece, groups are indented.
fn explain(pattern: &str, en: bool) -> String {
    let t = |cs: &str, text: &str| if en { text.to_owned() } else { cs.to_owned() };
    let c: Vec<char> = pattern.chars().collect();
    let mut out: Vec<String> = Vec::new();
    let (mut i, mut depth, mut group) = (0, 0usize, 0);
    while i < c.len() {
        let from = i;
        let rest: String = c[i..].iter().collect();
        let mut inside = depth;
        let what = match c[i] {
            '^' => t("začátek textu nebo řádku", "start of the text or line"),
            '$' => t("konec textu nebo řádku", "end of the text or line"),
            '.' => t("libovolný znak kromě konce řádku", "any character except a line break"),
            '|' => {
                inside = depth.saturating_sub(1);
                t("nebo", "or")
            }
            ')' => {
                depth = depth.saturating_sub(1);
                inside = depth;
                t("konec skupiny", "end of the group")
            }
            '(' => {
                depth += 1;
                let kinds = [
                    ("(?:", "skupina, která se neukládá", "group that is not captured"), ("(?=", "dál musí být", "must be followed by"), ("(?!", "dál nesmí být", "must not be followed by"),
                    ("(?<=", "před tím musí být", "must be preceded by"), ("(?<!", "před tím nesmí být", "must not be preceded by"), ("(?>", "skupina bez návratu", "group without going back"),
                ];
                if let Some((mark, cs, text)) = kinds.iter().find(|k| rest.starts_with(k.0)) {
                    i += mark.len() - 1;
                    t(cs, text)
                } else if let Some(name) = rest.strip_prefix("(?<").or_else(|| rest.strip_prefix("(?P<")).and_then(|r| r.split_once('>')).map(|r| r.0.to_owned()) {
                    group += 1;
                    i += rest.chars().position(|c| c == '>').unwrap_or(0);
                    t(&format!("skupina {group} se jménem {name}"), &format!("group {group} named {name}"))
                } else if rest.starts_with("(?") {
                    let end = rest.chars().position(|c| matches!(c, ')' | ':')).unwrap_or(1);
                    i += end;
                    depth -= usize::from(c.get(i) == Some(&')'));
                    t("přepínače: i bez ohledu na velikost, m po řádcích, s tečka i pro konec řádku", "flags: i ignores case, m works by lines, s lets the dot match line breaks")
                } else {
                    group += 1;
                    t(&format!("skupina {group}"), &format!("group {group}"))
                }
            }
            '[' => {
                let mut j = i + 1;
                if c.get(j) == Some(&'^') {
                    j += 1;
                }
                if c.get(j) == Some(&']') {
                    j += 1;
                }
                while j < c.len() && c[j] != ']' {
                    j += if c[j] == '\\' { 2 } else { 1 };
                }
                i = j.min(c.len() - 1);
                if c.get(from + 1) == Some(&'^') { t("jeden znak, který v seznamu není", "one character that is not listed") } else { t("jeden ze znaků v seznamu", "one of the listed characters") }
            }
            '*' | '+' | '?' | '{' => {
                let mut text = match c[i] {
                    '*' => t("kolikrát chce, i vůbec", "any number of times, even none"),
                    '+' => t("jednou nebo víckrát", "once or more"),
                    '?' => t("jednou nebo vůbec", "once or not at all"),
                    _ => {
                        let end = rest.chars().position(|c| c == '}').unwrap_or(0);
                        let inner: String = rest.chars().skip(1).take(end.saturating_sub(1)).collect();
                        let numbers = !inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit() || c == ',');
                        if numbers {
                            i += end;
                        }
                        match inner.split_once(',') {
                            _ if !numbers => t("znak {", "the character {"),
                            None => t(&format!("přesně {inner}×"), &format!("exactly {inner} times")),
                            Some((a, "")) => t(&format!("aspoň {a}×"), &format!("at least {a} times")),
                            Some((a, b)) => t(&format!("{a}× až {b}×"), &format!("{a} to {b} times")),
                        }
                    }
                };
                match c.get(i + 1) {
                    Some('?') => {
                        i += 1;
                        text += &t(", co nejméně", ", as few as possible");
                    }
                    Some('+') => {
                        i += 1;
                        text += &t(", bez návratu", ", without going back");
                    }
                    _ => {}
                }
                format!("↳ {text}")
            }
            '\\' if i + 1 < c.len() => {
                i += 1;
                match c[i] {
                    'd' => t("číslice", "a digit"),
                    'D' => t("cokoli kromě číslice", "anything but a digit"),
                    'w' => t("písmeno, číslice nebo podtržítko", "a letter, digit or underscore"),
                    'W' => t("cokoli kromě písmene, číslice a podtržítka", "anything but a letter, digit or underscore"),
                    's' => t("mezera, tabulátor nebo konec řádku", "a space, tab or line break"),
                    'S' => t("cokoli kromě mezery", "anything but a space"),
                    'b' => t("hranice slova", "a word boundary"),
                    'B' => t("místo uvnitř slova", "not a word boundary"),
                    'n' => t("konec řádku", "a line break"),
                    't' => t("tabulátor", "a tab"),
                    'A' => t("začátek textu", "start of the text"),
                    'z' | 'Z' => t("konec textu", "end of the text"),
                    'p' | 'P' if c.get(i + 1) == Some(&'{') => {
                        i += c[i..].iter().position(|c| *c == '}').unwrap_or(0);
                        t("znak z této skupiny Unicode", "a character of this Unicode group")
                    }
                    x if x.is_ascii_digit() => t(&format!("totéž, co našla skupina {x}"), &format!("the same as group {x} found")),
                    x => t(&format!("znak {x}"), &format!("the character {x}")),
                }
            }
            _ => {
                // Common letters up to a mark or a count that belongs to the last one.
                while i + 1 < c.len() && !"^$.|()[]*+?{\\".contains(c[i + 1]) && !c.get(i + 2).is_some_and(|n| "*+?{".contains(*n)) {
                    i += 1;
                }
                t("přesně tento text", "exactly this text")
            }
        };
        i += 1;
        let piece: String = c[from..i.min(c.len())].iter().collect();
        out.push(format!("{}{piece}   {what}", "    ".repeat(inside)));
    }
    if let Err(e) = regex::Regex::new(pattern) {
        let e = e.to_string();
        let last = e.lines().last().unwrap_or_default().trim_start_matches("error: ");
        // Look-around is fine in other languages.
        if !last.contains("look-around") && !last.contains("backreferences") {
            out.insert(0, format!("{} {last}", t("Pozor, výraz má chybu:", "The expression has an error:")));
        }
    }
    out.join("\n")
}

fn quote(kind: &str, back: bool, text: &str) -> Option<String> {
    if !back {
        return Some(match kind {
            "json" => serde_json::to_string(text).ok()?,
            "js" => {
                let mut out = String::from("'");
                for c in text.chars() {
                    match c {
                        '\\' => out += "\\\\",
                        '\'' => out += "\\'",
                        '\n' => out += "\\n",
                        '\r' => out += "\\r",
                        '\t' => out += "\\t",
                        '\u{2028}' | '\u{2029}' => out += &format!("\\u{:04x}", c as u32),
                        c if c.is_control() => out += &format!("\\x{:02x}", c as u32),
                        c => out.push(c),
                    }
                }
                out + "'"
            }
            "sql" => format!("'{}'", text.replace('\'', "''")),
            "csv" => format!("\"{}\"", text.replace('"', "\"\"")),
            _ => format!("'{}'", text.replace('\'', "'\\''")),
        });
    }
    let s = text.trim();
    match kind {
        "json" => serde_json::from_str(s).ok(),
        "sql" => Some(s.strip_prefix('\'')?.strip_suffix('\'')?.replace("''", "'")),
        "csv" => Some(s.strip_prefix('"')?.strip_suffix('"')?.replace("\"\"", "\"")),
        "js" => {
            let q = s.chars().next().filter(|c| matches!(c, '\'' | '"' | '`'))?;
            let mut chars = s.strip_prefix(q)?.strip_suffix(q)?.chars();
            let mut units: Vec<u16> = Vec::new();
            let mut push = |c: char| units.extend(c.encode_utf16(&mut [0; 2]).iter());
            let mut raw = Vec::new();
            while let Some(c) = chars.next() {
                if c != '\\' {
                    push(c);
                    continue;
                }
                match chars.next()? {
                    'n' => push('\n'),
                    'r' => push('\r'),
                    't' => push('\t'),
                    'b' => push('\u{8}'),
                    'f' => push('\u{c}'),
                    'v' => push('\u{b}'),
                    '0' => push('\0'),
                    '\n' => {}
                    'x' => push(char::from_u32(u32::from_str_radix(&chars.by_ref().take(2).collect::<String>(), 16).ok()?)?),
                    'u' => {
                        let first = chars.next()?;
                        let hex: String = if first == '{' { chars.by_ref().take_while(|c| *c != '}').collect() } else { std::iter::once(first).chain(chars.by_ref().take(3)).collect() };
                        let n = u32::from_str_radix(&hex, 16).ok()?;
                        match char::from_u32(n) {
                            Some(c) => push(c),
                            // Halves of a pair meet again in UTF-16.
                            None => raw.push(n),
                        }
                        if let [a, b] = raw[..] {
                            push(char::decode_utf16([a as u16, b as u16]).next()?.ok()?);
                            raw.clear();
                        }
                    }
                    c => push(c),
                }
            }
            raw.is_empty().then(|| String::from_utf16(&units).ok())?
        }
        _ => {
            let words = shlex::split(s)?;
            (words.len() == 1).then(|| words.into_iter().next())?
        }
    }
}
