//! The other formats: YAML, SQL, Markdown, HTML, TypeScript and JSON Schema.
use super::{
    Dialect,
    json::{self, Value},
    table::{self, Table},
};
use serde_yaml_ng as yaml_ng;

/// A value as YAML gives it. Whole numbers keep all their digits.
struct Yaml(Value);
impl<'de> serde::Deserialize<'de> for Yaml {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Visitor;
        type Out<E> = Result<Yaml, E>;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Yaml;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a value")
            }
            fn visit_unit<E>(self) -> Out<E> {
                Ok(Yaml(Value::Null))
            }
            fn visit_bool<E>(self, v: bool) -> Out<E> {
                Ok(Yaml(Value::Bool(v)))
            }
            fn visit_i64<E>(self, v: i64) -> Out<E> {
                Ok(Yaml(Value::Number(v.to_string())))
            }
            fn visit_u64<E>(self, v: u64) -> Out<E> {
                Ok(Yaml(Value::Number(v.to_string())))
            }
            fn visit_i128<E>(self, v: i128) -> Out<E> {
                Ok(Yaml(Value::Number(v.to_string())))
            }
            fn visit_u128<E>(self, v: u128) -> Out<E> {
                Ok(Yaml(Value::Number(v.to_string())))
            }
            fn visit_f64<E>(self, v: f64) -> Out<E> {
                let text = yaml_ng::Number::from(v).to_string();
                Ok(Yaml(if json::number(&text) { Value::Number(text) } else { Value::Text(text) }))
            }
            fn visit_str<E>(self, v: &str) -> Out<E> {
                Ok(Yaml(Value::Text(v.into())))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut from: A) -> Out<A::Error> {
                let mut all = Vec::new();
                while let Some(Yaml(v)) = from.next_element()? {
                    all.push(v);
                }
                Ok(Yaml(Value::List(all)))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut from: A) -> Out<A::Error> {
                let mut all: Vec<(String, Value)> = Vec::new();
                let mut used = std::collections::HashSet::new();
                let mut merged = Vec::new();
                while let Some((Yaml(k), Yaml(v))) = from.next_entry()? {
                    let key = match k {
                        Value::Text(s) => s,
                        k => k.write(false),
                    };
                    if key == "<<" {
                        match v {
                            Value::List(all) => merged.extend(all),
                            v => merged.push(v),
                        }
                        continue;
                    }
                    if !used.insert(key.clone()) {
                        return Err(serde::de::Error::custom(format!("{key:?} ×2")));
                    }
                    all.push((key, v));
                }
                // What `<<` brings in never replaces the keys written here.
                for part in merged {
                    let Value::Object(part) = part else { return Err(serde::de::Error::custom("<<")) };
                    for (k, v) in part {
                        if used.insert(k.clone()) {
                            all.push((k, v));
                        }
                    }
                }
                Ok(Yaml(Value::Object(all)))
            }
            fn visit_enum<A: serde::de::EnumAccess<'de>>(self, from: A) -> Out<A::Error> {
                use serde::de::VariantAccess;
                from.variant::<String>()?.1.newtype_variant()
            }
        }
        from.deserialize_any(Visitor)
    }
}

pub fn from_yaml(text: &str) -> Result<Value, String> {
    use serde::Deserialize;
    let mut all = Vec::new();
    for part in yaml_ng::Deserializer::from_str(text.trim_start_matches('\u{feff}')) {
        all.push(Yaml::deserialize(part).map_err(|e| e.to_string())?.0);
    }
    Ok(if all.len() == 1 { all.remove(0) } else { Value::List(all) })
}

pub fn yaml(v: &Value) -> String {
    fn word(s: &str) -> String {
        const WORDS: [&str; 11] = ["true", "false", "null", "yes", "no", "on", "off", "y", "n", "~", "nan"];
        let plain = s.starts_with(|c: char| c.is_alphabetic() || c == '_' || c == '/')
            && !s.ends_with([' ', ':'])
            && s.chars().all(|c| c.is_alphanumeric() || " _-./@+()%".contains(c))
            && !WORDS.contains(&s.to_lowercase().as_str());
        if plain { s.into() } else { json::quote(s) }
    }
    fn put(v: &Value, level: usize, out: &mut String) {
        let pad = "  ".repeat(level);
        match v {
            Value::List(all) if !all.is_empty() => {
                for v in all {
                    let mut inner = String::new();
                    put(v, level + 1, &mut inner);
                    // The first line of an item continues after the dash.
                    *out += &format!("{pad}- {}", inner.trim_start_matches(' '));
                }
            }
            Value::Object(all) if !all.is_empty() => {
                for (k, v) in all {
                    let nested = matches!(v, Value::List(a) if !a.is_empty()) || matches!(v, Value::Object(a) if !a.is_empty());
                    if nested {
                        *out += &format!("{pad}{}:\n", word(k));
                        put(v, level + 1, out);
                    } else {
                        let mut inner = String::new();
                        put(v, 0, &mut inner);
                        *out += &format!("{pad}{}: {inner}", word(k));
                    }
                }
            }
            Value::Text(s) => *out += &format!("{pad}{}\n", word(s)),
            v => *out += &format!("{pad}{}\n", v.write(false)),
        }
    }
    let mut out = String::new();
    put(v, 0, &mut out);
    out
}

