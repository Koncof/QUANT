//! Tables: reading and writing CSV, and changes of rows and columns.
use super::json::{self, Value};
use std::{cmp::Ordering, collections::HashSet};
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub head: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

/// Splits text into rows. A line without any content is skipped. The second
/// value is the line with a quote that never closes.
pub fn read(text: &str, separator: char) -> (Vec<Vec<String>>, Option<usize>) {
    let text = text.trim_start_matches('\u{feff}');
    let (mut rows, mut row, mut cell) = (Vec::new(), Vec::new(), String::new());
    let (mut line, mut fresh, mut open) = (1, true, None);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' && fresh {
            fresh = false;
            open = Some(line);
            while let Some(c) = chars.next() {
                if c == '"' {
                    if chars.next_if_eq(&'"').is_none() {
                        open = None;
                        break;
                    }
                } else if c == '\n' {
                    line += 1;
                }
                cell.push(c);
            }
            if open.is_some() {
                break;
            }
            // Text after the closing quote means that the quotes were text too.
            if chars.peek().is_some_and(|c| *c != separator && !matches!(c, '\n' | '\r')) {
                cell = format!("\"{}\"", cell.replace('"', "\"\""));
            }
            if chars.peek().is_none_or(|c| matches!(c, '\n' | '\r')) && row.is_empty() && cell.is_empty() {
                // `""` alone is a row with one empty cell.
                rows.push(vec![String::new()]);
                if chars.next_if_eq(&'\r').is_some() | chars.next_if_eq(&'\n').is_some() {
                    line += 1;
                }
                fresh = true;
            }
        } else if c == separator {
            row.push(std::mem::take(&mut cell));
            fresh = true;
        } else if c == '\n' || c == '\r' {
            if c == '\r' {
                chars.next_if_eq(&'\n');
            }
            line += 1;
            if !row.is_empty() || !cell.is_empty() {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            fresh = true;
        } else {
            cell.push(c);
            fresh = false;
        }
    }
    if !row.is_empty() || !cell.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    (rows, open)
}

/// The separator that gives the most columns with the same count in each row.
pub fn separator(text: &str) -> Option<char> {
    let end = text.char_indices().nth(64_000).map_or(text.len(), |(i, _)| i);
    let score = |s: char| {
        let (mut rows, _) = read(&text[..end], s);
        if end < text.len() {
            rows.pop();
        }
        rows.truncate(50);
        let wide = rows.first()?.len();
        let same = rows.iter().filter(|r| r.len() == wide).count();
        (wide > 1).then(|| (same * 100 / rows.len(), wide))
    };
    [',', ';', '\t', '|'].into_iter().filter_map(|s| Some((score(s)?, s))).max_by_key(|(score, s)| (*score, *s == ',')).map(|(_, s)| s)
}

pub fn cell(text: &str, separator: char) -> String {
    if text.contains([separator, '"', '\n', '\r']) || text.starts_with(' ') || text.ends_with(' ') {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.into()
    }
}

/// `1 234,50` and `1,234.50` are numbers too.
pub fn number(text: &str) -> Option<f64> {
    let text: String = text.trim().chars().filter(|c| !matches!(c, ' ' | '\u{a0}' | '\u{202f}')).collect();
    let text = text.replace('−', "-");
    if !text.starts_with(|c: char| c.is_ascii_digit() || "+-.,".contains(c)) || !text.ends_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let plain = match (text.rfind(','), text.rfind('.')) {
        (Some(c), Some(d)) if c > d => text.replace('.', "").replace(',', "."),
        (Some(_), Some(_)) => text.replace(',', ""),
        (Some(_), None) if text.matches(',').count() == 1 => text.replace(',', "."),
        (Some(_), None) => text.replace(',', ""),
        _ => text,
    };
    plain.parse().ok().filter(|n: &f64| n.is_finite())
}

