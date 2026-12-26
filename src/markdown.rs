//! Markdown: preview, HTML in both directions, contents, tidying and links.
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd, html};
use std::collections::{HashMap, HashSet};

pub(crate) mod from_html;
mod panel;
pub use panel::{Panel, actions};

pub const LIMIT: usize = 2_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    Preview,
    Html,
    FromHtml,
    Contents,
    Tidy,
    Links,
    Plain,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub action: Action,
    pub text: String,
    /// A whole page instead of only its content.
    pub page: bool,
}

pub fn parser(text: &str) -> Parser<'_> {
    Parser::new_ext(text, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_FOOTNOTES)
}
pub fn level(l: HeadingLevel) -> usize {
    l as usize
}

pub fn apply(plan: &Plan, en: bool) -> Result<String, String> {
    if plan.text.len() > LIMIT {
        return Err(if en { "The text is too long. Split it into parts." } else { "Text je moc dlouhý. Rozděl ho na části." }.into());
    }
    let text = plan.text.as_str();
    Ok(match plan.action {
        Action::Preview => text.into(),
        Action::Html => to_html(text, plan.page, en),
        Action::FromHtml => from_html::convert(text),
        Action::Contents => contents(text),
        Action::Tidy => tidy(text),
        Action::Links => links(text).join("\n"),
        Action::Plain => plain(text),
    })
}

fn safe(link: &str) -> bool {
    let link: String = link.chars().filter(|c| !c.is_whitespace() && !c.is_control()).collect::<String>().to_lowercase();
    match link.split_once(':') {
        Some((scheme, _)) if !scheme.contains(['/', '?', '#']) => matches!(scheme, "http" | "https" | "mailto" | "tel"),
        _ => true,
    }
}
/// A picture stored right in the text. SVG could hold a script.
fn stored(link: &str) -> bool {
    let start = link.get(..22).unwrap_or(link).to_ascii_lowercase();
    ["png", "jpeg", "gif", "webp"].iter().any(|k| start.starts_with(&format!("data:image/{k};base64,")))
}
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// HTML written inside the Markdown is shown as text, and links can't run code.
fn to_html(text: &str, page: bool, en: bool) -> String {
    let events: Vec<Event> = parser(text).collect();
    let mut title = String::new();
    let mut inside = false;
    for event in &events {
        match event {
            Event::Start(Tag::Heading { .. }) if title.is_empty() => inside = true,
            Event::End(TagEnd::Heading(_)) => inside = false,
            Event::Text(t) | Event::Code(t) if inside => title += t,
            _ => {}
        }
    }
    let events = events.into_iter().map(|e| match e {
        Event::Html(t) | Event::InlineHtml(t) => Event::Text(t),
        Event::Start(Tag::Link { link_type, dest_url, title, id }) if !safe(&dest_url) => {
            Event::Start(Tag::Link { link_type, dest_url: "#".into(), title, id })
        }
        Event::Start(Tag::Image { link_type, dest_url, title, id }) if !safe(&dest_url) && !stored(&dest_url) => {
            Event::Start(Tag::Image { link_type, dest_url: "".into(), title, id })
        }
        e => e,
    });
    let mut out = String::new();
    html::push_html(&mut out, events);
    if !page {
        return out;
    }
    let lang = if en { "en" } else { "cs" };
    let title = if title.trim().is_empty() { "Dokument".to_string() } else { escape(title.trim()) };
    format!(
        "<!doctype html>\n<html lang=\"{lang}\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width\">\n<title>{title}</title>\n<style>\nbody {{ max-width: 45rem; margin: 2rem auto; padding: 0 1rem; font: 1rem/1.6 system-ui, sans-serif; }}\npre {{ overflow: auto; padding: 1rem; background: #f4f4f6; }}\ntable {{ border-collapse: collapse; }}\ntd, th {{ border: 1px solid #ccc; padding: .3rem .6rem; }}\nimg {{ max-width: 100%; }}\n</style>\n</head>\n<body>\n{out}</body>\n</html>\n"
    )
}

/// The headings as a list of links that work on GitHub.
fn contents(text: &str) -> String {
    let mut found: Vec<(usize, String)> = Vec::new();
    let mut now: Option<(usize, String)> = None;
    for event in parser(text) {
        match event {
            Event::Start(Tag::Heading { level: l, .. }) => now = Some((level(l), String::new())),
            Event::End(TagEnd::Heading(_)) => found.extend(now.take().filter(|h| !h.1.trim().is_empty())),
            Event::Text(t) | Event::Code(t) => {
                if let Some((_, name)) = &mut now {
                    *name += &t;
                }
            }
            _ => {}
        }
    }
    let top = found.iter().map(|h| h.0).min().unwrap_or(1);
    let mut used: HashMap<String, usize> = HashMap::new();
    let mut taken: HashSet<String> = HashSet::new();
    let line = |(level, name): (usize, String)| {
        let slug: String = name
            .trim()
            .to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
            .map(|c| if c == ' ' { '-' } else { c })
            .collect();
        let n = used.entry(slug.clone()).or_default();
        let mut one = if *n == 0 { slug.clone() } else { format!("{slug}-{n}") };
        while !taken.insert(one.clone()) {
            *n += 1;
            one = format!("{slug}-{n}");
        }
        *n += 1;
        let slug = one;
        let name = name.trim().replace('\\', "\\\\").replace('[', "\\[").replace(']', "\\]");
        format!("{}- [{name}](#{slug})", "  ".repeat(level - top))
    };
    found.into_iter().map(line).collect::<Vec<_>>().join("\n")
}

