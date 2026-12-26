//! Pictures of these tools. What is shown is what will be saved.
use super::{Action, Plan};
use crate::form::{hex, picture, unpack};
use eframe::egui::{Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind, Ui, vec2};

/// Places of the colour spots in percent.
pub const SPOTS: [(u32, u32); 4] = [(15, 20), (85, 10), (75, 85), (10, 90)];

pub fn grain(size: f64, power: f64, w: f64, h: f64) -> String {
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\"><filter id=\"n\"><feTurbulence type=\"fractalNoise\" baseFrequency=\"{:.3}\" numOctaves=\"3\" stitchTiles=\"stitch\"/><feColorMatrix type=\"saturate\" values=\"0\"/></filter><rect width=\"{w}\" height=\"{h}\" filter=\"url(#n)\" opacity=\"{power:.2}\"/></svg>",
        0.9 / size
    )
}
fn css(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}
fn ink(c: Color32) -> Color32 {
    if 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32 > 150. { Color32::from_rgb(17, 17, 17) } else { Color32::WHITE }
}

/// A picture with a headline: size, headline, smaller text, two colours.
pub fn poster(v: &[&str]) -> Option<String> {
    use ab_glyph::{Font, FontArc};
    let at = |i: usize| v.get(i).copied().unwrap_or_default().trim();
    let (w, h) = at(0).split_once('x')?;
    let (w, h): (f32, f32) = (w.parse().ok()?, h.parse().ok()?);
    let (from, to) = (hex(at(3))?, hex(at(4))?);
    let title = Some(at(1)).filter(|t| !t.is_empty() && t.chars().count() <= 300)?;
    let fonts = eframe::egui::FontDefinitions::default();
    let font = FontArc::try_from_vec(fonts.font_data.get("Ubuntu-Light")?.font.to_vec()).ok()?;
    let units = font.units_per_em()?;
    let long = |s: &str, size: f32| s.chars().map(|c| font.h_advance_unscaled(font.glyph_id(c)) * size / units).sum::<f32>();
    let room = w * 0.84;
    let wrap = |s: &str, size: f32| {
        let mut rows: Vec<String> = Vec::new();
        for line in s.lines() {
            let mut row = String::new();
            for word in line.split_whitespace() {
                let joined = if row.is_empty() { word.to_owned() } else { format!("{row} {word}") };
                if long(&joined, size) > room && !row.is_empty() {
                    rows.push(std::mem::replace(&mut row, word.into()));
                } else {
                    row = joined;
                }
            }
            rows.push(row);
        }
        rows
    };
    // The largest letters that fit.
    let mut size = h.min(w) * 0.26;
    let (big, small, step) = loop {
        let big = wrap(title, size);
        let step = size * 0.42;
        let small = if at(2).is_empty() { vec![] } else { wrap(at(2), step) };
        let high = big.len() as f32 * size * 1.12 + small.len() as f32 * step * 1.35 + if small.is_empty() { 0. } else { size * 0.35 };
        if high <= h * 0.8 && big.iter().all(|r| long(r, size) <= room) && small.iter().all(|r| long(r, step) <= room) {
            break (big, small, step);
        }
        size *= 0.93;
        if size < 6. {
            return None;
        }
    };
    let middle = Color32::from_rgb(((from.r() as u16 + to.r() as u16) / 2) as u8, ((from.g() as u16 + to.g() as u16) / 2) as u8, ((from.b() as u16 + to.b() as u16) / 2) as u8);
    let color = css(ink(middle));
    let mut out = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\"><defs><linearGradient id=\"g\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"1\"><stop offset=\"0\" stop-color=\"{}\"/><stop offset=\"1\" stop-color=\"{}\"/></linearGradient></defs><rect width=\"{w}\" height=\"{h}\" fill=\"url(#g)\"/>", css(from), css(to));
    let high = big.len() as f32 * size * 1.12 + small.len() as f32 * step * 1.35 + if small.is_empty() { 0. } else { size * 0.35 };
    let mut y = (h - high) / 2.;
    for row in &big {
        y += size * 1.12;
        let letters = crate::data_plus::preview::lettering(&font, row, (w - long(row, size)) / 2., y - size * 0.24, size, &color)?;
        // The font is thin, an outline makes the headline stronger.
        out += &letters.replacen("<path ", &format!("<path stroke=\"{color}\" stroke-width=\"{:.2}\" ", size * 0.035), 1);
    }
    y += if small.is_empty() { 0. } else { size * 0.35 };
    for row in &small {
        y += step * 1.35;
        out += &crate::data_plus::preview::lettering(&font, row, (w - long(row, step)) / 2., y - step * 0.35, step, &color)?;
    }
    Some(out + "</svg>")
}

