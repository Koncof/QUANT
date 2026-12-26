//! Markdown on pages of a PDF: headings, lists, tables, quotes, code and links.
use crate::paperwork::pdf::{BLUE, INK, Look, Paper, SOFT};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Parser, Tag, TagEnd};
use super::container::Media;
use std::sync::atomic::{AtomicBool, Ordering};

const DEEP: usize = 30;
const PAGES: usize = 1000;
const EDGE: f32 = 50.;

#[derive(Clone, Debug, Default)]
struct Span {
    text: String,
    look: Look,
    strike: bool,
    link: Option<String>,
    /// Address of a picture, its name in the PDF and its size in points.
    image: Option<(String, String, f32, f32)>,
    /// The description of a picture.
    alt: bool,
}
#[derive(Debug)]
enum Block {
    Heading(usize, Vec<Span>),
    Text(Vec<Span>),
    Code(String),
    Rule,
    Next,
    Quote(Vec<Block>),
    List(Option<u64>, Vec<Vec<Block>>),
    Table(Vec<Alignment>, Vec<Vec<Vec<Span>>>),
}

/// Reads blocks until the end of the one that holds them.
fn blocks(events: &mut std::iter::Peekable<Parser>, depth: usize) -> Vec<Block> {
    let mut out = Vec::new();
    while let Some(event) = events.peek() {
        match event {
            Event::End(_) => {
                events.next();
                return out;
            }
            Event::Text(_) | Event::Code(_) | Event::SoftBreak | Event::HardBreak | Event::InlineHtml(_) | Event::TaskListMarker(_) | Event::FootnoteReference(_) | Event::InlineMath(_) | Event::DisplayMath(_)
            | Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. } | Tag::Image { .. } | Tag::Superscript | Tag::Subscript) => {
                // Items of a tight list hold their text directly.
                out.push(Block::Text(spans(events, false)));
                continue;
            }
            _ => {}
        }
        match events.next() {
            Some(Event::Rule) => out.push(Block::Rule),
            Some(Event::Html(text)) if text.trim() == super::word::NEXT => out.push(Block::Next),
            Some(Event::Html(text)) if !text.trim().is_empty() && !text.trim().starts_with("<!--") => out.push(Block::Code(text.trim_end().into())),
            Some(Event::Start(tag)) => match tag {
                Tag::Heading { level, .. } => out.push(Block::Heading(level as usize, spans(events, true))),
                Tag::Paragraph => out.push(Block::Text(spans(events, true))),
                Tag::CodeBlock(kind) => {
                    let mut text = String::new();
                    for event in events.by_ref() {
                        match event {
                            Event::End(TagEnd::CodeBlock) => break,
                            Event::Text(t) => text += &t,
                            _ => {}
                        }
                    }
                    let _: CodeBlockKind = kind;
                    out.push(Block::Code(text.trim_end().into()));
                }
                Tag::List(first) => {
                    let mut items = Vec::new();
                    while let Some(event) = events.next() {
                        match event {
                            Event::Start(Tag::Item) => items.push(blocks(events, depth + 1)),
                            Event::End(TagEnd::List(_)) => break,
                            _ => {}
                        }
                    }
                    out.push(Block::List(first, items));
                }
                Tag::Table(sides) => {
                    let (mut rows, mut row) = (Vec::new(), Vec::new());
                    while let Some(event) = events.next() {
                        match event {
                            Event::Start(Tag::TableCell) => row.push(spans(events, true)),
                            Event::End(TagEnd::TableHead | TagEnd::TableRow) => rows.push(std::mem::take(&mut row)),
                            Event::End(TagEnd::Table) => break,
                            _ => {}
                        }
                    }
                    out.push(Block::Table(sides, rows));
                }
                Tag::BlockQuote(_) if depth < DEEP => {
                    let inner = blocks(events, depth + 1);
                    out.push(Block::Quote(inner));
                }
                _ => out.extend(blocks(events, depth + 1)),
            },
            _ => {}
        }
    }
    out
}