fn links(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    for event in parser(text) {
        if let Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) = event
            && !dest_url.is_empty()
            && seen.insert(dest_url.to_string())
        {
            out.push(dest_url.to_string());
        }
    }
    out
}

/// The text without any marks, for example for a message.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut lists: Vec<Option<u64>> = Vec::new();
    let gap = |out: &mut String, lines: usize| {
        let kept = out.trim_end_matches('\n').len();
        out.truncate(kept);
        if !out.is_empty() {
            out.push_str(&"\n".repeat(lines));
        }
    };
    for event in parser(text) {
        match event {
            Event::Start(Tag::Paragraph) if lists.is_empty() => gap(&mut out, 2),
            Event::Start(Tag::Heading { .. } | Tag::CodeBlock(_) | Tag::Table(_) | Tag::BlockQuote(_)) => gap(&mut out, 2),
            Event::Start(Tag::List(first)) => {
                gap(&mut out, if lists.is_empty() { 2 } else { 1 });
                lists.push(first);
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                let lines = if out.ends_with("\n\n") { 2 } else { 1 };
                gap(&mut out, lines);
                out += &"  ".repeat(lists.len().saturating_sub(1));
                match lists.last_mut() {
                    Some(Some(n)) => {
                        out += &format!("{n}. ");
                        *n += 1;
                    }
                    _ => out += "- ",
                }
            }
            Event::End(TagEnd::TableCell) => out.push('\t'),
            Event::End(TagEnd::TableHead | TagEnd::TableRow) => {
                let kept = out.trim_end_matches('\t').len();
                out.truncate(kept);
                out.push('\n');
            }
            Event::Text(t) | Event::Code(t) => out += &t,
            Event::SoftBreak => out.push(' '),
            Event::HardBreak => out.push('\n'),
            Event::TaskListMarker(done) => out += if done { "[x] " } else { "[ ] " },
            _ => {}
        }
    }
    out.trim().into()
}

/// The same look for headings, lists, tables and empty lines. The page never
/// changes: what would change it stays as it was.
fn tidy(text: &str) -> String {
    let page = shape(text);
    let mut ways: Vec<u8> = (0..32).collect();
    ways.sort_by_key(|w| w.count_ones());
    ways.into_iter().map(|without| tidied(text, without)).find(|new| shape(new) == page).unwrap_or_else(|| text.into())
}
const HEADINGS: u8 = 1;
const TABLES: u8 = 2;
const BULLETS: u8 = 4;
const ENDS: u8 = 8;
const GAPS: u8 = 16;

