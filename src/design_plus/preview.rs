//! Live pictures of what the CSS will do.
use super::{colour, *};
use crate::form::{hex, picture};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};

pub fn draw(ui: &mut Ui, plan: &Plan, en: bool) {
    use Action::*;
    let v = unpack(&plan.text);
    let at = |i: usize| v.get(i).copied().unwrap_or_default().trim();
    let n = |i: usize| number(at(i)).unwrap_or(0.) as f32;
    let color = |i: usize| hex(at(i)).unwrap_or(Color32::GRAY);
    match plan.action {
        Path => return picture(ui, ("path", &plan.text), || path_picture(at(0), number(at(1))?, number(at(2))?, number(at(3))?)),
        Raster => {
            let svg = at(0).to_owned();
            return picture(ui, ("raster", at(0)), || fitted(&svg, 480., 220.));
        }
        Sprite | Random => return,
        _ => {}
    }
    let height = if matches!(plan.action, Gamut | Warmth | Filter) { 70. } else { 150. };
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().min(620.), height), Sense::hover());
    let p = ui.painter_at(r);
    let middle = r.center();
    let sample = tr(en, "Příliš žluťoučký", "Sample text");
    let time = ui.input(|i| i.time) as f32;
    p.rect_filled(r, 8, Color32::from_rgb(236, 238, 242));
    match plan.action {
        Shadow => {
            let blur = n(2).min(40.);
            for i in 0..14 {
                let turn = i as f32 / 14. * std::f32::consts::TAU;
                let at = middle + vec2(n(0), n(1)) + vec2(turn.cos(), turn.sin()) * blur * 0.35;
                p.text(at, Align2::CENTER_CENTER, sample, FontId::proportional(44.), color(3).gamma_multiply(if blur < 0.5 { 1. } else { 0.12 }));
            }
            p.text(middle, Align2::CENTER_CENTER, sample, FontId::proportional(44.), Color32::from_rgb(28, 32, 40));
        }
        Letters => {
            let (sin, cos) = n(0).to_radians().sin_cos();
            let letters: Vec<char> = sample.chars().collect();
            let size = 46.;
            let widths: Vec<f32> = letters.iter().map(|c| p.layout_no_wrap(c.to_string(), FontId::proportional(size), Color32::BLACK).size().x).collect();
            let all: f32 = widths.iter().sum();
            let mut x = middle.x - all / 2.;
            for (c, w) in letters.iter().zip(widths) {
                let k = (0.5 + ((x + w / 2. - middle.x) * sin) / (all * sin.abs() + size * cos.abs())).clamp(0., 1.);
                p.text(pos2(x, middle.y), Align2::LEFT_CENTER, c, FontId::proportional(size), color(1).lerp_to_gamma(color(2), k));
                x += w;
            }
        }
        Dashed => {
            let b = Rect::from_center_size(middle, vec2(260., 96.));
            let radius = n(3).min(48.);
            let mut path: Vec<Pos2> = Vec::new();
            for (corner, from) in [(b.right_top(), 270f32), (b.right_bottom(), 0.), (b.left_bottom(), 90.), (b.left_top(), 180.)] {
                let inner = corner + vec2(if corner.x > middle.x { -radius } else { radius }, if corner.y > middle.y { -radius } else { radius });
                path.extend((0..=12).map(|i| {
                    let a = (from + i as f32 * 7.5).to_radians();
                    inner + vec2(a.cos(), a.sin()) * radius
                }));
            }
            path.push(path[0]);
            p.extend(Shape::dashed_line(&path, Stroke::new(n(0).min(30.), color(4)), n(1).max(1.), n(2)));
        }
        Triangle => {
            let k = (130. / n(1).max(n(2)).max(1.)).min(1.);
            let (w, h) = (n(1) * k / 2., n(2) * k / 2.);
            let points = match at(0) {
                "up" => [vec2(0., -h), vec2(w, h), vec2(-w, h)],
                "down" => [vec2(-w, -h), vec2(w, -h), vec2(0., h)],
                "left" => [vec2(-w, 0.), vec2(w, -h), vec2(w, h)],
                _ => [vec2(-w, -h), vec2(w, 0.), vec2(-w, h)],
            };
            p.add(Shape::convex_polygon(points.map(|v| middle + v).to_vec(), color(3), Stroke::NONE));
        }
        Motion => {
            let seconds = n(1).max(0.05);
            // A short rest shows where one run ends.
            let t = ((time % (seconds + 0.6)) / seconds).min(1.);
            let eased = t * t * (3. - 2. * t);
            let wave = (t * std::f32::consts::PI).sin();
            let (alpha, shift, scale, angle) = match at(0) {
                "fade" => (eased, vec2(0., 0.), 1., 0.),
                "slide" => (eased, vec2(0., 24. * (1. - eased)), 1., 0.),
                "zoom" => (eased, vec2(0., 0.), 0.8 + 0.2 * eased, 0.),
                "bounce" => (1., vec2(0., -24. * wave), 1., 0.),
                "shake" => (1., vec2(-10. * wave, 0.), 1., -2. * wave),
                _ => (1., vec2(0., 0.), 1., 360. * eased),
            };
            box_at(&p, middle + shift, vec2(120., 60.) * scale, angle, Color32::from_rgb(74, 128, 240).gamma_multiply(alpha));
            ui.ctx().request_repaint();
        }
        Loader => {
            let (size, t, c) = (n(1).min(120.), (time / n(2).max(0.1)).fract(), color(3));
            match at(0) {
                "ring" => {
                    p.circle_stroke(middle, size / 2., Stroke::new((size / 10.).max(2.), c.gamma_multiply(0.2)));
                    let arc = (0..=16).map(|i| {
                        let a = (t + i as f32 / 64.) * std::f32::consts::TAU;
                        middle + vec2(a.cos(), a.sin()) * size / 2.
                    });
                    p.add(Shape::line(arc.collect(), Stroke::new((size / 10.).max(2.), c)));
                }
                "pulse" => {
                    let k = (t * std::f32::consts::PI).sin();
                    p.circle_filled(middle, size / 2. * (0.5 + 0.5 * k), c.gamma_multiply(0.4 + 0.6 * k));
                }
                _ => {
                    for i in 0..((t * 5.) as usize).min(4) {
                        p.circle_filled(middle + vec2((i as f32 - 1.5) * size / 4., 0.), size / 9., c);
                    }
                }
            }
            ui.ctx().request_repaint();
        }
        Scrollbar => {
            let b = Rect::from_center_size(middle, vec2(300., 120.));
            p.rect(b, 6, Color32::WHITE, Stroke::new(1.0_f32, Color32::LIGHT_GRAY), StrokeKind::Inside);
            let bar = Rect::from_min_max(pos2(b.right() - n(0).min(60.), b.top()), b.max);
            p.rect_filled(bar, 0, color(3));
            p.rect_filled(Rect::from_min_size(bar.min + vec2(0., 14.), vec2(bar.width(), 46.)), n(1).min(30.), color(2));
        }
        Flex => {
            let b = r.shrink(8.);
            let (row, back) = (at(0).starts_with("row"), at(0).ends_with("reverse"));
            let sizes = [vec2(64., 34.), vec2(90., 46.), vec2(48., 28.), vec2(76., 40.)];
            let gap = n(4).min(60.);
            let along = |v: egui::Vec2| if row { v.x } else { v.y * 0.62 };
            let across = |v: egui::Vec2| if row { v.y } else { v.x };
            let (long, wide) = if row { (b.width(), b.height()) } else { (b.height(), b.width()) };
            let used: f32 = sizes.iter().map(|s| along(*s)).sum::<f32>() + gap * 3.;
            let free = (long - used).max(0.);
            let (mut place, between) = match at(1) {
                "center" => (free / 2., 0.),
                "flex-end" => (free, 0.),
                "space-between" => (0., free / 3.),
                "space-around" => (free / 8., free / 4.),
                "space-evenly" => (free / 5., free / 5.),
                _ => (0., 0.),
            };
            for (i, s) in sizes.iter().enumerate() {
                let (a, c) = (along(*s), if at(2) == "stretch" { wide } else { across(*s) });
                let side = match at(2) { "center" => (wide - c) / 2., "flex-end" => wide - c, _ => 0. };
                let from = if back { long - place - a } else { place };
                let item = if row { Rect::from_min_size(b.min + vec2(from, side), vec2(a, c)) } else { Rect::from_min_size(b.min + vec2(side, from), vec2(c, a)) };
                p.rect_filled(item, 5, Color32::from_rgb(74, 128, 240));
                p.text(item.center(), Align2::CENTER_CENTER, i + 1, FontId::proportional(15.), Color32::WHITE);
                place += a + gap + between;
            }
        }
        Filter => {
            p.circle_filled(middle - vec2(150., 0.), 22., Color32::BLACK);
            p.text(middle - vec2(105., 0.), Align2::CENTER_CENTER, "→", FontId::proportional(24.), Color32::DARK_GRAY);
            let target = color(0);
            // The search takes a moment, so it runs only for a new colour.
            let id = egui::Id::new("filter-preview");
            let kept = ui.data(|d| d.get_temp::<(Color32, Color32)>(id)).filter(|k| k.0 == target);
            let made = kept.map_or_else(|| {
                let c = colour::filtered(colour::solve([target.r(), target.g(), target.b()].map(|x| x as f64 / 255.)).0).map(|x| (x * 255.).round() as u8);
                let made = Color32::from_rgb(c[0], c[1], c[2]);
                ui.data_mut(|d| d.insert_temp(id, (target, made)));
                made
            }, |k| k.1);
            p.circle_filled(middle - vec2(60., 0.), 22., made);
            p.circle_filled(middle + vec2(60., 0.), 22., target);
            p.text(middle + vec2(92., 0.), Align2::LEFT_CENTER, tr(en, "cíl", "target"), FontId::proportional(14.), Color32::DARK_GRAY);
        }
        Warmth => {
            let [red, g, b] = colour::kelvin(n(0) as f64);
            p.rect_filled(r, 8, Color32::from_rgb(red, g, b));
        }
        Golden => {
            let phi = 1.618_034;
            let w = r.width() - 24.;
            let (a, b) = (w / phi, w - w / phi);
            let from = r.min + vec2(12., 30.);
            for (x, w, c) in [(0., a, Color32::from_rgb(74, 128, 240)), (a, b, Color32::from_rgb(240, 160, 74))] {
                p.rect_filled(Rect::from_min_size(from + vec2(x, 0.), vec2(w - 2., 90.)), 4, c);
            }
        }
        Fonts => {
            let (_, _, _, use_for) = FONTS.iter().find(|f| f.0 == at(0)).copied().unwrap_or(FONTS[0]);
            p.text(middle - vec2(0., 14.), Align2::CENTER_CENTER, at(0), FontId::proportional(30.), Color32::from_rgb(28, 32, 40));
            p.text(middle + vec2(0., 22.), Align2::CENTER_CENTER, format!("{} {}", tr(en, "Hodí se na:", "Good for:"), crate::form::say(en, use_for)), FontId::proportional(15.), Color32::DARK_GRAY);
        }
        Gamut => {
            let list: Vec<Color32> = at(0).lines().filter_map(colour::read).filter_map(|c| hex(&colour::gamut(c).hex)).take(24).collect();
            swatches(&p, r, &list);
        }
        _ => {}
    }
}
pub fn swatches(p: &egui::Painter, r: Rect, list: &[Color32]) {
    let w = r.width() / list.len().max(1) as f32;
    for (i, c) in list.iter().enumerate() {
        p.rect_filled(Rect::from_min_size(r.min + vec2(i as f32 * w, 0.), vec2(w + 0.5, r.height())), 0, *c);
    }
}
fn box_at(p: &egui::Painter, center: Pos2, size: egui::Vec2, degrees: f32, color: Color32) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let points = [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)].map(|(x, y)| {
        let v = vec2(x * size.x / 2., y * size.y / 2.);
        center + vec2(v.x * cos - v.y * sin, v.x * sin + v.y * cos)
    });
    p.add(Shape::convex_polygon(points.to_vec(), color, Stroke::NONE));
}