/// Text until the end of its block. Without `whole` it stops before other blocks.
fn spans(events: &mut std::iter::Peekable<Parser>, whole: bool) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    let mut now = Span::default();
    let mut depth = 0;
    let push = |out: &mut Vec<Span>, now: &Span, text: &str, mono: bool| {
        out.push(Span { text: text.into(), look: Look { mono: mono || now.look.mono, ..now.look }, ..now.clone() });
    };
    loop {
        match events.peek() {
            None => return out,
            Some(Event::End(_)) if depth == 0 => {
                if whole {
                    events.next();
                }
                return out;
            }
            Some(Event::Start(t)) if depth == 0 && !matches!(t, Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. } | Tag::Image { .. } | Tag::Superscript | Tag::Subscript) => return out,
            _ => {}
        }
        match events.next() {
            Some(Event::Text(t)) => push(&mut out, &now, &t, false),
            Some(Event::InlineHtml(t)) if matches!(t.trim_end_matches(['/', ' ', '>']), "<br") => push(&mut out, &now, "\n", false),
            Some(Event::Html(t) | Event::InlineHtml(t) | Event::Code(t) | Event::InlineMath(t) | Event::DisplayMath(t)) => push(&mut out, &now, &t, true),
            Some(Event::SoftBreak) => push(&mut out, &now, " ", false),
            Some(Event::HardBreak) => push(&mut out, &now, "\n", false),
            Some(Event::TaskListMarker(done)) => push(&mut out, &now, if done { "[x] " } else { "[ ] " }, true),
            Some(Event::FootnoteReference(t)) => push(&mut out, &now, &format!("[{t}]"), false),
            Some(Event::Start(tag)) => {
                depth += 1;
                match tag {
                    Tag::Strong => now.look.bold = true,
                    Tag::Emphasis => now.look.italic = true,
                    Tag::Strikethrough => now.strike = true,
                    Tag::Link { dest_url, .. } => now.link = Some(dest_url.to_string()),
                    Tag::Image { dest_url, .. } => {
                        out.push(Span { image: Some((dest_url.to_string(), String::new(), 0., 0.)), ..Default::default() });
                        (now.look.italic, now.alt) = (true, true);
                    }
                    _ => {}
                }
            }
            Some(Event::End(tag)) => {
                depth -= 1;
                match tag {
                    TagEnd::Strong => now.look.bold = false,
                    TagEnd::Emphasis => now.look.italic = false,
                    TagEnd::Image => (now.look.italic, now.alt) = (false, false),
                    TagEnd::Strikethrough => now.strike = false,
                    TagEnd::Link => now.link = None,
                    _ => {}
                }
            }
            Some(Event::Rule) | None => {}
        }
    }
}

/// Letters no font here has get a box, so that one emoji can't stop a document.
fn known(paper: &Paper, text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{fe0f}' | '\u{fe0e}' | '\u{feff}' | '\u{1f3fb}'..='\u{1f3ff}'))
        .map(|c| if c == '\n' || paper.has(c) { c } else { '□' })
        .collect()
}

/// Spans divided to rows that fit the width.
fn rows(paper: &Paper, all: &[Span], size: f32, width: f32) -> Vec<Vec<Span>> {
    let mut out: Vec<Vec<Span>> = vec![Vec::new()];
    let mut used = 0.;
    // Pieces between two spaces stay together, even when their look changes.
    let mut word: Vec<Span> = Vec::new();
    let place = |word: &mut Vec<Span>, out: &mut Vec<Vec<Span>>, used: &mut f32| {
        let long: f32 = word.iter().map(|s| paper.measure_look(&s.text, size, s.look)).sum();
        let row = out.last().is_some_and(|r| !r.is_empty());
        if row && *used + long > width {
            if let Some(last) = out.last_mut().and_then(|r| r.last_mut()) {
                last.text.truncate(last.text.trim_end().len());
            }
            out.push(Vec::new());
            *used = 0.;
        }
        for span in word.drain(..) {
            let mut piece = Span { text: String::new(), ..span.clone() };
            for c in span.text.chars() {
                let step = paper.measure_look(c.encode_utf8(&mut [0; 4]), size, span.look);
                if *used + step > width && *used > 0. {
                    if let Some(row) = out.last_mut() {
                        row.push(std::mem::replace(&mut piece, Span { text: String::new(), ..span.clone() }));
                    }
                    out.push(Vec::new());
                    *used = 0.;
                }
                piece.text.push(c);
                *used += step;
            }
            if let Some(row) = out.last_mut().filter(|_| !piece.text.is_empty()) {
                row.push(piece);
            }
        }
    };
    for span in all {
        if let Some((_, name, w, h)) = &span.image {
            if name.is_empty() {
                continue;
            }
            // A picture takes a row and as many empty ones as it is high.
            place(&mut word, &mut out, &mut used);
            if out.last().is_some_and(|r| !r.is_empty()) {
                out.push(Vec::new());
            }
            let high = (paper.height - 2. * EDGE) * 0.9;
            let k = (width / w).min(high / h).min(1.);
            let mut span = span.clone();
            if let Some(i) = &mut span.image {
                (i.2, i.3) = (w * k, h * k);
            }
            if let Some(row) = out.last_mut() {
                row.push(span);
            }
            let step = size * 1.4;
            out.extend(vec![Vec::new(); ((h * k + 4.) / step).ceil().max(1.) as usize]);
            used = 0.;
            continue;
        }
        let text = known(paper, &span.text);
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                place(&mut word, &mut out, &mut used);
                out.push(Vec::new());
                used = 0.;
            }
            for (j, piece) in line.split([' ', '\t']).enumerate() {
                if j > 0 {
                    place(&mut word, &mut out, &mut used);
                    let space = paper.measure_look(" ", size, span.look);
                    if used > 0. && used + space <= width {
                        if let Some(row) = out.last_mut() {
                            row.push(Span { text: " ".into(), ..span.clone() });
                        }
                        used += space;
                    }
                }
                if !piece.is_empty() {
                    word.push(Span { text: piece.into(), ..span.clone() });
                }
            }
        }
    }
    place(&mut word, &mut out, &mut used);
    if all.iter().rfind(|s| s.image.is_some() || !s.text.trim().is_empty()).is_some_and(|s| s.image.as_ref().is_some_and(|i| !i.1.is_empty())) {
        out.pop();
    }
    out
}

