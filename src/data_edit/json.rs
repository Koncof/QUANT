//! JSON that keeps the order of keys and numbers exactly as written.
use std::fmt::Write;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(String),
    Text(String),
    List(Vec<Value>),
    Object(Vec<(String, Value)>),
}
use Value::{Bool, List, Null, Number, Object, Text};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fault {
    End,
    Unexpected,
    Number,
    Text,
    Escape,
    Key,
    Comma,
    Extra,
    Deep,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Error {
    pub fault: Fault,
    pub line: usize,
    pub column: usize,
}
impl Error {
    pub fn text(&self, en: bool) -> String {
        let (cs, text) = match self.fault {
            Fault::End => ("JSON končí předčasně", "The JSON ends too early"),
            Fault::Unexpected => ("nečekaný znak", "unexpected character"),
            Fault::Number => ("neplatné číslo", "invalid number"),
            Fault::Text => ("text musí mít obě uvozovky a nesmí obsahovat nový řádek", "text needs both quotes and can't contain a new line"),
            Fault::Escape => ("neplatná sekvence za zpětným lomítkem", "invalid sequence after a backslash"),
            Fault::Key => ("název klíče musí být v uvozovkách", "a key must be in quotes"),
            Fault::Comma => ("chybí nebo přebývá čárka", "missing or extra comma"),
            Fault::Extra => ("za koncem JSON je další text", "there is more text after the JSON"),
            Fault::Deep => ("příliš hluboké vnoření", "too deep nesting"),
        };
        if en {
            format!("Line {}, column {}: {text}.", self.line, self.column)
        } else {
            format!("Řádek {}, sloupec {}: {cs}.", self.line, self.column)
        }
    }
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
    /// Keys written more than once in the same object.
    twice: Vec<String>,
}

pub fn number(text: &str) -> bool {
    let b = text.strip_prefix('-').unwrap_or(text).as_bytes();
    let digits = |from: usize| b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let mut at = digits(0);
    if at == 0 || at > 1 && b[0] == b'0' {
        return false;
    }
    if b.get(at) == Some(&b'.') {
        let n = digits(at + 1);
        if n == 0 {
            return false;
        }
        at += 1 + n;
    }
    if matches!(b.get(at), Some(b'e' | b'E')) {
        at += 1 + usize::from(matches!(b.get(at + 1), Some(b'+' | b'-')));
        let n = if at <= b.len() { digits(at) } else { 0 };
        if n == 0 {
            return false;
        }
        at += n;
    }
    at == b.len()
}

impl Parser<'_> {
    fn error(&self, fault: Fault) -> Error {
        let before = &self.text[..self.at];
        let fault = if self.at >= self.text.len() && fault != Fault::Text { Fault::End } else { fault };
        let start = before.rfind('\n').map_or(0, |i| i + 1);
        Error { fault, line: before.matches('\n').count() + 1, column: before[start..].chars().count() + 1 }
    }
    fn peek(&mut self) -> Option<u8> {
        let b = self.text.as_bytes();
        while matches!(b.get(self.at), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.at += 1;
        }
        b.get(self.at).copied()
    }
    fn value(&mut self, depth: usize) -> Result<Value, Error> {
        if depth > 200 {
            return Err(self.error(Fault::Deep));
        }
        match self.peek() {
            Some(b'{') => {
                self.at += 1;
                let mut all: Vec<(String, Value)> = Vec::new();
                let mut places = std::collections::HashMap::new();
                if self.peek() == Some(b'}') {
                    self.at += 1;
                    return Ok(Object(all));
                }
                loop {
                    if self.peek() != Some(b'"') {
                        let extra = self.peek() == Some(b'}');
                        return Err(self.error(if extra { Fault::Comma } else { Fault::Key }));
                    }
                    let key = self.string()?;
                    if self.peek() != Some(b':') {
                        return Err(self.error(Fault::Unexpected));
                    }
                    self.at += 1;
                    let value = self.value(depth + 1)?;
                    // The last one wins, as in browsers.
                    if let Some(&i) = places.get(&key) {
                        all[i as usize].1 = value;
                        self.twice.push(key);
                    } else {
                        places.insert(key.clone(), all.len() as u32);
                        all.push((key, value));
                    }
                    if self.next(b'}')? {
                        return Ok(Object(all));
                    }
                }
            }
            Some(b'[') => {
                self.at += 1;
                let mut all = Vec::new();
                if self.peek() == Some(b']') {
                    self.at += 1;
                    return Ok(List(all));
                }
                loop {
                    if self.peek() == Some(b']') {
                        return Err(self.error(Fault::Comma));
                    }
                    all.push(self.value(depth + 1)?);
                    if self.next(b']')? {
                        return Ok(List(all));
                    }
                }
            }
            Some(b'"') => Ok(Text(self.string()?)),
            Some(c) if c == b'-' || c.is_ascii_digit() => {
                let rest = &self.text[self.at..];
                let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || "+-.".contains(c))).unwrap_or(rest.len());
                if !number(&rest[..end]) {
                    return Err(self.error(Fault::Number));
                }
                self.at += end;
                Ok(Number(rest[..end].into()))
            }
            Some(_) => {
                for (word, value) in [("true", Bool(true)), ("false", Bool(false)), ("null", Null)] {
                    if self.text[self.at..].starts_with(word) {
                        self.at += word.len();
                        return Ok(value);
                    }
                }
                Err(self.error(Fault::Unexpected))
            }
            None => Err(self.error(Fault::End)),
        }
    }
    /// True at the closing bracket, false after a comma.
    fn next(&mut self, close: u8) -> Result<bool, Error> {
        let found = self.peek();
        if found == Some(close) || found == Some(b',') {
            self.at += 1;
            return Ok(found == Some(close));
        }
        Err(self.error(Fault::Comma))
    }
    fn hex(&mut self) -> Option<u32> {
        let code = self.text.get(self.at..self.at + 4).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))?;
        self.at += 4;
        u32::from_str_radix(code, 16).ok()
    }
    fn string(&mut self) -> Result<String, Error> {
        self.at += 1;
        let mut out = String::new();
        loop {
            let rest = &self.text[self.at..];
            let Some(end) = rest.find(|c: char| c == '"' || c == '\\' || c < ' ') else {
                self.at = self.text.len();
                return Err(self.error(Fault::Text));
            };
            out += &rest[..end];
            self.at += end;
            match rest.as_bytes()[end] {
                b'"' => {
                    self.at += 1;
                    return Ok(out);
                }
                b'\\' => {
                    let bad = self.error(Fault::Escape);
                    self.at += 2;
                    out.push(match rest.as_bytes().get(end + 1) {
                        Some(b'n') => '\n',
                        Some(b't') => '\t',
                        Some(b'r') => '\r',
                        Some(b'b') => '\u{8}',
                        Some(b'f') => '\u{c}',
                        Some(c @ (b'"' | b'\\' | b'/')) => *c as char,
                        Some(b'u') => {
                            let mut code = self.hex().ok_or(bad)?;
                            if (0xd800..0xdc00).contains(&code) && self.text[self.at..].starts_with("\\u") {
                                let start = self.at;
                                self.at += 2;
                                match self.hex() {
                                    Some(low) if (0xdc00..0xe000).contains(&low) => {
                                        code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
                                    }
                                    _ => self.at = start,
                                }
                            }
                            // Half of a pair alone is not a character.
                            char::from_u32(code).unwrap_or('\u{fffd}')
                        }
                        _ => return Err(bad),
                    });
                }
                _ => return Err(self.error(Fault::Text)),
            }
        }
    }
}