/// `3. 1. 2025` as a number that grows with time.
pub fn day(text: &str) -> Option<u32> {
    let mut parts = text.trim().splitn(3, '.').map(|p| p.trim().parse::<u32>().ok());
    let (d, m, y) = (parts.next()??, parts.next()??, parts.next()??);
    (y >= 1000 && y <= 9999 && chrono::NaiveDate::from_ymd_opt(y as i32, m, d).is_some()).then_some(y * 10_000 + m * 100 + d)
}
/// Whole numbers that a computer number would round.
fn long(text: &str) -> bool {
    text.len() > 15 && text.bytes().all(|b| b.is_ascii_digit())
}
/// Order of two written numbers or days, if both are the same kind.
pub fn order(a: &str, b: &str) -> Option<Ordering> {
    if let (Some(a), Some(b)) = (day(a), day(b)) {
        return Some(a.cmp(&b));
    }
    let (x, y) = (number(a)?, number(b)?);
    Some(if x == y && long(a) && long(b) { digits(a).cmp(&digits(b)) } else { x.partial_cmp(&y)? })
}
fn digits(text: &str) -> (usize, String) {
    let text = text.trim_start_matches('0');
    (text.len(), text.into())
}

/// Czech order: č after c, ř after r, š after s, ž after z and ch after h.
fn order_key(text: &str) -> Vec<u32> {
    let mut out = Vec::new();
    let mut chars = text.chars().flat_map(char::to_lowercase).peekable();
    while let Some(c) = chars.next() {
        if c == 'c' && chars.next_if_eq(&'h').is_some() {
            out.push('h' as u32 * 4 + 2);
            continue;
        }
        let base = std::iter::once(c).nfd().next().unwrap_or(c);
        out.push(base as u32 * 4 + u32::from("čřšž".contains(c)));
    }
    out
}
/// How a cell sorts. It is made once for each cell, not for each comparison.
#[derive(Clone, Debug)]
pub enum Key {
    Number(f64, Option<(usize, String)>),
    Day(u32),
    Text(Vec<u32>, String),
    Empty,
}
pub fn key(text: &str) -> Key {
    if let Some(day) = day(text) {
        return Key::Day(day);
    }
    match (text.trim(), number(text)) {
        ("", _) => Key::Empty,
        (text, Some(n)) => Key::Number(n, long(text).then(|| digits(text))),
        (text, _) => Key::Text(order_key(text), text.into()),
    }
}
/// Numbers go first and by value, then days and text. Empty cells are always last.
pub fn compare(a: &Key, b: &Key, down: bool) -> Ordering {
    use Key::*;
    let order = match (a, b) {
        (Empty, Empty) => return Ordering::Equal,
        (Empty, _) => return Ordering::Greater,
        (_, Empty) => return Ordering::Less,
        (Number(x, a), Number(y, b)) => x.total_cmp(y).then_with(|| a.cmp(b)),
        (Day(x), Day(y)) => x.cmp(y),
        (Number(..), _) | (Day(_), Text(..)) => Ordering::Less,
        (_, Number(..)) | (Text(..), Day(_)) => Ordering::Greater,
        (Text(x, a), Text(y, b)) => x.cmp(y).then_with(|| a.cmp(b)),
    };
    if down { order.reverse() } else { order }
}

/// One long row would make all the others as long, so a small file could need
/// more memory than the computer has.
pub const CELLS: usize = 40_000_000;
pub fn fits(rows: usize, wide: usize) -> bool {
    rows.saturating_mul(wide) <= CELLS
}

impl Table {
    /// Every row gets the same number of cells and every column its own name.
    pub fn new(mut rows: Vec<Vec<String>>, header: bool) -> Self {
        let wide = rows.iter().map(Vec::len).max().unwrap_or(0);
        let mut head = if header && !rows.is_empty() { rows.remove(0) } else { Vec::new() };
        head.resize(wide, String::new());
        let mut used = HashSet::new();
        for (i, name) in head.iter_mut().enumerate() {
            let base = match name.trim() {
                "" => format!("column_{}", i + 1),
                s => s.to_string(),
            };
            let mut new = base.clone();
            let mut n = 2;
            while !used.insert(new.clone()) {
                new = format!("{base}_{n}");
                n += 1;
            }
            *name = new;
        }
        rows.iter_mut().for_each(|r| r.resize(wide, String::new()));
        Self { head, rows }
    }