struct Writer<'a> {
    paper: Paper,
    y: f32,
    cancel: &'a AtomicBool,
    en: bool,
}
type Done = Result<(), String>;
impl Writer<'_> {
    fn bottom(&self) -> f32 {
        self.paper.height - EDGE
    }
    fn next(&mut self) -> Done {
        if self.cancel.load(Ordering::Relaxed) {
            return Err("×".into());
        }
        if self.paper.pages.len() >= PAGES {
            return Err(if self.en { "The text takes over 1,000 pages." } else { "Text má přes 1 000 stránek." }.into());
        }
        self.paper.pages.push(String::new());
        self.y = EDGE;
        Ok(())
    }
    /// Starts a new page when so much does not fit.
    fn need(&mut self, high: f32) -> Done {
        if self.y + high > self.bottom() && self.y > EDGE { self.next() } else { Ok(()) }
    }
    fn row(&mut self, spans: &[Span], x: f32, base: f32, size: f32, color: [f32; 3]) -> Done {
        let mut x = x;
        for span in spans {
            if let Some((_, name, w, h)) = &span.image {
                self.paper.place(name, x, base - size + 2., *w, *h);
                continue;
            }
            let long = self.paper.measure_look(&span.text, size, span.look);
            let color = if span.link.is_some() { BLUE } else { color };
            if span.look.mono {
                self.paper.fill(x - 0.5, base - size * 0.82, long + 1., size * 1.1, [0.95, 0.95, 0.96]);
            }
            self.paper.run(x, base, size, color, span.look, &span.text)?;
            if span.strike {
                self.paper.fill(x, base - size * 0.3, long, size * 0.06, color);
            }
            if let Some(link) = &span.link {
                self.paper.fill(x, base + size * 0.14, long, size * 0.05, BLUE);
                self.paper.link(x, base - size, long, size * 1.3, link);
            }
            x += long;
        }
        Ok(())
    }
    fn text(&mut self, spans: &[Span], x: f32, width: f32, size: f32, color: [f32; 3]) -> Done {
        for row in rows(&self.paper, spans, size, width) {
            let picture = row.iter().find_map(|s| Some(s.image.as_ref()?.3 + 4.));
            self.need(picture.unwrap_or(size * 1.45))?;
            self.row(&row, x, self.y + size, size, color)?;
            self.y += size * 1.45;
        }
        Ok(())
    }
    fn table(&mut self, sides: &[Alignment], all: &[Vec<Vec<Span>>], x: f32, width: f32) -> Done {
        let columns = all.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return Ok(());
        }
        let pad = 5.;
        let bold: Vec<Vec<Span>> = all[0].iter().map(|c| c.iter().cloned().map(|mut s| { s.look.bold = true; s }).collect()).collect();
        let cell = |r: usize, c: usize| if r == 0 { bold.get(c) } else { all[r].get(c) }.map(Vec::as_slice).unwrap_or_default();
        // The widest cell and the longest word decide, smaller letters help many columns.
        let sizes = [10., 9., 8., 7., 6.];
        let mut fit = (6., vec![width / columns as f32; columns]);
        let mut narrow = Vec::new();
        for size in sizes {
            let measure = |c: usize| {
                let (mut line, mut word) = (0_f32, 0_f32);
                for r in 0..all.len() {
                    line = line.max(cell(r, c).iter().map(|s| s.image.as_ref().map_or_else(|| self.paper.measure_look(&s.text, size, s.look), |i| if i.1.is_empty() { 0. } else { i.2 })).sum());
                    for s in cell(r, c) {
                        word = s.text.split_whitespace().map(|w| self.paper.measure_look(w, size, s.look)).fold(word, f32::max);
                    }
                }
                (line + 2. * pad + 1., word.min(width / 3.) + 2. * pad + 1.)
            };
            let needs: Vec<(f32, f32)> = (0..columns).map(measure).collect();
            let (full, least) = (needs.iter().map(|n| n.0).sum::<f32>(), needs.iter().map(|n| n.1).sum::<f32>());
            if full <= width {
                // Short tables stay narrow, others take the whole width.
                let k = if full > width * 0.7 { width / full } else { 1. };
                fit = (size, needs.iter().map(|n| n.0 * k).collect());
                break;
            }
            if least <= width {
                // Short columns keep one line, the long ones share the rest.
                let mut done: Vec<Option<f32>> = vec![None; columns];
                loop {
                    let open = done.iter().filter(|d| d.is_none()).count();
                    let share = (width - done.iter().flatten().sum::<f32>()) / open.max(1) as f32;
                    let Some(c) = (0..columns).find(|c| done[*c].is_none() && (needs[*c].0 <= share || needs[*c].1 > share)) else {
                        fit = (size, done.iter().map(|d| d.unwrap_or(share)).collect());
                        break;
                    };
                    done[c] = Some(if needs[c].0 <= share { needs[c].0 } else { needs[c].1 });
                }
                break;
            }
            narrow = needs.iter().map(|n| n.1).collect();
            if size > sizes[4] {
                narrow.clear();
            }
        }
        // Too many columns go in more tables, each with the first column again.
        if columns > 2 && !narrow.is_empty() {
            let mut from = 1;
            while from < columns {
                let mut to = from;
                let mut used = narrow[0];
                while to < columns && (to == from || used + narrow[to] <= width) {
                    used += narrow[to];
                    to += 1;
                }
                let pick = |r: &Vec<Vec<Span>>| std::iter::once(0).chain(from..to).map(|c| r.get(c).cloned().unwrap_or_default()).collect::<Vec<_>>();
                let part: Vec<Vec<Vec<Span>>> = all.iter().map(pick).collect();
                let part_sides: Vec<Alignment> = std::iter::once(0).chain(from..to).map(|c| sides.get(c).copied().unwrap_or(Alignment::None)).collect();
                if from > 1 {
                    self.y += 14.;
                }
                if to - from + 1 >= columns {
                    break;
                }
                self.table(&part_sides, &part, x, width)?;
                from = to;
            }
            if from >= columns {
                return Ok(());
            }
        }
        let (size, wide) = fit;
        let step = size * 1.4;
        let laid: Vec<Vec<Vec<Vec<Span>>>> = (0..all.len()).map(|r| (0..columns).map(|c| rows(&self.paper, cell(r, c), size, (wide[c] - 2. * pad).max(size))).collect()).collect();
        let lines = |r: usize| laid[r].iter().map(Vec::len).max().unwrap_or(1).max(1);
        let page = self.bottom() - EDGE;
        let head = lines(0) as f32 * step + 2. * pad;
        let repeat = head < page / 3.;
        let total: f32 = wide.iter().sum();
        let mut r = 0;
        let mut from = 0;
        while r < all.len() {
            let left = lines(r) - from;
            let high = left as f32 * step + 2. * pad;
            let alone = r == 0 && all.len() > 1;
            if self.y + high + if alone { step + 2. * pad } else { 0. } > self.bottom() && self.y > EDGE + 1. && (high <= page - head || self.bottom() - self.y < step * 2. + 2. * pad) {
                self.next()?;
                if repeat && r > 0 {
                    self.line(&laid[0], sides, &wide, x, size, step, pad, 0, lines(0), true)?;
                }
            }
            let room = (((self.bottom() - self.y - 2. * pad) / step).floor() as usize).max(1);
            let take = left.min(room);
            self.line(&laid[r], sides, &wide, x, size, step, pad, from, take, r == 0)?;
            from += take;
            if from >= lines(r) {
                r += 1;
                from = 0;
            } else {
                self.next()?;
            }
        }
        let _ = total;
        Ok(())
    }
    #[allow(clippy::too_many_arguments)]
    fn line(&mut self, cells: &[Vec<Vec<Span>>], sides: &[Alignment], wide: &[f32], x: f32, size: f32, step: f32, pad: f32, from: usize, take: usize, head: bool) -> Done {
        let high = take as f32 * step + 2. * pad;
        let total: f32 = wide.iter().sum();
        if head {
            self.paper.fill(x, self.y, total, high, [0.93, 0.94, 0.96]);
        }
        let mut left = x;
        for (c, cell) in cells.iter().enumerate() {
            for (i, row) in cell.iter().skip(from).take(take).enumerate() {
                let long: f32 = row.iter().map(|s| s.image.as_ref().map_or_else(|| self.paper.measure_look(&s.text, size, s.look), |i| i.2)).sum();
                let gap = wide[c] - 2. * pad - long;
                let shift = match sides.get(c) {
                    Some(Alignment::Right) => gap.max(0.),
                    Some(Alignment::Center) => gap.max(0.) / 2.,
                    _ => 0.,
                };
                self.row(row, left + pad + shift, self.y + pad + i as f32 * step + size, size, INK)?;
            }
            left += wide[c];
        }
        let bottom = self.y + high;
        self.paper.fill(x, bottom, total, 0.5, [0.75, 0.78, 0.82]);
        if head {
            self.paper.fill(x, self.y, total, 0.5, [0.75, 0.78, 0.82]);
        }
        self.y = bottom + 0.5;
        Ok(())
    }
    fn blocks(&mut self, all: &[Block], x: f32, width: f32, close: bool) -> Done {
        let width = width.max(60.);
        for (i, block) in all.iter().enumerate() {
            let gap = if i == 0 { 0. } else if close { 3. } else { 9. };
            if self.y > EDGE {
                self.y += gap;
            }
            match block {
                Block::Heading(level, spans) => {
                    let size = [23., 18., 15., 13., 12., 11.][level - 1];
                    let title: String = spans.iter().map(|s| s.text.as_str()).collect();
                    let spans: Vec<Span> = spans.iter().cloned().map(|mut s| { s.look.bold = true; s }).collect();
                    if self.y > EDGE {
                        self.y += size * 0.4;
                    }
                    // A heading never stays alone at the end of a page.
                    let count = rows(&self.paper, &spans, size, width).len() as f32;
                    self.need((count * size * 1.45 + 34.).min(300.))?;
                    self.paper.mark(*level, &title, (self.y - 6.).max(0.));
                    self.text(&spans, x, width, size, BLUE)?;
                }
                Block::Text(spans) => self.text(spans, x, width, 11., INK)?,
                Block::Code(text) => {
                    let look = Look { mono: true, ..Default::default() };
                    let size = 9.;
                    for line in text.lines() {
                        let text = known(&self.paper, &line.replace('\t', "    ")).replace(' ', "\u{a0}");
                        let parts = rows(&self.paper, &[Span { text, look, ..Default::default() }], size, width - 12.);
                        for part in parts {
                            self.need(size * 1.4)?;
                            self.paper.fill(x, self.y, width, size * 1.4 + 0.3, [0.95, 0.95, 0.96]);
                            let mut at = x + 6.;
                            for s in part {
                                self.paper.run(at, self.y + size, size, INK, look, &s.text)?;
                                at += self.paper.measure_look(&s.text, size, look);
                            }
                            self.y += size * 1.4;
                        }
                    }
                }
                Block::Rule => {
                    self.need(12.)?;
                    self.paper.fill(x, self.y + 5., width, 0.7, [0.75, 0.78, 0.82]);
                    self.y += 11.;
                }
                Block::Next => {
                    if self.y > EDGE {
                        self.next()?;
                    }
                }
                Block::Quote(inner) => {
                    let (page, top) = (self.paper.pages.len(), self.y);
                    self.blocks(inner, x + 14., width - 14., false)?;
                    // The line at the side goes over every page of the quote.
                    let last = self.paper.pages.len();
                    for n in page..=last {
                        let from = if n == page { top } else { EDGE };
                        let to = if n == last { self.y } else { self.bottom() };
                        self.paper.fill_on(n - 1, x + 2., from, 2.5, (to - from).max(0.), [0.70, 0.76, 0.86]);
                    }
                }
                Block::List(first, items) => {
                    let marks: Vec<String> = (0..items.len()).map(|i| first.map_or_else(|| "•".into(), |n| format!("{}.", n.saturating_add(i as u64)))).collect();
                    let wide = marks.iter().map(|m| self.paper.measure(m, 11.)).fold(8., f32::max) + 8.;
                    for (i, item) in items.iter().enumerate() {
                        if i > 0 {
                            self.y += 2.;
                        }
                        self.need(16.)?;
                        let mark = &marks[i];
                        let at = x + wide - 7. - self.paper.measure(mark, 11.);
                        self.paper.run(at, self.y + 11., 11., SOFT, Look::default(), mark)?;
                        if item.is_empty() {
                            self.y += 16.;
                        }
                        self.blocks(item, x + wide, width - wide, true)?;
                    }
                }
                Block::Table(sides, rows) => self.table(sides, rows, x, width)?,
            }
        }
        Ok(())
    }
}

