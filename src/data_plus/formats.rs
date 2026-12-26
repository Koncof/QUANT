use super::{Action::*, *};
use roxmltree::{Document, Node};
use serde_json::{Value, json};

fn stringify(v: &Value) -> Option<String> {
    serde_json::to_string_pretty(v).ok()
}
fn xml_value(n: Node<'_, '_>, depth: u8) -> Option<Value> {
    if depth > 40 {
        return None;
    }
    let mut obj = serde_json::Map::new();
    for a in n.attributes() {
        obj.insert(format!("@{}", a.name()), json!(a.value()));
    }
    let mut text = String::new();
    for child in n.children() {
        if child.is_text() {
            text += child.text()?
        }
        if !child.is_element() {
            continue;
        }
        let key = child.tag_name().name();
        let val = xml_value(child, depth + 1)?;
        match obj.get_mut(key) {
            None => {
                obj.insert(key.into(), val);
            }
            Some(Value::Array(arr)) => arr.push(val),
            Some(old) => {
                *old = Value::Array(vec![old.take(), val]);
            }
        }
    }
    if obj.is_empty() {
        return Some(json!(text));
    }
    if !text.trim().is_empty() {
        obj.insert("#text".into(), json!(text.trim()));
    }
    Some(Value::Object(obj))
}
fn xml_name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_alphanumeric() || "._-".contains(c))
}
fn escaped(val: &Value) -> Option<String> {
    if val.is_object() || val.is_array() {
        return None;
    }
    let text = val.as_str().map(str::to_owned).unwrap_or_else(|| val.to_string());
    Some(
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;"),
    )
}
fn tag(k: &str, v: &Value, out: &mut String, depth: u8) -> Option<()> {
    if depth > 40 || !xml_name(k) || out.len() > 1_000_000 {
        return None;
    }
    if let Some(items) = v.as_array() {
        for value in items {
            tag(k, value, out, depth + 1)?
        }
        return Some(());
    }
    *out += &format!("<{k}");
    if let Some(obj) = v.as_object() {
        for (key, value) in obj {
            if let Some(attr) = key.strip_prefix('@') {
                if !xml_name(attr) {
                    return None;
                }
                *out += &format!(" {attr}=\"{}\"", escaped(value)?)
            }
        }
        out.push('>');
        for (key, value) in obj {
            if key == "#text" {
                *out += &escaped(value)?
            } else if !key.starts_with('@') {
                tag(key, value, out, depth + 1)?
            }
        }
    } else {
        out.push('>');
        *out += &escaped(v)?
    }
    *out += &format!("</{k}>");
    Some(())
}
fn coordinates(x: &str, y: &str) -> Option<Value> {
    let (x, y) = (number(x)?, number(y)?);
    (x.abs() <= 180. && y.abs() <= 90.).then(|| json!([x, y]))
}
fn geo(doc: &Document) -> Option<String> {
    let mut features = vec![];
    for n in doc.descendants().filter(Node::is_element) {
        let coords = match n.tag_name().name() {
            "wpt" => vec![coordinates(n.attribute("lon")?, n.attribute("lat")?)?],
            "trkseg" | "rte" => n
                .children()
                .filter(|x| matches!(x.tag_name().name(), "trkpt" | "rtept"))
                .map(|x| coordinates(x.attribute("lon")?, x.attribute("lat")?))
                .collect::<Option<Vec<_>>>()?,
            "coordinates" => n
                .text()?
                .split_whitespace()
                .map(|point| {
                    let mut p = point.split(',');
                    coordinates(p.next()?, p.next()?)
                })
                .collect::<Option<Vec<_>>>()?,
            _ => continue,
        };
        let geometry = match coords.len() {
            0 => continue,
            1 => json!({"type":"Point","coordinates":coords[0]}),
            _ if n.parent_element().is_some_and(|p| p.has_tag_name("LinearRing")) => {
                json!({"type":"Polygon","coordinates":[coords]})
            }
            _ => json!({"type":"LineString","coordinates":coords}),
        };
        features.push(json!({"type":"Feature","properties":{},"geometry":geometry}));
    }
    if features.is_empty() {
        return None;
    }
    stringify(&json!({"type":"FeatureCollection","features":features}))
}

