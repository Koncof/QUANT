//! Markdown from documents: headings, lists, tables, links and heavier letters.
use super::container::Parts;
use std::{
    collections::{HashMap, HashSet},
    sync::atomic::{AtomicBool, Ordering},
};

type Node<'a> = roxmltree::Node<'a, 'a>;

/// The most levels of nesting, so a made up file can't fill the stack.
const DEEP: usize = 40;
const MOST: usize = 1_500_000;

fn attr<'a>(n: Node<'a>, name: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == name).map(|a| a.value())
}
fn child<'a>(n: Node<'a>, name: &str) -> Option<Node<'a>> {
    n.children().find(|c| c.tag_name().name() == name)
}
/// `<w:b/>` is on, `<w:b w:val="0"/>` is off.
fn on(props: Option<Node>, name: &str) -> bool {
    props.and_then(|p| child(p, name)).is_some_and(|n| !matches!(attr(n, "val"), Some("0" | "false" | "none" | "off")))
}

/// Text that Markdown would take for its marks keeps its look.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '*' | '_' | '`' | '[' | ']' | '<') {
            out.push('\\');
        }
        out.push(if c == '\n' || c == '\r' { ' ' } else { c });
    }
    out
}
/// The first characters of a line could start a list or a heading.
fn guard(line: &str) -> String {
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let rest = &line[digits..];
    if digits > 0 && digits < 10 && (rest.starts_with(". ") || rest.starts_with(") ")) {
        return format!("{}\\{rest}", &line[..digits]);
    }
    if line.starts_with(['#', '>', '|', '=', '~']) || ["- ", "+ "].iter().any(|s| line.starts_with(s)) || line.len() > 2 && line.chars().all(|c| c == '-') {
        return format!("\\{line}");
    }
    line.into()
}

/// Pieces of one paragraph. Marks may not touch spaces from inside.
#[derive(Default)]
struct Line {
    out: String,
    open: (bool, bool, bool),
}
impl Line {
    fn look(&mut self, want: (bool, bool, bool)) {
        if self.open == want {
            return;
        }
        let kept = self.out.trim_end_matches(' ').len();
        let space = self.out.split_off(kept);
        let (bold, italic, strike) = self.open;
        for (on, mark) in [(strike, "~~"), (italic, "*"), (bold, "**")] {
            if on {
                // Nothing was written since the mark opened.
                if self.out.ends_with(mark) && !self.out.ends_with(&format!("\\{mark}")) {
                    self.out.truncate(self.out.len() - mark.len());
                } else {
                    self.out += mark;
                }
            }
        }
        self.out += &space;
        self.open = (false, false, false);
    }
    fn push(&mut self, text: &str, want: (bool, bool, bool)) {
        if text.is_empty() {
            return;
        }
        if text.trim().is_empty() {
            self.out += text;
            return;
        }
        if self.open != want {
            self.look(want);
            let inner = text.trim_start();
            self.out += &text[..text.len() - inner.len()];
            for (on, mark) in [(want.0, "**"), (want.1, "*"), (want.2, "~~")] {
                if on {
                    self.out += mark;
                }
            }
            self.open = want;
            self.out += inner;
        } else {
            self.out += text;
        }
    }
    fn end(mut self) -> String {
        self.look((false, false, false));
        self.out.trim().into()
    }
}