fn each_span(all: &mut [Block], f: &mut dyn FnMut(&mut Vec<Span>)) {
    for block in all {
        match block {
            Block::Heading(_, s) | Block::Text(s) => f(s),
            Block::Quote(inner) => each_span(inner, f),
            Block::List(_, items) => items.iter_mut().for_each(|i| each_span(i, f)),
            Block::Table(_, rows) => rows.iter_mut().flatten().for_each(&mut *f),
            Block::Code(_) | Block::Rule | Block::Next => {}
        }
    }
}
/// Puts pictures of these spans in the PDF. One that can't be read keeps its description.
fn pictures(spans: &mut Vec<Span>, paper: &mut Paper, media: &Media) {
    use base64::Engine as _;
    let mut i = 0;
    while i < spans.len() {
        let Some(image) = &mut spans[i].image else {
            i += 1;
            continue;
        };
        let source = image.0.clone();
        let (path, size) = source.strip_prefix("doc:").map_or((source.as_str(), None), |p| p.rsplit_once('#').map_or((p, None), |(p, s)| (p, s.split_once('x'))));
        let inline = source.strip_prefix("data:image/").and_then(|d| {
            let (kind, data) = d.split_once(',')?;
            if !kind.contains("base64") {
                return Some(percent_encoding::percent_decode_str(data).collect());
            }
            let clean: String = data.replace("%2B", "+").replace("%2F", "/").replace("%3D", "=").chars().filter(|c| !c.is_whitespace()).collect();
            base64::engine::general_purpose::STANDARD.decode(clean).ok()
        });
        let found = inline.as_deref().or_else(|| media.get(path).map(Vec::as_slice)).and_then(|b| paper.picture(path, b));
        if let Some((name, w, h)) = found {
            let asked = size.and_then(|(w, h)| Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?))).filter(|s| s.0 > 1. && s.1 > 1.);
            let (w, h) = asked.unwrap_or((w * 0.75, h * 0.75));
            (image.1, image.2, image.3) = (name, w.max(1.), h.max(1.));
            // Its description is for those who don't see it.
            while spans.get(i + 1).is_some_and(|s| s.alt) {
                spans.remove(i + 1);
            }
        }
        i += 1;
    }
}

