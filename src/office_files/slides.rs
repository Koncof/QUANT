//! PowerPoint slides on pages of a PDF: every text, picture, shape and table in
//! its place. The rules follow Open Jellykit (MIT), see THIRD_PARTY.md.
use super::container::{self, Media, Parts, resolve};
use crate::paperwork::pdf::{Look, Paper};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::atomic::{AtomicBool, Ordering},
};

type Node<'a> = roxmltree::Node<'a, 'a>;
type Rgb = [f32; 3];
#[derive(Clone, Copy, PartialEq, Debug)]
struct Paint {
    rgb: Rgb,
    alpha: f32,
}
const BLACK: Paint = Paint { rgb: [0.; 3], alpha: 1. };
const WHITE: Paint = Paint { rgb: [1.; 3], alpha: 1. };
const DEEP: usize = 20;
const SHAPES: usize = 20_000;

fn attr<'a>(n: Node<'a>, name: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == name && a.namespace().is_none()).map(|a| a.value())
}
/// `r:id`, `r:embed` and the like.
fn link<'a>(n: Node<'a>, name: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == name && a.namespace().is_some()).map(|a| a.value())
}
fn int(n: Option<Node>, name: &str) -> Option<f32> {
    attr(n?, name)?.trim().parse().ok()
}
fn child<'a>(n: Option<Node<'a>>, name: &str) -> Option<Node<'a>> {
    n?.children().find(|c| c.is_element() && c.tag_name().name() == name)
}
fn path<'a>(n: Option<Node<'a>>, names: &[&str]) -> Option<Node<'a>> {
    names.iter().fold(n, |n, name| child(n, name))
}
fn all<'a, 'b: 'a>(n: Option<Node<'b>>, name: &'a str) -> impl Iterator<Item = Node<'b>> + 'a {
    n.into_iter().flat_map(|n| n.children()).filter(move |c| c.is_element() && c.tag_name().name() == name)
}
fn first<'a>(n: Option<Node<'a>>, names: &[&str]) -> Option<Node<'a>> {
    n?.children().find(|c| c.is_element() && names.contains(&c.tag_name().name()))
}
fn yes(n: Option<Node>, name: &str) -> bool {
    n.and_then(|n| attr(n, name)).is_some_and(|v| matches!(v, "1" | "true" | "on"))
}
fn pt(emu: f32) -> f32 {
    emu / 12_700.
}

// ---- Colours

#[derive(Clone, Default)]
struct Colors {
    theme: HashMap<String, Rgb>,
    map: HashMap<String, String>,
    holder: Option<Paint>,
}
fn hex(text: &str) -> Option<Rgb> {
    let n = u32::from_str_radix(text.get(..6)?, 16).ok()?;
    Some([16, 8, 0].map(|s| (n >> s & 255) as f32 / 255.))
}
fn curve(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    if x <= 0.003_130_8 { x * 12.92 } else { 1.055 * x.powf(1. / 2.4) - 0.055 }
}
fn light(x: f32) -> f32 {
    if x <= 0.040_45 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
}
fn hsl([r, g, b]: Rgb) -> Rgb {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (l, d) = ((max + min) / 2., max - min);
    if d <= 0. {
        return [0., 0., l];
    }
    let h = if max == r { ((g - b) / d).rem_euclid(6.) } else if max == g { (b - r) / d + 2. } else { (r - g) / d + 4. };
    [h * 60., d / (1. - (2. * l - 1.).abs()), l]
}
fn rgb([h, s, l]: Rgb) -> Rgb {
    let c = (1. - (2. * l - 1.).abs()) * s;
    let x = c * (1. - ((h / 60.).rem_euclid(2.) - 1.).abs());
    let m = l - c / 2.;
    let [r, g, b] = match (h / 60.) as i32 % 6 { 0 => [c, x, 0.], 1 => [x, c, 0.], 2 => [0., c, x], 3 => [0., x, c], 4 => [x, 0., c], _ => [c, 0., x] };
    [r + m, g + m, b + m]
}
impl Colors {
    /// The colour written inside of a node such as `solidFill`.
    fn inside(&self, n: Option<Node>) -> Option<Paint> {
        n?.children().filter(Node::is_element).find_map(|c| self.of(c))
    }
    fn of(&self, n: Node) -> Option<Paint> {
        let part = |name: &str| int(Some(n), name).unwrap_or(0.) / 100_000.;
        let val = attr(n, "val").unwrap_or_default();
        let base = match n.tag_name().name() {
            "srgbClr" => Paint { rgb: hex(val)?, alpha: 1. },
            "schemeClr" if val == "phClr" => self.holder?,
            "schemeClr" => Paint { rgb: *self.theme.get(self.map.get(val).map_or(val, String::as_str))?, alpha: 1. },
            "sysClr" => Paint { rgb: attr(n, "lastClr").and_then(hex).unwrap_or(if val == "window" { [1.; 3] } else { [0.; 3] }), alpha: 1. },
            "prstClr" => Paint { rgb: named(val)?, alpha: 1. },
            "scrgbClr" => Paint { rgb: ["r", "g", "b"].map(|c| curve(part(c))), alpha: 1. },
            "hslClr" => Paint { rgb: rgb([(int(Some(n), "hue").unwrap_or(0.) / 60_000.).rem_euclid(360.), part("sat").clamp(0., 1.), part("lum").clamp(0., 1.)]), alpha: 1. },
            _ => return None,
        };
        let mut p = base;
        for c in n.children().filter(Node::is_element) {
            let Some(k) = int(Some(c), "val").map(|v| v / 100_000.) else { continue };
            let change = |f: &dyn Fn(Rgb) -> Rgb| rgb(f(hsl(p.rgb)).map(|v| v.max(0.)));
            match c.tag_name().name() {
                "lumMod" => p.rgb = change(&|[h, s, l]| [h, s, (l * k).min(1.)]),
                "lumOff" => p.rgb = change(&|[h, s, l]| [h, s, (l + k).min(1.)]),
                "satMod" => p.rgb = change(&|[h, s, l]| [h, (s * k).min(1.), l]),
                // Tints and shades are counted in light, not in the numbers of the screen.
                "tint" => p.rgb = p.rgb.map(|v| curve(1. - (1. - light(v)) * k.clamp(0., 1.))),
                "shade" => p.rgb = p.rgb.map(|v| curve(light(v) * k.clamp(0., 1.))),
                "alpha" => p.alpha = k.clamp(0., 1.),
                "alphaMod" => p.alpha = (p.alpha * k).clamp(0., 1.),
                _ => {}
            }
        }
        p.rgb = p.rgb.map(|v| v.clamp(0., 1.));
        Some(p)
    }
}
/// Names of colours that PowerPoint shares with web pages, some of them shorter.
fn named(name: &str) -> Option<Rgb> {
    let long = [("dk", "dark"), ("lt", "light"), ("med", "medium")].iter().find_map(|(a, b)| Some(format!("{b}{}", name.strip_prefix(a)?)));
    let c: svgtypes::Color = [Some(name.to_owned()), long].into_iter().flatten().find_map(|n| n.to_ascii_lowercase().parse().ok())?;
    Some([c.red, c.green, c.blue].map(|v| f32::from(v) / 255.))
}

// ---- Shapes

