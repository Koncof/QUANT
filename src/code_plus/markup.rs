//! HTML to JSX and the check of HTML tags.
use crate::calculate::common::tr;
use std::collections::HashSet;

const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];

pub enum Piece<'a> {
    Text(&'a str),
    Comment(&'a str),
    Open { name: &'a str, attributes: Vec<(&'a str, Option<&'a str>)>, closed: bool, line: usize },
    Close { name: &'a str, line: usize },
}

/// Divides HTML into tags and text the way browsers do.
pub fn pieces(html: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut text = 0;
    let mut line = 1;
    let mut counted = 0;
    while let Some(found) = html[at..].find('<').map(|i| at + i) {
        let rest = &html[found..];
        let second = rest[1..].chars().next().unwrap_or(' ');
        line += html[counted..found].matches('\n').count();
        counted = found;
        let known = rest.starts_with("<!--") || matches!(second, '!' | '?') || second.is_ascii_alphabetic() || second == '/' && rest[2..].starts_with(|c: char| c.is_ascii_alphabetic());
        if !known {
            at = found + 1;
            continue;
        }
        if text < found {
            out.push(Piece::Text(&html[text..found]));
        }
        if let Some(body) = rest.strip_prefix("<!--") {
            let end = body.find("-->");
            out.push(Piece::Comment(&body[..end.unwrap_or(body.len())]));
            at = end.map_or(html.len(), |e| found + 4 + e + 3);
        } else if matches!(second, '!' | '?') {
            at = rest.find('>').map_or(html.len(), |e| found + e + 1);
        } else {
            let end = found + crate::text_edit::tag_end(rest);
            let tag = html[found..end].trim_start_matches(['<', '/']).trim_end_matches('>');
            let name = &tag[..tag.find(|c: char| c.is_whitespace() || c == '/').unwrap_or(tag.len())];
            if second == '/' {
                out.push(Piece::Close { name, line });
                at = end;
            } else {
                let (attributes, closed) = attributes(&tag[name.len()..]);
                out.push(Piece::Open { name, attributes, closed, line });
                at = end;
                // Scripts and styles hold no tags.
                let low = name.to_ascii_lowercase();
                if !closed && matches!(low.as_str(), "script" | "style" | "textarea" | "title") {
                    let stop = html[at..].to_ascii_lowercase().find(&format!("</{low}")).map_or(html.len(), |i| at + i);
                    if stop > at {
                        out.push(Piece::Text(&html[at..stop]));
                    }
                    at = stop;
                }
            }
        }
        text = at;
    }
    if text < html.len() {
        out.push(Piece::Text(&html[text..]));
    }
    out
}
fn attributes(mut rest: &str) -> (Vec<(&str, Option<&str>)>, bool) {
    let mut out: Vec<(&str, Option<&str>)> = Vec::new();
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            return (out, false);
        }
        if let Some(after) = rest.strip_prefix('/') {
            if after.trim().is_empty() {
                return (out, true);
            }
            rest = after;
            continue;
        }
        let first = rest.chars().next().map_or(1, char::len_utf8);
        let end = rest[first..].find(|c: char| c.is_whitespace() || matches!(c, '=' | '/')).map_or(rest.len(), |i| i + first);
        let name = &rest[..end];
        rest = rest[end..].trim_start();
        let mut value = None;
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            if let Some(q) = after.chars().next().filter(|c| matches!(c, '"' | '\'')) {
                let end = after[1..].find(q).map_or(after.len(), |i| i + 1);
                value = Some(&after[1..end]);
                rest = after.get(end + 1..).unwrap_or("");
            } else {
                let end = after.find(char::is_whitespace).unwrap_or(after.len());
                value = Some(&after[..end]);
                rest = &after[end..];
            }
        }
        if !out.iter().any(|a| a.0.eq_ignore_ascii_case(name)) {
            out.push((name, value));
        }
    }
}

/// Names that React writes with capitals inside.
const REACT: &str = "className htmlFor acceptCharset httpEquiv accessKey allowFullScreen autoCapitalize autoComplete autoFocus autoPlay cellPadding cellSpacing charSet colSpan contentEditable controlsList crossOrigin dateTime encType enterKeyHint fetchPriority formAction formEncType formMethod formNoValidate formTarget frameBorder hrefLang inputMode isMap itemID itemProp itemRef itemScope itemType marginHeight marginWidth maxLength minLength noModule noValidate playsInline popoverTarget popoverTargetAction readOnly referrerPolicy rowSpan spellCheck srcDoc srcLang srcSet tabIndex useMap viewBox preserveAspectRatio gradientUnits gradientTransform patternUnits clipPathUnits stdDeviation onClick onChange onSubmit onInput onKeyDown onKeyUp onKeyPress onMouseDown onMouseUp onMouseEnter onMouseLeave onMouseMove onMouseOver onMouseOut onFocus onBlur onLoad onError onScroll onDoubleClick onContextMenu onDragStart onDragEnd onDragOver onDrop onTouchStart onTouchEnd onWheel onPaste onCopy onReset onSelect onToggle";

fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut up = false;
    for c in name.chars() {
        if matches!(c, '-' | ':') {
            up = true;
        } else if std::mem::take(&mut up) {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
    }
    out
}
fn react_name(name: &str) -> String {
    let low = name.to_ascii_lowercase();
    match low.as_str() {
        "class" => return "className".into(),
        "for" => return "htmlFor".into(),
        "ondblclick" => return "onDoubleClick".into(),
        "accept-charset" => return "acceptCharset".into(),
        "http-equiv" => return "httpEquiv".into(),
        _ => {}
    }
    if low.starts_with("data-") || low.starts_with("aria-") {
        return low;
    }
    REACT.split(' ').find(|r| r.eq_ignore_ascii_case(name)).map_or_else(|| camel(name), str::to_owned)
}
fn quoted(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}
fn style(css: &str) -> String {
    let mut parts = Vec::new();
    let (mut depth, mut quote, mut start) = (0, None, 0);
    for (i, c) in css.char_indices().chain([(css.len(), ';')]) {
        match c {
            c if quote == Some(c) => quote = None,
            '"' | '\'' if quote.is_none() => quote = Some(c),
            '(' if quote.is_none() => depth += 1,
            ')' if quote.is_none() => depth -= 1,
            ';' if quote.is_none() && depth <= 0 || i == css.len() => {
                if let Some((k, v)) = css[start..i].split_once(':') {
                    let k = k.trim();
                    let key = if k.starts_with("--") { quoted(k) } else { camel(k.strip_prefix("-ms-").map(|r| format!("ms-{r}")).as_deref().unwrap_or(k)) };
                    parts.push(format!("{key}: {}", quoted(v.trim())));
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    format!("{{{{ {} }}}}", parts.join(", "))
}

pub fn jsx(html: &str) -> String {
    let mut out = String::new();
    let mut open: Vec<String> = Vec::new();
    let mut roots = 0;
    // An opening tag that ends another one by itself.
    let ends = |new: &str, old: &str| match old {
        "p" => " address article aside blockquote div dl fieldset figure footer form h1 h2 h3 h4 h5 h6 header hr main nav ol p pre section table ul ".contains(&format!(" {new} ")),
        "li" => new == "li",
        "dt" | "dd" => matches!(new, "dt" | "dd"),
        "option" => matches!(new, "option" | "optgroup"),
        "td" | "th" => matches!(new, "td" | "th" | "tr" | "tbody" | "tfoot"),
        "tr" => matches!(new, "tr" | "tbody" | "tfoot"),
        "thead" | "tbody" => matches!(new, "tbody" | "tfoot"),
        _ => false,
    };
    for piece in pieces(html) {
        match piece {
            Piece::Comment(text) => out += &format!("{{/*{}*/}}", text.replace("*/", "* /")),
            Piece::Text(text) => {
                let inside = open.last().map(String::as_str);
                if matches!(inside, Some("script" | "style")) {
                    out += &format!("{{{}}}", quoted(text));
                    continue;
                }
                roots += usize::from(open.is_empty() && !text.trim().is_empty());
                for c in text.chars() {
                    match c {
                        '{' | '}' => out += &format!("{{'{c}'}}"),
                        '<' => out += "&lt;",
                        '>' => out += "&gt;",
                        c => out.push(c),
                    }
                }
            }
            Piece::Open { name, attributes, closed, .. } => {
                let name = if name.starts_with(|c: char| c.is_ascii_uppercase()) { name.to_ascii_lowercase() } else { name.to_owned() };
                while open.last().is_some_and(|old| ends(&name, old)) {
                    out += &format!("</{}>", open.pop().unwrap_or_default());
                }
                roots += usize::from(open.is_empty());
                out += &format!("<{name}");
                for (key, value) in attributes {
                    let react = react_name(key);
                    let value = value.map(crate::text_edit::decode_html);
                    out += &match value {
                        None => format!(" {react}"),
                        Some(css) if react == "style" => format!(" style={}", style(&css)),
                        Some(code) if react.starts_with("on") && react.len() > 2 => format!(" {react}={{() => {{ {code} }}}}"),
                        Some(v) if v.contains(['"', '\n', '\\', '{']) => format!(" {react}={{{}}}", quoted(&v)),
                        Some(v) => format!(" {react}=\"{v}\""),
                    };
                }
                if closed || VOID.contains(&name.to_ascii_lowercase().as_str()) {
                    out += " />";
                } else {
                    out.push('>');
                    open.push(name);
                }
            }
            Piece::Close { name, .. } => {
                // A closing tag without its opening one is left out.
                if let Some(at) = open.iter().rposition(|o| o.eq_ignore_ascii_case(name)) {
                    for name in open.drain(at..).rev() {
                        out += &format!("</{name}>");
                    }
                }
            }
        }
    }
    for name in open.into_iter().rev() {
        out += &format!("</{name}>");
    }
    if roots > 1 { format!("<>\n{}\n</>", out.trim()) } else { out.trim().into() }
}

pub fn check(html: &str, en: bool) -> String {
    let t = |cs: &str, text: &str| if en { text.to_owned() } else { cs.to_owned() };
    let row = |line: usize, text: String| format!("{} {line}  {text}", tr(en, "řádek", "line"));
    let mut out = Vec::new();
    let mut open: Vec<(String, usize)> = Vec::new();
    let mut ids = HashSet::new();
    let mut level = 0;
    for piece in pieces(html) {
        match piece {
            Piece::Open { name, attributes, closed, line } => {
                let name = name.to_ascii_lowercase();
                let get = |key: &str| attributes.iter().find(|a| a.0.eq_ignore_ascii_case(key)).map(|a| a.1.unwrap_or(""));
                if let Some(id) = get("id")
                    && !ids.insert(id.to_owned())
                {
                    out.push(row(line, t(&format!("id „{id}“ už na stránce je"), &format!("id \"{id}\" is already used"))));
                }
                if name == "img" && get("alt").is_none() {
                    out.push(row(line, t("obrázek nemá popis alt", "the image has no alt text")));
                }
                if name == "a" && get("target") == Some("_blank") && !get("rel").is_some_and(|r| r.contains("noopener") || r.contains("noreferrer")) {
                    out.push(row(line, t("odkazu do nového okna chybí rel=\"noopener\"", "a link to a new window lacks rel=\"noopener\"")));
                }
                if let Some(n) = name.strip_prefix('h').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=6).contains(n)) {
                    if level > 0 && n > level + 1 {
                        out.push(row(line, t(&format!("po nadpisu h{level} následuje rovnou h{n}"), &format!("h{level} is followed by h{n}"))));
                    }
                    level = n;
                }
                if ["font", "center", "marquee", "big", "strike", "tt"].contains(&name.as_str()) {
                    out.push(row(line, t(&format!("značka <{name}> je zastaralá"), &format!("<{name}> is obsolete"))));
                }
                let void = VOID.contains(&name.as_str());
                if closed && !void && !matches!(name.as_str(), "path" | "circle" | "rect" | "line" | "polyline" | "polygon" | "ellipse" | "use" | "stop" | "image" | "svg" | "g") {
                    out.push(row(line, t(&format!("<{name}/> se samo nezavře, lomítko prohlížeč přeskočí"), &format!("<{name}/> does not close itself, browsers skip the slash"))));
                }
                if !void && !closed {
                    open.push((name, line));
                }
            }
            Piece::Close { name, line } => {
                let name = name.to_ascii_lowercase();
                if VOID.contains(&name.as_str()) {
                    out.push(row(line, t(&format!("</{name}> sem nepatří, značka se nezavírá"), &format!("</{name}> does not belong here"))));
                } else if let Some(at) = open.iter().rposition(|o| o.0 == name) {
                    for (tag, from) in open.drain(at..).skip(1).filter(|o| !matches!(o.0.as_str(), "p" | "li" | "dt" | "dd" | "td" | "th" | "tr" | "option" | "tbody" | "thead" | "tfoot")) {
                        out.push(row(from, t(&format!("značka <{tag}> není zavřená"), &format!("<{tag}> is not closed"))));
                    }
                } else {
                    out.push(row(line, t(&format!("</{name}> nemá otevírací značku"), &format!("</{name}> has no opening tag"))));
                }
            }
            _ => {}
        }
    }
    for (tag, from) in open.into_iter().filter(|o| !matches!(o.0.as_str(), "html" | "body" | "p" | "li" | "dt" | "dd" | "option")) {
        out.push(row(from, t(&format!("značka <{tag}> není zavřená"), &format!("<{tag}> is not closed"))));
    }
    if out.is_empty() { t("V pořádku, žádnou chybu ve značkách jsem nenašel.", "Fine, no mistakes in the tags.") } else { out.join("\n") }
}