pub fn sql(table: &Table, name: &str, dialect: Dialect) -> String {
    let id = |s: &str| match dialect {
        Dialect::Standard => format!("\"{}\"", s.replace('"', "\"\"")),
        Dialect::MySql => format!("`{}`", s.replace('`', "``")),
        Dialect::SqlServer => format!("[{}]", s.replace(']', "]]")),
    };
    let text = |s: &str| {
        let s = s.replace('\0', "").replace('\'', "''");
        match dialect {
            Dialect::MySql => format!("'{}'", s.replace('\\', "\\\\")),
            Dialect::SqlServer if !s.is_ascii() => format!("N'{s}'"),
            _ => format!("'{s}'"),
        }
    };
    let whole = |s: &str| json::number(s) && !s.contains(['.', 'e', 'E']);
    let kinds: Vec<&str> = (0..table.head.len())
        .map(|i| {
            let mut cells = table.rows.iter().map(|r| r[i].as_str()).filter(|c| !c.is_empty()).peekable();
            if cells.peek().is_none() {
                return "";
            }
            let cells: Vec<_> = cells.collect();
            // Eighteen digits always fit in a 64-bit number.
            if cells.iter().all(|c| whole(c) && c.len() <= 18) {
                "BIGINT"
            } else if cells.iter().all(|c| json::number(c) && c.len() <= 18 && !c.contains(['e', 'E']) && c.split_once('.').is_none_or(|(_, d)| d.len() <= 10)) {
                "DECIMAL(38, 10)"
            } else {
                ""
            }
        })
        .collect();
    let long = match dialect {
        Dialect::SqlServer => "NVARCHAR(MAX)",
        _ => "TEXT",
    };
    let name = name.split('.').map(|p| id(p.trim())).collect::<Vec<_>>().join(".");
    let columns: Vec<_> = table.head.iter().zip(&kinds).map(|(h, k)| format!("  {} {}", id(h), if k.is_empty() { long } else { k })).collect();
    let mut out = format!("CREATE TABLE {name} (\n{}\n);\n", columns.join(",\n"));
    let list = table.head.iter().map(|h| id(h)).collect::<Vec<_>>().join(", ");
    for part in table.rows.chunks(500) {
        let rows: Vec<_> = part
            .iter()
            .map(|r| {
                let cells = r.iter().zip(&kinds).map(|(c, kind)| match (c.is_empty(), kind.is_empty()) {
                    (true, _) => "NULL".into(),
                    (_, true) => text(c),
                    _ => c.clone(),
                });
                format!("  ({})", cells.collect::<Vec<_>>().join(", "))
            })
            .collect();
        out += &format!("\nINSERT INTO {name} ({list}) VALUES\n{};\n", rows.join(",\n"));
    }
    out
}

pub fn markdown(table: &Table) -> String {
    let safe = |s: &String| s.trim().replace('\\', "\\\\").replace('<', "\\<").replace('|', "\\|").replace("\r\n", "<br>").replace(['\n', '\r'], "<br>");
    let all: Vec<Vec<String>> = std::iter::once(&table.head).chain(&table.rows).map(|r| r.iter().map(safe).collect()).collect();
    let long = |s: &String| s.chars().count();
    let wide: Vec<usize> = (0..table.head.len()).map(|i| all.iter().map(|r| long(&r[i])).max().unwrap_or(0).clamp(3, 60)).collect();
    let numeric: Vec<bool> = (0..table.head.len())
        .map(|i| table.rows.iter().any(|r| !r[i].is_empty()) && table.rows.iter().all(|r| r[i].is_empty() || table::number(&r[i]).is_some()))
        .collect();
    let line = |r: &Vec<String>| {
        let cells = r.iter().enumerate().map(|(i, c)| {
            let gap = " ".repeat(wide[i].saturating_sub(long(c)));
            if numeric[i] { format!("{gap}{c}") } else { format!("{c}{gap}") }
        });
        format!("| {} |", cells.collect::<Vec<_>>().join(" | "))
    };
    let rule = wide.iter().zip(&numeric).map(|(n, right)| if *right { "-".repeat(n - 1) + ":" } else { "-".repeat(*n) });
    let mut out = vec![line(&all[0]), format!("| {} |", rule.collect::<Vec<_>>().join(" | "))];
    out.extend(all[1..].iter().map(line));
    out.join("\n")
}