/// The value and the keys that were written twice.
pub fn parse(text: &str) -> Result<(Value, Vec<String>), Error> {
    let text = text.trim_start_matches('\u{feff}');
    let mut p = Parser { text, at: 0, twice: Vec::new() };
    let value = p.value(0)?;
    match p.peek() {
        None => Ok((value, p.twice)),
        Some(_) => Err(p.error(Fault::Extra)),
    }
}

pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out += "\\\"",
            '\\' => out += "\\\\",
            '\n' => out += "\\n",
            '\r' => out += "\\r",
            '\t' => out += "\\t",
            // Some programs take the last three for the end of a line.
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}') => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out + "\""
}

impl Value {
    /// One line when `pretty` is off, otherwise two spaces for each level.
    pub fn write(&self, pretty: bool) -> String {
        let mut out = String::new();
        self.put(&mut out, pretty, 0);
        out
    }
    fn put(&self, out: &mut String, pretty: bool, level: usize) {
        let gap = |out: &mut String, level: usize| {
            if pretty {
                out.push('\n');
                out.push_str(&"  ".repeat(level));
            }
        };
        match self {
            Null => *out += "null",
            Bool(b) => *out += if *b { "true" } else { "false" },
            Number(n) => *out += n,
            Text(s) => *out += &quote(s),
            List(all) if all.is_empty() => *out += "[]",
            Object(all) if all.is_empty() => *out += "{}",
            List(all) => {
                out.push('[');
                for (i, v) in all.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    gap(out, level + 1);
                    v.put(out, pretty, level + 1);
                }
                gap(out, level);
                out.push(']');
            }
            Object(all) => {
                out.push('{');
                for (i, (k, v)) in all.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    gap(out, level + 1);
                    *out += &quote(k);
                    *out += if pretty { ": " } else { ":" };
                    v.put(out, pretty, level + 1);
                }
                gap(out, level);
                out.push('}');
            }
        }
    }
    pub fn sorted(self) -> Self {
        match self {
            List(all) => List(all.into_iter().map(Self::sorted).collect()),
            Object(mut all) => {
                all.sort_by(|a, b| a.0.cmp(&b.0));
                Object(all.into_iter().map(|(k, v)| (k, v.sorted())).collect())
            }
            v => v,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Key(String),
    Index(i64),
    All,
    Slice(Option<i64>, Option<i64>),
    /// The next step applies at every level below.
    Deep,
    /// `[?(@.price < 10)]`: path, sign and value. Without a sign the path must exist.
    Test(Vec<Step>, String, Value),
}

/// Reads `$.a["b c"][0]..name`. The `$` at the start can be left out.
/// Very long paths are refused, as each step can hold another path.
pub fn path(text: &str) -> Option<Vec<Step>> {
    if text.len() > 2000 {
        return None;
    }
    let mut rest = text.trim();
    rest = rest.strip_prefix(['$', '@']).unwrap_or(rest);
    let mut out = Vec::new();
    while !rest.is_empty() {
        if let Some(inner) = rest.strip_prefix('[') {
            let end = close(inner)?;
            let body = inner[..end].trim();
            rest = &inner[end + 1..];
            if body == "*" {
                out.push(Step::All);
            } else if body.starts_with('"') {
                let (Text(key), _) = parse(body).ok()? else { return None };
                out.push(Step::Key(key));
            } else if body.len() > 1 && body.starts_with('\'') && body.ends_with('\'') {
                out.push(Step::Key(body[1..body.len() - 1].replace("\\'", "'")));
            } else if let Some(test) = body.strip_prefix("?(").and_then(|b| b.strip_suffix(')')) {
                let sign = ["==", "!=", "<=", ">=", "<", ">"].iter().filter_map(|s| Some((test.find(s)?, *s))).min_by_key(|(i, s)| (*i, 2 - s.len()));
                out.push(match sign {
                    Some((i, sign)) => {
                        let value = test[i + sign.len()..].trim();
                        let value = match value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
                            Some(v) => Text(v.into()),
                            None => parse(value).ok()?.0,
                        };
                        Step::Test(path(test[..i].trim())?, sign.into(), value)
                    }
                    None => Step::Test(path(test)?, String::new(), Null),
                });
            } else if let Some((a, b)) = body.split_once(':') {
                let side = |s: &str| if s.trim().is_empty() { Some(None) } else { s.trim().parse().ok().map(Some) };
                out.push(Step::Slice(side(a)?, side(b)?));
            } else {
                out.push(Step::Index(body.parse().ok()?));
            }
            continue;
        }
        if let Some(deep) = rest.strip_prefix("..") {
            out.push(Step::Deep);
            rest = deep;
            if rest.starts_with('[') {
                continue;
            }
        } else if let Some(next) = rest.strip_prefix('.') {
            rest = next;
        } else if !out.is_empty() || text.trim().starts_with(['$', '@']) {
            return None;
        }
        let end = rest.find(['.', '[']).unwrap_or(rest.len());
        if end == 0 {
            return None;
        }
        out.push(if &rest[..end] == "*" { Step::All } else { Step::Key(rest[..end].into()) });
        rest = &rest[end..];
    }
    Some(out)
}
/// The matching `]`, skipping text in quotes and inner brackets.
fn close(text: &str) -> Option<usize> {
    let (mut quoted, mut skip, mut depth) = (None, false, 0);
    for (i, c) in text.char_indices() {
        match (quoted, c) {
            _ if skip => skip = false,
            (Some(_), '\\') => skip = true,
            (Some(q), c) if c == q => quoted = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quoted = Some(c),
            (None, '[') => depth += 1,
            (None, ']') if depth == 0 => return Some(i),
            (None, ']') => depth -= 1,
            _ => {}
        }
    }
    None
}