type Points = Vec<(f32, f32)>;
/// Drawing commands of a PDF with `y` going down.
#[derive(Clone, Default, Debug)]
struct Outline {
    text: String,
    fill: bool,
    stroke: bool,
    /// The first two and the last two points, for arrows.
    ends: Option<[(f32, f32); 4]>,
}
fn polygon(points: &[(f32, f32)], closed: bool) -> Outline {
    let mut text = String::new();
    for (i, (x, y)) in points.iter().enumerate() {
        text += &format!("{x:.2} {y:.2} {} ", if i == 0 { 'm' } else { 'l' });
    }
    if closed {
        text += "h ";
    }
    let n = points.len();
    Outline { text, fill: closed, stroke: true, ends: (!closed && n > 1).then(|| [points[0], points[1], points[n - 2], points[n - 1]]) }
}
const ROUND: f32 = 0.552_284_8;
fn round(w: f32, h: f32, r: f32) -> Outline {
    let r = r.clamp(0., w.min(h) / 2.);
    ellipse_corners(w, h, r, r)
}
/// A rectangle whose corners are quarters of an ellipse.
fn ellipse_corners(w: f32, h: f32, rx: f32, ry: f32) -> Outline {
    let (kx, ky) = (rx * (1. - ROUND), ry * (1. - ROUND));
    let text = format!(
        "{rx:.2} 0 m {:.2} 0 l {:.2} 0 {w:.2} {ky:.2} {w:.2} {ry:.2} c {w:.2} {:.2} l {w:.2} {:.2} {:.2} {h:.2} {:.2} {h:.2} c {rx:.2} {h:.2} l {kx:.2} {h:.2} 0 {:.2} 0 {:.2} c 0 {ry:.2} l 0 {ky:.2} {kx:.2} 0 {rx:.2} 0 c h ",
        w - rx, w - kx, h - ry, h - ky, w - kx, w - rx, h - ky, h - ry
    );
    Outline { text, fill: true, stroke: true, ends: None }
}
fn star(w: f32, h: f32, tips: usize, inner: f32) -> Points {
    (0..tips * 2).map(|i| {
        let a = std::f32::consts::PI * (i as f32 / tips as f32 - 0.5);
        let r = if i % 2 == 0 { 0.5 } else { inner * 0.5 };
        (w * (0.5 + r * a.cos()), h * (0.5 + r * a.sin()))
    }).collect()
}
/// `None` for a shape that is not known here.
fn preset(kind: &str, w: f32, h: f32, list: Option<Node>) -> Option<Vec<Outline>> {
    let adjust = |name: &str, or: f32| {
        let value = all(list, "gd").find(|g| attr(*g, "name") == Some(name)).and_then(|g| attr(g, "fmla")?.trim().strip_prefix("val ")?.trim().parse::<f32>().ok());
        value.unwrap_or(or) / 100_000.
    };
    let ss = w.min(h);
    let closed = |p: &[(f32, f32)]| Some(vec![polygon(p, true)]);
    let open = |p: &[(f32, f32)]| Some(vec![polygon(p, false)]);
    let (cx, cy) = (w / 2., h / 2.);
    match kind {
        "rect" | "flowChartProcess" | "actionButtonBlank" => closed(&[(0., 0.), (w, 0.), (w, h), (0., h)]),
        "roundRect" => Some(vec![round(w, h, ss * adjust("adj", 16_667.))]),
        "flowChartAlternateProcess" => Some(vec![round(w, h, ss * 0.16667)]),
        "flowChartTerminator" => Some(vec![round(w, h, ss / 2.)]),
        "ellipse" | "flowChartConnector" => Some(vec![ellipse_corners(w, h, cx, cy)]),
        "line" | "straightConnector1" => open(&[(0., 0.), (w, h)]),
        "bentConnector2" => open(&[(0., 0.), (w, 0.), (w, h)]),
        "bentConnector3" => { let x = w * adjust("adj1", 50_000.); open(&[(0., 0.), (x, 0.), (x, h), (w, h)]) }
        "curvedConnector3" => {
            let x = w * adjust("adj1", 50_000.);
            Some(vec![Outline { text: format!("0 0 m {x:.2} 0 {x:.2} {h:.2} {w:.2} {h:.2} c "), fill: false, stroke: true, ends: Some([(0., 0.), (x, 0.), (x, h), (w, h)]) }])
        }
        "triangle" | "flowChartExtract" => closed(&[(w * adjust("adj", 50_000.), 0.), (w, h), (0., h)]),
        "flowChartMerge" => closed(&[(0., 0.), (w, 0.), (cx, h)]),
        "rtTriangle" => closed(&[(0., 0.), (w, h), (0., h)]),
        "diamond" | "flowChartDecision" => closed(&[(cx, 0.), (w, cy), (cx, h), (0., cy)]),
        "parallelogram" | "flowChartInputOutput" => { let x = w.min(ss * adjust("adj", 25_000.)); closed(&[(x, 0.), (w, 0.), (w - x, h), (0., h)]) }
        "trapezoid" => { let x = cx.min(ss * adjust("adj", 25_000.)); closed(&[(0., h), (x, 0.), (w - x, 0.), (w, h)]) }
        "pentagon" => closed(&[(cx, 0.), (w, h * 0.382), (w * 0.809, h), (w * 0.191, h), (0., h * 0.382)]),
        "hexagon" | "flowChartPreparation" => { let x = cx.min(ss * adjust("adj", 25_000.)); closed(&[(x, 0.), (w - x, 0.), (w, cy), (w - x, h), (x, h), (0., cy)]) }
        "octagon" => { let x = (ss / 2.).min(ss * adjust("adj", 29_289.)); closed(&[(x, 0.), (w - x, 0.), (w, x), (w, h - x), (w - x, h), (x, h), (0., h - x), (0., x)]) }
        "homePlate" => { let x = w - w.min(ss * adjust("adj", 50_000.)); closed(&[(0., 0.), (x, 0.), (w, cy), (x, h), (0., h)]) }
        "chevron" => { let x = cx.min(ss * adjust("adj", 50_000.)); closed(&[(0., 0.), (w - x, 0.), (w, cy), (w - x, h), (0., h), (x, cy)]) }
        "rightArrow" | "leftArrow" => {
            let (s, x) = (h * adjust("adj1", 50_000.) / 2., w - w.min(ss * adjust("adj2", 50_000.)));
            let p = [(0., cy - s), (x, cy - s), (x, 0.), (w, cy), (x, h), (x, cy + s), (0., cy + s)];
            closed(&if kind == "leftArrow" { p.map(|(x, y)| (w - x, y)) } else { p })
        }
        "downArrow" | "upArrow" => {
            let (s, y) = (w * adjust("adj1", 50_000.) / 2., h - h.min(ss * adjust("adj2", 50_000.)));
            let p = [(cx - s, 0.), (cx - s, y), (0., y), (cx, h), (w, y), (cx + s, y), (cx + s, 0.)];
            closed(&if kind == "upArrow" { p.map(|(x, y)| (x, h - y)) } else { p })
        }
        "leftRightArrow" => {
            let (s, x) = (h * adjust("adj1", 50_000.) / 2., cx.min(ss * adjust("adj2", 50_000.)));
            closed(&[(0., cy), (x, 0.), (x, cy - s), (w - x, cy - s), (w - x, 0.), (w, cy), (w - x, h), (w - x, cy + s), (x, cy + s), (x, h)])
        }
        "plus" | "mathPlus" => { let x = (ss / 2.).min(ss * adjust("adj", 25_000.)); closed(&[(x, 0.), (w - x, 0.), (w - x, x), (w, x), (w, h - x), (w - x, h - x), (w - x, h), (x, h), (x, h - x), (0., h - x), (0., x), (x, x)]) }
        "cloud" => {
            let at = |i: usize, r: f32| { let a = std::f32::consts::TAU * i as f32 / 22.; (cx + cx * r * a.cos(), cy + cy * r * a.sin()) };
            let start = at(0, 0.86);
            let mut text = format!("{:.2} {:.2} m ", start.0, start.1);
            for i in 0..11 {
                let (a, b, c) = (at(2 * i, 1.12), at(2 * i + 2, 1.12), at(2 * i + 2, 0.86));
                text += &format!("{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c ", a.0, a.1, b.0, b.1, c.0, c.1);
            }
            Some(vec![Outline { text: text + "h ", fill: true, stroke: true, ends: None }])
        }
        "star4" => closed(&star(w, h, 4, 0.25)),
        "star5" => closed(&star(w, h, 5, 0.382)),
        "star6" => closed(&star(w, h, 6, 0.577)),
        "star8" => closed(&star(w, h, 8, 0.75)),
        "snip1Rect" => { let x = (ss / 2.).min(ss * adjust("adj", 16_667.)); closed(&[(0., 0.), (w - x, 0.), (w, x), (w, h), (0., h)]) }
        "wedgeRectCallout" => {
            let (x, y) = (cx + w * adjust("adj1", -20_833.), cy + h * adjust("adj2", 62_500.));
            let mut p = vec![(0., 0.), (w, 0.), (w, h), (w * 5. / 12., h), (x, y), (w / 6., h), (0., h)];
            if y < h {
                p = if y < 0. { vec![(0., 0.), (w / 6., 0.), (x, y), (w * 5. / 12., 0.), (w, 0.), (w, h), (0., h)] } else { vec![(0., 0.), (w, 0.), (w, h), (0., h)] };
            }
            closed(&p)
        }
        _ => None,
    }
}
/// A shape drawn by hand. `None` when a point is a formula.
fn custom(n: Node, w: f32, h: f32) -> Option<Vec<Outline>> {
    let mut out = Vec::new();
    for p in all(child(Some(n), "pathLst"), "path") {
        let scale = |name: &str, size: f32| int(Some(p), name).filter(|v| *v > 0.).map_or(1. / 12_700., |v| size / v);
        let (sx, sy) = (scale("w", w), scale("h", h));
        let point = |n: Node| Some((attr(n, "x")?.parse::<f32>().ok()? * sx, attr(n, "y")?.parse::<f32>().ok()? * sy));
        let mut text = String::new();
        let (mut now, mut start) = ((0., 0.), (0., 0.));
        let mut done: Points = Vec::new();
        let mut closed = false;
        for c in p.children().filter(Node::is_element) {
            let pts = all(Some(c), "pt").map(point).collect::<Option<Points>>()?;
            match (c.tag_name().name(), pts.as_slice()) {
                ("moveTo", [a, ..]) => { text += &format!("{:.2} {:.2} m ", a.0, a.1); (now, start) = (*a, *a); done.push(now); }
                ("lnTo", [a, ..]) => { text += &format!("{:.2} {:.2} l ", a.0, a.1); now = *a; done.push(now); }
                ("cubicBezTo", [a, b, c]) => { text += &format!("{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c ", a.0, a.1, b.0, b.1, c.0, c.1); now = *c; done.extend([*b, *c]); }
                ("quadBezTo", [a, c]) => {
                    let mix = |p: (f32, f32)| (p.0 + 2. / 3. * (a.0 - p.0), p.1 + 2. / 3. * (a.1 - p.1));
                    let (one, two) = (mix(now), mix(*c));
                    text += &format!("{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c ", one.0, one.1, two.0, two.1, c.0, c.1);
                    now = *c;
                    done.extend([two, *c]);
                }
                ("arcTo", _) => {
                    let get = |name: &str| attr(c, name)?.parse::<f32>().ok();
                    let (rx, ry) = (get("wR")? * sx, get("hR")? * sy);
                    let (from, sweep) = ((get("stAng")? / 60_000.).to_radians(), (get("swAng")? / 60_000.).clamp(-360., 360.).to_radians());
                    if rx <= 0. || ry <= 0. || sweep == 0. {
                        continue;
                    }
                    let bend = |a: f32| { let t = (rx * a.sin()).atan2(ry * a.cos()); t + ((a - t) / std::f32::consts::TAU).round() * std::f32::consts::TAU };
                    let (from, to) = (bend(from), bend(from + sweep));
                    let center = (now.0 - rx * from.cos(), now.1 - ry * from.sin());
                    let parts = ((to - from).abs() / std::f32::consts::FRAC_PI_2).ceil().max(1.);
                    let step = (to - from) / parts;
                    let k = 4. / 3. * (step / 4.).tan();
                    for i in 0..parts as usize {
                        let (a, b) = (from + step * i as f32, from + step * (i + 1) as f32);
                        let end = (center.0 + rx * b.cos(), center.1 + ry * b.sin());
                        text += &format!("{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c ", now.0 - k * rx * a.sin(), now.1 + k * ry * a.cos(), end.0 + k * rx * b.sin(), end.1 - k * ry * b.cos(), end.0, end.1);
                        now = end;
                        done.push(now);
                    }
                }
                ("close", _) => { text += "h "; now = start; closed = true; }
                ("moveTo" | "lnTo" | "cubicBezTo" | "quadBezTo", _) => return None,
                _ => {}
            }
        }
        if !text.is_empty() && text.contains(" m ") {
            let n = done.len();
            let ends = (!closed && n > 1).then(|| [done[0], done[1], done[n - 2], done[n - 1]]);
            out.push(Outline { text, fill: attr(p, "fill") != Some("none"), stroke: !matches!(attr(p, "stroke"), Some("0" | "false")), ends });
        }
    }
    (!out.is_empty()).then_some(out)
}

