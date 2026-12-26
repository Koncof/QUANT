//! Markdown from HTML. Scripts, styles and unknown elements are left out.
use crate::text_edit::html::{SKIP, decode, tag_end};

#[derive(Default)]
struct Writer {
    out: String,
    /// Quotes and lists that every new line starts with.
    prefix: Vec<String>,
    breaks: usize,
    space: bool,
    /// Right after `- ` or `> `, where a new block needs no new line.
    fresh: bool,
}
impl Writer {
    fn gap(&mut self, n: usize) {
        if !self.fresh {
            self.breaks = self.breaks.max(n);
        }
        self.space = false;
    }
    fn flush(&mut self) {
        self.fresh = false;
        if self.breaks > 0 && !self.out.is_empty() {
            let prefix = self.prefix.concat();
            let kept = self.out.trim_end_matches([' ']).len();
            self.out.truncate(kept);
            for i in 0..self.breaks {
                self.out.push('\n');
                self.out += if i + 1 < self.breaks { prefix.trim_end() } else { &prefix };
            }
        } else if self.out.is_empty() {
            self.out = self.prefix.concat();
        } else if self.space && !self.out.ends_with([' ', '\n']) {
            self.out.push(' ');
        }
        (self.breaks, self.space) = (0, false);
    }
    fn mark(&mut self, text: &str) {
        self.flush();
        self.out += text;
    }
    /// A closing mark belongs right after the text, before any space.
    fn end(&mut self, text: &str) {
        self.out += text;
    }
    fn text(&mut self, text: &str) {
        for (i, word) in text.split([' ', '\n', '\t', '\r']).enumerate() {
            self.space |= i > 0;
            if word.is_empty() {
                continue;
            }
            let start = self.breaks > 0 || self.out.is_empty();
            self.flush();
            for (j, c) in word.char_indices() {
                let first = start && j == 0 && (matches!(c, '#' | '>' | '+') || c == '-' && word.len() == 1);
                if first || matches!(c, '\\' | '*' | '_' | '`' | '[' | ']' | '<') {
                    self.out.push('\\');
                }
                self.out.push(c);
            }
        }
    }
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find(name).map(|i| i + from) {
        from = at + name.len();
        let rest = tag[from..].trim_start();
        if !tag[..at].ends_with(|c: char| c.is_whitespace() || c == '"' || c == '\'') || !rest.starts_with('=') {
            continue;
        }
        let rest = rest[1..].trim_start();
        let value = match rest.chars().next()? {
            q @ ('"' | '\'') => rest[1..].split(q).next()?,
            _ => rest.split(|c: char| c.is_whitespace() || c == '>').next()?,
        };
        return Some(decode(value).trim().into());
    }
    None
}
fn target(url: &str) -> String {
    if url.contains([' ', '(', ')']) { format!("<{}>", url.replace(['<', '>'], "")) } else { url.into() }
}