fn children(v: &Value) -> Vec<&Value> {
    match v {
        List(all) => all.iter().collect(),
        Object(all) => all.iter().map(|(_, v)| v).collect(),
        _ => Vec::new(),
    }
}
fn below<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
    out.push(v);
    children(v).into_iter().for_each(|c| below(c, out));
}
fn holds(found: &[&Value], sign: &str, want: &Value) -> bool {
    use std::cmp::Ordering::*;
    let Some(have) = found.first() else { return sign == "!=" };
    let order = match (have, want) {
        (Number(a), Number(b)) => a.parse::<f64>().ok().zip(b.parse().ok()).and_then(|(a, b)| a.partial_cmp(&b)),
        (Text(a), Text(b)) => Some(a.cmp(b)),
        (a, b) if *a == b => Some(Equal),
        _ => None,
    };
    match sign {
        "" => true,
        "==" => order == Some(Equal),
        "!=" => order != Some(Equal),
        "<" => order == Some(Less),
        ">" => order == Some(Greater),
        "<=" => matches!(order, Some(Less | Equal)),
        _ => matches!(order, Some(Greater | Equal)),
    }
}
pub fn find<'a>(root: &'a Value, steps: &[Step]) -> Vec<&'a Value> {
    let mut now = vec![root];
    for step in steps {
        let mut next = Vec::new();
        for v in now {
            match (step, v) {
                (Step::Key(k), Object(all)) => next.extend(all.iter().find(|(name, _)| name == k).map(|(_, v)| v)),
                (Step::Index(i), List(all)) => {
                    let i = if *i < 0 { all.len() as i64 + i } else { *i };
                    next.extend(usize::try_from(i).ok().and_then(|i| all.get(i)));
                }
                (Step::Slice(a, b), List(all)) => {
                    let n = all.len() as i64;
                    let at = |i: i64| (if i < 0 { n + i } else { i }).clamp(0, n) as usize;
                    let (a, b) = (at(a.unwrap_or(0)), at(b.unwrap_or(n)));
                    next.extend(all.get(a..b.max(a)).unwrap_or_default());
                }
                (Step::All, v) => next.extend(children(v)),
                (Step::Deep, v) => below(v, &mut next),
                (Step::Test(path, sign, want), v) => {
                    next.extend(children(v).into_iter().filter(|c| holds(&find(c, path), sign, want)));
                }
                _ => {}
            }
        }
        // Several `..` reach the same place by many ways. One is enough.
        let mut seen = std::collections::HashSet::new();
        next.retain(|v| seen.insert(std::ptr::from_ref(*v)));
        now = next;
    }
    now
}

