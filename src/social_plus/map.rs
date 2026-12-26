//! Shapes of GeoJSON drawn without a map, and the parts of a phone screen that
//! video apps cover.
use super::{Action, Plan};
use crate::form::{picture, unpack};
use eframe::egui::{self, Ui};
use serde_json::Value;

pub struct Shape {
    pub points: Vec<[f64; 2]>,
    pub closed: bool,
}

pub fn read(text: &str) -> Option<Vec<Shape>> {
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let mut out = Vec::new();
    walk(&v, &mut out, 0);
    (!out.is_empty()).then_some(out)
}
fn walk(v: &Value, out: &mut Vec<Shape>, depth: usize) {
    if depth > 32 || out.len() > 50_000 {
        return;
    }
    for key in ["features", "geometries"] {
        for inner in v[key].as_array().into_iter().flatten() {
            walk(inner, out, depth + 1);
        }
    }
    if v["geometry"].is_object() {
        walk(&v["geometry"], out, depth + 1);
    }
    let point = |p: &Value| Some([p.get(0)?.as_f64()?, p.get(1)?.as_f64()?]).filter(|p| p.iter().all(|x| x.is_finite() && x.abs() < 1e7));
    let list = |l: &Value| l.as_array().map(|l| l.iter().filter_map(point).collect::<Vec<_>>()).unwrap_or_default();
    let mut add = |points: Vec<[f64; 2]>, closed: bool| {
        if !points.is_empty() {
            out.push(Shape { points, closed });
        }
    };
    let c = &v["coordinates"];
    let each = |v: &Value| v.as_array().cloned().unwrap_or_default();
    match v["type"].as_str().unwrap_or_default() {
        "Point" => add(point(c).into_iter().collect(), false),
        "MultiPoint" => list(c).into_iter().for_each(|p| add(vec![p], false)),
        "LineString" => add(list(c), false),
        "MultiLineString" => each(c).iter().for_each(|l| add(list(l), false)),
        "Polygon" => each(c).iter().for_each(|l| add(list(l), true)),
        "MultiPolygon" => each(c).iter().flat_map(each).for_each(|l| add(list(&l), true)),
        _ => {}
    }
}
pub fn bounds(shapes: &[Shape]) -> [f64; 4] {
    shapes.iter().flat_map(|s| &s.points).fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])])
}
pub fn svg(text: &str) -> Option<String> {
    let shapes = read(text)?;
    let b = bounds(&shapes);
    // One degree of longitude is shorter further from the equator.
    let squash = ((b[1] + b[3]) / 2.).clamp(-85., 85.).to_radians().cos();
    let (w, h) = (((b[2] - b[0]) * squash).max(1e-9), (b[3] - b[1]).max(1e-9));
    let k = (900. / w).min(520. / h).min(1e7);
    let (dx, dy) = ((960. - w * k) / 2., (580. - h * k) / 2.);
    let at = |p: &[f64; 2]| format!("{:.2} {:.2}", (p[0] - b[0]) * squash * k + dx, (b[3] - p[1]) * k + dy);
    let mut out = String::from("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"960\" height=\"580\"><rect width=\"960\" height=\"580\" fill=\"#f3f5f9\"/>");
    for s in shapes.iter().filter(|s| s.points.len() > 1) {
        let path: Vec<String> = s.points.iter().map(at).collect();
        out += &format!("<path d=\"M{}{}\" fill=\"{}\" fill-opacity=\"0.25\" stroke=\"#2f62cc\" stroke-width=\"2\" stroke-linejoin=\"round\"/>", path.join("L"), if s.closed { "Z" } else { "" }, if s.closed { "#4a80f0" } else { "none" });
    }
    for s in shapes.iter().filter(|s| s.points.len() == 1) {
        let p = at(&s.points[0]);
        let (x, y) = p.split_once(' ')?;
        out += &format!("<circle cx=\"{x}\" cy=\"{y}\" r=\"6\" fill=\"#e0533d\" stroke=\"#ffffff\" stroke-width=\"2\"/>");
    }
    Some(out + "</svg>")
}

/// Covered parts of a 1080 × 1920 screen: top, right, bottom, left.
/// Measured by Open Jellykit (MIT), apps move them from time to time.
pub fn margins(app: &str) -> [f64; 4] {
    match app {
        "tiktok" => [150., 150., 420., 60.],
        "reels" => [220., 140., 480., 60.],
        "shorts" => [170., 150., 400., 60.],
        _ => [220., 150., 480., 60.],
    }
}