fn letters() -> Option<ab_glyph::FontArc> {
    let fonts = eframe::egui::FontDefinitions::default();
    ab_glyph::FontArc::try_from_vec(fonts.font_data.get("Ubuntu-Light")?.font.to_vec()).ok()
}
/// One line in the middle of a box, as large as it fits.
fn middle(text: &str, (w, h): (f32, f32), share: f32, color: Color32) -> Option<String> {
    use ab_glyph::Font;
    let font = letters()?;
    let units = font.units_per_em()?;
    if text.chars().any(|c| !c.is_whitespace() && font.glyph_id(c).0 == 0) {
        return None;
    }
    let long = text.chars().map(|c| font.h_advance_unscaled(font.glyph_id(c)) / units).sum::<f32>().max(0.1);
    let size = (w * 0.8 / long).min(h * share);
    let color = css(color);
    let svg = crate::data_plus::preview::lettering(&font, text, (w - long * size) / 2., h / 2. + size * 0.35, size, &color)?;
    Some(svg.replacen("<path ", &format!("<path stroke=\"{color}\" stroke-width=\"{:.2}\" ", size * 0.035), 1))
}
/// Filler for a page in the making: width, height, label and colours.
pub fn placeholder(v: &[&str]) -> Option<String> {
    let at = |i: usize| v.get(i).copied().unwrap_or_default().trim();
    let side = |i: usize| crate::calculate::common::number(at(i)).filter(|x| (1. ..=8192.).contains(x) && x.fract() == 0.);
    let (w, h) = (side(0)?, side(1)?);
    let (back, color) = (hex(at(3))?, hex(at(4))?);
    let label = if at(2).is_empty() { format!("{w} × {h}") } else { at(2).chars().take(200).collect() };
    let text = middle(&label, (w as f32, h as f32), 0.3, color)?;
    Some(format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\"><rect width=\"{w}\" height=\"{h}\" fill=\"{}\"/>{text}</svg>", css(back)))
}
/// A small picture from a letter or two: text, shape and colours.
pub fn letter(v: &[&str]) -> Option<String> {
    let at = |i: usize| v.get(i).copied().unwrap_or_default().trim();
    let text = Some(at(0)).filter(|t| (1..=4).contains(&t.chars().count()))?;
    let (back, color) = (css(hex(at(2))?), hex(at(3))?);
    let shape = match at(1) {
        "circle" => format!("<circle cx=\"256\" cy=\"256\" r=\"256\" fill=\"{back}\"/>"),
        "round" => format!("<rect width=\"512\" height=\"512\" rx=\"112\" fill=\"{back}\"/>"),
        "square" => format!("<rect width=\"512\" height=\"512\" fill=\"{back}\"/>"),
        _ => return None,
    };
    Some(format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"512\" height=\"512\">{shape}{}</svg>", middle(text, (512., 512.), 0.72, color)?))
}

pub fn draw(ui: &mut Ui, plan: &Plan, _: bool) {
    let v = unpack(&plan.text);
    let at = |i: usize| v.get(i).copied().unwrap_or_default().trim();
    let n = |i: usize| crate::calculate::common::number(at(i)).unwrap_or(0.);
    let color = |i: usize| hex(at(i)).unwrap_or(Color32::GRAY);
    match plan.action {
        Action::Poster => picture(ui, ("poster", &plan.text), || poster(&v)),
        Action::Placeholder => picture(ui, ("placeholder", &plan.text), || placeholder(&v)),
        Action::Letter => picture(ui, ("letter", &plan.text), || letter(&v)),
        Action::Grain => {
            let (size, power, back) = (n(0).clamp(0.1, 5.), n(1) / 100., css(color(2)));
            picture(ui, ("grain", &plan.text), || {
                let svg = grain(size, power, 560., 180.);
                Some(svg.replacen("<filter", &format!("<rect width=\"560\" height=\"180\" fill=\"{back}\"/><filter"), 1))
            });
        }
        Action::Mesh => {
            let colors: Vec<String> = (0..5).map(|i| css(color(i))).collect();
            picture(ui, ("mesh", &plan.text), || {
                let (w, h) = (560., 220.);
                let mut out = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\"><rect width=\"{w}\" height=\"{h}\" fill=\"{}\"/>", colors[0]);
                // The first gradient of the CSS lies on top.
                for (i, (x, y)) in SPOTS.iter().enumerate().rev() {
                    let (cx, cy) = (*x as f64 / 100. * w, *y as f64 / 100. * h);
                    // CSS ends the ellipse in the farthest corner.
                    let (fx, fy) = (cx.max(w - cx), cy.max(h - cy));
                    let (rx, ry) = (fx * 2f64.sqrt(), fy * 2f64.sqrt());
                    out += &format!("<defs><radialGradient id=\"m{i}\" gradientUnits=\"userSpaceOnUse\" cx=\"0\" cy=\"0\" r=\"1\" gradientTransform=\"translate({cx} {cy}) scale({rx} {ry})\"><stop offset=\"0\" stop-color=\"{c}\"/><stop offset=\"0.55\" stop-color=\"{c}\" stop-opacity=\"0\"/></radialGradient></defs><rect width=\"{w}\" height=\"{h}\" fill=\"url(#m{i})\"/>", c = colors[i + 1]);
                }
                Some(out + "</svg>")
            });
        }
        Action::Brutal => {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().min(560.), 150.), Sense::hover());
            let p = ui.painter_at(r);
            p.rect_filled(r, 8, Color32::from_rgb(236, 238, 242));
            let b = Rect::from_center_size(r.center(), vec2(190., 64.));
            p.rect_filled(b.translate(vec2(1., 1.) * (n(3) as f32).min(40.)), 0, color(1));
            p.rect(b, 0, color(0), Stroke::new((n(2) as f32).min(24.), color(1)), StrokeKind::Inside);
            p.text(b.center(), Align2::CENTER_CENTER, "QUANT", FontId::proportional(22.), color(1));
        }
        _ => {}
    }
}