/// The way to a value: `a.b[0]["c d"]`.
pub fn join(path: &str, key: &str) -> String {
    let simple = !key.is_empty() && key.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-');
    match (simple, path.is_empty()) {
        (true, true) => key.into(),
        (true, false) => format!("{path}.{key}"),
        _ => format!("{path}[{}]", quote(key)),
    }
}
pub fn flatten(v: &Value) -> Value {
    fn walk(v: &Value, path: String, out: &mut Vec<(String, Value)>) {
        match v {
            List(all) if !all.is_empty() => {
                for (i, v) in all.iter().enumerate() {
                    walk(v, format!("{path}[{i}]"), out);
                }
            }
            Object(all) if !all.is_empty() => {
                for (k, v) in all {
                    walk(v, join(&path, k), out);
                }
            }
            v => out.push((path, v.clone())),
        }
    }
    if children(v).is_empty() {
        return v.clone();
    }
    let mut out = Vec::new();
    walk(v, String::new(), &mut out);
    Object(out)
}
/// The opposite of `flatten`. `Err` is the key that can't be placed.
pub fn unflatten(v: &Value) -> Result<Value, String> {
    let Object(all) = v else { return Ok(v.clone()) };
    let mut root = Null;
    let mut empty = 0;
    for (key, value) in all {
        let steps = path(key).filter(|s| !s.is_empty()).unwrap_or_else(|| vec![Step::Key(key.clone())]);
        if steps.len() > 200 {
            return Err(key.chars().take(40).collect::<String>() + "…");
        }
        let mut now = &mut root;
        for step in steps {
            now = match step {
                Step::Key(k) => {
                    if *now == Null {
                        *now = Object(Vec::new());
                    }
                    let Object(all) = now else { return Err(key.clone()) };
                    let i = all.iter().position(|(name, _)| *name == k).unwrap_or(all.len());
                    if i == all.len() {
                        all.push((k, Null));
                    }
                    &mut all[i].1
                }
                Step::Index(i @ 0..=1_000_000) => {
                    if *now == Null {
                        *now = List(Vec::new());
                    }
                    let List(all) = now else { return Err(key.clone()) };
                    let i = i as usize;
                    if i >= all.len() {
                        empty += i - all.len();
                        if empty > 1_000_000 {
                            return Err(key.clone());
                        }
                        all.resize(i + 1, Null);
                    }
                    &mut all[i]
                }
                _ => return Err(key.clone()),
            };
        }
        if *now != Null {
            return Err(key.clone());
        }
        *now = value.clone();
    }
    Ok(root)
}

