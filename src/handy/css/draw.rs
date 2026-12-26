//! Lays the sample page out with Taffy and turns it to shapes for egui.
use super::style::{Child, Element, INHERITED, Rule, Size as Len, Units, Values, cascade, divide, length};
use eframe::egui::{Align, Color32, CornerRadius, FontFamily, FontId, Mesh, Rect, Shape, Stroke, StrokeKind, Vec2, epaint, pos2, text::LayoutJob, text::TextFormat, vec2};
use std::{collections::HashMap, sync::Arc};
use taffy::prelude::{AvailableSpace, NodeId, TaffyTree};
use taffy::style::{self as t, Dimension, LengthPercentage, LengthPercentageAuto};
use taffy::style_helpers::{TaffyAuto, TaffyZero};

/// What browsers draw without any CSS.
pub const PLAIN: &str = r#"
html,body,div,main,header,footer,nav,article,section,aside,form,p,h1,h2,h3,h4,h5,h6,ul,ol,blockquote,fieldset,legend,caption,pre,figure,figcaption,hr{display:block}
html{color:#000;font-size:16px;line-height:normal;background-color:#fff}
body{margin:8px}
p,ul,ol,pre{margin:1em 0} blockquote,figure{margin:1em 40px}
h1{font-size:2em;margin:.67em 0} h2{font-size:1.5em;margin:.83em 0} h3{font-size:1.17em;margin:1em 0} h4{margin:1.33em 0} h5{font-size:.83em;margin:1.67em 0} h6{font-size:.67em;margin:2.33em 0}
h1,h2,h3,h4,h5,h6,b,strong,th{font-weight:bold} i,em,cite{font-style:italic} code,kbd,samp,pre{font-family:monospace;font-size:.85em} small{font-size:.83em}
ul,ol{padding-left:40px} ul{list-style-type:disc} ol{list-style-type:decimal} li{display:list-item}
a{color:#0000ee;text-decoration:underline} hr{border-top:1px solid #888;margin:.5em 0}
table{display:table;border-spacing:2px} td,th{display:table-cell;padding:1px} th{text-align:center} caption{text-align:center} tr{display:table-row} thead,tbody,tfoot{display:table-row-group}
fieldset{margin:0 2px;padding:.35em .75em .625em;border:2px solid #c0c0c0} legend{padding:0 2px}
input,select,textarea,button{display:inline-block;font-size:13.333px;font-weight:normal;font-style:normal;line-height:normal;letter-spacing:normal;text-transform:none;text-align:left;color:#000;background-color:#fff;border:1px solid #767676;border-radius:3px;padding:2px 4px}
input{width:165px} textarea{width:180px;white-space:pre-wrap} select{box-sizing:border-box}
input[type=radio],input[type=checkbox]{width:13px;height:13px;margin:3px;padding:0;box-sizing:border-box;border-color:#767676} input[type=radio]{border-radius:50%}
button{box-sizing:border-box;padding:2px 7px;text-align:center;background-color:#efefef}
"#;

pub fn color(text: &str, now: Color32) -> Option<Color32> {
    let text = text.trim().to_ascii_lowercase();
    match text.as_str() {
        "currentcolor" => return Some(now),
        "transparent" => return Some(Color32::TRANSPARENT),
        _ => {}
    }
    let inner = |name: &str| text.strip_prefix(name)?.strip_prefix('(')?.strip_suffix(')').map(|s| s.replace(['/', ','], " ").split_whitespace().map(str::to_owned).collect::<Vec<_>>());
    if let Some(v) = inner("oklch").or_else(|| inner("oklab")) {
        let n = |i: usize, whole: f32| v.get(i).and_then(|s| s.strip_suffix('%').map_or_else(|| s.trim_end_matches("deg").parse::<f32>().ok(), |p| p.parse::<f32>().ok().map(|p| p / 100. * whole)));
        let (l, a, b) = if text.starts_with("oklch") { let (c, h) = (n(1, 0.4)?, n(2, 360.)?.to_radians()); (n(0, 1.)?, c * h.cos(), c * h.sin()) } else { (n(0, 1.)?, n(1, 0.4)?, n(2, 0.4)?) };
        let cube = |x: f32, y: f32| (l + x * a + y * b).powi(3);
        let (l, m, s) = (cube(0.396_337_78, 0.215_803_76), cube(-0.105_561_346, -0.063_854_17), cube(-0.089_484_18, -1.291_485_5));
        let out = |x: f32| { let x = x.clamp(0., 1.); ((if x <= 0.003_130_8 { x * 12.92 } else { 1.055 * x.powf(1. / 2.4) - 0.055 }) * 255.).round() as u8 };
        return Some(Color32::from_rgba_unmultiplied(out(4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s), out(-1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s), out(-0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s), (n(3, 1.).unwrap_or(1.).clamp(0., 1.) * 255.).round() as u8));
    }
    if let Some(v) = text.strip_prefix("color-mix(").and_then(|s| s.strip_suffix(')')) {
        let parts = divide(v, |c| c == ',');
        let part = |s: &str| { let w: Vec<&str> = divide(s.trim(), char::is_whitespace); let share = w.iter().find_map(|w| w.strip_suffix('%')?.parse::<f32>().ok()); Some((color(w.iter().find(|w| !w.ends_with('%'))?, now)?, share)) };
        let (a, b) = (part(parts.get(1)?)?, part(parts.get(2)?)?);
        let k = a.1.unwrap_or_else(|| 100. - b.1.unwrap_or(50.)) / 100.;
        return Some(mix(b.0, a.0, k.clamp(0., 1.)));
    }
    let c: svgtypes::Color = text.parse().ok()?;
    Some(Color32::from_rgba_unmultiplied(c.red, c.green, c.blue, c.alpha))
}
fn mix(a: Color32, b: Color32, k: f32) -> Color32 {
    let (x, y) = (a.to_srgba_unmultiplied(), b.to_srgba_unmultiplied());
    let alpha = f32::from(x[3]) * (1. - k) + f32::from(y[3]) * k;
    let one = |i: usize| if alpha <= 0. { 0. } else { (f32::from(x[i]) * f32::from(x[3]) * (1. - k) + f32::from(y[i]) * f32::from(y[3]) * k) / alpha };
    Color32::from_rgba_unmultiplied(one(0).round() as u8, one(1).round() as u8, one(2).round() as u8, alpha.round() as u8)
}

#[derive(Default, Clone)]
struct Look {
    fill: Color32,
    /// Angle in degrees and colours with their place.
    gradient: Option<(f32, Vec<(f32, Color32)>)>,
    border: [(f32, Color32, bool); 4],
    radius: [f32; 4],
    shadow: Vec<([f32; 4], Color32)>,
    opacity: f32,
    clip: bool,
    hidden: bool,
    marker: Option<(String, f32, Color32)>,
}
enum Leaf {
    Box,
    /// The text and heavier letters over it, their side and a shift down.
    Text(LayoutJob, Option<LayoutJob>, Align, f32),
    /// Round or square mark of a field, whether it is on, and its colour.
    Mark(bool, Color32),
}
struct Boxed {
    look: Look,
    leaf: Leaf,
}
enum Piece {
    Run(String, Values),
    Atom(NodeId),
    Block(NodeId),
}
pub struct Page {
    /// Shapes with the area that cuts them.
    pub shapes: Vec<(Option<Rect>, Shape)>,
    pub size: Vec2,
    pub fill: Color32,
}
struct Maker<'a> {
    all: &'a [Element],
    sheets: &'a [Vec<Rule>],
    width: f32,
    tree: TaffyTree<usize>,
    boxes: Vec<Boxed>,
    rem: f32,
    canvas: Color32,
    /// How deep inside of one another elements are.
    depth: usize,
}
fn value<'a>(v: &'a Values, name: &str) -> &'a str {
    v.get(name).map_or("", |s| s.trim())
}

impl Maker<'_> {
    fn units(&self, v: &Values) -> Units {
        Units { em: v.get("font-size").and_then(|s| s.strip_suffix("px")?.parse().ok()).unwrap_or(16.), rem: self.rem, wide: self.width, high: 700. }
    }
    /// All values of an element, its letters already in pixels.
    fn values(&mut self, at: usize, made: Option<&str>, parent: Option<&Values>) -> Values {
        let mut v = cascade(self.sheets, self.all, at, made, parent, self.width);
        let up = parent.map_or(16., |p| self.units(p).em);
        let base = Units { em: up, rem: self.rem, wide: self.width, high: 700. };
        let size = match value(&v, "font-size") {
            "" => up,
            "xx-small" => 9., "x-small" => 10., "small" => 13., "medium" => 16., "large" => 18., "x-large" => 24., "xx-large" => 32.,
            "smaller" => up / 1.2, "larger" => up * 1.2,
            text => length(text, &base).map_or(up, |l| l.px + l.part * up),
        }.clamp(1., 300.);
        v.insert("font-size".into(), format!("{size}px"));
        // A plain number of lines stays a number, other heights are counted now.
        let line = value(&v, "line-height").to_owned();
        if line.parse::<f32>().is_err() && let Some(l) = length(&line, &Units { em: size, ..base }) {
            v.insert("line-height".into(), format!("{}px", l.px + l.part * size));
        }
        if at == 0 && made.is_none() { self.rem = size; }
        let space = value(&v, "letter-spacing").to_owned();
        if let Some(l) = length(&space, &Units { em: size, ..base }) { v.insert("letter-spacing".into(), format!("{}px", l.px)); }
        v
    }
    fn ink(&self, v: &Values) -> Color32 {
        color(value(v, "color"), Color32::BLACK).unwrap_or(Color32::BLACK)
    }
    fn look(&self, v: &Values) -> Look {
        let (u, ink) = (self.units(v), self.ink(v));
        let mut out = Look { fill: color(value(v, "background-color"), ink).unwrap_or(Color32::TRANSPARENT), opacity: value(v, "opacity").parse::<f32>().unwrap_or(1.).clamp(0., 1.), ..Default::default() };
        out.clip = matches!(value(v, "overflow"), "hidden" | "clip" | "auto" | "scroll");
        out.hidden = value(v, "visibility") == "hidden";
        for (i, side) in ["top", "right", "bottom", "left"].iter().enumerate() {
            let kind = value(v, &format!("border-{side}-style"));
            if !matches!(kind, "" | "none" | "hidden") {
                out.border[i] = (self.border(v, side), color(value(v, &format!("border-{side}-color")), ink).unwrap_or(ink), matches!(kind, "dashed" | "dotted"));
            }
        }
        for (i, corner) in ["top-left", "top-right", "bottom-right", "bottom-left"].iter().enumerate() {
            // A part of the box is known only when it is drawn, so it is kept below zero.
            out.radius[i] = length(value(v, &format!("border-{corner}-radius")).split_whitespace().next().unwrap_or(""), &u).map_or(0., |l| if l.part > 0. { -l.part } else { l.px.max(0.) });
        }
        let shadow = value(v, "box-shadow");
        for one in divide(shadow, |c| c == ',') {
            let words: Vec<&str> = divide(one.trim(), char::is_whitespace);
            let sizes: Vec<f32> = words.iter().filter_map(|w| length(w, &u)).map(|l| l.px).collect();
            if sizes.len() >= 2 && !words.contains(&"inset") {
                let shade = words.iter().filter(|w| length(w, &u).is_none()).find_map(|w| color(w, ink)).unwrap_or(ink);
                out.shadow.push(([sizes[0], sizes[1], sizes.get(2).copied().unwrap_or(0.), sizes.get(3).copied().unwrap_or(0.)], shade));
            }
        }
        out.gradient = gradient(value(v, "background-image"), ink, &u);
        out
    }
    fn border(&self, v: &Values, side: &str) -> f32 {
        if matches!(value(v, &format!("border-{side}-style")), "" | "none" | "hidden") {
            return 0.;
        }
        match value(v, &format!("border-{side}-width")) { "thin" => 1., "medium" | "" => 3., "thick" => 5., w => length(w, &self.units(v)).map_or(0., |l| l.px.max(0.)) }
    }
    fn style(&self, v: &Values) -> t::Style {
        let u = self.units(v);
        let get = |name: &str| length(value(v, name), &u);
        // Points together with a part of the box: the box is taken as wide as the window.
        let flat = |l: Len| if l.part == 0. { (l.px, false) } else if l.px == 0. { (l.part, true) } else { (l.px + l.part * self.width, false) };
        let part = |name: &str| get(name).map(flat).map_or(LengthPercentage::ZERO, |(n, p)| if p { LengthPercentage::percent(n.max(0.)) } else { LengthPercentage::length(n.max(0.)) });
        let auto = |name: &str, or: LengthPercentageAuto| match value(v, name) { "auto" => LengthPercentageAuto::AUTO, _ => get(name).map(flat).map_or(or, |(n, p)| if p { LengthPercentageAuto::percent(n) } else { LengthPercentageAuto::length(n) }) };
        let size = |name: &str| get(name).map(flat).map_or(Dimension::AUTO, |(n, p)| if p { Dimension::percent(n.max(0.)) } else { Dimension::length(n.max(0.)) });
        let four = |f: &dyn Fn(&str) -> LengthPercentageAuto| taffy::Rect { left: f("left"), right: f("right"), top: f("top"), bottom: f("bottom") };
        let items = |name: &str| match value(v, name) { "start" | "flex-start" | "left" | "self-start" => Some(t::AlignItems::START), "end" | "flex-end" | "right" | "self-end" => Some(t::AlignItems::END), "center" => Some(t::AlignItems::CENTER), "baseline" => Some(t::AlignItems::BASELINE), "stretch" => Some(t::AlignItems::STRETCH), _ => None };
        let content = |name: &str| match value(v, name) { "start" | "flex-start" | "left" => t::AlignContent::START, "end" | "flex-end" | "right" => t::AlignContent::END, "center" => t::AlignContent::CENTER, "space-between" => t::AlignContent::SPACE_BETWEEN, "space-around" => t::AlignContent::SPACE_AROUND, "space-evenly" => t::AlignContent::SPACE_EVENLY, "stretch" => t::AlignContent::STRETCH, _ => t::AlignContent::NORMAL };
        let mut s = t::Style {
            display: match value(v, "display") { "flex" | "inline-flex" => t::Display::Flex, "grid" | "inline-grid" => t::Display::Grid, _ => t::Display::Block },
            box_sizing: if value(v, "box-sizing") == "border-box" { t::BoxSizing::BorderBox } else { t::BoxSizing::ContentBox },
            position: if matches!(value(v, "position"), "absolute" | "fixed") { t::Position::Absolute } else { t::Position::Relative },
            size: taffy::Size { width: size("width"), height: size("height") },
            min_size: taffy::Size { width: auto("min-width", LengthPercentageAuto::AUTO), height: auto("min-height", LengthPercentageAuto::AUTO) },
            max_size: taffy::Size { width: auto("max-width", LengthPercentageAuto::AUTO), height: auto("max-height", LengthPercentageAuto::AUTO) },
            margin: four(&|s| auto(&format!("margin-{s}"), LengthPercentageAuto::ZERO)),
            padding: taffy::Rect { left: part("padding-left"), right: part("padding-right"), top: part("padding-top"), bottom: part("padding-bottom") },
            border: taffy::Rect { left: LengthPercentage::length(self.border(v, "left")), right: LengthPercentage::length(self.border(v, "right")), top: LengthPercentage::length(self.border(v, "top")), bottom: LengthPercentage::length(self.border(v, "bottom")) },
            gap: taffy::Size { width: part("column-gap"), height: part("row-gap") },
            align_self: items("align-self"),
            justify_self: items("justify-self"),
            align_content: content("align-content"),
            justify_content: content("justify-content"),
            flex_direction: match value(v, "flex-direction") { "column" => t::FlexDirection::Column, "row-reverse" => t::FlexDirection::RowReverse, "column-reverse" => t::FlexDirection::ColumnReverse, _ => t::FlexDirection::Row },
            flex_wrap: match value(v, "flex-wrap") { "wrap" => t::FlexWrap::Wrap, "wrap-reverse" => t::FlexWrap::WrapReverse, _ => t::FlexWrap::NoWrap },
            flex_basis: size("flex-basis"),
            flex_grow: value(v, "flex-grow").parse::<f32>().unwrap_or(0.).max(0.),
            flex_shrink: value(v, "flex-shrink").parse::<f32>().unwrap_or(1.).max(0.),
            aspect_ratio: ratio(value(v, "aspect-ratio")),
            grid_template_columns: tracks(value(v, "grid-template-columns"), &u),
            grid_template_rows: tracks(value(v, "grid-template-rows"), &u),
            grid_column: lines(v, "column"),
            grid_row: lines(v, "row"),
            grid_auto_flow: match value(v, "grid-auto-flow") { f if f.contains("column") => t::GridAutoFlow::Column, f if f.contains("dense") => t::GridAutoFlow::RowDense, _ => t::GridAutoFlow::Row },
            ..Default::default()
        };
        if value(v, "position") != "static" && !value(v, "position").is_empty() { s.inset = four(&|s| auto(s, LengthPercentageAuto::AUTO)); }
        if let Some(a) = items("align-items") { s.align_items = a; }
        if let Some(a) = items("justify-items") { s.justify_items = a; }
        s
    }
    fn node(&mut self, style: t::Style, look: Look, leaf: Leaf, children: &[NodeId]) -> Option<NodeId> {
        self.boxes.push(Boxed { look, leaf });
        let at = self.boxes.len() - 1;
        let node = if children.is_empty() { self.tree.new_leaf_with_context(style, at).ok()? } else { let n = self.tree.new_with_children(style, children).ok()?; self.tree.set_node_context(n, Some(at)).ok()?; n };
        Some(node)
    }
    /// Letters of the runs joined to one text. `None` when there is nothing to see.
    fn text(&mut self, runs: Vec<(String, Values)>, around: &Values) -> Option<NodeId> {
        let side = match value(around, "text-align") { "center" => Align::Center, "right" | "end" => Align::RIGHT, _ => Align::LEFT };
        let mut jobs = [LayoutJob { halign: side, ..Default::default() }, LayoutJob { halign: side, ..Default::default() }];
        let mut space = true;
        let mut heavy = false;
        let mut shift = 0.;
        let count = runs.len();
        for (n, (raw, v)) in runs.into_iter().enumerate() {
            let keep = value(&v, "white-space").starts_with("pre");
            let mut text = String::new();
            for c in raw.chars() {
                if keep || c == '\u{2028}' { space = false; text.push(if c == '\u{2028}' { '\n' } else { c }); if c == '\u{2028}' { space = true; } continue }
                if c.is_whitespace() && c != '\u{a0}' { if !space { text.push(' '); } space = true; } else { text.push(c); space = false; }
            }
            if n + 1 == count && !keep { text.truncate(text.trim_end_matches(' ').len()); }
            match value(&v, "text-transform") { "uppercase" => text = text.to_uppercase(), "lowercase" => text = text.to_lowercase(), "capitalize" => { let mut start = true; text = text.chars().map(|c| { let out = if start { c.to_uppercase().next().unwrap_or(c) } else { c }; start = c.is_whitespace(); out }).collect(); } _ => {} }
            if text.is_empty() { continue }
            let (u, ink) = (self.units(&v), self.ink(&v));
            let mono = ["mono", "consolas", "courier"].iter().any(|m| value(&v, "font-family").to_lowercase().contains(m));
            let line = value(&v, "line-height");
            let high = line.parse::<f32>().map_or_else(|_| length(line, &u).map_or(u.em * 1.3, |l| l.px), |k| k * u.em).clamp(1., 600.);
            shift = f32::max(shift, (high - u.em * 1.2) / 2.);
            let decoration = value(&v, "text-decoration-line");
            let thin = Stroke::new((u.em / 16.).max(1.), ink);
            let own = color(value(&v, "background-color"), ink).filter(|_| !INHERITED.contains(&"background-color")).unwrap_or(Color32::TRANSPARENT);
            let format = TextFormat {
                font_id: FontId::new(u.em, if mono { FontFamily::Monospace } else { FontFamily::Proportional }),
                extra_letter_spacing: length(value(&v, "letter-spacing"), &u).map_or(0., |l| l.px),
                line_height: Some(high),
                color: ink,
                background: own,
                italics: value(&v, "font-style") == "italic" || value(&v, "font-style") == "oblique",
                underline: if decoration == "underline" { thin } else { Stroke::NONE },
                strikethrough: if decoration == "line-through" { thin } else { Stroke::NONE },
                ..Default::default()
            };
            let bold = matches!(value(&v, "font-weight"), "bold" | "bolder") || value(&v, "font-weight").parse::<u32>().is_ok_and(|w| w >= 600);
            heavy |= bold;
            jobs[0].append(&text, 0., format.clone());
            jobs[1].append(&text, 0., TextFormat { color: if bold { ink } else { Color32::TRANSPARENT }, background: Color32::TRANSPARENT, underline: Stroke::NONE, strikethrough: Stroke::NONE, ..format });
        }
        // Letters of all sizes stand on one line. egui aligns the ends of their rows, so
        // smaller letters get a row that is shorter only by the difference above the line.
        let largest = jobs[0].sections.iter().map(|s| (s.format.font_id.size, s.format.line_height.unwrap_or(0.))).fold((0., 0.), |a: (f32, f32), b| if b.0 > a.0 { b } else { a });
        for s in jobs.iter_mut().flat_map(|j| &mut j.sections) {
            s.format.line_height = Some((largest.1 - (largest.0 - s.format.font_id.size)).max(1.));
        }
        if jobs[0].text.trim_matches(' ').is_empty() { return None }
        if value(around, "white-space") == "nowrap" || value(around, "white-space") == "pre" { jobs.iter_mut().for_each(|j| j.wrap.max_width = -1.); }
        let [job, bold] = jobs;
        let look = Look { opacity: 1., ..Default::default() };
        self.node(t::Style::default(), look, Leaf::Text(job, heavy.then_some(bold), side, shift.max(0.)), &[])
    }
    /// What stands in an element: runs of text and boxes.
    fn pieces(&mut self, at: usize, v: &Values, out: &mut Vec<Piece>) {
        self.made(at, "before", v, out);
        for child in &self.all[at].children {
            match child {
                Child::Text(text) => out.push(Piece::Run(text.clone(), v.clone())),
                Child::Element(e) => {
                    if self.all[*e].tag == "br" { out.push(Piece::Run("\u{2028}".into(), v.clone())); continue }
                    let mut own = self.values(*e, None, Some(v));
                    // Everything directly in a flex or a grid is a box of its own.
                    if matches!(value(v, "display"), "flex" | "grid" | "inline-flex" | "inline-grid") && matches!(value(&own, "display"), "" | "inline") { own.insert("display".into(), "block".into()); }
                    match value(&own, "display") {
                        "none" => {}
                        "" | "inline" | "contents" if self.depth < 60 => { self.depth += 1; self.pieces(*e, &own, out); self.depth -= 1; }
                        d @ ("inline-block" | "inline-flex" | "inline-grid") => { let _ = d; if let Some(n) = self.element(*e, own) { out.push(Piece::Atom(n)); } }
                        _ => if let Some(n) = self.element(*e, own) { out.push(Piece::Block(n)); },
                    }
                }
            }
        }
        self.made(at, "after", v, out);
    }
    fn made(&mut self, at: usize, which: &'static str, parent: &Values, out: &mut Vec<Piece>) {
        if !self.sheets.iter().flatten().any(|r| r.selectors.iter().any(|s| s.made == Some(which))) { return }
        let v = self.values(at, Some(which), Some(parent));
        let content = value(&v, "content");
        if content.is_empty() || matches!(content, "none" | "normal") || value(&v, "display") == "none" { return }
        let text: String = divide(content, char::is_whitespace).iter().filter_map(|w| w.strip_prefix(['"', '\''])?.strip_suffix(['"', '\''])).collect::<String>();
        let text = unescape(&text);
        if matches!(value(&v, "display"), "" | "inline") && !matches!(value(&v, "position"), "absolute" | "fixed") {
            out.push(Piece::Run(text, v));
            return;
        }
        let (style, look) = (self.style(&v), self.look(&v));
        let inner: Vec<NodeId> = self.text(vec![(text, v.clone())], &v).into_iter().collect();
        if let Some(n) = self.node(style, look, Leaf::Box, &inner) { out.push(if value(&v, "display").starts_with("inline") { Piece::Atom(n) } else { Piece::Block(n) }); }
    }
    /// Runs and small boxes next to each other share a line.
    fn flow(&mut self, pieces: Vec<Piece>, v: &Values) -> Vec<NodeId> {
        let apart = matches!(value(v, "display"), "flex" | "grid" | "inline-flex" | "inline-grid");
        let mut out = Vec::new();
        let mut line: Vec<Piece> = Vec::new();
        for p in pieces.into_iter().map(Some).chain([None]) {
            match p {
                Some(Piece::Block(n)) => { self.line(std::mem::take(&mut line), v, apart, &mut out); out.push(n); }
                Some(p) => line.push(p),
                None => self.line(std::mem::take(&mut line), v, apart, &mut out),
            }
        }
        out
    }
    fn line(&mut self, line: Vec<Piece>, v: &Values, apart: bool, out: &mut Vec<NodeId>) {
        let mixed = line.iter().any(|p| matches!(p, Piece::Atom(_)));
        let mut nodes = Vec::new();
        let mut runs = Vec::new();
        for p in line {
            match p {
                Piece::Run(text, v) => runs.push((text, v)),
                Piece::Atom(n) | Piece::Block(n) => { nodes.extend(self.text(std::mem::take(&mut runs), v)); nodes.push(n); }
            }
        }
        nodes.extend(self.text(runs, v));
        if apart || !mixed { out.extend(nodes); return }
        let justify_content = match value(v, "text-align") { "center" => t::AlignContent::CENTER, "right" | "end" => t::AlignContent::END, _ => t::AlignContent::START };
        let gap = self.units(v).em * 0.28;
        let style = t::Style { display: t::Display::Flex, flex_wrap: t::FlexWrap::Wrap, align_items: t::AlignItems::CENTER, justify_content, gap: taffy::Size { width: LengthPercentage::length(gap), height: LengthPercentage::ZERO }, ..Default::default() };
        out.extend(self.node(style, Look { opacity: 1., ..Default::default() }, Leaf::Box, &nodes));
    }
    fn element(&mut self, at: usize, v: Values) -> Option<NodeId> {
        if self.depth > 60 || self.boxes.len() > 20_000 { return None }
        self.depth += 1;
        let made = self.inside(at, v);
        self.depth -= 1;
        made
    }
    fn inside(&mut self, at: usize, v: Values) -> Option<NodeId> {
        let e = &self.all[at];
        let (mut style, mut look) = (self.style(&v), self.look(&v));
        if e.tag == "body" && self.canvas == Color32::TRANSPARENT { self.canvas = std::mem::take(&mut look.fill); }
        let kind = e.attribute("type").unwrap_or("text");
        match e.tag.as_str() {
            "input" if matches!(kind, "radio" | "checkbox") => {
                let accent = color(value(&v, "accent-color"), Color32::BLACK).unwrap_or(Color32::from_rgb(0, 117, 255));
                let on = e.attribute("checked").is_some();
                if on { look.border.iter_mut().for_each(|b| b.1 = accent); }
                style.flex_shrink = 0.;
                return self.node(style, look, if on { Leaf::Mark(kind == "radio", accent) } else { Leaf::Box }, &[]);
            }
            "input" | "select" | "textarea" => {
                let own = |c: &Child| if let Child::Element(o) = c { self.all[*o].children.iter().find_map(|c| if let Child::Text(t) = c { Some(t.clone()) } else { None }) } else { None };
                let (mut text, mut inner) = (e.attribute("value").unwrap_or_default().to_owned(), v.clone());
                if e.tag == "select" { text = e.children.iter().find_map(own).unwrap_or_default() + "   ▾"; }
                if text.is_empty() && let Some(hint) = e.attribute("placeholder") { text = hint.into(); inner.insert("color".into(), "#757575".into()); }
                if text.is_empty() { text = "\u{a0}".into(); }
                if e.tag == "textarea" { text += &"\n".repeat(e.attribute("rows").and_then(|r| r.parse::<usize>().ok()).unwrap_or(2).clamp(1, 50) - 1); inner.insert("white-space".into(), "pre-wrap".into()); } else { inner.insert("white-space".into(), "nowrap".into()); }
                let children: Vec<NodeId> = self.text(vec![(text, inner.clone())], &inner).into_iter().collect();
                return self.node(style, look, Leaf::Box, &children);
            }
            _ => {}
        }
        if value(&v, "display") == "table" { return self.table(at, v, style, look) }
        if value(&v, "display") == "list-item" {
            let list = e.parent.map(|p| &self.all[p]);
            let number = list.map_or(1, |l| l.children.iter().filter_map(|c| if let Child::Element(x) = c { Some(*x) } else { None }).take_while(|x| *x != at).count() + 1);
            let mark = match value(&v, "list-style-type") { "none" => None, "decimal" => Some(format!("{number}.")), "circle" => Some("○".into()), "square" => Some("▪".into()), "lower-alpha" | "lower-latin" => Some(format!("{}.", char::from(b'a' + ((number - 1) % 26) as u8))), "upper-alpha" => Some(format!("{}.", char::from(b'A' + ((number - 1) % 26) as u8))), t if t.starts_with(['"', '\'']) => Some(unescape(t.trim_matches(['"', '\'']))), _ => Some("•".into()) };
            look.marker = mark.map(|m| (m, self.units(&v).em, self.ink(&v)));
        }
        let mut pieces = Vec::new();
        self.pieces(at, &v, &mut pieces);
        let children = self.flow(pieces, &v);
        self.node(style, look, Leaf::Box, &children)
    }
    fn table(&mut self, at: usize, v: Values, mut style: t::Style, look: Look) -> Option<NodeId> {
        let (mut rows, mut captions) = (Vec::new(), Vec::new());
        // Rows with the values that come from the parts around them.
        let mut open: Vec<(usize, Values)> = vec![(at, v.clone())];
        while let Some((from, values)) = open.pop() {
            let mut inner = Vec::new();
            for c in &self.all[from].children {
                let Child::Element(e) = c else { continue };
                let own = self.values(*e, None, Some(&values));
                match self.all[*e].tag.as_str() { "tr" => rows.push((*e, own)), "caption" => captions.push((*e, own)), "thead" | "tbody" | "tfoot" => inner.push((*e, own)), _ => {} }
            }
            open.extend(inner.into_iter().rev());
        }
        let span = |m: &Self, e: usize| m.all[e].attribute("colspan").and_then(|s| s.parse::<u16>().ok()).unwrap_or(1).clamp(1, 60);
        let (mut cells, mut columns) = (Vec::new(), 1);
        let joined = value(&v, "border-collapse") == "collapse";
        for (n, (row, values)) in rows.iter().enumerate() {
            let line = self.look(values);
            let mut x = 0;
            for c in &self.all[*row].children {
                let Child::Element(e) = c else { continue };
                let mut own = self.values(*e, None, Some(values));
                if value(&own, "background-color").is_empty() && line.fill != Color32::TRANSPARENT { own.insert("background-color".into(), value(values, "background-color").into()); }
                for side in ["top", "bottom"] {
                    if joined && self.border(&own, side) == 0. && self.border(values, side) > 0. {
                        for k in ["width", "style", "color"] { let k = format!("border-{side}-{k}"); if let Some(x) = values.get(&k) { own.insert(k, x.clone()); } }
                    }
                }
                own.insert("display".into(), "block".into());
                let wide = span(self, *e);
                own.insert("grid-column-start".into(), (x + 1).to_string());
                own.insert("grid-column-end".into(), format!("span {wide}"));
                own.insert("grid-row-start".into(), (n + 1).to_string());
                x += wide;
                cells.extend(self.element(*e, own));
            }
            columns = columns.max(x);
        }
        let gap = if joined { 0. } else { length(value(&v, "border-spacing"), &self.units(&v)).map_or(2., |l| l.px) };
        let filled = !style.size.width.is_auto();
        let grid = t::Style { display: t::Display::Grid, grid_template_columns: vec![t::GridTemplateComponent::AUTO; usize::from(columns)], justify_content: if filled { t::AlignContent::STRETCH } else { t::AlignContent::START }, gap: taffy::Size { width: LengthPercentage::length(gap), height: LengthPercentage::length(gap) }, ..Default::default() };
        let grid = self.node(grid, Look { opacity: 1., ..Default::default() }, Leaf::Box, &cells)?;
        let mut children: Vec<NodeId> = captions.into_iter().filter_map(|(e, mut v)| { v.insert("display".into(), "block".into()); self.element(e, v) }).collect();
        children.push(grid);
        style.display = t::Display::Block;
        self.node(style, look, Leaf::Box, &children)
    }
}
fn unescape(text: &str) -> String {
    let (mut out, mut chars) = (String::new(), text.chars().peekable());
    while let Some(c) = chars.next() {
        if c != '\\' { out.push(c); continue }
        let mut code = String::new();
        while code.len() < 6 && let Some(h) = chars.next_if(char::is_ascii_hexdigit) { code.push(h); }
        if code.is_empty() { out.extend(chars.next()); } else { chars.next_if_eq(&' '); out.extend(u32::from_str_radix(&code, 16).ok().and_then(char::from_u32)); }
    }
    out
}
fn ratio(text: &str) -> Option<f32> {
    let (a, b) = text.split_once('/').unwrap_or((text, "1"));
    Some(a.trim().parse::<f32>().ok()? / b.trim().parse::<f32>().ok()?).filter(|r| r.is_finite() && *r > 0.)
}
fn lines(v: &Values, axis: &str) -> taffy::Line<t::GridPlacement> {
    let whole = value(v, &format!("grid-{axis}")).to_owned();
    let (a, b) = whole.split_once('/').map_or((whole.as_str(), ""), |(a, b)| (a, b));
    let one = |own: &str, or: &str| {
        let text = if own.is_empty() { or.trim() } else { own };
        if let Some(n) = text.strip_prefix("span").and_then(|n| n.trim().parse::<u16>().ok()) { return t::GridPlacement::Span(n.clamp(1, 100)) }
        text.parse::<i16>().ok().filter(|n| *n != 0 && n.abs() < 200).map_or(t::GridPlacement::Auto, |n| t::GridPlacement::Line(n.into()))
    };
    taffy::Line { start: one(value(v, &format!("grid-{axis}-start")), a), end: one(value(v, &format!("grid-{axis}-end")), b) }
}
fn tracks(text: &str, u: &Units) -> Vec<t::GridTemplateComponent<String>> {
    use taffy::style_helpers::{fr, minmax};
    fn one(text: &str, u: &Units) -> Option<t::TrackSizingFunction> {
        let text = text.trim();
        if let Some(inner) = text.strip_prefix("minmax(").and_then(|t| t.strip_suffix(')')) {
            let (a, b) = inner.split_once(',').filter(|_| divide(inner, |c| c == ',').len() == 2).or_else(|| { let d = divide(inner, |c| c == ','); (d.len() == 2).then(|| inner.split_at(d[0].len())).map(|(a, b)| (a, &b[1..])) })?;
            return Some(minmax(low(a, u)?, high(b, u)?));
        }
        if let Some(inner) = text.strip_prefix("fit-content(").and_then(|t| t.strip_suffix(')')) { return Some(minmax(t::MinTrackSizingFunction::AUTO, high(inner, u)?)) }
        Some(minmax(low(text, u)?, high(text, u)?))
    }
    fn low(text: &str, u: &Units) -> Option<t::MinTrackSizingFunction> {
        Some(match text.trim() { "auto" | "max-content" => t::MinTrackSizingFunction::AUTO, "min-content" => t::MinTrackSizingFunction::min_content(), s if s.ends_with("fr") => t::MinTrackSizingFunction::AUTO, s => { let l = length(s, u)?; if l.part != 0. { t::MinTrackSizingFunction::percent(l.part) } else { t::MinTrackSizingFunction::length(l.px.max(0.)) } } })
    }
    fn high(text: &str, u: &Units) -> Option<t::MaxTrackSizingFunction> {
        Some(match text.trim() { "auto" => t::MaxTrackSizingFunction::AUTO, "max-content" => t::MaxTrackSizingFunction::max_content(), "min-content" => t::MaxTrackSizingFunction::min_content(), s if s.ends_with("fr") => fr(s.trim_end_matches("fr").trim().parse::<f32>().ok()?.max(0.)), s => { let l = length(s, u)?; if l.part != 0. { t::MaxTrackSizingFunction::percent(l.part) } else { t::MaxTrackSizingFunction::length(l.px.max(0.)) } } })
    }
    let mut out = Vec::new();
    for word in divide(text, char::is_whitespace).into_iter().filter(|w| !w.is_empty() && !w.starts_with('[')).take(200) {
        if let Some(inner) = word.strip_prefix("repeat(").and_then(|t| t.strip_suffix(')')) {
            let parts = divide(inner, |c| c == ',');
            let Some(list) = inner.get(parts[0].len() + 1..).map(|l| divide(l, char::is_whitespace).into_iter().filter(|w| !w.is_empty()).filter_map(|w| one(w, u)).collect::<Vec<_>>()).filter(|l| !l.is_empty()) else { continue };
            // Columns that repeat by the room need a fixed smallest size.
            let count = match parts[0].trim() { "auto-fit" => t::RepetitionCount::AutoFit, "auto-fill" => t::RepetitionCount::AutoFill, n => { let Ok(n) = n.parse::<u16>() else { continue }; t::RepetitionCount::Count(n.clamp(1, 100)) } };
            out.push(taffy::style_helpers::repeat(count, list));
        } else if let Some(t) = one(word, u) { out.push(t::GridTemplateComponent::Single(t)); }
    }
    out
}
fn gradient(text: &str, ink: Color32, u: &Units) -> Option<(f32, Vec<(f32, Color32)>)> {
    let inner = text.trim().strip_prefix("linear-gradient(").or_else(|| text.trim().strip_prefix("radial-gradient(")).and_then(|t| t.strip_suffix(')'))?;
    let mut parts = divide(inner, |c| c == ',').into_iter().map(str::trim).collect::<Vec<_>>();
    let mut angle = 180.;
    let first = *parts.first()?;
    if let Some(side) = first.strip_prefix("to ") {
        angle = match side { "top" => 0., "right" => 90., "left" => 270., "top right" | "right top" => 45., "bottom right" | "right bottom" => 135., "bottom left" | "left bottom" => 225., "top left" | "left top" => 315., _ => 180. };
        parts.remove(0);
    } else if let Some(d) = first.strip_suffix("deg").and_then(|d| d.parse::<f32>().ok()).or_else(|| first.strip_suffix("turn")?.parse::<f32>().ok().map(|t| t * 360.)) {
        angle = d;
        parts.remove(0);
    } else if color(divide(first, char::is_whitespace)[0], ink).is_none() { parts.remove(0); }
    let mut stops: Vec<(Option<f32>, Color32)> = Vec::new();
    for p in parts {
        let words = divide(p, char::is_whitespace);
        let c = color(words[0], ink)?;
        stops.push((words.get(1).and_then(|w| length(w, u)).map(|l| l.part + l.px / 400.), c));
    }
    let n = stops.len();
    (n > 1).then(|| (angle, stops.iter().enumerate().map(|(i, s)| (s.0.unwrap_or(i as f32 / (n - 1) as f32), s.1)).collect()))
}

/// The whole page for a window this wide.
pub fn draw(ctx: &eframe::egui::Context, all: &[Element], sheets: &[Vec<Rule>], width: f32) -> Option<Page> {
    let mut m = Maker { all, sheets, width, tree: TaffyTree::new(), boxes: Vec::new(), rem: 16., canvas: Color32::TRANSPARENT, depth: 0 };
    m.tree.disable_rounding();
    let mut v = m.values(0, None, None);
    let own = color(value(&v, "background-color"), Color32::BLACK).unwrap_or(Color32::WHITE);
    v.insert("background-color".into(), "transparent".into());
    if own != Color32::WHITE { m.canvas = own; }
    let root = m.element(0, v)?;
    if let Ok(s) = m.tree.style(root) {
        let s = t::Style { size: taffy::Size { width: Dimension::length(width), height: Dimension::AUTO }, box_sizing: t::BoxSizing::BorderBox, margin: taffy::Rect { left: LengthPercentageAuto::ZERO, right: LengthPercentageAuto::ZERO, top: LengthPercentageAuto::ZERO, bottom: LengthPercentageAuto::ZERO }, ..s.clone() };
        m.tree.set_style(root, s).ok()?;
    }
    let mut boxes = std::mem::take(&mut m.boxes);
    ctx.fonts(|fonts| {
        let mut known: HashMap<(usize, u32), Vec2> = HashMap::new();
        m.tree.compute_layout_with_measure(root, taffy::Size { width: AvailableSpace::Definite(width), height: AvailableSpace::MaxContent }, |inputs, _, at, style| {
            taffy::compute_leaf_layout(inputs, style, |_, _| 0., |size, room| {
                let Some((at, Leaf::Text(job, ..))) = at.map(|a| (*a, &boxes[*a].leaf)) else { return taffy::Size { width: size.width.unwrap_or(0.), height: size.height.unwrap_or(0.) } };
                let wide = size.width.unwrap_or(match room.width { AvailableSpace::Definite(w) => w, AvailableSpace::MinContent => 0., AvailableSpace::MaxContent => f32::INFINITY });
                let found = *known.entry((at, wide.to_bits())).or_insert_with(|| fonts.layout_job(wrap(job, wide)).size());
                taffy::Size { width: size.width.unwrap_or(found.x.ceil()), height: size.height.unwrap_or(found.y) }
            })
        })
    }).ok()?;
    let mut page = Page { shapes: Vec::new(), size: vec2(width, 0.), fill: if m.canvas == Color32::TRANSPARENT { Color32::WHITE } else { m.canvas } };
    paint(ctx, &m.tree, root, vec2(0., 0.), 1., None, &mut boxes, &mut page);
    page.size.y = page.size.y.min(20_000.);
    Some(page)
}
fn wrap(job: &LayoutJob, wide: f32) -> LayoutJob {
    let mut job = job.clone();
    // Below zero means that the text never wraps.
    job.wrap.max_width = if job.wrap.max_width < 0. { f32::INFINITY } else { wide.max(0.) + 0.01 };
    job
}
#[allow(clippy::too_many_arguments)]
fn paint(ctx: &eframe::egui::Context, tree: &TaffyTree<usize>, node: NodeId, from: Vec2, opacity: f32, cut: Option<Rect>, boxes: &mut [Boxed], page: &mut Page) {
    let (Ok(l), Some(at)) = (tree.layout(node), tree.get_node_context(node)) else { return };
    let rect = Rect::from_min_size(pos2(from.x + l.location.x, from.y + l.location.y), vec2(l.size.width, l.size.height));
    page.size.y = page.size.y.max(rect.bottom());
    let b = &boxes[*at];
    let opacity = opacity * b.look.opacity;
    let fade = |c: Color32| if opacity < 1. { c.gamma_multiply(opacity) } else { c };
    let mut inner_cut = cut;
    if !b.look.hidden {
        let mut put = |s: Shape| page.shapes.push((cut, s));
        let half = rect.width().min(rect.height()) / 2.;
        let r = b.look.radius.map(|r| (if r < 0. { -r * rect.width().max(rect.height()) } else { r }).min(half));
        let radius = CornerRadius { nw: r[0].min(255.) as u8, ne: r[1].min(255.) as u8, se: r[2].min(255.) as u8, sw: r[3].min(255.) as u8 };
        for ([x, y, blur, spread], c) in b.look.shadow.iter().rev() {
            let byte = |v: f32| v.clamp(0., 255.) as u8;
            put(epaint::Shadow { offset: [x.clamp(-127., 127.) as i8, y.clamp(-127., 127.) as i8], blur: byte(*blur), spread: byte(*spread), color: fade(*c) }.as_shape(rect, radius).into());
        }
        if b.look.fill != Color32::TRANSPARENT { put(Shape::rect_filled(rect, radius, fade(b.look.fill))); }
        if let Some((angle, stops)) = &b.look.gradient { put(shaded(rect, *angle, stops, r[0], &fade).into()); }
        let border = &b.look.border;
        if border[0].0 > 0. && border.iter().all(|s| *s == border[0]) && !border[0].2 {
            put(epaint::RectShape::stroke(rect, radius, Stroke::new(border[0].0, fade(border[0].1)), StrokeKind::Inside).into());
        } else {
            for (i, (w, c, dashed)) in border.iter().enumerate().filter(|(_, s)| s.0 > 0.) {
                let side = match i { 0 => Rect::from_min_size(rect.min, vec2(rect.width(), *w)), 1 => Rect::from_min_max(pos2(rect.right() - w, rect.top()), rect.max), 2 => Rect::from_min_max(pos2(rect.left(), rect.bottom() - w), rect.max), _ => Rect::from_min_size(rect.min, vec2(*w, rect.height())) };
                if *dashed {
                    let (a, z) = if i % 2 == 0 { (side.left_center(), side.right_center()) } else { (side.center_top(), side.center_bottom()) };
                    Shape::dashed_line(&[a, z], Stroke::new(*w, fade(*c)), w * 3., w * 2.).into_iter().for_each(&mut put);
                } else { put(Shape::rect_filled(side, 0., fade(*c))); }
            }
        }
        if let Some((mark, size, ink)) = &b.look.marker {
            let g = ctx.fonts(|f| f.layout_no_wrap(mark.clone(), FontId::proportional(*size), fade(*ink)));
            // Next to the first line, whatever its height is.
            let down = first_text(tree, node, boxes).map_or(0., |t| t);
            put(Shape::galley(pos2(rect.left() - g.size().x - size * 0.5, rect.top() + down), g, Color32::BLACK));
        }
        match &b.leaf {
            Leaf::Box => {}
            Leaf::Mark(round, c) => if *round { put(Shape::circle_filled(rect.center(), rect.width() * 0.28, fade(*c))) } else {
                put(Shape::rect_filled(rect, radius, fade(*c)));
                let p = |x: f32, y: f32| pos2(rect.left() + rect.width() * x, rect.top() + rect.height() * y);
                put(Shape::line(vec![p(0.22, 0.52), p(0.43, 0.73), p(0.8, 0.28)], Stroke::new(1.6_f32, Color32::WHITE)));
            },
            Leaf::Text(job, bold, side, shift) => {
                let x = match side { Align::Min => rect.left(), Align::Center => rect.center().x, Align::Max => rect.right() };
                for (n, job) in std::iter::once(job).chain(bold).enumerate() {
                    let mut job = wrap(job, rect.width() + 0.5);
                    if opacity < 1. { for s in &mut job.sections { s.format.color = fade(s.format.color); s.format.background = fade(s.format.background); s.format.underline.color = fade(s.format.underline.color); } }
                    // egui puts lines under a text at the end of the row, here they belong to the letters.
                    let lines: Vec<(Stroke, Stroke, f32)> = job.sections.iter().map(|s| (s.format.underline, s.format.strikethrough, s.format.font_id.size)).collect();
                    job.sections.iter_mut().for_each(|s| (s.format.underline, s.format.strikethrough) = (Stroke::NONE, Stroke::NONE));
                    let g: Arc<_> = ctx.fonts(|f| f.layout_job(job));
                    for row in &g.rows {
                        let mut from = 0;
                        while let Some(first) = row.glyphs.get(from) {
                            let run = row.glyphs[from..].iter().take_while(|g| g.section_index == first.section_index).count();
                            let last = &row.glyphs[from + run - 1];
                            let (under, through, size) = lines[first.section_index as usize];
                            for (stroke, down) in [(under, size * 0.13), (through, -size * 0.28)] {
                                if stroke.width > 0. {
                                    let y = rect.top() + shift + first.pos.y + down;
                                    put(Shape::line_segment([pos2(x + first.pos.x, y), pos2(x + last.pos.x + last.advance_width, y)], stroke));
                                }
                            }
                            from += run;
                        }
                    }
                    put(Shape::galley(pos2(x + n as f32 * 0.55, rect.top() + shift), g, Color32::BLACK));
                }
            }
        }
        if b.look.clip { inner_cut = Some(cut.map_or(rect, |c| c.intersect(rect))); }
    }
    let marked = b.look.marker.is_some();
    let _ = marked;
    if let Ok(children) = tree.children(node) {
        for c in children { paint(ctx, tree, c, rect.min.to_vec2(), opacity, inner_cut, boxes, page); }
    }
}
/// How far down the first line of an element is.
fn first_text(tree: &TaffyTree<usize>, node: NodeId, boxes: &[Boxed]) -> Option<f32> {
    if let Some(Leaf::Text(.., shift)) = tree.get_node_context(node).map(|a| &boxes[*a].leaf) { return Some(*shift) }
    tree.children(node).ok()?.into_iter().find_map(|c| Some(first_text(tree, c, boxes)? + tree.layout(c).ok()?.location.y))
}
fn shaded(rect: Rect, angle: f32, stops: &[(f32, Color32)], radius: f32, fade: &dyn Fn(Color32) -> Color32) -> Mesh {
    const N: u32 = 24;
    let (sin, cos) = angle.to_radians().sin_cos();
    let long = (rect.width() * sin).abs() + (rect.height() * cos).abs();
    let at = |p: eframe::egui::Pos2| {
        let d = p - rect.center();
        let k = if long > 0. { (d.x * sin - d.y * cos) / long + 0.5 } else { 0. };
        let next = stops.iter().position(|s| s.0 >= k).unwrap_or(stops.len() - 1);
        if next == 0 || k >= stops[next].0 { return stops[next].1 }
        let (a, b) = (stops[next - 1], stops[next]);
        mix(a.1, b.1, (k - a.0) / (b.0 - a.0).max(1e-6))
    };
    let mut mesh = Mesh::default();
    for j in 0..=N {
        let y = rect.top() + rect.height() * j as f32 / N as f32;
        // Rounded corners make the first and the last rows shorter.
        let near = (y - rect.top()).min(rect.bottom() - y);
        let inset = if near < radius { radius - (radius * radius - (radius - near) * (radius - near)).max(0.).sqrt() } else { 0. };
        for i in 0..=N {
            let p = pos2(rect.left() + inset + (rect.width() - 2. * inset) * i as f32 / N as f32, y);
            mesh.colored_vertex(p, fade(at(p)));
            if i < N && j < N {
                let k = j * (N + 1) + i;
                mesh.add_triangle(k, k + 1, k + N + 1);
                mesh.add_triangle(k + 1, k + N + 1, k + N + 2);
            }
        }
    }
    mesh
}