/// Rows of a table. Cells are one line in Markdown.
fn table(rows: &[Vec<String>]) -> String {
    let wide = rows.iter().map(Vec::len).max().unwrap_or(0);
    if wide == 0 {
        return String::new();
    }
    let row = |r: &Vec<String>| {
        let cells: Vec<String> = (0..wide).map(|i| r.get(i).map(|c| c.replace('|', "\\|").split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default()).collect();
        format!("| {} |", cells.join(" | "))
    };
    let mut out = vec![row(&rows[0]), format!("|{}", " --- |".repeat(wide))];
    out.extend(rows[1..].iter().map(row));
    out.join("\n")
}

#[derive(Default)]
struct Out {
    text: String,
    /// The last block was an item of a list, the next one follows right after it.
    item: bool,
}
impl Out {
    fn block(&mut self, text: &str, item: bool) {
        if text.trim().is_empty() {
            return;
        }
        if !self.text.is_empty() {
            self.text += if item && self.item { "\n" } else { "\n\n" };
        }
        self.text += text;
        self.item = item;
    }
}

struct Docx<'a> {
    headings: HashMap<String, usize>,
    /// Lists with numbers: the list and its level.
    ordered: HashSet<(String, usize)>,
    links: HashMap<String, String>,
    /// Paths of pictures by their id. Empty when only text is wanted.
    pictures: HashMap<String, String>,
    cancel: &'a AtomicBool,
}
/// A picture for the typesetter, its size is in points.
pub fn picture(path: &str, w: f32, h: f32) -> String {
    let size = if w > 0. && h > 0. { format!("#{w:.0}x{h:.0}") } else { String::new() };
    format!("![](<doc:{}{size}>)", path.replace(['<', '>', '\n'], ""))
}
impl Docx<'_> {
    fn line(&self, n: Node, line: &mut Line, depth: usize) {
        if depth > DEEP {
            return;
        }
        for part in n.children().filter(Node::is_element) {
            match part.tag_name().name() {
                "r" => {
                    let props = child(part, "rPr");
                    let want = (on(props, "b"), on(props, "i"), on(props, "strike"));
                    for piece in part.children() {
                        match piece.tag_name().name() {
                            "t" => line.push(&escape(piece.text().unwrap_or_default()), want),
                            "tab" => line.out.push(' '),
                            "br" if attr(piece, "type").is_none() => {
                                line.look((false, false, false));
                                line.out += "\\\n";
                            }
                            "noBreakHyphen" => line.push("-", want),
                            "sym" => line.push("•", want),
                            "drawing" | "pict" | "object" | "AlternateContent" => {
                                // A choice and its fallback hold the same picture twice.
                                let from = if piece.tag_name().name() == "AlternateContent" { child(piece, "Choice").unwrap_or(piece) } else { piece };
                                let size = from.descendants().find(|d| d.tag_name().name() == "extent");
                                let emu = |name: &str| size.and_then(|s| attr(s, name)?.parse::<f32>().ok()).unwrap_or(0.) / 12_700.;
                                for blip in from.descendants().filter(|d| matches!(d.tag_name().name(), "blip" | "imagedata")) {
                                    let path = ["embed", "id"].iter().find_map(|n| self.pictures.get(attr(blip, n)?));
                                    if let Some(path) = path {
                                        line.look((false, false, false));
                                        line.out += &picture(path, emu("cx"), emu("cy"));
                                    }
                                }
                                // Text of boxes belongs to the paragraph they hang on.
                                if let Some(text) = piece.descendants().find(|d| d.tag_name().name() == "txbxContent") {
                                    for p in text.children().filter(|p| p.tag_name().name() == "p") {
                                        self.line(p, line, depth + 1);
                                        line.out.push(' ');
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                "hyperlink" => {
                    let mut inner = Line::default();
                    self.line(part, &mut inner, depth + 1);
                    let text = inner.end();
                    let link = attr(part, "id").and_then(|id| self.links.get(id));
                    line.look((false, false, false));
                    match link.filter(|_| !text.is_empty()) {
                        Some(link) => line.out += &format!("[{text}](<{}>)", link.replace(['<', '>', '\n'], "")),
                        None => line.out += &text,
                    }
                }
                "ins" | "smartTag" | "sdt" | "sdtContent" | "fldSimple" | "bdo" | "dir" => self.line(part, line, depth + 1),
                _ => {}
            }
        }
    }
    fn blocks(&self, n: Node, out: &mut Out, depth: usize) -> Option<()> {
        for part in n.children().filter(Node::is_element) {
            if self.cancel.load(Ordering::Relaxed) || out.text.len() > MOST {
                return None;
            }
            match part.tag_name().name() {
                "p" => {
                    let props = child(part, "pPr");
                    let mut line = Line::default();
                    self.line(part, &mut line, 0);
                    let text = line.end();
                    let style = props.and_then(|p| child(p, "pStyle")).and_then(|s| attr(s, "val")).unwrap_or_default();
                    let outline = props.and_then(|p| child(p, "outlineLvl")).and_then(|o| attr(o, "val")?.parse::<usize>().ok()).filter(|l| *l < 9).map(|l| l + 1);
                    if let Some(level) = outline.or_else(|| self.headings.get(style).copied()) {
                        if !text.is_empty() {
                            out.block(&format!("{} {}", "#".repeat(level.clamp(1, 6)), text.replace("\\\n", " ").replace("**", "")), false);
                        }
                        continue;
                    }
                    let list = props.and_then(|p| child(p, "numPr")).and_then(|n| {
                        let id = attr(child(n, "numId")?, "val")?;
                        let level = child(n, "ilvl").and_then(|l| attr(l, "val")?.parse::<usize>().ok()).unwrap_or(0).min(8);
                        (id != "0").then(|| (id.to_owned(), level))
                    });
                    if let Some(list) = list.filter(|_| !text.is_empty()) {
                        let mark = if self.ordered.contains(&list) { "1. " } else { "- " };
                        out.block(&format!("{}{mark}{}", "   ".repeat(list.1), text.replace("\\\n", " ")), true);
                    } else {
                        out.block(&guard(&text), false);
                    }
                }
                "tbl" if depth < DEEP => {
                    let mut rows = Vec::new();
                    for row in part.children().filter(|r| r.tag_name().name() == "tr") {
                        let mut cells = Vec::new();
                        for cell in row.children().filter(|c| c.tag_name().name() == "tc") {
                            let mut inner = Out::default();
                            self.blocks(cell, &mut inner, depth + 1)?;
                            // A table in a cell has no other way than its text.
                            cells.push(inner.text.replace("\\\n", " ").replace("| --- ", ""));
                            let span = child(cell, "tcPr").and_then(|p| child(p, "gridSpan")).and_then(|s| attr(s, "val")?.parse::<usize>().ok()).unwrap_or(1);
                            cells.extend((1..span.min(60)).map(|_| String::new()));
                        }
                        rows.push(cells);
                    }
                    if !rows.is_empty() {
                        out.block(&table(&rows), false);
                    }
                }
                "sdt" | "sdtContent" | "ins" | "customXml" if depth < DEEP => self.blocks(part, out, depth + 1)?,
                _ => {}
            }
        }
        Some(())
    }
}

/// Czech Word calls its styles `Nadpis1`, but their inner name stays `heading 1`.
fn headings(styles: Option<&String>) -> HashMap<String, usize> {
    let mut out: HashMap<String, usize> = (1..=6).map(|i| (format!("Heading{i}"), i)).collect();
    let Some(Ok(doc)) = styles.map(|s| roxmltree::Document::parse(s)) else { return out };
    for style in doc.descendants().filter(|n| n.tag_name().name() == "style") {
        let name = child(style, "name").and_then(|n| attr(n, "val")).unwrap_or_default().to_lowercase();
        let level = name.strip_prefix("heading ").and_then(|l| l.trim().parse().ok()).or((name == "title").then_some(1)).or((name == "subtitle").then_some(2));
        if let (Some(id), Some(level)) = (attr(style, "styleId"), level) {
            out.insert(id.into(), level);
        }
    }
    out
}

pub fn docx(parts: &Parts, whole: bool, cancel: &AtomicBool) -> Option<String> {
    let mut ordered = HashSet::new();
    if let Some(Ok(doc)) = parts.get("word/numbering.xml").map(|s| roxmltree::Document::parse(s)) {
        let mut kinds: HashMap<&str, Vec<usize>> = HashMap::new();
        for list in doc.descendants().filter(|n| n.tag_name().name() == "abstractNum") {
            let levels = list.children().filter(|l| l.tag_name().name() == "lvl").filter(|l| child(*l, "numFmt").and_then(|f| attr(f, "val")).is_some_and(|f| f != "bullet" && f != "none"));
            kinds.insert(attr(list, "abstractNumId")?, levels.filter_map(|l| attr(l, "ilvl")?.parse().ok()).collect());
        }
        for list in doc.descendants().filter(|n| n.tag_name().name() == "num") {
            let kind = child(list, "abstractNumId").and_then(|a| attr(a, "val")).and_then(|a| kinds.get(a));
            if let (Some(id), Some(levels)) = (attr(list, "numId"), kind) {
                ordered.extend(levels.iter().map(|l| (id.to_owned(), *l)));
            }
        }
    }
    let (mut links, mut pictures) = (HashMap::new(), HashMap::new());
    if let Some(Ok(doc)) = parts.get("word/_rels/document.xml.rels").map(|s| roxmltree::Document::parse(s)) {
        for link in doc.descendants().filter(|n| attr(*n, "TargetMode") == Some("External")) {
            if let (Some(id), Some(to)) = (attr(link, "Id"), attr(link, "Target")) {
                links.insert(id.into(), to.into());
            }
        }
        for link in doc.descendants().filter(|n| whole && attr(*n, "Type").is_some_and(|t| t.ends_with("/image")) && attr(*n, "TargetMode").is_none()) {
            if let (Some(id), Some(to)) = (attr(link, "Id"), attr(link, "Target")) {
                pictures.insert(id.into(), super::container::resolve("word/document.xml", to));
            }
        }
    }
    let source = roxmltree::Document::parse(parts.get("word/document.xml")?.trim()).ok()?;
    let body = source.root_element().children().find(|n| n.tag_name().name() == "body")?;
    let mut out = Out::default();
    Docx { headings: headings(parts.get("word/styles.xml")), ordered, links, pictures, cancel }.blocks(body, &mut out, 0)?;
    Some(out.text)
}

/// Styles of a run that change its look: bold, italic and struck out.
type Looks = HashMap<String, (bool, bool, bool)>;
struct Odt<'a> {
    looks: Looks,
    ordered: HashSet<String>,
    whole: bool,
    cancel: &'a AtomicBool,
}
/// `2.5cm` in points.
fn points(text: &str) -> f32 {
    let at = text.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(text.len());
    let unit = match &text[at..] { "cm" => 28.346, "mm" => 2.8346, "in" => 72., "px" => 0.75, _ => 1. };
    text[..at].parse::<f32>().unwrap_or(0.) * unit
}
impl Odt<'_> {
    fn line(&self, n: Node, look: (bool, bool, bool), line: &mut Line, depth: usize) {
        if depth > DEEP {
            return;
        }
        for part in n.children() {
            if part.is_text() {
                line.push(&escape(part.text().unwrap_or_default()), look);
                continue;
            }
            match part.tag_name().name() {
                "span" => {
                    let own = attr(part, "style-name").and_then(|s| self.looks.get(s)).copied().unwrap_or_default();
                    self.line(part, (look.0 | own.0, look.1 | own.1, look.2 | own.2), line, depth + 1);
                }
                "a" => {
                    let mut inner = Line::default();
                    self.line(part, (false, false, false), &mut inner, depth + 1);
                    let text = inner.end();
                    line.look((false, false, false));
                    match attr(part, "href").filter(|_| !text.is_empty()) {
                        Some(link) => line.out += &format!("[{text}](<{}>)", link.replace(['<', '>', '\n'], "")),
                        None => line.out += &text,
                    }
                }
                "s" => line.out += &" ".repeat(attr(part, "c").and_then(|c| c.parse::<usize>().ok()).unwrap_or(1).min(100)),
                "tab" => line.out.push(' '),
                "line-break" => {
                    line.look((false, false, false));
                    line.out += "\\\n";
                }
                "annotation" | "tracked-changes" | "note-citation" => {}
                "frame" if self.whole && child(part, "image").is_some() => {
                    let Some(path) = child(part, "image").and_then(|i| attr(i, "href")) else { continue };
                    let size = |name: &str| attr(part, name).map_or(0., points);
                    line.look((false, false, false));
                    line.out += &picture(path.trim_start_matches("./"), size("width"), size("height"));
                }
                "note" | "note-body" | "p" | "frame" | "text-box" | "bookmark-ref" | "date" | "time" | "page-number" | "title" => self.line(part, look, line, depth + 1),
                _ => {}
            }
        }
    }
    fn blocks(&self, n: Node, out: &mut Out, list: Option<(usize, bool)>, depth: usize) -> Option<()> {
        if depth > DEEP {
            return Some(());
        }
        let mut first = true;
        for part in n.children().filter(Node::is_element) {
            if self.cancel.load(Ordering::Relaxed) || out.text.len() > MOST {
                return None;
            }
            match part.tag_name().name() {
                name @ ("h" | "p") => {
                    let mut line = Line::default();
                    let own = attr(part, "style-name").and_then(|s| self.looks.get(s)).copied().unwrap_or_default();
                    self.line(part, own, &mut line, 0);
                    let text = line.end();
                    if text.is_empty() {
                        continue;
                    }
                    if name == "h" {
                        let level = attr(part, "outline-level").and_then(|l| l.parse::<usize>().ok()).unwrap_or(1);
                        out.block(&format!("{} {}", "#".repeat(level.clamp(1, 6)), text.replace("\\\n", " ").replace("**", "")), false);
                    } else if let Some((level, numbers)) = list {
                        let pad = "   ".repeat(level);
                        let mark = if !first { "   " } else if numbers { "1. " } else { "- " };
                        out.block(&format!("{pad}{mark}{}", text.replace("\\\n", " ")), true);
                        first = false;
                    } else {
                        out.block(&guard(&text), false);
                    }
                }
                "list" => {
                    let numbers = attr(part, "style-name").map_or_else(|| list.is_some_and(|l| l.1), |s| self.ordered.contains(s));
                    let level = list.map_or(0, |l| (l.0 + 1).min(8));
                    for item in part.children().filter(|i| matches!(i.tag_name().name(), "list-item" | "list-header")) {
                        self.blocks(item, out, Some((level, numbers)), depth + 1)?;
                    }
                }
                "table" => {
                    let mut rows = Vec::new();
                    for row in part.descendants().filter(|r| r.tag_name().name() == "table-row") {
                        let mut cells = Vec::new();
                        for cell in row.children().filter(|c| matches!(c.tag_name().name(), "table-cell" | "covered-table-cell")) {
                            let mut inner = Out::default();
                            self.blocks(cell, &mut inner, None, depth + 1)?;
                            let again = attr(cell, "number-columns-repeated").and_then(|n| n.parse::<usize>().ok()).unwrap_or(1).min(60);
                            cells.extend(vec![inner.text.replace("\\\n", " "); again]);
                        }
                        rows.push(cells);
                    }
                    if !rows.is_empty() {
                        out.block(&table(&rows), false);
                    }
                }
                "section" | "index-body" | "table-of-content" | "text-box" | "frame" => self.blocks(part, out, list, depth + 1)?,
                _ => {}
            }
        }
        Some(())
    }
}

pub fn odt(parts: &Parts, whole: bool, cancel: &AtomicBool) -> Option<String> {
    let source = roxmltree::Document::parse(parts.get("content.xml")?.trim()).ok()?;
    let mut looks = Looks::new();
    let mut ordered = HashSet::new();
    for style in source.descendants().filter(Node::is_element) {
        let Some(id) = attr(style, "name") else { continue };
        match style.tag_name().name() {
            "style" => {
                if let Some(p) = child(style, "text-properties") {
                    let bold = attr(p, "font-weight").is_some_and(|w| w == "bold" || w.parse::<u32>().is_ok_and(|w| w >= 600));
                    let italic = matches!(attr(p, "font-style"), Some("italic" | "oblique"));
                    let strike = attr(p, "text-line-through-style").is_some_and(|s| s != "none");
                    looks.insert(id.into(), (bold, italic, strike));
                }
            }
            "list-style" if child(style, "list-level-style-number").is_some() => _ = ordered.insert(id.to_owned()),
            _ => {}
        }
    }
    let body = source.descendants().find(|n| n.tag_name().name() == "text" && n.parent().is_some_and(|p| p.tag_name().name() == "body"))?;
    let mut out = Out::default();
    Odt { looks, ordered, whole, cancel }.blocks(body, &mut out, None, 0)?;
    Some(out.text)
}

/// Between slides, so that each gets its own page in a PDF.
pub const NEXT: &str = "<!-- page -->";

pub fn slides(all: &[&String], cancel: &AtomicBool) -> Option<String> {
    let mut out = Out::default();
    for (i, source) in all.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) || out.text.len() > MOST {
            return None;
        }
        if i > 0 {
            out.block(NEXT, false);
        }
        let doc = roxmltree::Document::parse(source.trim()).ok()?;
        for shape in doc.descendants().filter(|n| matches!(n.tag_name().name(), "sp" | "tbl")) {
            if shape.tag_name().name() == "tbl" {
                let text = |c: Node| c.descendants().filter(|t| t.tag_name().name() == "t").filter_map(|t| t.text()).map(escape).collect::<Vec<_>>().join(" ");
                let rows: Vec<Vec<String>> = shape.children().filter(|r| r.tag_name().name() == "tr").map(|r| r.children().filter(|c| c.tag_name().name() == "tc").map(text).collect()).collect();
                if !rows.is_empty() {
                    out.block(&table(&rows), false);
                }
                continue;
            }
            let kind = shape.descendants().find(|n| n.tag_name().name() == "ph").map(|p| attr(p, "type").unwrap_or("body"));
            if matches!(kind, Some("sldNum" | "ftr" | "dt")) {
                continue;
            }
            for p in shape.descendants().filter(|n| n.tag_name().name() == "p") {
                let mut line = Line::default();
                for run in p.children() {
                    match run.tag_name().name() {
                        "r" | "fld" => {
                            let props = child(run, "rPr");
                            let is = |name: &str| props.and_then(|p| attr(p, name)).is_some_and(|v| v == "1" || v == "true");
                            line.push(&escape(child(run, "t").and_then(|t| t.text()).unwrap_or_default()), (is("b"), is("i"), false));
                        }
                        "br" => line.out.push(' '),
                        _ => {}
                    }
                }
                let text = line.end();
                if text.is_empty() {
                    continue;
                }
                match kind {
                    Some("title" | "ctrTitle") => out.block(&format!("# {}", text.replace("**", "")), false),
                    Some("subTitle") => out.block(&format!("## {}", text.replace("**", "")), false),
                    Some(_) => {
                        let level = child(p, "pPr").and_then(|p| attr(p, "lvl")?.parse::<usize>().ok()).unwrap_or(0).min(8);
                        out.block(&format!("{}- {text}", "   ".repeat(level)), true);
                    }
                    None => out.block(&guard(&text), false),
                }
            }
        }
    }
    Some(out.text)
}