    pub fn csv(&self, separator: char, header: bool) -> String {
        let line = |r: &Vec<String>| {
            let text = r.iter().map(|c| cell(c, separator)).collect::<Vec<_>>().join(&separator.to_string());
            // An empty line would be skipped when reading it again.
            if text.is_empty() { "\"\"".into() } else { text }
        };
        header.then_some(&self.head).into_iter().chain(&self.rows).map(line).collect::<Vec<_>>().join("\n")
    }

    /// Objects become rows and nested objects columns with a dot in the name.
    pub fn from_json(v: &Value) -> Option<Self> {
        fn put(v: &Value, path: String, row: &mut Vec<(String, String)>) {
            match v {
                Value::Object(all) if !all.is_empty() => {
                    for (k, v) in all {
                        put(v, if path.is_empty() { k.clone() } else { format!("{path}.{k}") }, row);
                    }
                }
                v => row.push((path, show(v))),
            }
        }
        fn show(v: &Value) -> String {
            match v {
                Value::Null => String::new(),
                Value::Text(s) => s.clone(),
                v => v.write(false),
            }
        }
        let one = [v.clone()];
        let list = if let Value::List(all) = v { all.as_slice() } else { &one };
        if !list.is_empty() && list.iter().all(|r| matches!(r, Value::List(_))) {
            let rows: Vec<Vec<String>> = list.iter().map(|r| if let Value::List(all) = r { all.iter().map(show).collect() } else { vec![] }).collect();
            return fits(rows.len(), rows.iter().map(Vec::len).max().unwrap_or(0)).then(|| Self::new(rows, false));
        }
        let mut head: Vec<String> = Vec::new();
        let mut places = std::collections::HashMap::new();
        let mut rows = Vec::new();
        for item in list {
            let mut found = Vec::new();
            put(item, String::new(), &mut found);
            let mut row = vec![String::new(); head.len()];
            let mut used = HashSet::new();
            for (k, v) in found {
                let base: String = if k.is_empty() { "value".into() } else { k };
                // `{"a.b": 1, "a": {"b": 2}}` has two values with one path.
                let mut k = base.clone();
                let mut n = 2;
                while !used.insert(k.clone()) {
                    k = format!("{base}_{n}");
                    n += 1;
                }
                let i = *places.entry(k.clone()).or_insert_with(|| {
                    head.push(k);
                    head.len() - 1
                });
                if i >= row.len() {
                    row.resize(i + 1, String::new());
                }
                row[i] = v;
            }
            rows.push(row);
            if !fits(list.len(), head.len()) {
                return None;
            }
        }
        rows.iter_mut().for_each(|r| r.resize(head.len(), String::new()));
        Some(Self { head, rows })
    }

    /// A list of objects. With `types`, numbers and true/false lose their quotes.
    pub fn json(&self, types: bool) -> Value {
        let value = |s: &String| match s.as_str() {
            _ if !types => Value::Text(s.clone()),
            "" => Value::Null,
            "true" | "false" => Value::Bool(s == "true"),
            // Longer numbers are codes, which other programs would round.
            s if json::number(s) && s.bytes().filter(u8::is_ascii_digit).count() <= 15 => Value::Number(s.into()),
            s => Value::Text(s.into()),
        };
        let row = |r: &Vec<String>| Value::Object(self.head.iter().cloned().zip(r.iter().map(value)).collect());
        Value::List(self.rows.iter().map(row).collect())
    }

    /// Columns by name or number, for example `name, 3`. `Err` is the unknown one.
    pub fn columns(&self, text: &str) -> Result<Vec<usize>, String> {
        text.split([',', ';'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| {
                let named = self.head.iter().position(|h| h == s);
                let named = named.or_else(|| self.head.iter().position(|h| h.to_lowercase() == s.to_lowercase()));
                named.or_else(|| s.parse::<usize>().ok()?.checked_sub(1).filter(|i| *i < self.head.len())).ok_or_else(|| s.to_string())
            })
            .collect()
    }

    pub fn pick(&self, columns: &[usize]) -> Self {
        let take = |r: &Vec<String>| columns.iter().map(|i| r[*i].clone()).collect::<Vec<_>>();
        Self { head: take(&self.head), rows: self.rows.iter().map(take).collect() }
    }
}