/// What the page shows, without the way it was written.
fn shape(text: &str) -> String {
    let mut out = String::new();
    let mut code = false;
    for event in parser(text) {
        match event {
            Event::Text(t) if code => out += &t,
            Event::Text(t) | Event::Html(t) | Event::InlineHtml(t) => t.split(' ').filter(|w| !w.is_empty()).for_each(|w| {
                out += w;
                out.push(' ');
            }),
            Event::SoftBreak => out.push(' '),
            e => {
                match &e {
                    Event::Start(Tag::CodeBlock(_)) => code = true,
                    Event::End(TagEnd::CodeBlock) => code = false,
                    _ => {}
                }
                out += &format!("{e:?}");
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn tidied(text: &str, without: u8) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    let mut table: Vec<String> = Vec::new();
    let finish = |table: &mut Vec<String>, out: &mut Vec<String>| {
        if !table.is_empty() {
            out.extend(align(&std::mem::take(table)));
        }
    };
    let all: Vec<&str> = text.lines().collect();
    for (i, &line) in all.iter().enumerate() {
        let trimmed = line.trim_start();
        let mark = trimmed.chars().next().unwrap_or(' ');
        let run = trimmed.chars().take_while(|c| *c == mark).count();
        if let Some((c, n)) = fence {
            if mark == c && run >= n && trimmed.trim_end().chars().all(|x| x == c) {
                fence = None;
            }
            out.push(line.into());
            continue;
        }
        if matches!(mark, '`' | '~') && run >= 3 {
            finish(&mut table, &mut out);
            fence = Some((mark, run));
            out.push(line.trim_end().into());
            continue;
        }
        let indent = line.len() - trimmed.len();
        if trimmed.starts_with('|') && indent < 4 && without & TABLES == 0 {
            table.push(trimmed.trim_end().into());
            continue;
        }
        finish(&mut table, &mut out);
        // Two spaces at the end are a line break when the paragraph continues.
        // They are easy to miss, so they become a backslash.
        let next = all.get(i + 1).map_or("", |l| l.trim_start());
        let continues = next.starts_with(|c: char| c.is_alphanumeric() || "*_[(\"„“'!".contains(c)) && !next.starts_with("* ");
        let hard = without & ENDS == 0 && line.ends_with("  ") && !trimmed.is_empty() && continues;
        let mut line = if without & ENDS == 0 { line.trim_end() } else { line }.to_string();
        let above = out.last().cloned().unwrap_or_default();
        let text_above = !above.trim().is_empty() && !above.trim_start().starts_with(['#', '>', '-', '|', '`']) && !above.starts_with("    ");
        if indent < 4 && !trimmed.is_empty() && without & HEADINGS == 0 {
            let rule = trimmed.trim_end();
            if text_above && (rule.chars().all(|c| c == '=') || rule.chars().all(|c| c == '-')) {
                let sign = if rule.starts_with('=') { "#" } else { "##" };
                out.pop();
                if out.last().is_some_and(|l| !l.is_empty()) {
                    out.push(String::new());
                }
                out.push(format!("{sign} {}", above.trim().trim_end_matches('\\')));
                continue;
            }
            if mark == '#' && run <= 6 && trimmed[run..].starts_with([' ', '\t']) {
                let name = trimmed[run..].trim();
                let closed = name.trim_end_matches('#');
                let name = if closed.is_empty() || closed.ends_with(' ') { closed.trim_end() } else { name };
                if !above.is_empty() {
                    out.push(String::new());
                }
                out.push(format!("{} {name}", "#".repeat(run)).trim_end().into());
                continue;
            }
        }
        if without & BULLETS == 0 && matches!(mark, '*' | '+') && run == 1 && trimmed[1..].starts_with(' ') {
            // A rule such as `* * *` is not a list.
            if !trimmed.chars().all(|c| c == '*' || c == ' ') {
                line = format!("{}-{}", &line[..indent], &line[indent + 1..]);
            }
        }
        if hard && !line.starts_with("    ") {
            line.push('\\');
        }
        let after_heading = above.starts_with('#') && !above.starts_with("#!");
        if after_heading && !line.is_empty() && without & GAPS == 0 {
            out.push(String::new());
        }
        if without & GAPS != 0 || !(line.is_empty() && out.last().is_none_or(String::is_empty)) {
            out.push(line);
        }
    }
    finish(&mut table, &mut out);
    let text = out.join("\n");
    let text = if without & GAPS == 0 { text.trim_end() } else { text.trim_end_matches('\n') };
    if text.is_empty() { String::new() } else { format!("{text}\n") }
}

fn align(lines: &[String]) -> Vec<String> {
    let split = |line: &String| {
        let line = line.trim().trim_start_matches('|');
        let line = line.strip_suffix('|').filter(|l| !l.ends_with('\\')).unwrap_or(line);
        let (mut cells, mut cell, mut code, mut skip) = (Vec::new(), String::new(), false, false);
        for c in line.chars() {
            if c == '|' && !skip && !code {
                cells.push(std::mem::take(&mut cell).trim().to_string());
                continue;
            }
            code ^= c == '`' && !skip;
            skip = c == '\\' && !skip;
            cell.push(c);
        }
        cells.push(cell.trim().to_string());
        cells
    };
    let mut rows: Vec<Vec<String>> = lines.iter().map(split).collect();
    let rule = |r: &Vec<String>| r.iter().all(|c| c.contains('-') && c.chars().all(|c| matches!(c, '-' | ':')));
    if rows.len() < 2 || !rule(&rows[1]) {
        return lines.to_vec();
    }
    let columns = rows[0].len();
    let sides: Vec<(bool, bool)> = rows[1].iter().map(|c| (c.starts_with(':'), c.len() > 1 && c.ends_with(':'))).collect();
    // Extra cells are ignored by Markdown, but deleting them would lose text.
    if rows.iter().any(|r| r.len() > columns) {
        return lines.to_vec();
    }
    rows.iter_mut().for_each(|r| r.resize(columns, String::new()));
    let long = |s: &String| s.chars().count();
    let wide: Vec<usize> = (0..columns).map(|i| rows.iter().enumerate().filter(|(n, _)| *n != 1).map(|(_, r)| long(&r[i])).max().unwrap_or(0).max(3)).collect();
    rows.iter()
        .enumerate()
        .map(|(n, r)| {
            let cells = (0..columns).map(|i| {
                let (left, right) = sides.get(i).copied().unwrap_or_default();
                if n == 1 {
                    let dashes = "-".repeat(wide[i] - usize::from(left) - usize::from(right));
                    return format!("{}{dashes}{}", if left { ":" } else { "" }, if right { ":" } else { "" });
                }
                let gap = wide[i].saturating_sub(long(&r[i]));
                let before = match (left, right) {
                    (true, true) => gap / 2,
                    (false, true) => gap,
                    _ => 0,
                };
                format!("{}{}{}", " ".repeat(before), r[i], " ".repeat(gap - before))
            });
            format!("| {} |", cells.collect::<Vec<_>>().join(" | "))
        })
        .collect()
}

#[cfg(test)]
mod tests;