/// The SVG with a size that fits the screen.
fn fitted(svg: &str, w: f32, h: f32) -> Option<String> {
    let tree = resvg::usvg::Tree::from_data(svg.as_bytes(), &Default::default()).ok()?;
    let size = tree.size();
    let k = (w / size.width()).min(h / size.height());
    let start = svg.find("<svg")?;
    let end = start + crate::text_edit::tag_end(&svg[start..]);
    // The original stays whole inside of a new one of the right size.
    let inner = &svg[start..];
    let own = regex::Regex::new(r#"\s(?:width|height)\s*=\s*("[^"]*"|'[^']*')"#).ok()?;
    let head = own.replace_all(&svg[start..end], "");
    let view = if head.contains("viewBox") { String::new() } else { format!(" viewBox=\"0 0 {} {}\"", size.width(), size.height()) };
    Some(format!("<svg width=\"{}\" height=\"{}\"{view}{}{}", size.width() * k, size.height() * k, &head[4..], &inner[end - start..]))
}
fn path_picture(d: &str, k: f64, dx: f64, dy: f64) -> Option<String> {
    let new = path::change(d, k, dx, dy, 4)?;
    let old = path::change(d, 1., 0., 0., 4)?;
    let bounds = |d: &str| {
        let svg = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"><path d=\"{d}\"/></svg>");
        Some(resvg::usvg::Tree::from_data(svg.as_bytes(), &Default::default()).ok()?.root().abs_bounding_box())
    };
    let (a, b) = (bounds(&old)?, bounds(&new)?);
    let (left, top) = (a.left().min(b.left()), a.top().min(b.top()));
    let (w, h) = ((a.right().max(b.right()) - left).max(1e-3), (a.bottom().max(b.bottom()) - top).max(1e-3));
    let pad = w.max(h) * 0.06;
    let scale = (560. / (w + 2. * pad)).min(240. / (h + 2. * pad));
    let line = w.max(h) / 160.;
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"{} {} {} {}\"><rect x=\"{}\" y=\"{}\" width=\"100%\" height=\"100%\" fill=\"#eceef2\"/><path d=\"{old}\" fill=\"none\" stroke=\"#a9b0bd\" stroke-width=\"{line}\"/><path d=\"{new}\" fill=\"#4a80f0\" fill-opacity=\"0.25\" stroke=\"#2f62cc\" stroke-width=\"{line}\"/></svg>",
        (w + 2. * pad) * scale, (h + 2. * pad) * scale, left - pad, top - pad, w + 2. * pad, h + 2. * pad, left - pad, top - pad
    ))
}
