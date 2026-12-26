use super::{Action::*, container::*, *};
use crate::markdown;
use serde_json::Value;
use std::sync::atomic::Ordering;

pub fn docx(s: &str) -> Option<Vec<u8>> {
    let mut body =
        String::from(r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>"#);
    for line in s.lines() {
        let level = line.chars().take_while(|c| *c == '#').count();
        let heading = (1..=6).contains(&level) && line[level..].starts_with(' ');
        let (style, run, text) = if heading {
            (
                format!("<w:pPr><w:pStyle w:val=\"Heading{level}\"/></w:pPr>"),
                format!("<w:rPr><w:b/><w:sz w:val=\"{}\"/></w:rPr>", 38 - level * 2),
                line[level..].trim_start(),
            )
        } else {
            (String::new(), String::new(), line)
        };
        body += &format!(
            r#"<w:p>{style}<w:r>{run}<w:t xml:space="preserve">{}</w:t></w:r></w:p>"#,
            escape(text)
        );
    }
    package("docx", &(body + "</w:body></w:document>"))
}
/// Chapters of a book in their order.
fn chapters(parts: &Parts) -> Option<Vec<String>> {
    if let Some(meta) = parts.get("META-INF/container.xml") {
        let doc = xml(meta)?;
        let name = doc
            .descendants()
            .find(|n| n.has_tag_name("rootfile"))?
            .attribute("full-path")?;
        let root = name.rsplit_once('/').map_or("", |x| x.0);
        let book = xml(parts.get(name)?)?;
        let items: std::collections::BTreeMap<_, _> = book
            .descendants()
            .filter(|n| n.has_tag_name("item"))
            .filter_map(|n| Some((n.attribute("id")?, n.attribute("href")?)))
            .collect();
        return book
            .descendants()
            .filter(|n| n.has_tag_name("itemref"))
            .map(|n| {
                let path = items.get(n.attribute("idref")?)?;
                Some(if root.is_empty() {
                    path.to_string()
                } else {
                    format!("{root}/{path}")
                })
            })
            .collect();
    }
    None
}
pub fn extract(parts: &Parts, md: bool, cancel: &AtomicBool) -> Option<String> {
    read(parts, md, false, cancel)
}
/// Markdown with pictures and the pictures themselves.
pub fn whole(path: &str, cancel: &AtomicBool) -> Option<(String, Media)> {
    let data = files::load(path)?;
    Some((read(&container::read(&data, cancel)?, true, true, cancel)?, media(&data, cancel)))
}
/// The page and pictures that it holds or that lie next to it.
pub fn page(text: &str) -> Option<(String, Media)> {
    let v = crate::form::unpack(text);
    let path = v.get(1).map(|p| p.trim()).unwrap_or_default();
    if path.is_empty() {
        return Some((v.first().filter(|t| !t.trim().is_empty())?.to_string(), Media::new()));
    }
    let data = files::load(path)?;
    let html = String::from_utf8(data).unwrap_or_else(|e| e.into_bytes().iter().map(|b| char::from(*b)).collect());
    let mut found = Media::new();
    let folder = Path::new(path).parent()?.canonicalize().ok()?;
    static SOURCES: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r#"(?i)<img\b[^>]*?\bsrc\s*=\s*["']?([^"'\s>]+)"#).unwrap());
    for source in SOURCES.captures_iter(&html).map(|c| c[1].to_owned()).take(500) {
        let plain = source.replace("%20", " ");
        if source.contains(':') || found.contains_key(&source) {
            continue;
        }
        // Only files in the folder of the page and below it.
        if let Some(file) = folder.join(&plain).canonicalize().ok().filter(|f| f.starts_with(&folder))
            && let Some(bytes) = files::load(&file.display().to_string()).filter(|b| b.len() < 30_000_000)
        {
            found.insert(source, bytes);
        }
    }
    Some((html, found))
}
fn read(parts: &Parts, md: bool, pictures: bool, cancel: &AtomicBool) -> Option<String> {
    let text = if parts.contains_key("word/document.xml") {
        word::docx(parts, pictures, cancel)?
    } else if parts.contains_key("content.xml") {
        word::odt(parts, pictures, cancel)?
    } else if parts.contains_key("META-INF/container.xml") {
        let mut out = Vec::new();
        for name in chapters(parts)? {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let text = markdown::from_html::convert(parts.get(&name)?);
            static IMAGE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"!\[([^\]]*)\]\(<?([^)>:]+)>?\)").unwrap());
            let text = if pictures { IMAGE.replace_all(&text, |c: &regex::Captures| word::picture(&resolve(&name, &c[2].replace("%20", " ")), 0., 0.)) } else { text.as_str().into() };
            out.push(text.trim().to_owned());
        }
        out.retain(|c| !c.is_empty());
        out.join("\n\n")
    } else {
        let mut slides: Vec<_> = parts
            .keys()
            .filter_map(|key| {
                Some((
                    key.strip_prefix("ppt/slides/slide")?
                        .strip_suffix(".xml")?
                        .parse::<u32>()
                        .ok()?,
                    key.clone(),
                ))
            })
            .collect();
        slides.sort();
        let all: Vec<&String> = slides.iter().filter_map(|s| parts.get(&s.1)).collect();
        (!all.is_empty()).then(|| word::slides(&all, cancel))??
    };
    if md {
        return Some(text);
    }
    let plan = markdown::Plan { action: markdown::Action::Plain, text, page: false };
    markdown::apply(&plan, true).ok()
}
pub fn merge(s: &str) -> Option<Vec<String>> {
    let (template, data) = s.split_once("\n---\n")?;
    let table = crate::data_plus::tables::read(data)?;
    if table.rows.is_empty() || table.rows.len() > 200 || template.len() * table.rows.len() > 1_000_000 {
        return None;
    }
    let mut result = vec![];
    let mut total = 0;
    for row in table.rows {
        let mut tail = template;
        let mut out = String::new();
        while let Some((prefix, rest)) = tail.split_once("{{") {
            let (field, next) = rest.split_once("}}")?;
            let k = table.head.iter().position(|x| x.eq_ignore_ascii_case(field.trim()))?;
            out += prefix;
            out += &row[k];
            tail = next;
            if out.len() + total > 1_000_000 {
                return None;
            }
        }
        out += tail;
        total += out.len();
        if total > 1_000_000 {
            return None;
        }
        result.push(out);
    }
    Some(result)
}
pub fn solve(a: Action, s: &str, en: bool, cancel: &AtomicBool) -> Option<String> {
    let convert = |action, text: &str| {
        markdown::apply(
            &markdown::Plan {
                action,
                text: text.into(),
                ..Default::default()
            },
            en,
        )
        .ok()
    };
    match a {
        DocText | DocMd | DocPdf => {
            let text = extract(&container::read(&files::load(s)?, cancel)?, a != DocText, cancel)?;
            Some(if a == DocMd { text.replace(word::NEXT, "---") } else { text })
        }
        CreateDoc => {
            docx(s)?;
            Some(s.to_owned())
        }
        Merge => Some(merge(&s.replace("\r\n", "\n"))?.join("\n---\n")),
        Pdf => Some(s.into()),
        PdfMd => Some(s.into()),
        PdfHtml => convert(markdown::Action::FromHtml, &page(s)?.0),
        Notebook => {
            let value: Value = if s.starts_with('{') {
                serde_json::from_str(s).ok()?
            } else {
                serde_json::from_slice(&files::load(s)?).ok()?
            };
            let mut out = String::new();
            for cell in value.get("cells")?.as_array()? {
                let source = cell.get("source")?;
                let text = if let Some(s) = source.as_str() {
                    s.to_owned()
                } else {
                    source
                        .as_array()?
                        .iter()
                        .map(Value::as_str)
                        .collect::<Option<String>>()?
                };
                if cell.get("cell_type")? == "code" {
                    out += &format!("~~~\n{text}\n~~~\n\n")
                } else {
                    out += &text;
                    out += "\n\n"
                }
                if out.len() > 1000000 {
                    return None;
                }
            }
            Some(out)
        }
        _ => None,
    }
}
