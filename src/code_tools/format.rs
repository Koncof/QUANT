use super::{Action::*, *};

// Keep quoted strings and comments intact.
fn code(s: &str, css: bool, min: bool) -> Option<String> {
    let mut out = String::new();
    let mut p = s.chars().peekable();
    let mut depth = 0usize;
    let mut gap = false;
    while let Some(c) = p.next() {
        if c.is_whitespace() {
            gap = true;
            continue;
        }
        if gap
            && !out.is_empty()
            && !out.ends_with([' ', '\n'])
            && !(css && ("{};,".contains(c) || out.ends_with(['{', ';', ':', ','])))
        {
            out.push(' ');
        }
        gap = false;
        if matches!(c, '\'' | '"' | '\x60') {
            out.push(c);
            loop {
                let x = p.next()?;
                out.push(x);
                if x == '\\' {
                    out.push(p.next()?)
                } else if x == c {
                    break;
                }
            }
        } else if c == '/' && p.peek() == Some(&'*') {
            p.next();
            out += "/*";
            loop {
                let x = p.next()?;
                out.push(x);
                if x == '*' && p.peek() == Some(&'/') {
                    out.push(p.next()?);
                    break;
                }
            }
        } else if !css && c == '-' && p.peek() == Some(&'-') {
            out.push(c);
            for x in p.by_ref() {
                out.push(x);
                if x == '\n' {
                    break;
                }
            }
        } else if css && "{};".contains(c) {
            if c == '}' {
                depth = depth.checked_sub(1)?;
                if !min {
                    out.truncate(out.trim_end().len());
                    out.push('\n');
                    out += &"  ".repeat(depth);
                }
            }
            if c == '{' {
                if !min {
                    out.push(' ')
                }
                depth += 1;
                if depth > 64 {
                    return None;
                }
            }
            out.push(c);
            if !min {
                out.push('\n');
                out += &"  ".repeat(depth)
            }
        } else if !css && !min && c.is_ascii_alphabetic() {
            let mut word = c.to_string();
            while p.peek().is_some_and(|x| x.is_ascii_alphanumeric() || *x == '_') {
                word.push(p.next()?)
            }
            if matches!(
                word.to_ascii_uppercase().as_str(),
                "FROM" | "WHERE" | "GROUP" | "ORDER" | "LIMIT" | "HAVING" | "JOIN" | "UNION" | "VALUES" | "SET"
            ) && out.ends_with(' ')
            {
                out.pop();
                out.push('\n');
            }
            out += &word;
        } else {
            out.push(c)
        }
        if out.len() > 1_000_000 {
            return None;
        }
    }
    (depth == 0).then(|| out.trim().to_owned())
}
fn markup(s: &str, min: bool, html: bool) -> Option<String> {
    let lower = s.to_ascii_lowercase();
    if ["<script", "<style", "<pre", "<textarea", "<![cdata[", "xml:space"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return None;
    }
    let mut rest = s;
    let mut out = String::new();
    let mut stack: Vec<String> = vec![];
    let mut inline = false;
    while !rest.is_empty() {
        if !rest.starts_with('<') {
            let i = rest.find('<').unwrap_or(rest.len());
            let text = &rest[..i];
            if !text.trim().is_empty() {
                out += text;
                inline = true
            }
            rest = &rest[i..];
            continue;
        }
        let mut quote = None;
        let mut end = 0;
        if rest.starts_with("<!--") {
            end = rest.find("-->")? + 3
        } else {
            for (i, c) in rest.char_indices() {
                if quote == Some(c) {
                    quote = None
                } else if quote.is_none() {
                    if c == '>' {
                        end = i + 1;
                        break;
                    }
                    if c == '\'' || c == '"' {
                        quote = Some(c)
                    }
                }
            }
        }
        if end < 3 {
            return None;
        }
        let tag = &rest[..end];
        rest = &rest[end..];
        let close = tag.starts_with("</");
        let raw = tag[1..tag.len() - 1].trim_matches('/').split_whitespace().next()?;
        let name = if html { raw.to_ascii_lowercase() } else { raw.to_owned() };
        if close && stack.pop()? != name {
            return None;
        }
        if !min && !inline && !out.is_empty() {
            out.push('\n');
            out += &"  ".repeat(stack.len())
        }
        out += tag;
        inline = false;
        let void = html
            && matches!(
                name.as_str(),
                "area"
                    | "base"
                    | "br"
                    | "col"
                    | "embed"
                    | "hr"
                    | "img"
                    | "input"
                    | "link"
                    | "meta"
                    | "param"
                    | "source"
                    | "track"
                    | "wbr"
            );
        if !close && !void && !tag.ends_with("/>") && !tag.starts_with("<!") && !tag.starts_with("<?") {
            stack.push(name);
            if stack.len() > 64 {
                return None;
            }
        }
        if out.len() > 1_000_000 {
            return None;
        }
    }
    stack.is_empty().then_some(out)
}
pub fn solve(a: Action, s: &str, _: bool, _: &AtomicBool) -> Option<String> {
    match a {
        Html | MinHtml | Xml => markup(s, a == MinHtml, a != Xml),
        _ => code(s, matches!(a, Css | MinCss), matches!(a, MinCss | MinSql)),
    }
}