pub fn html(table: &Table) -> String {
    let safe = |s: &String| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\n', "<br>");
    let row = |r: &Vec<String>, tag: &str| {
        let cells: String = r.iter().map(|c| format!("<{tag}>{}</{tag}>", safe(c))).collect();
        format!("    <tr>{cells}</tr>\n")
    };
    let rows: String = table.rows.iter().map(|r| row(r, "td")).collect();
    format!("<table>\n  <thead>\n{}  </thead>\n  <tbody>\n{rows}  </tbody>\n</table>", row(&table.head, "th"))
}

/// Every kind of value seen in one place.
#[derive(Default, Clone)]
struct Shape {
    null: bool,
    bool: bool,
    whole: bool,
    real: bool,
    text: bool,
    list: Option<Box<Shape>>,
    /// Keys in order, each with the number of objects that have it.
    keys: Vec<(String, Shape, usize)>,
    objects: usize,
}
impl Shape {
    fn add(&mut self, v: &Value) {
        match v {
            Value::Null => self.null = true,
            Value::Bool(_) => self.bool = true,
            Value::Number(n) if n.contains(['.', 'e', 'E']) => self.real = true,
            Value::Number(_) => self.whole = true,
            Value::Text(_) => self.text = true,
            Value::List(all) => {
                let inner = self.list.get_or_insert_default();
                all.iter().for_each(|v| inner.add(v));
            }
            Value::Object(all) => {
                self.objects += 1;
                for (k, v) in all {
                    let i = self.keys.iter().position(|x| x.0 == *k).unwrap_or_else(|| {
                        self.keys.push((k.clone(), Shape::default(), 0));
                        self.keys.len() - 1
                    });
                    self.keys[i].1.add(v);
                    self.keys[i].2 += 1;
                }
            }
        }
    }
    fn typescript(&self, level: usize) -> String {
        let mut kinds: Vec<String> = Vec::new();
        for (on, name) in [(self.text, "string"), (self.whole || self.real, "number"), (self.bool, "boolean")] {
            if on {
                kinds.push(name.into());
            }
        }
        if let Some(inner) = &self.list {
            let inner = inner.typescript(level);
            // A union needs brackets before `[]`, an object does not.
            let several = inner.contains(" | ") && !inner.starts_with('{');
            kinds.push(if several { format!("({inner})[]") } else { format!("{inner}[]") });
        }
        if self.objects > 0 {
            if self.keys.is_empty() {
                kinds.push("Record<string, unknown>".into());
            } else {
                let pad = "  ".repeat(level + 1);
                let mut out = String::from("{\n");
                for (k, shape, seen) in &self.keys {
                    let simple = !k.is_empty()
                        && !k.starts_with(|c: char| c.is_ascii_digit())
                        && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
                    let key = if simple { k.clone() } else { json::quote(k) };
                    let mark = if *seen < self.objects { "?" } else { "" };
                    out += &format!("{pad}{key}{mark}: {};\n", shape.typescript(level + 1));
                }
                kinds.push(out + &"  ".repeat(level) + "}");
            }
        }
        if self.null {
            kinds.push("null".into());
        }
        if kinds.is_empty() { "unknown".into() } else { kinds.join(" | ") }
    }
    fn schema(&self) -> Vec<(String, Value)> {
        let text = |s: &str| Value::Text(s.into());
        let mut kinds = Vec::new();
        for (on, name) in [
            (self.text, "string"),
            (self.real, "number"),
            (self.whole && !self.real, "integer"),
            (self.bool, "boolean"),
            (self.list.is_some(), "array"),
            (self.objects > 0, "object"),
            (self.null, "null"),
        ] {
            if on {
                kinds.push(text(name));
            }
        }
        let mut out = Vec::new();
        match kinds.len() {
            0 => {}
            1 => out.push(("type".into(), kinds.remove(0))),
            _ => out.push(("type".into(), Value::List(kinds))),
        }
        if let Some(inner) = &self.list {
            let inner = inner.schema();
            if !inner.is_empty() {
                out.push(("items".into(), Value::Object(inner)));
            }
        }
        if !self.keys.is_empty() {
            out.push(("properties".into(), Value::Object(self.keys.iter().map(|(k, s, _)| (k.clone(), Value::Object(s.schema()))).collect())));
            let always: Vec<_> = self.keys.iter().filter(|k| k.2 == self.objects).map(|k| text(&k.0)).collect();
            if !always.is_empty() {
                out.push(("required".into(), Value::List(always)));
            }
        }
        out
    }
}

pub fn typescript(v: &Value) -> String {
    let mut shape = Shape::default();
    shape.add(v);
    format!("export type Root = {};\n", shape.typescript(0))
}

pub fn schema(v: &Value) -> Value {
    let mut shape = Shape::default();
    shape.add(v);
    let mut out = vec![("$schema".into(), Value::Text("https://json-schema.org/draft/2020-12/schema".into()))];
    out.extend(shape.schema());
    Value::Object(out)
}