pub fn convert(source: &str) -> String {
    let mut w = Writer::default();
    // The number of the next item and how deep the list started.
    let mut lists: Vec<(Option<i64>, usize)> = Vec::new();
    let mut hrefs: Vec<Option<(String, usize)>> = Vec::new();
    let mut pre: Option<String> = None;
    let mut row: Option<Vec<String>> = None;
    // Where the text of an open cell starts and the line breaks owed before it.
    let (mut cell, mut ruled) = (None::<(usize, usize)>, false);
    let mut rest = source;
    while !rest.is_empty() {
        let next = rest.find('<').unwrap_or(rest.len());
        if next > 0 {
            let shown = decode(&rest[..next]);
            match &mut pre {
                Some(code) => *code += &shown,
                None => w.text(&shown),
            }
            rest = &rest[next..];
            continue;
        }
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
            continue;
        }
        let closing = rest.starts_with("</");
        let body = &rest[1 + usize::from(closing)..];
        if !body.starts_with(|c: char| c.is_ascii_alphabetic() || c == '!' || c == '?') {
            match &mut pre {
                Some(code) => code.push('<'),
                None => w.text("<"),
            }
            rest = &rest[1..];
            continue;
        }
        let end = tag_end(rest);
        let tag = &rest[..end];
        rest = &rest[end..];
        let name = body.chars().take_while(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
        let name = name.as_str();
        if SKIP.contains(&name) && !closing && !tag.ends_with("/>") {
            let ends = |at: usize| rest[at + 2..].get(..name.len()).is_some_and(|n| n.eq_ignore_ascii_case(name));
            rest = rest.match_indices("</").find(|(at, _)| ends(*at)).map_or("", |(at, _)| &rest[at..]);
            rest = &rest[tag_end(rest)..];
            continue;
        }
        if pre.is_some() && !(name == "pre" && closing) {
            if name == "br"
                && let Some(code) = &mut pre
            {
                code.push('\n');
            }
            continue;
        }
        if matches!((name, closing), ("td" | "th" | "tr", _) | ("table", true))
            && let (Some((at, breaks)), Some(row)) = (cell.take(), &mut row)
        {
            row.push(w.out.split_off(at.min(w.out.len())).trim().replace('|', "\\|"));
            (w.breaks, w.space) = (breaks, false);
        }
        if matches!((name, closing), ("tr", _) | ("table", true))
            && let Some(cells) = row.take().filter(|r| !r.is_empty())
        {
            w.gap(1);
            w.mark(&format!("| {} |", cells.join(" | ")));
            if !ruled {
                ruled = true;
                w.gap(1);
                w.mark(&format!("|{}", " --- |".repeat(cells.len())));
            }
            w.gap(1);
        }
        // A table cell is one line, so blocks inside it are only spaces.
        if cell.is_some() && !matches!(name, "td" | "th" | "tr" | "table" | "a" | "b" | "strong" | "i" | "em" | "code" | "img" | "s" | "del") {
            w.space = true;
            continue;
        }
        match (name, closing) {
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", false) => {
                w.gap(2);
                w.mark(&format!("{} ", "#".repeat(usize::from(name.as_bytes()[1] - b'0'))));
            }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "table", true) => w.gap(2),
            ("p" | "figure" | "dl", _) => w.gap(if lists.is_empty() { 2 } else { 1 }),
            ("br", _) => {
                if !w.out.is_empty() && w.breaks == 0 {
                    w.out.push('\\');
                }
                w.gap(1);
            }
            ("hr", _) => {
                w.gap(2);
                w.mark("---");
                w.gap(2);
            }
            ("b" | "strong", false) => w.mark("**"),
            ("b" | "strong", true) => w.end("**"),
            ("i" | "em", false) => w.mark("*"),
            ("i" | "em", true) => w.end("*"),
            ("s" | "del" | "strike", false) => w.mark("~~"),
            ("s" | "del" | "strike", true) => w.end("~~"),
            ("code" | "kbd" | "samp", false) => {
                let close = rest.find("</").unwrap_or(rest.len());
                let code = decode(&rest[..close]).split_whitespace().collect::<Vec<_>>().join(" ");
                let run = code.split(|c| c != '`').map(str::len).max().unwrap_or(0);
                let mark = "`".repeat(run + 1);
                let pad = if code.starts_with('`') || code.ends_with('`') { " " } else { "" };
                if !code.is_empty() && !code.contains('<') {
                    w.mark(&format!("{mark}{pad}{code}{pad}{mark}"));
                    rest = &rest[close..];
                    rest = &rest[tag_end(rest)..];
                }
            }
            ("pre", false) => pre = Some(String::new()),
            ("pre", true) => {
                if let Some(code) = pre.take() {
                    let run = code.split(|c| c != '`').map(str::len).max().unwrap_or(0);
                    let fence = "`".repeat((run + 1).max(3));
                    w.gap(2);
                    w.mark(&fence);
                    for line in code.trim_matches('\n').lines() {
                        w.gap(1);
                        w.mark(line);
                    }
                    w.gap(1);
                    w.mark(&fence);
                    w.gap(2);
                }
            }
            ("blockquote", false) => {
                w.gap(2);
                if w.out.is_empty() {
                    w.breaks = 0;
                }
                // The empty line before a quote is not a part of it.
                w.flush();
                w.prefix.push(if w.prefix.len() < 60 { "> " } else { "" }.into());
                w.out += "> ";
                w.fresh = true;
            }
            ("blockquote", true) => {
                if let Some(at) = w.prefix.iter().rposition(|p| p.starts_with('>') || p.is_empty()) {
                    w.prefix.truncate(at);
                }
                w.fresh = false;
                w.gap(2);
            }
            ("ul" | "ol", false) => {
                w.gap(if lists.is_empty() { 2 } else { 1 });
                let first = attribute(tag, "start").and_then(|s| s.parse().ok()).unwrap_or(1);
                lists.push(((name == "ol").then_some(first), w.prefix.len()));
            }
            ("ul" | "ol", true) => {
                if let Some((_, depth)) = lists.pop() {
                    w.prefix.truncate(depth);
                }
                w.fresh = false;
                w.gap(if lists.is_empty() { 2 } else { 1 });
            }
            ("li", false) => {
                // The end of the item before can be left out.
                if let Some((_, depth)) = lists.last()
                    && w.prefix.len() > *depth
                {
                    w.prefix.truncate(*depth);
                    w.fresh = false;
                }
                let mark = match lists.last_mut() {
                    Some((Some(n), _)) => {
                        *n += 1;
                        format!("{}. ", *n - 1)
                    }
                    _ => "- ".into(),
                };
                w.gap(1);
                w.mark(&mark);
                // Nobody reads deeper lists and their gaps would fill the memory.
                w.prefix.push(" ".repeat(if lists.len() < 60 { mark.len() } else { 0 }));
                w.fresh = true;
            }
            ("li", true) => {
                w.prefix.truncate(lists.last().map_or(0, |l| l.1));
                w.fresh = false;
                w.gap(1);
            }
            ("a", false) => {
                let href = attribute(tag, "href").filter(|h| !h.is_empty() && super::safe(h));
                if href.is_some() {
                    w.mark("[");
                }
                hrefs.push(href.map(|h| (h, w.out.len())));
            }
            ("a", true) => {
                if let Some(Some((href, at))) = hrefs.pop() {
                    if w.out.len() == at {
                        w.out.pop();
                    } else {
                        w.end(&format!("]({})", target(&href)));
                    }
                }
            }
            ("img", _) => {
                if let Some(src) = attribute(tag, "src").filter(|s| !s.is_empty()) {
                    let alt = attribute(tag, "alt").unwrap_or_default().replace(['[', ']'], "");
                    w.mark(&format!("![{alt}]({})", target(&src)));
                }
            }
            ("table", false) => {
                w.gap(2);
                ruled = false;
            }
            ("tr", false) => row = Some(Vec::new()),
            ("td" | "th", false) if row.is_some() => {
                cell = Some((w.out.len(), std::mem::take(&mut w.breaks)));
                w.space = false;
            }
            ("div" | "section" | "article" | "header" | "footer" | "main" | "aside" | "nav" | "dt" | "dd" | "address" | "form", _) => w.gap(1),
            _ => {}
        }
    }
    let text = w.out.trim();
    let text = text.strip_suffix('\\').unwrap_or(text);
    if text.is_empty() { String::new() } else { format!("{text}\n") }
}
