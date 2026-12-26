use super::*;
use eframe::egui::{Color32, Rect, Sense, Ui, pos2, vec2};

pub fn draw(ui: &mut Ui, plan: &Plan, _: bool) {
    let s = plan.text.trim();
    if matches!(plan.action, Action::Inspect | Action::MinSvg | Action::React | Action::Wave | Action::Blob) {
        // What is shown is the file itself, only larger and in colour.
        return crate::form::picture(ui, (plan.action as u8, s), || {
            let made = matches!(plan.action, Action::Wave | Action::Blob);
            let svg = if made { style::solve(plan.action, s, true, &AtomicBool::new(false))? } else { s.to_owned() };
            let size = resvg::usvg::Tree::from_data(svg.as_bytes(), &Default::default()).ok()?.size();
            let k = (480. / size.width()).min(200. / size.height());
            let at = svg.find("<svg")? + 4;
            let end = svg[at..].find('>')? + at;
            let own = regex::Regex::new(r#"\s(?:width|height)\s*=\s*("[^"]*"|'[^']*')"#).ok()?;
            let head = own.replace_all(&svg[at..end], "");
            let view = if head.contains("viewBox") { String::new() } else { format!(" viewBox=\"0 0 {} {}\"", size.width(), size.height()) };
            Some(format!("{} width=\"{}\" height=\"{}\"{view}{}{head}{}", &svg[..at], size.width() * k, size.height() * k, if made { " fill=\"#4a80f0\"" } else { "" }, &svg[end..]))
        });
    }
    if s.len() > 2048 || s.is_empty() {
        return;
    }
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().clamp(20., 600.), 132.), Sense::hover());
    let painter = ui.painter_at(r);
    if let Some(list) = colors::swatches(plan.action, s) {
        let w = r.width() / list.len() as f32;
        for (i, c) in list.iter().enumerate() {
            let [red, g, b] = colors::bytes(*c);
            let x = r.left() + w * i as f32;
            painter.rect_filled(
                Rect::from_min_size(pos2(x, r.top()), vec2(w, 132.)),
                0.,
                Color32::from_rgb(red, g, b),
            );
        }
    } else {
        let _ = style_preview(ui, r, plan);
    }
}

fn style_preview(ui: &Ui, r: Rect, plan: &Plan) -> Option<()> {
    use Action::*;
    use eframe::egui::{Align2, FontId, Shape, Stroke};
    let a = plan.action;
    let s = plan.text.trim();
    style::solve(a, s, true, &AtomicBool::new(false))?;
    let p = ui.painter_at(r);
    let args: Vec<_> = s.split(';').map(str::trim).collect();
    let v = |i: usize| Some(number(args.get(i)?)? as f32);
    let color = |i: usize| {
        let [red, g, b] = colors::bytes(colors::parse(args.get(i)?)?);
        Some(Color32::from_rgb(red, g, b))
    };
    let accent = Color32::from_rgb(74, 128, 240);
    let center = r.center();
    let card = Rect::from_center_size(center, vec2(144., 68.));
    let point = |x: f32, y: f32| pos2(r.left() + x * r.width(), r.top() + y * r.height());
    let cubic = |x: [f32; 4], y: [f32; 4]| {
        (0..=48)
            .map(|i| {
                let t = i as f32 / 48.;
                let u = 1. - t;
                let f =
                    |v: [f32; 4]| v[0] * u * u * u + 3. * v[1] * t * u * u + 3. * v[2] * t * t * u + v[3] * t * t * t;
                point(f(x), f(y))
            })
            .collect::<Vec<_>>()
    };
    match a {
        Shadow | Neo => {
            let (delta, blur, c) = if a == Neo {
                (vec2(v(0)?, v(0)?), v(1)?, Color32::from_rgb(163, 177, 198))
            } else {
                (vec2(v(0)?, v(1)?), v(2)?, color(3)?)
            };
            let bg = Color32::from_rgb(224, 229, 236);
            if a == Neo {
                p.rect_filled(r, 6., bg);
            }
            for i in 0..12 {
                let b = card.expand(blur * i as f32 / 24.);
                p.rect_filled(b.translate(delta), 8., c.gamma_multiply(0.13));
                if a == Neo {
                    p.rect_filled(b.translate(-delta), 8., Color32::WHITE.gamma_multiply(0.16));
                }
            }
            p.rect_filled(card, 8., if a == Neo { bg } else { accent });
        }
        Radius => {
            p.rect_filled(card, v(0)?, accent);
        }
        Button => {
            p.rect_filled(card, v(2)?, color(0)?);
            p.text(
                center,
                Align2::CENTER_CENTER,
                "QUANT",
                FontId::proportional(17.),
                color(1)?,
            );
        }
        Glass => {
            p.circle_filled(center - vec2(54., 10.), 46., accent);
            p.circle_filled(center + vec2(40., 12.), 42., Color32::LIGHT_RED);
            p.rect_filled(card, 10., Color32::from_white_alpha((v(1)? * 2.55) as u8));
            p.rect_filled(card, 10., Color32::from_white_alpha(v(0)?.min(80.) as u8));
        }
        Clip => {
            let points = style::polygon(v(0)? as usize)
                .into_iter()
                .map(|[x, y]| center + vec2(x as f32 - 50., y as f32 - 50.))
                .collect();
            p.add(Shape::convex_polygon(points, accent, Stroke::NONE));
        }
        Curve => {
            let pts = cubic([0., v(0)?, v(2)?, 1.], [1., 1. - v(1)?, 1. - v(3)?, 0.]);
            p.add(Shape::line(pts, Stroke::new(3.0_f32, accent)));
        }
        Grid => {
            let n = v(0)? as usize;
            let w = r.width() / n as f32;
            for i in 0..n {
                p.rect_filled(
                    Rect::from_min_size(
                        pos2(r.left() + w * i as f32, r.top()),
                        vec2((w - v(1)?).max(1.), r.height()),
                    ),
                    3.,
                    accent,
                );
            }
        }
        Pattern => {
            let d = v(0)?.max(6.);
            let c = color(2)?;
            for i in 0..=(r.width() / d) as usize {
                for j in 0..=(r.height() / d) as usize {
                    p.circle_filled(r.min + vec2(i as f32 * d, j as f32 * d), v(1)?.min(64.), c);
                }
            }
        }
        Scale | Spacing | Rem | Fluid | Clamp => {
            let count = match a {
                Scale => v(2)? as usize,
                Spacing => v(1)? as usize,
                _ => 1,
            }
            .min(5);
            for i in 0..count {
                let size = match a {
                    Scale => v(0)? * v(1)?.powi(i as i32),
                    Spacing => v(0)? * (i + 1) as f32,
                    Rem => v(0)?,
                    _ => {
                        let k = ((r.width() - v(2)?) / (v(3)? - v(2)?).max(0.001)).clamp(0., 1.);
                        v(0)? + (v(1)? - v(0)?) * k
                    }
                };
                let at = point((i as f32 + 0.5) / count as f32, 0.5);
                if a == Spacing {
                    p.rect_filled(Rect::from_center_size(at, vec2(22., size.min(120.))), 2., accent);
                } else {
                    p.text(
                        at,
                        Align2::CENTER_CENTER,
                        "Aa",
                        FontId::proportional(size.clamp(5., 72.)),
                        ui.visuals().text_color(),
                    );
                }
            }
        }
        _ => {}
    }
    Some(())
}