/// What changed between two values, with the way to each change.
pub fn differences(a: &Value, b: &Value) -> Vec<String> {
    fn walk(a: &Value, b: &Value, path: &str, out: &mut Vec<String>) {
        let name = |p: &str| if p.is_empty() { "$".into() } else { p.to_string() };
        match (a, b) {
            (Object(x), Object(y)) => {
                let other: std::collections::HashMap<_, _> = y.iter().map(|(k, v)| (k, v)).collect();
                let own: std::collections::HashSet<_> = x.iter().map(|(k, _)| k).collect();
                for (k, v) in x {
                    match other.get(k) {
                        Some(w) => walk(v, w, &join(path, k), out),
                        None => out.push(format!("- {}: {}", join(path, k), v.write(false))),
                    }
                }
                for (k, w) in y.iter().filter(|(k, _)| !own.contains(k)) {
                    out.push(format!("+ {}: {}", join(path, k), w.write(false)));
                }
            }
            (List(x), List(y)) => {
                for i in 0..x.len().max(y.len()) {
                    let path = format!("{path}[{i}]");
                    match (x.get(i), y.get(i)) {
                        (Some(v), Some(w)) => walk(v, w, &path, out),
                        (Some(v), None) => out.push(format!("- {path}: {}", v.write(false))),
                        (None, Some(w)) => out.push(format!("+ {path}: {}", w.write(false))),
                        _ => {}
                    }
                }
            }
            (Number(x), Number(y)) if x.parse::<f64>().ok() == y.parse().ok() && x.len().max(y.len()) < 16 => {}
            (a, b) if a != b => {
                out.push(format!("- {}: {}", name(path), a.write(false)));
                out.push(format!("+ {}: {}", name(path), b.write(false)));
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(a, b, "", &mut out);
    out
}
