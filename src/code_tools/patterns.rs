use super::{Action::*, *};
use std::sync::atomic::Ordering;
pub fn solve(a: Action, s: &str, en: bool, cancel: &AtomicBool) -> Option<String> {
    if a == Escape {
        return Some(regex::escape(s));
    }
    if a == Patterns {
        return Some(
            match s {
                "email" => r#"^[^@\s]+@[^@\s]+\.[^@\s]+$"#,
                "url" => r#"https?://[^\s<>\"']+"#,
                "date" => r#"^\d{4}-(?:0[1-9]|1[0-2])-(?:0[1-9]|[12]\d|3[01])$"#,
                "czdate" => r#"\b(?:0?[1-9]|[12]\d|3[01])\. ?(?:0?[1-9]|1[0-2])\. ?\d{4}\b"#,
                "time" => r#"\b(?:[01]?\d|2[0-3]):[0-5]\d(?::[0-5]\d)?\b"#,
                "hex" => r#"(?i)#(?:[0-9a-f]{3}){1,2}\b"#,
                "uuid" => r#"(?i)\b[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}\b"#,
                "ip" => r#"\b(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)\b"#,
                "mac" => r#"(?i)\b(?:[0-9a-f]{2}[:-]){5}[0-9a-f]{2}\b"#,
                "phone" => r#"(?:\+420 ?)?[1-9]\d{2} ?\d{3} ?\d{3}\b"#,
                "zip" => r#"\b\d{3} ?\d{2}\b"#,
                "ico" => r#"\b\d{8}\b"#,
                "dic" => r#"\bCZ\d{8,10}\b"#,
                "iban" => r#"\b[A-Z]{2}\d{2}(?: ?[A-Z0-9]{4}){2,7}(?: ?[A-Z0-9]{1,3})?\b"#,
                "number" => r#"[-+]?\d+(?:[.,]\d+)?"#,
                "money" => r#"\d{1,3}(?:[ \u{a0}]?\d{3})*(?:,\d{2})? ?Kč"#,
                "tag" => r#"</?[A-Za-z][^>]*>"#,
                "hashtag" => r#"#[\p{L}\p{N}_]+"#,
                "space" => r#"(?m)[ \t]+$"#,
                "empty" => r#"(?m)^\s*\n"#,
                "quoted" => r#""[^"\n]*""#,
                "semver" => r#"\bv?\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?\b"#,
                "slug" => r#"^[a-z0-9]+(?:-[a-z0-9]+)*$"#,
                "password" => r#"^\S{8,}$"#,
                _ => return None,
            }
            .into(),
        );
    }
    let (pattern, body) = s.split_once('\n')?;
    if pattern.len() > 1024 {
        return None;
    }
    let re = regex::RegexBuilder::new(pattern.trim_end_matches('\r'))
        .size_limit(1 << 20)
        .build()
        .ok()?;
    let mut rows = vec![];
    if a == Test {
        // Groups show what the brackets caught.
        for (i, m) in re.captures_iter(body).enumerate() {
            if cancel.load(Ordering::Relaxed) || i >= 10_000 {
                return None;
            }
            let whole = m.get(0)?;
            rows.push(format!("{}..{}  {}", whole.start(), whole.end(), whole.as_str()));
            for (n, (group, name)) in m.iter().zip(re.capture_names()).enumerate().skip(1) {
                let name = name.map_or(n.to_string(), str::to_owned);
                rows.push(format!("    {name} = {}", group.map_or("–", |g| g.as_str())));
            }
        }
    }
    let mut last = 0;
    for m in re.find_iter(body).filter(|_| a != Test) {
        if cancel.load(Ordering::Relaxed) || rows.len() >= 10000 {
            return None;
        }
        rows.push(match a {
            Separate => body[last..m.start()].to_string(),
            _ => m.as_str().to_string(),
        });
        last = m.end();
    }
    if a == Separate {
        rows.push(body[last..].into())
    }
    Some(if rows.is_empty() {
        tr(en, "Bez shody", "No matches").into()
    } else {
        rows.join("\n")
    })
}