pub fn solve(a: Action, s: &str, en: bool, _: &AtomicBool) -> Option<String> {
    match a {
        JsonXml => {
            let value: Value = serde_json::from_str(s).ok()?;
            let obj = value.as_object()?;
            if obj.len() != 1 {
                return None;
            }
            let (k, v) = obj.iter().next()?;
            if v.is_array() {
                return None;
            }
            let mut out = String::new();
            tag(k, v, &mut out, 0)?;
            Document::parse(&out).ok()?;
            Some(out)
        }
        Json5 => {
            if s.matches(['[', '{']).count() > 64 {
                return None;
            }
            stringify(&json5::from_str(s).ok()?)
        }
        Toml if s.starts_with('{') => {
            let value: Value = serde_json::from_str(s).ok()?;
            toml::to_string_pretty(&value).ok()
        }
        Toml => {
            if s.matches(['[', '{', '.']).count() > 128 {
                return None;
            }
            stringify(&toml::from_str(s).ok()?)
        }
        Ini | Env => {
            let mut section = String::new();
            let mut out = vec![];
            for line in s
                .lines()
                .map(str::trim)
                .filter(|x| !x.is_empty() && !x.starts_with(['#', ';']))
            {
                if a == Ini && line.starts_with('[') && line.ends_with(']') {
                    section = format!("{}_", line.trim_matches(['[', ']']));
                    if section == "env_" {
                        section.clear();
                    }
                    if section.len() > 128 {
                        return None;
                    }
                } else {
                    let (key, value) = line.trim_start_matches("export ").split_once('=')?;
                    let k = format!("{section}{}", key.trim());
                    if key.trim().is_empty()
                        || k.starts_with(|c: char| c.is_ascii_digit())
                        || k.len() > 256
                        || !k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    {
                        return None;
                    }
                    out.push(format!("{k}={}", value.trim()))
                }
            }
            if a == Env {
                out.insert(0, "[env]".into())
            }
            Some(out.join("\n"))
        }
        Ndjson if s.starts_with('[') => {
            let values: Vec<Value> = serde_json::from_str(s).ok()?;
            Some(values.iter().map(Value::to_string).collect::<Vec<_>>().join("\n"))
        }
        Ndjson => {
            let values = s
                .lines()
                .filter(|x| !x.trim().is_empty())
                .map(|x| serde_json::from_str(x).ok())
                .collect::<Option<Vec<_>>>()?;
            stringify(&Value::Array(values))
        }
        _ => {
            if a == Xpath {
                let (path, xml) = s.split_once('\n')?;
                return super::xpath::find(path.trim(), xml, en);
            }
            let doc = Document::parse_with_options(
                s,
                roxmltree::ParsingOptions {
                    nodes_limit: 8000,
                    ..Default::default()
                },
            )
            .ok()?;
            let root = doc.root_element();
            match a {
                Geo => geo(&doc),
                XmlJson => stringify(&json!({(root.tag_name().name()):xml_value(root,0)?})),
                Html => {
                    let mut lines = vec![];
                    for row in doc.descendants().filter(|n| n.has_tag_name("tr")) {
                        let mut cells = vec![];
                        for cell in row.children().filter(|n| matches!(n.tag_name().name(), "td" | "th")) {
                            let text = cell
                                .descendants()
                                .filter(Node::is_text)
                                .filter_map(|n| n.text())
                                .collect::<String>();
                            cells.push(crate::data_edit::table::cell(text.trim(), ';'))
                        }
                        lines.push(cells.join(";"));
                        if lines.len() > 2000 {
                            return None;
                        }
                    }
                    Some(lines.join("\n"))
                }
                _ => None,
            }
        }
    }
}

#[test]
fn env_roundtrip() {
    let c = AtomicBool::new(false);
    let s = "PORT=8080\nNAME=Milan";
    let ini = solve(Action::Env, s, false, &c).unwrap();
    assert_eq!(solve(Action::Ini, &ini, false, &c).unwrap(), s);
    assert!(solve(Action::Ini, "9NAME=no", false, &c).is_none());
}