#[derive(Clone, Copy, Debug)]
struct Stroke<'a> {
    paint: Paint,
    width: f32,
    head: &'a str,
    tail: &'a str,
}
/// Place on the slide in points, turned clockwise around its middle.
#[derive(Clone, Copy, Debug, Default)]
struct Spot {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    turn: f32,
    flip: (bool, bool),
}
fn raw(form: Option<Node>) -> Option<Spot> {
    let (off, ext) = (child(form, "off"), child(form, "ext"));
    Some(Spot {
        x: int(off, "x")?,
        y: int(off, "y")?,
        w: int(ext, "cx")?,
        h: int(ext, "cy")?,
        turn: int(form, "rot").unwrap_or(0.) / 60_000.,
        flip: (yes(form, "flipH"), yes(form, "flipV")),
    })
}
fn form_of(n: Option<Node>) -> Option<Node> {
    match n?.tag_name().name() {
        "graphicFrame" => child(n, "xfrm"),
        "grpSp" => path(n, &["grpSpPr", "xfrm"]),
        _ => path(n, &["spPr", "xfrm"]),
    }
}
/// A group: its own place and the one its members count from.
#[derive(Clone, Copy)]
struct Group {
    spot: Spot,
    from: (f32, f32),
    scale: (f32, f32),
}
fn place(mut s: Spot, groups: &[Group]) -> Spot {
    for g in groups.iter().rev() {
        // A shape on its side swaps the scales of the group.
        let side = ((s.turn.rem_euclid(180.)) - 90.).abs() < 45.;
        let (mut cx, mut cy) = (g.spot.x + (s.x + s.w / 2. - g.from.0) * g.scale.0, g.spot.y + (s.y + s.h / 2. - g.from.1) * g.scale.1);
        let (kx, ky) = if side { (g.scale.1, g.scale.0) } else { g.scale };
        (s.w, s.h) = (s.w * kx, s.h * ky);
        let (gx, gy) = (g.spot.x + g.spot.w / 2., g.spot.y + g.spot.h / 2.);
        if g.spot.flip.0 {
            (cx, s.flip.0, s.turn) = (2. * gx - cx, !s.flip.0, -s.turn);
        }
        if g.spot.flip.1 {
            (cy, s.flip.1, s.turn) = (2. * gy - cy, !s.flip.1, -s.turn);
        }
        if g.spot.turn != 0. {
            let (sin, cos) = g.spot.turn.to_radians().sin_cos();
            let (dx, dy) = (cx - gx, cy - gy);
            (cx, cy) = (gx + dx * cos - dy * sin, gy + dx * sin + dy * cos);
            s.turn += g.spot.turn;
        }
        (s.x, s.y) = (cx - s.w / 2., cy - s.h / 2.);
    }
    Spot { x: pt(s.x), y: pt(s.y), w: pt(s.w), h: pt(s.h), ..s }
}

// ---- Text

/// Nine levels of a list style.
type Levels<'a> = Vec<Option<Node<'a>>>;
fn levels<'a>(list: Option<Node<'a>>) -> Levels<'a> {
    let plain = child(list, "defPPr");
    (1..=9).map(|i| child(list, &format!("lvl{i}pPr")).or(plain)).collect()
}
#[derive(Clone, Default)]
struct Style<'a> {
    /// The nearest first, `far` come after the colour of the shape.
    near: Vec<Levels<'a>>,
    far: Vec<Levels<'a>>,
    bodies: Vec<Option<Node<'a>>>,
    color: Option<Paint>,
    bold: bool,
    /// Margins and position in a cell of a table.
    cell: Option<([f32; 4], &'a str)>,
}
#[derive(Clone, Debug)]
struct Run {
    text: String,
    size: f32,
    look: Look,
    under: bool,
    strike: bool,
    paint: Paint,
    shift: f32,
    link: Option<String>,
}
#[derive(Clone, Copy, Debug)]
enum Gap {
    Points(f32),
    Lines(f32),
}
#[derive(Clone, Debug)]
struct Paragraph {
    runs: Vec<Run>,
    side: &'static str,
    left: f32,
    indent: f32,
    bullet: Option<Run>,
    line: Gap,
    before: Gap,
    after: Gap,
    end: f32,
}
#[derive(Clone, Debug)]
struct Frame {
    all: Vec<Paragraph>,
    /// Left, top, right and bottom.
    pad: [f32; 4],
    anchor: &'static str,
    wrap: bool,
    scale: f32,
    tight: f32,
    turn: f32,
}
#[derive(Clone, Debug)]
struct Piece {
    x: f32,
    y: f32,
    run: Run,
    size: f32,
    long: f32,
}

fn gap(n: Option<Node>, or: Gap) -> Gap {
    if let Some(v) = int(child(n, "spcPct"), "val") {
        return Gap::Lines((v / 100_000.).max(0.));
    }
    int(child(n, "spcPts"), "val").map_or(or, |v| Gap::Points((v / 100.).max(0.)))
}
fn roman(n: usize) -> String {
    let mut n = n.min(3999);
    let mut out = String::new();
    for (value, text) in [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
        while n >= value {
            out += text;
            n -= value;
        }
    }
    out
}
fn number(scheme: &str, n: usize) -> String {
    let n = n.clamp(1, 32_767);
    let mut core = if scheme.starts_with("roman") { roman(n) } else if scheme.starts_with("alpha") { char::from(b'a' + ((n - 1) % 26) as u8).to_string().repeat((n - 1) / 26 + 1) } else { n.to_string() };
    if scheme.contains("Uc") {
        core = core.to_uppercase();
    }
    if scheme.ends_with("ParenBoth") { format!("({core})") } else if scheme.ends_with("ParenR") { core + ")" } else if scheme.ends_with("Plain") { core } else if scheme.ends_with("Minus") { format!("- {core} -") } else { core + "." }
}

/// Everything one slide needs from the file.
struct Deck<'a> {
    rels: &'a HashMap<String, HashMap<String, Rel>>,
    media: &'a Media,
}
#[derive(Clone, Debug)]
struct Rel {
    kind: String,
    target: String,
    outside: bool,
}
struct Slide<'a, 'b> {
    deck: &'b Deck<'a>,
    paper: &'b mut Paper,
    colors: Colors,
    theme: Option<Node<'a>>,
    /// The part whose links are followed now.
    part: String,
    /// Placeholders of the layout and of the master.
    holders: [Vec<Node<'a>>; 2],
    master: Option<Node<'a>>,
    defaults: Levels<'a>,
    tables: Option<Node<'a>>,
    number: usize,
    shapes: usize,
    left_out: &'b mut BTreeMap<&'static str, BTreeSet<usize>>,
    missing: &'b mut BTreeSet<char>,
}
const FILLS: [&str; 6] = ["noFill", "solidFill", "gradFill", "pattFill", "blipFill", "grpFill"];
fn holder<'a>(n: Node<'a>) -> Option<Node<'a>> {
    let own = n.children().find(|c| c.tag_name().name().starts_with("nv"));
    path(own, &["nvPr", "ph"])
}
fn kind_of<'a>(ph: Node<'a>) -> &'a str {
    attr(ph, "type").unwrap_or("obj")
}
fn title(kind: &str) -> bool {
    matches!(kind, "title" | "ctrTitle")
}
fn small(kind: &str) -> bool {
    matches!(kind, "dt" | "ftr" | "sldNum" | "hdr")
}