/// A PDF from Markdown. `wide` turns the paper for tables with many columns.
pub fn pdf(text: &str, wide: bool, media: &Media, en: bool, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
    if text.trim().is_empty() || text.len() > 20_000_000 {
        return Err(if en { "The document is empty or too long." } else { "Dokument je prázdný nebo příliš dlouhý." }.into());
    }
    let (w, h) = if wide { (842., 595.) } else { (595., 842.) };
    let mut writer = Writer { paper: Paper::new(w, h, en)?, y: EDGE, cancel, en };
    let mut events = crate::markdown::parser(text).peekable();
    let mut all = Vec::new();
    while events.peek().is_some() {
        all.extend(blocks(&mut events, 0));
    }
    each_span(&mut all, &mut |spans| pictures(spans, &mut writer.paper, media));
    writer.blocks(&all, EDGE, w - 2. * EDGE, false)?;
    let total = writer.paper.pages.len();
    if total > 1 {
        for n in 0..total {
            writer.paper.at = Some(n);
            let text = format!("{} / {total}", n + 1);
            let x = (w - writer.paper.measure(&text, 8.5)) / 2.;
            writer.paper.text(x, h - 25., 8.5, SOFT, false, &text)?;
        }
        writer.paper.at = None;
    }
    writer.paper.finish()
}
