use super::{Action::*, *};
use mailparse::{DispositionType, MailHeaderMap};
use std::io::{Cursor, Read};

#[derive(Default)]
pub(super) struct Message {
    text: String,
    files: Vec<(String, Vec<u8>)>,
}
/// Names of the lines in the head of a letter.
const HEAD: [(&str, &str, &str); 7] = [("From", "Od", "From"), ("To", "Komu", "To"), ("Cc", "Kopie", "Cc"), ("Reply-To", "Odpovědět na", "Reply to"), ("Date", "Datum", "Date"), ("Subject", "Předmět", "Subject"), ("Message-ID", "ID", "ID")];

fn eml(data: &[u8], en: bool) -> Option<Message> {
    let parsed = mailparse::parse_mail(data).ok()?;
    if parsed.headers.is_empty() {
        return None;
    }
    let mut msg = Message::default();
    for (key, cs, name) in HEAD {
        if let Some(v) = parsed.headers.get_first_value(key) {
            msg.text += &format!("{}: {v}\n", if en { name } else { cs })
        }
    }
    // Most letters hold the same text twice, plain and as a page.
    let plain = parsed.parts().any(|p| p.ctype.mimetype == "text/plain" && p.get_content_disposition().disposition != DispositionType::Attachment);
    for (i, p) in parsed.parts().enumerate() {
        if i > 256 {
            return None;
        }
        if !p.subparts.is_empty() {
            continue;
        }
        let d = p.get_content_disposition();
        let name = d.params.get("filename").or_else(|| p.ctype.params.get("name"));
        if name.is_some() || d.disposition == DispositionType::Attachment || !p.ctype.mimetype.starts_with("text/") {
            msg.files.push((
                name.cloned().unwrap_or_else(|| "part.bin".into()),
                p.get_body_raw().ok()?,
            ))
        } else {
            let page = p.ctype.mimetype == "text/html";
            if page && plain {
                continue;
            }
            let body = p.get_body().ok()?;
            msg.text.push('\n');
            msg.text += &if page { crate::text_edit::plain_html(&body) } else { body };
        }
    }
    Some(msg)
}
fn msg(data: &[u8], en: bool) -> Option<Message> {
    let mut file = cfb::CompoundFile::open_strict(Cursor::new(data)).ok()?;
    let paths: Vec<_> = file
        .walk()
        .filter(|e| e.is_stream())
        .take(4097)
        .map(|e| e.path().to_owned())
        .collect();
    if paths.len() > 4096 {
        return None;
    }
    let mut items = std::collections::BTreeMap::new();
    let mut budget = 24_000_000;
    for path in paths {
        let name = path.file_name()?.to_str()?;
        if !name.starts_with("__substg1.0_") {
            continue;
        }
        let mut bytes = vec![];
        file.open_stream(&path)
            .ok()?
            .take(budget + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        budget = budget.checked_sub(bytes.len() as u64)?;
        items.insert(path, bytes);
    }
    let string = |path: &Path, key: &str| -> Option<String> {
        let base = format!("__substg1.0_{key}");
        if let Some(b) = items.get(&path.join(format!("{base}001F"))) {
            let chars = b
                .chunks_exact(2)
                .map(|v| u16::from_le_bytes([v[0], v[1]]))
                .collect::<Vec<_>>();
            Some(String::from_utf16_lossy(&chars).trim_end_matches('\0').to_owned())
        } else {
            let b = items.get(&path.join(format!("{base}001E")))?;
            Some(encoding_rs::WINDOWS_1250.decode(b).0.trim_end_matches('\0').to_string())
        }
    };
    let mut out = Message::default();
    let root = |key| string(Path::new("/"), key).filter(|v| !v.trim().is_empty());
    let address = root("5D01").or_else(|| root("0C1F")).filter(|a| a.contains('@'));
    let from = match (root("0C1A"), address) {
        (Some(name), Some(address)) if name != address => Some(format!("{name} <{address}>")),
        (name, address) => address.or(name),
    };
    let headers = root("007D");
    let date = headers.as_ref().and_then(|h| h.lines().find_map(|l| l.strip_prefix("Date:"))).map(|d| d.trim().to_owned());
    for (cs, name, value) in [("Od", "From", from), ("Komu", "To", root("0E04")), ("Kopie", "Cc", root("0E03")), ("Datum", "Date", date), ("Předmět", "Subject", root("0037"))] {
        if let Some(v) = value {
            out.text += &format!("{}: {v}\n", if en { name } else { cs });
        }
    }
    let page = || Some(crate::text_edit::plain_html(&String::from_utf8_lossy(items.get(Path::new("/__substg1.0_10130102"))?)));
    if let Some(body) = root("1000").or_else(page) {
        out.text += &format!("\n{body}\n");
    }
    for (path, bytes) in &items {
        if path.file_name()?.to_str()? == "__substg1.0_37010102" {
            let root = path.parent()?;
            let label = string(root, "3707")
                .or_else(|| string(root, "3704"))
                .unwrap_or_else(|| "part.bin".into());
            out.files.push((label, bytes.clone()));
        }
    }
    if out.files.is_empty() && out.text.is_empty() {
        return None;
    }
    Some(out)
}
pub(super) fn parse(b: &[u8], en: bool) -> Option<Message> {
    if b.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        msg(b, en)
    } else {
        eml(b, en)
    }
}
pub fn selected(s: &str) -> Option<(String, Vec<u8>)> {
    let (path, id) = s.split_once('\n')?;
    let m = parse(&files::load(path.trim())?, true)?;
    let i = id.trim().parse::<usize>().ok()?.checked_sub(1)?;
    m.files.into_iter().nth(i)
}
pub fn save_attachment(s: &str, path: &Path, cancel: &AtomicBool) -> Result<String, String> {
    let (name, bytes) = selected(s).ok_or("EML / MSG")?;
    publish(path, &safe_name(&name), &bytes, cancel)
}
pub fn solve(a: Action, s: &str, en: bool, _: &AtomicBool) -> Option<String> {
    if a == Attachment {
        let (name, bytes) = selected(s)?;
        return Some(format!(
            "{}  {name}  ({} B)",
            tr(en, "Příloha", "Attachment"),
            bytes.len()
        ));
    }
    let mut m = parse(&files::load(s)?, en)?;
    for (i, (name, data)) in m.files.iter().enumerate() {
        m.text += &format!("\n{}. {name} ({} B)", i + 1, data.len());
    }
    Some(m.text)
}
/// The name of the attachment without folders, control characters and names that
/// Windows reserves. Types that could be started by a click get `.bin` at the end.
pub(super) fn safe_name(name: &str) -> String {
    const PLAIN: [&str; 24] = [
        "pdf", "txt", "png", "jpg", "jpeg", "gif", "webp", "heic", "csv", "xlsx", "docx", "pptx", "odt", "ods", "odp", "rtf",
        "md", "json", "xml", "ics", "vcf", "zip", "mp3", "mp4",
    ];
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let hidden = |c: &char| !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}');
    let clean: String = last.chars().filter(hidden).map(|c| if matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') { '_' } else { c }).collect();
    let clean = clean.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if clean.is_empty() {
        return "attachment.bin".into();
    }
    let (stem, ext) = match clean.rsplit_once('.') {
        Some((stem, ext)) if PLAIN.contains(&ext.to_ascii_lowercase().as_str()) => (stem, ext),
        _ => (clean, "bin"),
    };
    let mut stem = stem.trim_end().to_owned();
    while stem.len() > 150 {
        stem.pop();
    }
    let device = stem.split('.').next().unwrap_or_default().trim().to_ascii_uppercase();
    let numbered = device.len() == 4 && (device.starts_with("COM") || device.starts_with("LPT")) && device.as_bytes()[3].is_ascii_digit();
    if matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered {
        stem.insert(0, '_');
    }
    format!("{stem}.{ext}")
}