impl<'a> Slide<'a, '_> {
    fn miss(&mut self, what: &'static str) {
        self.left_out.entry(what).or_default().insert(self.number);
    }
    /// Colour of a fill, or the node of a picture that fills it.
    fn fill(&mut self, n: Node<'a>, holder: Option<Paint>) -> (Option<Paint>, Option<Node<'a>>) {
        let colors = if holder.is_some() { &Colors { holder, ..self.colors.clone() } } else { &self.colors.clone() };
        match n.tag_name().name() {
            "solidFill" => (colors.inside(Some(n)), None),
            "gradFill" => {
                self.miss("gradient");
                let stops: Vec<Node> = all(child(Some(n), "gsLst"), "gs").collect();
                let at = |s: &&Node| int(Some(**s), "pos").unwrap_or(0.) as i64;
                (stops.iter().min_by_key(at).and_then(|s| colors.inside(Some(*s))), None)
            }
            "pattFill" => {
                self.miss("pattern");
                (colors.inside(child(Some(n), "fgClr")), None)
            }
            "blipFill" => (None, Some(n)),
            _ => (None, None),
        }
    }
    fn theme_style(&self, list: &str, index: f32) -> Option<Node<'a>> {
        path(self.theme, &["themeElements", "fmtScheme", list])?.children().filter(Node::is_element).nth((index as usize).checked_sub(1)?)
    }
    fn stroke(&mut self, own: Option<Node<'a>>, style: Option<Node<'a>>) -> Option<Stroke<'a>> {
        let link = child(style, "lnRef");
        let index = int(link, "idx").unwrap_or(0.);
        let base = (index > 0.).then(|| self.theme_style("lnStyleLst", index)).flatten();
        let color = self.colors.inside(link);
        let paint = if let Some(f) = first(own, &FILLS) {
            self.fill(f, None).0?
        } else if index > 0. {
            match first(base, &FILLS) {
                Some(f) => self.fill(f, color).0?,
                None => color?,
            }
        } else {
            return None;
        };
        let end = |name: &str| child(own, name).or(child(base, name)).and_then(|e| attr(e, "type")).unwrap_or("none");
        Some(Stroke { paint, width: pt(int(own, "w").or(int(base, "w")).unwrap_or(9525.)).clamp(0.1, 200.), head: end("headEnd"), tail: end("tailEnd") })
    }
    fn effects(&mut self, n: Option<Node>) {
        let list = child(n, "effectLst");
        if first(list, &["outerShdw", "innerShdw", "prstShdw"]).is_some() {
            self.miss("shadow");
        }
        if first(list, &["glow", "reflection", "softEdge", "blur"]).is_some() || first(n, &["scene3d", "sp3d"]).is_some() {
            self.miss("effect");
        }
    }
    /// The picture stored in the PDF: its name.
    fn picture(&mut self, fill: Option<Node<'a>>) -> Option<String> {
        let blip = child(fill, "blip")?;
        // A drawing saved next to its picture is sharper.
        let svg = blip.descendants().find(|d| d.tag_name().name() == "svgBlip").and_then(|s| link(s, "embed"));
        let rels = self.deck.rels.get(&self.part);
        let find = |id: &str| rels.and_then(|r| r.get(id)).filter(|r| !r.outside).map(|r| r.target.clone());
        for id in [svg, link(blip, "embed")].into_iter().flatten() {
            if let Some(path) = find(id)
                && let Some(bytes) = self.deck.media.get(&path)
                && let Some((name, ..)) = self.paper.picture(&path, bytes)
            {
                return Some(name);
            }
        }
        let target = link(blip, "embed").and_then(find).unwrap_or_default().to_lowercase();
        self.miss(if target.is_empty() { "linked" } else if target.ends_with("mf") { "vector" } else { "damaged" });
        None
    }

    /// Opens a space with the shape's corner at zero and `y` going down.
    fn open(&mut self, s: &Spot, mirror: bool) -> String {
        let (cx, cy) = (s.x + s.w / 2., self.paper.height - s.y - s.h / 2.);
        // With `y` down a turn to the right has the same numbers as on paper to the left.
        let (sin, cos) = (-s.turn.to_radians()).sin_cos();
        let mut out = format!("q {cos:.5} {sin:.5} {:.5} {cos:.5} {cx:.3} {cy:.3} cm ", -sin);
        let (fx, fy) = if mirror { (if s.flip.0 { -1. } else { 1. }, if s.flip.1 { 1. } else { -1. }) } else { (1., -1.) };
        out += &format!("{fx} 0 0 {fy} 0 0 cm 1 0 0 1 {:.3} {:.3} cm\n", -s.w / 2., -s.h / 2.);
        out
    }
    fn outlines(&mut self, s: &Spot, shapes: &[Outline], fill: Option<Paint>, picture: Option<String>, line: Option<Stroke>) {
        let mut out = self.open(s, true);
        if let Some(p) = fill {
            let area: String = shapes.iter().filter(|o| o.fill).map(|o| o.text.as_str()).collect();
            if !area.is_empty() {
                out += &format!("q {}{:.3} {:.3} {:.3} rg {area}f* Q\n", self.paper.alpha(p.alpha), p.rgb[0], p.rgb[1], p.rgb[2]);
            }
        }
        if let Some(name) = picture {
            let area: String = shapes.iter().filter(|o| o.fill).map(|o| o.text.as_str()).collect();
            out += &format!("q {area}W* n {:.3} 0 0 {:.3} 0 {:.3} cm /{name} Do Q\n", s.w, -s.h, s.h);
        }
        if let Some(l) = line {
            let [r, g, b] = l.paint.rgb;
            out += &format!("q {}{r:.3} {g:.3} {b:.3} RG {r:.3} {g:.3} {b:.3} rg {:.2} w ", self.paper.alpha(l.paint.alpha), l.width);
            for o in shapes.iter().filter(|o| o.stroke) {
                out += &format!("{}S ", o.text);
                if let Some([a, b, c, d]) = o.ends {
                    for (kind, from, to) in [(l.head, b, a), (l.tail, c, d)] {
                        out += &arrow(kind, from, to, l.width);
                    }
                }
            }
            out += "Q\n";
        }
        self.paper.add(&(out + "Q\n"));
    }

    fn paragraph(&mut self, p: Node<'a>, style: &Style<'a>, counters: &mut [Option<(String, usize, usize)>; 9]) -> Paragraph {
        let own = child(Some(p), "pPr");
        let level = int(own, "lvl").unwrap_or(0.).clamp(0., 8.) as usize;
        let at = |list: &Vec<Levels<'a>>| list.iter().map(|l| l.get(level).copied().flatten()).collect::<Vec<_>>();
        let (near, far) = (at(&style.near), at(&style.far));
        let whole: Vec<Option<Node<'a>>> = std::iter::once(own).chain(near.iter().copied()).chain(far.iter().copied()).collect();
        let plain: Vec<Option<Node<'a>>> = near.iter().chain(&far).map(|l| child(*l, "defRPr")).collect();
        let value = |list: &[Option<Node<'a>>], name: &str| list.iter().find_map(|n| attr((*n)?, name));
        let inner = |list: &[Option<Node<'a>>], names: &[&str]| list.iter().find_map(|n| first(*n, names));
        let mut source: Vec<(Option<Node<'a>>, String)> = Vec::new();
        let mut parts: Vec<Node> = p.children().filter(Node::is_element).collect();
        parts.reverse();
        while let Some(part) = parts.pop() {
            match part.tag_name().name() {
                "r" | "fld" => {
                    let text = if attr(part, "type") == Some("slidenum") { self.number.to_string() } else { child(Some(part), "t").and_then(|t| t.text()).unwrap_or_default().to_owned() };
                    source.push((child(Some(part), "rPr"), text));
                }
                "br" => source.push((child(Some(part), "rPr"), "\n".into())),
                "AlternateContent" => {
                    if child(Some(part), "Choice").is_some_and(|c| c.descendants().any(|d| d.tag_name().name() == "oMath")) {
                        self.miss("equation");
                    }
                    parts.extend(child(Some(part), "Fallback").into_iter().flat_map(|f| f.children()).filter(Node::is_element).rev());
                }
                "m" => self.miss("equation"),
                _ => {}
            }
        }
        let size_of = |own: Option<Node<'a>>| own.and_then(|o| attr(o, "sz")).or_else(|| value(&plain, "sz")).and_then(|s| s.parse::<f32>().ok()).filter(|s| *s > 0.).map_or(18., |s| (s / 100.).min(4000.));
        let mut runs = Vec::new();
        for (props, text) in source {
            let mut list = vec![props];
            list.extend(plain.iter().copied());
            if first(props, &["effectLst", "ln"]).is_some() {
                self.miss("wordart");
            }
            let click = child(props, "hlinkClick");
            let own_paint = |this: &mut Self, n: Option<Node<'a>>| first(n, &["solidFill", "gradFill"]).and_then(|f| this.fill(f, None).0);
            let mut paint = own_paint(self, props);
            if paint.is_none() && click.is_some() {
                paint = self.colors.theme.get(self.colors.map.get("hlink").map_or("hlink", String::as_str)).map(|rgb| Paint { rgb: *rgb, alpha: 1. });
            }
            for n in &near {
                paint = paint.or_else(|| own_paint(self, child(*n, "defRPr")));
            }
            paint = paint.or(style.color);
            for n in &far {
                paint = paint.or_else(|| own_paint(self, child(*n, "defRPr")));
            }
            let text_color = self.colors.theme.get(self.colors.map.get("tx1").map_or("dk1", String::as_str));
            let face = inner(&list, &["latin"]).and_then(|l| attr(l, "typeface")).unwrap_or_default().to_lowercase();
            let is = |name: &str| value(&list, name).map(|v| matches!(v, "1" | "true"));
            let target = click.and_then(|c| link(c, "id")).and_then(|id| self.deck.rels.get(&self.part)?.get(id)).filter(|r| r.outside).map(|r| r.target.clone());
            runs.push(Run {
                text: if value(&list, "cap") == Some("all") { text.to_uppercase() } else { text },
                size: size_of(props),
                look: Look {
                    bold: is("b").unwrap_or(style.bold),
                    italic: is("i").unwrap_or(false),
                    mono: ["courier", "consolas", "mono", "menlo", "typewriter", "fira code", "source code"].iter().any(|m| face.contains(m)),
                },
                under: value(&list, "u").is_some_and(|u| u != "none") || click.is_some(),
                strike: value(&list, "strike").is_some_and(|s| s != "noStrike"),
                paint: paint.or(text_color.map(|rgb| Paint { rgb: *rgb, alpha: 1. })).unwrap_or(BLACK),
                shift: (int(props, "baseline").unwrap_or(0.) / 100_000.).clamp(-1., 1.),
                link: target,
            });
        }
        let end = size_of(child(Some(p), "endParaRPr"));
        let lead = runs.iter().find(|r| !r.text.trim().is_empty()).cloned();
        let mut bullet = None;
        if let Some(lead) = lead {
            for deeper in counters.iter_mut().skip(level + 1) {
                *deeper = None;
            }
            let kind = inner(&whole, &["buNone", "buChar", "buAutoNum", "buBlip"]);
            let mut text = None;
            match kind.map(|k| k.tag_name().name()) {
                Some("buAutoNum") => {
                    let scheme = kind.and_then(|k| attr(k, "type")).unwrap_or("arabicPeriod").to_owned();
                    let start = int(kind, "startAt").unwrap_or(1.).max(1.) as usize;
                    let n = counters[level].as_ref().filter(|c| c.0 == scheme && c.1 == start).map_or(start, |c| c.2 + 1);
                    text = Some(number(&scheme, n));
                    counters[level] = Some((scheme, start, n));
                }
                other => {
                    counters[level] = None;
                    if other == Some("buChar") {
                        let sign = kind.and_then(|k| attr(k, "char")).unwrap_or("•");
                        let font = inner(&whole, &["buFont"]).and_then(|f| attr(f, "typeface")).unwrap_or_default().to_lowercase();
                        let symbols = ["wingdings", "webdings", "symbol", "marlett"].iter().any(|f| font.contains(f));
                        text = Some(if !symbols { sign.to_owned() } else { match sign { "§" | "n" | "q" => "▪", "Ø" => "►", "l" => "●", _ => "•" }.into() });
                    } else if other == Some("buBlip") {
                        text = Some("•".into());
                    }
                }
            }
            if let Some(text) = text {
                let paint = inner(&whole, &["buClr", "buClrTx"]).filter(|c| c.tag_name().name() == "buClr").and_then(|c| self.colors.inside(Some(c))).unwrap_or(lead.paint);
                let kind = inner(&whole, &["buSzPct", "buSzPts", "buSzTx"]);
                let size = match (kind.map(|k| k.tag_name().name()), int(kind, "val")) { (Some("buSzPct"), Some(v)) => lead.size * v / 100_000., (Some("buSzPts"), Some(v)) => v / 100., _ => lead.size };
                bullet = Some(Run { text, size: size.clamp(1., 4000.), paint, under: false, strike: false, shift: 0., link: None, look: Look { bold: lead.look.bold, ..Default::default() } });
            }
        }
        let place = |name: &str| pt(value(&whole, name).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.));
        Paragraph {
            runs,
            side: match value(&whole, "algn") { Some("ctr") => "center", Some("r") => "right", Some("just" | "justLow" | "dist" | "thaiDist") => "justify", _ => "left" },
            left: place("marL"),
            indent: place("indent"),
            bullet,
            line: gap(inner(&whole, &["lnSpc"]), Gap::Lines(1.)),
            before: gap(inner(&whole, &["spcBef"]), Gap::Points(0.)),
            after: gap(inner(&whole, &["spcAft"]), Gap::Points(0.)),
            end,
        }
    }
    /// `None` when there is nothing to read.
    fn frame(&mut self, body: Option<Node<'a>>, style: &Style<'a>) -> Option<Frame> {
        let mut style = style.clone();
        style.near.insert(0, levels(child(body, "lstStyle")));
        let mut counters: [Option<(String, usize, usize)>; 9] = Default::default();
        let text: Vec<Paragraph> = all(body, "p").map(|p| self.paragraph(p, &style, &mut counters)).collect();
        if !text.iter().any(|p| p.runs.iter().any(|r| !r.text.trim().is_empty())) {
            return None;
        }
        let bodies: Vec<Option<Node<'a>>> = std::iter::once(child(body, "bodyPr")).chain(style.bodies.iter().copied()).collect();
        let value = |name: &str| bodies.iter().find_map(|n| attr((*n)?, name));
        let pad = |name: &str, or: f32| pt(value(name).and_then(|v| v.parse::<f32>().ok()).unwrap_or(or)).max(0.);
        let fit = bodies.iter().find_map(|n| first(*n, &["normAutofit", "spAutoFit", "noAutofit"])).filter(|f| f.tag_name().name() == "normAutofit");
        if bodies.iter().find_map(|n| child(*n, "prstTxWarp")).and_then(|w| attr(w, "prst")).is_some_and(|w| w != "textNoShape") {
            self.miss("wordart");
        }
        let anchor = style.cell.map_or_else(|| value("anchor"), |c| Some(c.1));
        Some(Frame {
            all: text,
            pad: style.cell.map_or_else(|| [pad("lIns", 91_440.), pad("tIns", 45_720.), pad("rIns", 91_440.), pad("bIns", 45_720.)], |c| c.0),
            anchor: match anchor { Some("ctr") => "middle", Some("b") => "bottom", _ => "top" },
            wrap: value("wrap") != Some("none"),
            scale: (int(fit, "fontScale").unwrap_or(100_000.) / 100_000.).clamp(0.05, 1.),
            tight: (int(fit, "lnSpcReduction").unwrap_or(0.) / 100_000.).clamp(0., 0.9),
            turn: match value("vert") { Some("vert270") => 270., Some("vert" | "eaVert" | "mongolianVert" | "wordArtVert" | "wordArtVertRtl") => 90., _ => 0. },
        })
    }
    /// Lines of the text at one scale: the pieces and their height.
    fn lay(&mut self, f: &Frame, width: f32, scale: f32) -> (Vec<Piece>, f32) {
        let mut out: Vec<Piece> = Vec::new();
        let mut y = 0.;
        let right = width - f.pad[2];
        for (i, p) in f.all.iter().enumerate() {
            let left = f.pad[0] + p.left;
            let begin = f.pad[0].max(left + p.indent);
            let mut start = begin;
            let mut mark = None;
            if let Some(b) = &p.bullet {
                let run = Run { text: self.known(&b.text), ..b.clone() };
                let size = b.size * scale;
                let long = self.paper.measure_look(&run.text, size, run.look);
                start = if left > begin + long { left } else { begin + long + size * 0.3 };
                mark = Some(Piece { x: begin, y: 0., run, size, long });
            }
            // Words, spaces and ends of lines.
            let mut lines: Vec<(Vec<Piece>, f32, bool)> = vec![(Vec::new(), 0., false)];
            let mut used = 0.;
            let mut first_line = true;
            for r in &p.runs {
                let size = r.size * scale * if r.shift != 0. { 0.67 } else { 1. };
                let text = self.known(&r.text.replace('\u{b}', "\n"));
                let mut words: Vec<String> = Vec::new();
                for c in text.chars() {
                    let alike = words.last().and_then(|w| w.chars().last()).is_some_and(|l| c != '\n' && l != '\n' && (l == ' ') == (c == ' '));
                    if alike { if let Some(w) = words.last_mut() { w.push(c); } } else { words.push(c.into()); }
                }
                for word in words {
                    let room = (right - if first_line { start } else { left }).max(1.);
                    if word == "\n" {
                        if let Some(l) = lines.last_mut() { (l.1, l.2) = (l.1.max(size), true); }
                        lines.push((Vec::new(), 0., false));
                        (used, first_line) = (0., false);
                        continue;
                    }
                    let long = self.paper.measure_look(&word, size, r.look);
                    let space = word.starts_with(' ');
                    let count = lines.len();
                    let empty = lines.last().is_some_and(|l| l.0.iter().all(|p| p.run.text.starts_with(' ')));
                    if space && empty && count > 1 && !lines[count - 2].2 {
                        continue;
                    }
                    if f.wrap && !space && used + long > room && !empty {
                        lines.push((Vec::new(), 0., false));
                        (used, first_line) = (0., false);
                    }
                    let mut rest = word;
                    while !rest.is_empty() {
                        let room = (right - if first_line { start } else { left }).max(1.);
                        let mut cut = rest.len();
                        if f.wrap && !space && self.paper.measure_look(&rest, size, r.look) > room {
                            let mut sum = 0.;
                            cut = rest.char_indices().find(|(at, c)| { sum += self.paper.measure_look(c.encode_utf8(&mut [0; 4]), size, r.look); *at > 0 && sum > room }).map_or(rest.len(), |x| x.0);
                        }
                        let tail = rest.split_off(cut);
                        let long = self.paper.measure_look(&rest, size, r.look);
                        if let Some(l) = lines.last_mut() {
                            l.0.push(Piece { x: used, y: 0., run: Run { text: rest, ..r.clone() }, size, long });
                            l.1 = l.1.max(size);
                        }
                        used += long;
                        rest = tail;
                        if !rest.is_empty() {
                            lines.push((Vec::new(), 0., false));
                            (used, first_line) = (0., false);
                        }
                    }
                }
            }
            let space = |g: Gap, size: f32| match g { Gap::Points(v) => v * scale, Gap::Lines(v) => v * 1.2 * size };
            let count = lines.len();
            for (n, (mut line, mut high, forced)) in lines.into_iter().enumerate() {
                if high == 0. {
                    high = p.end * scale;
                }
                if n == 0 && i > 0 {
                    y += space(p.before, high);
                }
                while line.last().is_some_and(|p| p.run.text.starts_with(' ')) {
                    line.pop();
                }
                let step = match p.line { Gap::Points(v) => v * scale, Gap::Lines(v) => 1.2 * high * v * (1. - f.tight) };
                let base = y + (step - 0.295 * high).max(0.45 * high);
                let from = if n == 0 { start } else { left };
                let long = line.last().map_or(0., |p| p.x + p.long);
                let free = right - from - long;
                let gaps = line.iter().filter(|p| p.run.text.starts_with(' ')).count();
                let (mut x, mut wider) = (from, 0.);
                match p.side {
                    "center" => x += free / 2.,
                    "right" => x += free,
                    "justify" if n + 1 < count && !forced && gaps > 0 && f.wrap => wider = free.max(0.) / gaps as f32,
                    _ => {}
                }
                if n == 0
                    && let Some(m) = &mark
                {
                    out.push(Piece { y: base, ..m.clone() });
                }
                for piece in line {
                    let shift = piece.run.shift * piece.run.size * scale;
                    let at = x + piece.x;
                    if piece.run.text.starts_with(' ') {
                        x += wider;
                    }
                    out.push(Piece { x: at, y: base - shift, ..piece });
                }
                y += step;
                if n + 1 == count && i + 1 < f.all.len() {
                    y += space(p.after, high);
                }
            }
        }
        (out, y)
    }
    /// Letters no font here has are left out and listed.
    fn known(&mut self, text: &str) -> String {
        let mut out = String::new();
        for c in text.chars() {
            let c = if matches!(c, '\t' | '\u{a0}' | '\u{202f}') { ' ' } else { c };
            if c == '\n' || self.paper.has(c) {
                out.push(c);
            } else if !c.is_control() && !matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{fe0e}' | '\u{fe0f}' | '\u{feff}') {
                self.missing.insert(c);
            }
        }
        out
    }
    fn text(&mut self, f: &Frame, s: &Spot) -> Option<()> {
        // A shape flipped upside down turns its text, a mirrored one does not.
        let turn = f.turn + if s.flip.1 { 180. } else { 0. };
        let s = Spot { turn: s.turn + turn, flip: (false, false), ..*s };
        let s = if f.turn != 0. { Spot { x: s.x + (s.w - s.h) / 2., y: s.y + (s.h - s.w) / 2., w: s.h, h: s.w, ..s } } else { s };
        let room = (s.h - f.pad[1] - f.pad[3]).max(0.);
        let (mut pieces, mut high) = self.lay(f, s.w, f.scale);
        // Letters here are of another width, so a text that is too long gets smaller.
        if f.wrap && high > room + 0.5 && room > 0. {
            let (mut low, mut top) = (0.4, 1.);
            let mut best = None;
            for _ in 0..8 {
                let k = (low + top) / 2.;
                let tried = self.lay(f, s.w, f.scale * k);
                if tried.1 <= room + 0.5 {
                    (low, best) = (k, Some(tried));
                } else {
                    top = k;
                }
            }
            (pieces, high) = best.unwrap_or_else(|| self.lay(f, s.w, f.scale * 0.4));
        }
        let from = f.pad[1] + match f.anchor { "middle" => (room - high) / 2., "bottom" => room - high, _ => 0. };
        self.pieces(&pieces, from, &s)
    }
    fn pieces(&mut self, pieces: &[Piece], from: f32, s: &Spot) -> Option<()> {
        let turned = s.turn.rem_euclid(360.) != 0.;
        if turned {
            // The paper turns under the text.
            let (cx, cy) = (s.x + s.w / 2., self.paper.height - s.y - s.h / 2.);
            let (sin, cos) = (-s.turn.to_radians()).sin_cos();
            self.paper.add(&format!("q {cos:.5} {sin:.5} {:.5} {cos:.5} {:.3} {:.3} cm\n", -sin, cx - cx * cos + cy * sin, cy - cx * sin - cy * cos));
        }
        for p in pieces {
            let (x, y) = (s.x + p.x, s.y + from + p.y);
            let (rgb, text) = (p.run.paint.rgb, p.run.text.as_str());
            let clear = self.paper.alpha(p.run.paint.alpha);
            if !clear.is_empty() {
                self.paper.add(&format!("q {clear}\n"));
            }
            if !text.trim().is_empty() {
                self.paper.run(x, y, p.size, rgb, p.run.look, text).ok()?;
            }
            if p.run.under {
                self.paper.fill(x, y + p.size * 0.12, p.long, p.size * 0.055, rgb);
            }
            if p.run.strike {
                self.paper.fill(x, y - p.size * 0.28, p.long, p.size * 0.055, rgb);
            }
            if !clear.is_empty() {
                self.paper.add("Q\n");
            }
            if let Some(to) = p.run.link.as_ref().filter(|_| !turned) {
                self.paper.link(x, y - p.size, p.long, p.size * 1.25, to);
            }
        }
        if turned {
            self.paper.add("Q\n");
        }
        Some(())
    }

    fn geometry(&self, list: &[Option<Node<'a>>], s: &Spot) -> Option<Vec<Outline>> {
        for n in list {
            if let Some(p) = child(*n, "prstGeom") {
                return preset(attr(p, "prst").unwrap_or("rect"), s.w, s.h, child(Some(p), "avLst"));
            }
            if let Some(c) = child(*n, "custGeom") {
                return custom(c, s.w, s.h);
            }
        }
        preset("rect", s.w, s.h, None)
    }
    /// Shapes of the layout and the master that this one takes its look from.
    fn chain(&self, shape: Node<'a>, own: bool) -> (Vec<Option<Node<'a>>>, Option<&'a str>) {
        let Some(ph) = holder(shape).filter(|_| own) else { return (vec![Some(shape)], None) };
        let kind = kind_of(ph);
        let index = attr(ph, "idx");
        let same = |a: &str, b: &str| a == b || title(a) && title(b) || matches!(a, "body" | "subTitle" | "obj") && matches!(b, "body" | "subTitle" | "obj");
        let get = |n: &&Node<'a>| holder(**n).map(|h| (kind_of(h), attr(h, "idx")));
        let layout = self.holders[0].iter().find(|n| index.is_some() && get(n).is_some_and(|h| h.1 == index))
            .or_else(|| self.holders[0].iter().find(|n| get(n).is_some_and(|h| h.0 == kind)))
            .or_else(|| self.holders[0].iter().find(|n| get(n).is_some_and(|h| same(h.0, kind))));
        let kind = layout.and_then(|l| holder(*l)).map_or(kind, kind_of);
        let want = if title(kind) { "title" } else if small(kind) { kind } else { "body" };
        let master = self.holders[1].iter().find(|n| get(n).is_some_and(|h| h.0 == want));
        (vec![Some(shape), layout.copied(), master.copied()], Some(kind))
    }
    fn shape(&mut self, shape: Node<'a>, groups: &[Group], own: bool) -> Option<()> {
        let (chain, kind) = self.chain(shape, own);
        let Some(spot) = chain.iter().find_map(|n| raw(form_of(*n))).map(|s| place(s, groups)) else { return Some(()) };
        let props: Vec<Option<Node<'a>>> = chain.iter().map(|n| child(*n, "spPr")).collect();
        let style = child(Some(shape), "style");
        self.effects(props[0]);
        let mut fill = (None, None);
        if let Some(f) = props.iter().find_map(|p| first(*p, &FILLS)) {
            fill = self.fill(f, None);
        } else if let Some(index) = int(child(style, "fillRef"), "idx").filter(|i| *i > 0.) {
            let color = self.colors.inside(child(style, "fillRef"));
            let base = if index > 1000. { self.theme_style("bgFillStyleLst", index - 1000.) } else { self.theme_style("fillStyleLst", index) };
            fill = match base { Some(f) if f.tag_name().name() != "blipFill" => self.fill(f, color), _ => (color, None) };
        }
        let line = props.iter().find_map(|p| child(*p, "ln"));
        let line = self.stroke(line, style);
        let picture = fill.1.and_then(|f| self.picture(Some(f)));
        if fill.0.is_some() || picture.is_some() || line.is_some() {
            match self.geometry(&props, &spot) {
                Some(shapes) => self.outlines(&spot, &shapes, fill.0, picture, line),
                None => {
                    self.miss("shape");
                    if let Some(shapes) = preset("rect", spot.w, spot.h, None) {
                        self.outlines(&spot, &shapes, fill.0, picture, line);
                    }
                }
            }
        }
        let styles = child(self.master, "txStyles");
        let far = match kind {
            Some(k) if title(k) => vec![levels(child(styles, "titleStyle"))],
            Some(k) if !small(k) => vec![levels(child(styles, "bodyStyle"))],
            _ => vec![self.defaults.clone(), levels(child(styles, "otherStyle"))],
        };
        let style = Style {
            near: chain[1..].iter().map(|n| levels(path(*n, &["txBody", "lstStyle"]))).collect(),
            far,
            bodies: chain[1..].iter().map(|n| path(*n, &["txBody", "bodyPr"])).collect(),
            color: self.colors.inside(child(style, "fontRef")),
            ..Default::default()
        };
        if let Some(frame) = self.frame(child(Some(shape), "txBody"), &style) {
            if kind.is_some_and(title) {
                let text: String = frame.all.iter().flat_map(|p| &p.runs).map(|r| r.text.as_str()).collect();
                self.paper.mark(1, &text, 0.);
            }
            self.text(&frame, &spot)?;
        }
        Some(())
    }
    fn photo(&mut self, n: Node<'a>, groups: &[Group], own: bool) {
        let props = child(Some(n), "spPr");
        if let Some(media) = n.descendants().find(|d| matches!(d.tag_name().name(), "videoFile" | "audioFile" | "wavAudioFile" | "quickTimeFile" | "media")) {
            self.miss(if media.tag_name().name().to_lowercase().contains("audio") { "audio" } else { "video" });
        }
        self.effects(props);
        let (chain, _) = self.chain(n, own);
        let Some(spot) = chain.iter().find_map(|n| raw(form_of(*n))).map(|s| place(s, groups)) else { return };
        let fill = child(Some(n), "blipFill");
        let Some(name) = self.picture(fill) else { return };
        let cut = |side: &str| (int(child(fill, "srcRect"), side).unwrap_or(0.) / 100_000.).clamp(-10., 0.99);
        let (l, t, r, b) = (cut("l"), cut("t"), cut("r"), cut("b"));
        let (w, h) = (spot.w / (1. - l - r).max(0.01), spot.h / (1. - t - b).max(0.01));
        let shapes = self.geometry(&[props], &spot).or_else(|| preset("rect", spot.w, spot.h, None)).unwrap_or_default();
        let area: String = shapes.iter().map(|o| o.text.as_str()).collect();
        let clear = int(child(child(fill, "blip"), "alphaModFix"), "amt").map_or(1., |a| a / 100_000.);
        let mut out = self.open(&spot, true);
        out += &format!("{}q {area}W* n {w:.3} 0 0 {:.3} {:.3} {:.3} cm /{name} Do Q Q\n", self.paper.alpha(clear), -h, -l * w, h - t * h);
        self.paper.add(&out);
        if let Some(line) = self.stroke(child(props, "ln"), child(Some(n), "style")) {
            self.outlines(&spot, &shapes, None, None, Some(line));
        }
    }
    fn table(&mut self, frame: Node<'a>, table: Node<'a>, groups: &[Group]) -> Option<()> {
        let from = raw(form_of(Some(frame)))?;
        let spot = place(from, groups);
        let k = if from.w > 0. { (spot.w / pt(from.w), spot.h / pt(from.h).max(0.01)) } else { (1., 1.) };
        let props = child(Some(table), "tblPr");
        let (head, bands) = (yes(props, "firstRow"), yes(props, "bandRow"));
        let columns: Vec<f32> = all(child(Some(table), "tblGrid"), "gridCol").map(|c| pt(int(Some(c), "w").unwrap_or(0.).max(0.)) * k.0).collect();
        if columns.is_empty() || columns.len() > 500 {
            return Some(());
        }
        let id = child(props, "tableStyleId").and_then(|t| t.text()).map(str::trim);
        let style = all(self.tables, "tblStyle").find(|s| id.is_some() && attr(*s, "styleId") == id);
        let unknown = id.is_some() && style.is_none();
        if unknown {
            self.miss("table");
        }
        // The usual look of new tables is not written in the file.
        let accent = self.colors.theme.get("accent1").copied().unwrap_or([0.27, 0.45, 0.77]);
        let rows: Vec<Node> = all(Some(table), "tr").take(2000).collect();
        struct Cell<'a> {
            at: usize,
            wide: usize,
            tall: usize,
            frame: Option<Frame>,
            fill: Option<Paint>,
            lines: [Option<Stroke<'a>>; 4],
        }
        let mut heights: Vec<f32> = rows.iter().map(|r| pt(int(Some(*r), "h").unwrap_or(0.).max(0.)) * k.1).collect();
        let mut cells: Vec<Vec<Cell>> = Vec::new();
        for (r, row) in rows.iter().enumerate() {
            let mut names = Vec::new();
            if head && r == 0 { names.push("firstRow") } else if bands && (r - usize::from(head)) % 2 == 0 { names.push("band1H") }
            names.push("wholeTbl");
            let parts: Vec<Node<'a>> = names.iter().filter_map(|n| child(style, n)).collect();
            let mut out = Vec::new();
            for (at, cell) in all(Some(*row), "tc").enumerate().take(columns.len()) {
                if yes(Some(cell), "hMerge") || yes(Some(cell), "vMerge") {
                    continue;
                }
                let wide = (int(Some(cell), "gridSpan").unwrap_or(1.).max(1.) as usize).min(columns.len() - at);
                let tall = (int(Some(cell), "rowSpan").unwrap_or(1.).max(1.) as usize).min(rows.len() - r);
                let own = child(Some(cell), "tcPr");
                let mut fill = None;
                if let Some(f) = first(own, &FILLS) {
                    fill = self.fill(f, None).0;
                } else {
                    for p in &parts {
                        let look = child(Some(*p), "tcStyle");
                        if let Some(f) = first(child(look, "fill"), &FILLS) {
                            fill = self.fill(f, None).0;
                            break;
                        }
                        if let Some(f) = child(look, "fillRef") {
                            fill = self.colors.inside(Some(f));
                            break;
                        }
                    }
                    fill = fill.or_else(|| self.colors.inside(child(props, "solidFill")));
                }
                let looks: Vec<Node<'a>> = parts.iter().filter_map(|p| child(Some(*p), "tcTxStyle")).collect();
                let mut color = looks.iter().find_map(|l| self.colors.inside(Some(*l)).or_else(|| self.colors.inside(child(Some(*l), "fontRef"))));
                let mut bold = looks.iter().find_map(|l| attr(*l, "b")).is_some_and(|b| b == "on");
                if unknown && fill.is_none() {
                    let pale = |k: f32| Paint { rgb: accent.map(|v| 1. - (1. - v) * k), alpha: 1. };
                    fill = if head && r == 0 { Some(pale(1.)) } else if bands { Some(pale(if (r - usize::from(head)) % 2 == 0 { 0.32 } else { 0.16 })) } else { None };
                    if head && r == 0 {
                        (color, bold) = (Some(WHITE), true);
                    }
                }
                let mut lines = [None; 4];
                for (i, (name, side)) in [("lnL", if at == 0 { "left" } else { "insideV" }), ("lnT", if r == 0 { "top" } else { "insideH" }), ("lnR", if at + wide >= columns.len() { "right" } else { "insideV" }), ("lnB", if r + tall >= rows.len() { "bottom" } else { "insideH" })].into_iter().enumerate() {
                    lines[i] = if let Some(l) = child(own, name) {
                        self.stroke(Some(l), None)
                    } else if style.is_some() {
                        let l = parts.iter().find_map(|p| path(Some(*p), &["tcStyle", "tcBdr", side, "ln"]));
                        self.stroke(l, None)
                    } else if unknown {
                        Some(Stroke { paint: WHITE, width: 1., head: "none", tail: "none" })
                    } else {
                        None
                    };
                }
                let pad = |name: &str, or: f32| pt(int(own, name).unwrap_or(or)).max(0.);
                let look = Style {
                    far: vec![self.defaults.clone(), levels(path(self.master, &["txStyles", "otherStyle"]))],
                    color,
                    bold,
                    cell: Some(([pad("marL", 91_440.), pad("marT", 45_720.), pad("marR", 91_440.), pad("marB", 45_720.)], own.and_then(|o| attr(o, "anchor")).unwrap_or("t"))),
                    ..Default::default()
                };
                let frame = self.frame(child(Some(cell), "txBody"), &look);
                if let Some(f) = frame.as_ref().filter(|_| tall == 1) {
                    let high = self.lay(f, columns[at..at + wide].iter().sum(), 1.).1 + f.pad[1] + f.pad[3];
                    heights[r] = heights[r].max(high);
                }
                out.push(Cell { at, wide, tall, frame, fill, lines });
            }
            cells.push(out);
        }
        // Rows that grew too much are pushed back together, as far as the slide goes.
        let whole: f32 = heights.iter().sum();
        let room = (self.paper.height - spot.y).max(spot.h);
        if whole > room {
            heights.iter_mut().for_each(|h| *h *= room / whole);
        }
        let mut marks = Vec::new();
        let mut y = spot.y;
        for (r, row) in cells.iter().enumerate() {
            for c in row {
                let x = spot.x + columns[..c.at].iter().sum::<f32>();
                let s = Spot { x, y, w: columns[c.at..c.at + c.wide].iter().sum(), h: heights[r..r + c.tall].iter().sum(), ..Default::default() };
                if let Some(f) = c.fill {
                    let shape = preset("rect", s.w, s.h, None).unwrap_or_default();
                    self.outlines(&s, &shape, Some(f), None, None);
                }
                if let Some(f) = &c.frame {
                    self.text(f, &s)?;
                }
                let corner = [(s.x, s.y, s.x, s.y + s.h), (s.x, s.y, s.x + s.w, s.y), (s.x + s.w, s.y, s.x + s.w, s.y + s.h), (s.x, s.y + s.h, s.x + s.w, s.y + s.h)];
                marks.extend(c.lines.iter().zip(corner).filter_map(|(l, c)| Some(((*l)?, c))));
            }
            y += heights[r];
        }
        let high = self.paper.height;
        for (l, (a, b, c, d)) in marks {
            let [r, g, bl] = l.paint.rgb;
            let clear = self.paper.alpha(l.paint.alpha);
            self.paper.add(&format!("q {clear}{r:.3} {g:.3} {bl:.3} RG {:.2} w {a:.2} {:.2} m {c:.2} {:.2} l S Q\n", l.width, high - b, high - d));
        }
        Some(())
    }
    fn tree(&mut self, tree: Option<Node<'a>>, groups: &[Group], own: bool) -> Option<()> {
        if groups.len() > DEEP {
            return None;
        }
        for n in tree.into_iter().flat_map(|t| t.children()).filter(Node::is_element) {
            self.shapes += 1;
            if self.shapes > SHAPES {
                return None;
            }
            let about = n.children().find(|c| c.tag_name().name().starts_with("nv"));
            if yes(child(about, "cNvPr"), "hidden") || !own && holder(n).is_some() {
                continue;
            }
            match n.tag_name().name() {
                "sp" | "cxnSp" => self.shape(n, groups, own)?,
                "pic" => self.photo(n, groups, own),
                "grpSp" => {
                    let form = form_of(Some(n));
                    if let Some(spot) = raw(form) {
                        let (off, ext) = (child(form, "chOff"), child(form, "chExt"));
                        let (w, h) = (int(ext, "cx").unwrap_or(spot.w), int(ext, "cy").unwrap_or(spot.h));
                        let mut inner = groups.to_vec();
                        inner.push(Group { spot, from: (int(off, "x").unwrap_or(spot.x), int(off, "y").unwrap_or(spot.y)), scale: (if w > 0. { spot.w / w } else { 1. }, if h > 0. { spot.h / h } else { 1. }) });
                        self.tree(Some(n), &inner, own)?;
                    }
                }
                "graphicFrame" => {
                    let data = path(Some(n), &["graphic", "graphicData"]);
                    let kind = data.and_then(|d| attr(d, "uri")).unwrap_or_default();
                    if let Some(t) = child(data, "tbl") {
                        self.table(n, t, groups)?;
                    } else if kind.contains("chart") {
                        self.miss("chart");
                    } else if kind.ends_with("/diagram") {
                        self.miss("smartart");
                    } else {
                        self.miss("object");
                        // An object carries a picture of itself.
                        if let Some(p) = data.and_then(|d| d.descendants().find(|d| d.tag_name().name() == "pic"))
                            && let Some(spot) = raw(form_of(Some(n))).map(|s| place(s, groups))
                            && let Some(name) = self.picture(child(Some(p), "blipFill"))
                        {
                            self.paper.place(&name, spot.x, spot.y, spot.w, spot.h);
                        }
                    }
                }
                "AlternateContent" => {
                    let choice = child(Some(n), "Choice");
                    let equation = choice.is_some_and(|c| c.descendants().any(|d| d.tag_name().name() == "oMath"));
                    if equation {
                        self.miss("equation");
                    }
                    let usable = !equation && first(choice, &["sp", "pic", "grpSp", "graphicFrame", "cxnSp"]).is_some();
                    self.tree(if usable { choice } else { child(Some(n), "Fallback") }, groups, own)?;
                }
                _ => {}
            }
        }
        Some(())
    }
    fn background(&mut self, owners: &[(String, Node<'a>)]) {
        let mut paint = WHITE;
        let (w, h) = (self.paper.width, self.paper.height);
        for (part, n) in owners {
            let Some(bg) = path(Some(*n), &["cSld", "bg"]) else { continue };
            self.part.clone_from(part);
            if let Some(f) = first(child(Some(bg), "bgPr"), &FILLS) {
                let fill = self.fill(f, None);
                if let Some(name) = fill.1.and_then(|f| self.picture(Some(f))) {
                    return self.paper.place(&name, 0., 0., w, h);
                }
                paint = fill.0.unwrap_or(WHITE);
            } else if let Some(r) = child(Some(bg), "bgRef") {
                let color = self.colors.inside(Some(r));
                let base = int(Some(r), "idx").filter(|i| *i > 1000.).and_then(|i| self.theme_style("bgFillStyleLst", i - 1000.));
                paint = base.filter(|b| b.tag_name().name() != "blipFill").and_then(|b| self.fill(b, color).0).or(color).unwrap_or(WHITE);
            }
            break;
        }
        self.paper.fill(0., 0., w, h, paint.rgb);
    }
}
fn arrow(kind: &str, from: (f32, f32), to: (f32, f32), width: f32) -> String {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let long = dx.hypot(dy);
    if kind == "none" || long < 0.01 {
        return String::new();
    }
    let (ux, uy) = (dx / long, dy / long);
    let size = (width * 3.).max(4.5);
    let at = |along: f32, side: f32| (to.0 - ux * along - uy * side, to.1 - uy * along + ux * side);
    let points = match kind {
        "oval" | "diamond" => vec![at(-size / 2., 0.), at(0., size / 2.), at(size / 2., 0.), at(0., -size / 2.)],
        _ => vec![at(-width * 0.5, 0.), at(size, size / 2.), at(size, -size / 2.)],
    };
    polygon(&points, true).text + "f "
}

/// `1-3, 5` as positions from zero. Empty means all that are not hidden.
fn choose(spec: &str, count: usize, hidden: &dyn Fn(usize) -> bool, also: bool) -> Option<Vec<usize>> {
    if spec.trim().is_empty() {
        return Some((0..count).filter(|i| also || !hidden(*i)).collect());
    }
    Some(crate::pdf_edit::pages(spec, count as u32).ok()?.into_iter().map(|n| n as usize - 1).collect())
}

/// The PDF and what was left out of it. Input: file, slides, hidden and notes.
pub fn convert(text: &str, en: bool, cancel: &AtomicBool) -> Option<(Vec<u8>, String)> {
    let v = crate::form::unpack(text);
    let at = |i: usize| v.get(i).copied().unwrap_or_default();
    let data = super::files::load(at(0).trim())?;
    deck(&container::read(&data, cancel)?, &container::media(&data, cancel), [at(1), at(2), at(3)], en, cancel)
}
fn deck(parts: &Parts, media: &Media, [spec, hidden, notes]: [&str; 3], en: bool, cancel: &AtomicBool) -> Option<(Vec<u8>, String)> {
    let mut docs = HashMap::new();
    let mut rels: HashMap<String, HashMap<String, Rel>> = HashMap::new();
    for (name, text) in parts.iter().filter(|p| p.0.starts_with("ppt/")) {
        if name.contains("/_rels/") {
            let owner = name.replace("/_rels/", "/").trim_end_matches(".rels").to_owned();
            let doc = container::xml(text)?;
            let list = doc.descendants().filter(|n| n.tag_name().name() == "Relationship").filter_map(|n| {
                let outside = attr(n, "TargetMode") == Some("External");
                let target = attr(n, "Target")?;
                Some((attr(n, "Id")?.to_owned(), Rel { kind: attr(n, "Type")?.rsplit('/').next()?.into(), target: if outside { target.into() } else { resolve(&owner, target) }, outside }))
            }).collect();
            rels.insert(owner, list);
        } else if ["slides/", "slideLayouts/", "slideMasters/", "theme/", "notesSlides/", "presentation.xml", "tableStyles.xml"].iter().any(|k| name[4..].starts_with(k)) {
            docs.insert(name.clone(), container::xml(text.trim_start_matches('\u{feff}').trim())?);
        }
    }
    let deck = Deck { rels: &rels, media };
    let root = |name: &str| docs.get(name).map(|d| d.root_element());
    let link_of = |part: &str, kind: &str| rels.get(part)?.values().find(|r| r.kind == kind && !r.outside).map(|r| r.target.clone());
    let main = root("ppt/presentation.xml")?;
    let size = child(Some(main), "sldSz");
    let (w, h) = (pt(int(size, "cx").unwrap_or(9_144_000.)), pt(int(size, "cy").unwrap_or(6_858_000.)));
    if !(36. ..=4032.).contains(&w) || !(36. ..=4032.).contains(&h) {
        return None;
    }
    let order: Vec<String> = all(child(Some(main), "sldIdLst"), "sldId").filter_map(|s| rels.get("ppt/presentation.xml")?.get(link(s, "id")?)).map(|r| r.target.clone()).filter(|t| docs.contains_key(t)).collect();
    let concealed = |i: usize| root(&order[i]).is_some_and(|s| matches!(attr(s, "show"), Some("0" | "false")));
    let chosen = choose(spec, order.len(), &concealed, hidden == "yes")?;
    if chosen.is_empty() || chosen.len() > 2000 {
        return None;
    }
    let mut paper = Paper::new(w, h, en).ok()?;
    let mut left_out = BTreeMap::new();
    let mut missing = BTreeSet::new();
    let mut fresh = true;
    let mut speeches: Vec<(usize, Vec<String>)> = Vec::new();
    for i in &chosen {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        if !std::mem::take(&mut fresh) {
            paper.pages.push(String::new());
        }
        let part = order[*i].clone();
        let slide = root(&part)?;
        let layout_part = link_of(&part, "slideLayout").unwrap_or_default();
        let layout = root(&layout_part);
        let master_part = link_of(&layout_part, "slideMaster").unwrap_or_default();
        let master = root(&master_part);
        let theme = link_of(&master_part, "theme").and_then(|t| root(&t));
        let mut colors = Colors { map: [("bg1", "lt1"), ("tx1", "dk1"), ("bg2", "lt2"), ("tx2", "dk2")].map(|(a, b)| (a.to_owned(), b.to_owned())).into(), ..Default::default() };
        for c in path(theme, &["themeElements", "clrScheme"]).into_iter().flat_map(|c| c.children()).filter(Node::is_element) {
            if let Some(p) = Colors::default().inside(Some(c)) {
                colors.theme.insert(c.tag_name().name().into(), p.rgb);
            }
        }
        for map in [child(master, "clrMap"), path(layout, &["clrMapOvr", "overrideClrMapping"]), path(Some(slide), &["clrMapOvr", "overrideClrMapping"])].into_iter().flatten() {
            colors.map.extend(map.attributes().map(|a| (a.name().to_owned(), a.value().to_owned())));
        }
        let mut now = Slide {
            deck: &deck,
            paper: &mut paper,
            colors,
            theme,
            part: part.clone(),
            holders: [layout, master].map(|n| path(n, &["cSld", "spTree"]).into_iter().flat_map(|t| t.children()).filter(|n| n.is_element() && holder(*n).is_some()).collect()),
            master,
            defaults: levels(child(Some(main), "defaultTextStyle")),
            tables: root("ppt/tableStyles.xml"),
            number: i + 1,
            shapes: 0,
            left_out: &mut left_out,
            missing: &mut missing,
        };
        let owners: Vec<(String, Node)> = [(part.clone(), Some(slide)), (layout_part.clone(), layout), (master_part.clone(), master)].into_iter().filter_map(|(p, n)| Some((p, n?))).collect();
        now.background(&owners);
        let show = |n: Option<Node>| !n.and_then(|n| attr(n, "showMasterSp")).is_some_and(|v| v == "0" || v == "false");
        let tree = |n: Option<Node<'_>>| path(n, &["cSld", "spTree"]).map(|t| t.id());
        let find = |n: Option<Node<'_>>, part: &str| tree(n).and_then(|id| docs.get(part)?.get_node(id));
        if show(Some(slide)) && show(layout) {
            now.part.clone_from(&master_part);
            now.tree(find(master, &master_part), &[], false)?;
        }
        if show(Some(slide)) {
            now.part.clone_from(&layout_part);
            now.tree(find(layout, &layout_part), &[], false)?;
        }
        now.part.clone_from(&part);
        now.tree(find(Some(slide), &part), &[], true)?;
        if child(Some(slide), "timing").is_some_and(|t| t.descendants().any(|d| matches!(d.tag_name().name(), "anim" | "animEffect" | "set"))) {
            now.miss("animation");
        }
        if notes != "none" && !notes.is_empty() {
            let page = link_of(&part, "notesSlide").and_then(|p| root(&p));
            let body = path(page, &["cSld", "spTree"]).into_iter().flat_map(|t| t.children()).find(|n| holder(*n).is_some_and(|h| kind_of(h) == "body"));
            let lines: Vec<String> = all(child(body, "txBody"), "p").map(|p| p.children().map(|r| if r.tag_name().name() == "br" { "\n".into() } else { child(Some(r), "t").and_then(|t| t.text()).unwrap_or_default().to_owned() }).collect::<String>()).collect();
            if lines.iter().any(|l| !l.trim().is_empty()) {
                if notes == "after" {
                    speech(&mut paper, i + 1, &lines, en)?;
                } else {
                    speeches.push((i + 1, lines));
                }
            }
        }
    }
    for (n, lines) in speeches {
        speech(&mut paper, n, &lines, en)?;
    }
    let pages = paper.pages.len();
    let names = [
        ("chart", "Grafy|Charts"), ("smartart", "Diagramy SmartArt|SmartArt"), ("gradient", "Přechody barev, kreslí se jednou barvou|Gradients, drawn in one colour"), ("pattern", "Vzorované výplně, kreslí se jednou barvou|Patterns, drawn in one colour"),
        ("wordart", "Efekty písma|WordArt effects"), ("shadow", "Stíny|Shadows"), ("effect", "Záře, odlesky a 3D|Glows, reflections and 3D"), ("animation", "Animace|Animations"), ("video", "Video|Video"), ("audio", "Zvuk|Sound"),
        ("equation", "Rovnice|Equations"), ("vector", "Obrázky EMF a WMF|EMF and WMF pictures"), ("linked", "Obrázky mimo soubor|Pictures outside of the file"), ("damaged", "Poškozené obrázky|Damaged pictures"), ("object", "Vložené objekty|Embedded objects"),
        ("shape", "Neznámé tvary, místo nich je obdélník|Unknown shapes, a rectangle instead"), ("table", "Styl tabulky, použil se obvyklý vzhled|Table style, the usual look is used"),
    ];
    let mut report = vec![if en { format!("Slides {}, pages {pages}", chosen.len()) } else { format!("Snímků {}, stránek {pages}", chosen.len()) }];
    for (key, name) in names {
        if let Some(slides) = left_out.get(key) {
            let list = slides.iter().map(usize::to_string).collect::<Vec<_>>().join(", ");
            report.push(format!("{}  {} {list}", crate::form::say(en, name), if en { "slide" } else { "snímek" }));
        }
    }
    if report.len() == 1 && missing.is_empty() {
        report.push(if en { "Everything was drawn." } else { "Nakreslilo se všechno." }.into());
    }
    if !missing.is_empty() {
        report.push(format!("{}  {}", if en { "Characters the font lacks" } else { "Znaky, které písmo nemá" }, missing.iter().take(60).map(char::to_string).collect::<Vec<_>>().join(" ")));
    }
    Some((paper.finish().ok()?, report.join("\n")))
}
/// Notes of the speaker on their own pages.
fn speech(paper: &mut Paper, slide: usize, lines: &[String], en: bool) -> Option<()> {
    let size = (paper.height / 32.).clamp(8., 16.);
    let edge = paper.width * 0.07;
    let heading = if en { format!("Notes for slide {slide}") } else { format!("Poznámky ke snímku {slide}") };
    let mut y = f32::MAX;
    for (i, line) in std::iter::once(heading.as_str()).chain(lines.iter().flat_map(|l| l.split(['\n', '\u{b}']))).enumerate() {
        let text: String = line.chars().map(|c| if paper.has(c) { c } else { ' ' }).collect();
        let size = if i == 0 { size * 1.4 } else { size };
        for row in paper.wrap(&text, size, paper.width - 2. * edge) {
            if y > paper.height - edge {
                paper.pages.push(String::new());
                y = edge + size;
            }
            paper.text(edge, y, size, crate::paperwork::pdf::INK, i == 0, &row).ok()?;
            y += size * 1.45;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests;