pub fn draw(ui: &mut Ui, plan: &Plan, _: bool) {
    match plan.action {
        Action::Map => picture(ui, ("map", &plan.text), || svg(&plan.text)),
        Action::Zones => {
            let v = unpack(&plan.text);
            let (path, m) = (v[0].to_owned(), margins(v.get(1).copied().unwrap_or_default()));
            picture(ui, ("zones", &plan.text), || {
                let shown = image::open(&path).ok()?;
                let k = (270. / shown.width() as f32).max(480. / shown.height() as f32);
                let (w, h) = (shown.width() as f32 * k, shown.height() as f32 * k);
                let small = shown.resize(w.ceil() as u32 * 2, h.ceil() as u32 * 2, image::imageops::FilterType::Triangle);
                let mut data = std::io::Cursor::new(Vec::new());
                small.write_to(&mut data, image::ImageFormat::Png).ok()?;
                use base64::Engine;
                let data = base64::engine::general_purpose::STANDARD.encode(data.get_ref());
                let m = m.map(|x| x as f32 / 4.);
                let shade = |x: f32, y: f32, w: f32, h: f32| format!("<rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" fill=\"#e0334d\" fill-opacity=\"0.45\"/>");
                Some(format!(
                    "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"270\" height=\"480\"><image x=\"{}\" y=\"{}\" width=\"{w}\" height=\"{h}\" xlink:href=\"data:image/png;base64,{data}\"/>{}{}{}{}<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"none\" stroke=\"#60e5a0\" stroke-width=\"2\"/></svg>",
                    (270. - w) / 2., (480. - h) / 2.,
                    shade(0., 0., 270., m[0]), shade(0., 480. - m[2], 270., m[2]), shade(0., m[0], m[3], 480. - m[0] - m[2]), shade(270. - m[1], m[0], m[1], 480. - m[0] - m[2]),
                    m[3], m[0], 270. - m[1] - m[3], 480. - m[0] - m[2]
                ))
            });
        }
        Action::Links | Action::Signature => {
            let v = unpack(&plan.text);
            let at = |i: usize| v.get(i).copied().unwrap_or_default().trim().to_owned();
            let color = |i: usize| crate::form::hex(&at(i)).unwrap_or(egui::Color32::GRAY);
            let links = plan.action == Action::Links;
            let back = if links { color(4) } else { egui::Color32::WHITE };
            let ink = |c: egui::Color32| if 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32 > 150. { egui::Color32::from_rgb(17, 17, 17) } else { egui::Color32::WHITE };
            egui::Frame::new().fill(back).corner_radius(10).inner_margin(16).show(ui, |ui| {
                ui.set_width(340.);
                if links {
                    ui.vertical_centered(|ui| {
                        ui.label(egui::RichText::new(at(0)).size(22.).strong().color(ink(back)));
                        ui.label(egui::RichText::new(at(1)).color(ink(back)));
                        for row in at(2).lines().take(12) {
                            let name = row.split(';').next().unwrap_or_default();
                            let (r, _) = ui.allocate_exact_size(egui::vec2(300., 38.), egui::Sense::hover());
                            ui.painter().rect_filled(r, 9, color(3));
                            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, name, egui::FontId::proportional(15.), ink(color(3)));
                        }
                    });
                } else {
                    let r = ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.;
                        let line = |ui: &mut Ui, s: String, c: egui::Color32| ui.horizontal(|ui| { ui.add_space(12.); ui.label(egui::RichText::new(s).color(c)) });
                        ui.horizontal(|ui| { ui.add_space(12.); ui.label(egui::RichText::new(at(0)).size(17.).strong().color(color(6))) });
                        let job: Vec<String> = [at(1), at(2)].into_iter().filter(|s| !s.is_empty()).collect();
                        line(ui, job.join(", "), egui::Color32::from_rgb(51, 51, 51));
                        for i in 3..6 {
                            if !at(i).is_empty() {
                                line(ui, at(i), color(6));
                            }
                        }
                    }).response.rect;
                    ui.painter().rect_filled(egui::Rect::from_min_size(r.min, egui::vec2(3., r.height())), 0, color(6));
                }
            });
            ui.add_space(6.);
        }
        _ => {}
    }
}
