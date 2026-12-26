use super::{Action::*, *};
use std::collections::BTreeSet;
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

static LINK: LazyLock<Option<regex::Regex>> = LazyLock::new(|| {
    regex::Regex::new(r#"(?i)(?:https?://|www\.)[^\s<>"]+|\b(?:[a-z0-9][a-z0-9-]*\.)+(?:cz|sk|com|net|org|io|eu|de|co|uk)(?:/[^\s<>"]*)?"#).ok()
});
fn pieces(s: &str) -> Option<Vec<(&str, usize)>> {
    let mut out = vec![];
    let mut start = 0;
    let plain = |text: &str| {
        let emoji = text
            .chars()
            .any(|c| matches!(c as u32, 0x1f000..=0x1faff | 0xfe0f | 0x200d | 0x20e3));
        if emoji {
            2
        } else {
            text.chars()
                .map(|c| {
                    if matches!(c as u32,0..=0x10ff|0x2000..=0x200d|0x2010..=0x201f|0x2032..=0x2037) {
                        1
                    } else {
                        2
                    }
                })
                .sum()
        }
    };
    for m in LINK.as_ref()?.find_iter(s) {
        if s[..m.start()].ends_with('@') {
            continue;
        }
        let url = m.as_str().trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']']);
        out.extend(s[start..m.start()].graphemes(true).map(|g| (g, plain(g))));
        out.push((url, 23));
        start = m.start() + url.len();
    }
    out.extend(s[start..].graphemes(true).map(|g| (g, plain(g))));
    Some(out)
}
pub(super) fn card(s: &str) -> Option<(String, &str, &str)> {
    let mut lines = s.lines();
    let u = url::Url::parse(lines.next()?).ok()?;
    if !matches!(u.scheme(), "http" | "https") {
        return None;
    }
    let title = lines.next()?;
    let description = lines.next()?;
    if lines.next().is_some() || title.is_empty() || description.is_empty() {
        return None;
    }
    Some((u.to_string(), title, description))
}
fn chapters(s: &str) -> Option<String> {
    let mut previous = None;
    let mut out = vec![];
    for line in s.lines().filter(|x| !x.trim().is_empty()) {
        let (time, title) = line.trim().split_once(char::is_whitespace)?;
        let parts = time
            .split(':')
            .map(|x| x.parse::<u32>().ok())
            .collect::<Option<Vec<_>>>()?;
        let (h, m, sec) = match parts.as_slice() {
            &[m, s] => (0, m, s),
            &[h, m, s] if m < 60 => (h, m, s),
            _ => return None,
        };
        if h > 999 || m > 60000 || sec >= 60 || title.trim().is_empty() {
            return None;
        }
        let t = h * 3600 + m * 60 + sec;
        if previous.map_or(t != 0, |p| t < p + 10) {
            return None;
        }
        previous = Some(t);
        out.push(if t >= 3600 {
            format!("{}:{:02}:{sec:02} {}", t / 3600, t / 60 % 60, title.trim())
        } else {
            format!("{m}:{sec:02} {}", title.trim())
        })
    }
    (out.len() >= 3).then(|| out.join("\n"))
}
pub fn solve(a: Action, s: &str, en: bool, _: &AtomicBool) -> Option<String> {
    match a {
        Length | Thread => {
            let normalized = s.nfc().collect::<String>();
            let parts = pieces(&normalized)?;
            let n: usize = parts.iter().map(|x| x.1).sum();
            if a == Length {
                let len = normalized.graphemes(true).count();
                let mut out = format!("X   {n} / 280");
                for (name, k) in [
                    ("Threads", 500),
                    ("Bluesky", 300),
                    ("Instagram", 2200),
                    ("Instagram bio", 150),
                    ("LinkedIn", 3000),
                    ("TikTok", 4000),
                    ("YouTube", 100),
                    ("YouTube description", 5000),
                    ("Pinterest", 500),
                ] {
                    out += &format!("\n{name}   {len} / {k}");
                }
                return Some(out);
            }
            if n <= 280 {
                return Some(normalized);
            }
            let mut rows = vec![];
            let (mut text, mut used) = (String::new(), 0);
            for (g, w) in parts {
                if w > 267 {
                    return None;
                }
                if used + w > 267 {
                    if !text.trim().is_empty() {
                        rows.push(text.trim().to_owned())
                    }
                    text.clear();
                    used = 0;
                }
                text += g;
                used += w;
            }
            if !text.trim().is_empty() {
                rows.push(text.trim().into())
            }
            Some(
                rows.iter()
                    .enumerate()
                    .map(|(i, x)| format!("{x}  {}/{}", i + 1, rows.len()))
                    .collect::<Vec<_>>()
                    .join("\n\n"),
            )
        }
        Tags => {
            let mut seen = BTreeSet::new();
            Some(
                s.unicode_words()
                    .map(|w| w.to_lowercase())
                    .filter(|w| w.chars().any(char::is_alphabetic) && seen.insert(w.clone()))
                    .map(|w| format!("#{w}"))
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        }
        Caption => {
            let mut out = vec![];
            for line in s.lines().map(str::trim_end) {
                if !line.is_empty() || out.last() != Some(&"") {
                    out.push(line)
                }
            }
            Some(out.join("\n"))
        }
        Chapters => chapters(s),
        Search | Share | Schema => {
            let (url, title, description) = card(s)?;
            if a == Schema {
                serde_json::to_string_pretty(&serde_json::json!({"@context":"https://schema.org","@type":"Article","url":url,"headline":title,"description":description})).ok()
            } else {
                Some(format!(
                    "{}\n{title}\n{description}\n{url}",
                    tr(en, "Náhled", "Preview")
                ))
            }
        }
        _ => None,
    }
}
