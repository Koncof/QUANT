use super::{Action::*, *};

pub fn solve(a: Action, s: &str, en: bool, _: &AtomicBool) -> Option<String> {
    let doc = roxmltree::Document::parse_with_options(
        s,
        roxmltree::ParsingOptions {
            nodes_limit: 5000,
            ..Default::default()
        },
    )
    .ok()?;
    let root = doc.root_element();
    if !root.has_tag_name("svg") {
        return None;
    }
    match a {
        Inspect => Some(format!(
            "{} {}\nviewBox {}\n{} × {}",
            tr(en, "Prvky", "Elements"),
            doc.descendants().filter(|n| n.is_element()).count(),
            root.attribute("viewBox").unwrap_or("—"),
            root.attribute("width").unwrap_or("—"),
            root.attribute("height").unwrap_or("—")
        )),
        MinSvg => optimize(&doc, s),
        React => {
            let mut out = s.to_string();
            let mut edits = vec![];
            for n in doc.descendants() {
                if n.is_comment() {
                    edits.push((n.range(), String::new()))
                }
                if a != React {
                    continue;
                }
                if n.is_pi()
                    || matches!(n.tag_name().name(), "script" | "foreignObject" | "style")
                    || s.contains(['{', '}'])
                {
                    return None;
                }
                for attr in n.attributes() {
                    let k = attr.name();
                    if k.starts_with("on") || k == "style" || k == "href" && !attr.value().starts_with('#') {
                        return None;
                    }
                    if k == "class" {
                        edits.push((attr.range_qname(), "className".into()))
                    } else if k.contains('-') && !k.starts_with("aria-") && !k.starts_with("data-") {
                        let mut parts = k.split('-');
                        let mut key = parts.next()?.to_string();
                        for x in parts {
                            let mut chars = x.chars();
                            key.push(chars.next()?.to_ascii_uppercase());
                            key += chars.as_str();
                        }
                        edits.push((attr.range_qname(), key))
                    }
                }
            }
            edits.sort_by_key(|x| x.0.start);
            for (range, replacement) in edits.into_iter().rev() {
                out.replace_range(range, &replacement)
            }
            if a == React {
                if !out.trim_start().starts_with("<svg") {
                    return None;
                }
                Some(format!("export default function Icon() {{\n  return ({out});\n}}"))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Leaves out what does not change the picture: comments, notes of editors, gaps
/// between tags and digits that nobody can see.
fn optimize(doc: &roxmltree::Document, s: &str) -> Option<String> {
    const EDITORS: &[&str] = &["inkscape", "sodipodi", "sketch", "adobe", "figma", "bohemiancoding", "creativecommons", "purl.org", "rdf-syntax", "serif.com"];
    let foreign = |ns: Option<&str>| ns.is_some_and(|n| EDITORS.iter().any(|e| n.to_ascii_lowercase().contains(e)));
    let written = |r: std::ops::Range<usize>| s.get(r).unwrap_or_default();
    let mut out = String::new();
    let mut stack = vec![(doc.root_element(), false)];
    while let Some((node, close)) = stack.pop() {
        if !node.is_element() {
            // Text matters only inside of text elements and styles.
            let kept = node.ancestors().any(|a| matches!(a.tag_name().name(), "text" | "style" | "script" | "title" | "desc" | "foreignObject"));
            if node.is_text() && kept {
                out += written(node.range());
            }
            continue;
        }
        let tag = written(node.range());
        let name = tag[1..].split(|c: char| c.is_whitespace() || matches!(c, '>' | '/')).next()?;
        if close {
            out += &format!("</{name}>");
            continue;
        }
        let kind = node.tag_name().name();
        if foreign(node.tag_name().namespace()) || kind == "metadata" {
            continue;
        }
        let empty = !node.children().any(|c| c.is_element() || c.is_text() && !c.text().unwrap_or("").trim().is_empty());
        if empty && matches!(kind, "g" | "defs") && node.attribute("id").is_none() {
            continue;
        }
        out += &format!("<{name}");
        for ns in node.namespaces() {
            // Only names that this element adds, without those of editors.
            let new = node.parent_element().is_none_or(|p| !p.namespaces().any(|o| o.name() == ns.name() && o.uri() == ns.uri()));
            if new && !foreign(Some(ns.uri())) && ns.name() != Some("xml") {
                out += &format!(" xmlns{}=\"{}\"", ns.name().map(|n| format!(":{n}")).unwrap_or_default(), ns.uri());
            }
        }
        for a in node.attributes() {
            if foreign(a.namespace()) {
                continue;
            }
            let raw = written(a.range_value());
            let short = match a.name() {
                "d" => crate::design_plus::shorten(a.value()),
                _ => None,
            };
            let value = short.filter(|v| v.len() < raw.len()).unwrap_or_else(|| raw.to_owned());
            let quote = if value.contains('"') { '\'' } else { '"' };
            out += &format!(" {}={quote}{value}{quote}", written(a.range_qname()));
        }
        if empty && node.children().all(|c| !c.is_text() || !matches!(kind, "text" | "style")) {
            out += "/>";
        } else {
            out.push('>');
            stack.push((node, true));
            let mut children: Vec<_> = node.children().map(|c| (c, false)).collect();
            children.reverse();
            stack.extend(children);
        }
        if out.len() > 4_000_000 {
            return None;
        }
    }
    Some(out)
}
