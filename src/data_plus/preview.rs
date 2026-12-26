use super::{Action::*, *};
use ab_glyph::{Font, FontArc, OutlineCurve};
use eframe::egui::{self, Color32, Ui};

pub(crate) fn lettering(font: &FontArc, text: &str, x: f32, y: f32, size: f32, color: &str) -> Option<String> {
    let k = size / font.units_per_em()?;
    let mut pen = x;
    let mut path = String::new();
    for c in text.chars() {
        let id = font.glyph_id(c);
        let point = |p: ab_glyph::Point| format!("{:.2},{:.2}", pen + k * p.x, y - k * p.y);
        if let Some(outline) = font.outline(id) {
            let mut last = None;
            for curve in outline.curves {
                let (from, to, cmd) = match curve {
                    OutlineCurve::Line(a, b) => (a, b, format!("L{}", point(b))),
                    OutlineCurve::Quad(a, b, c) => (a, c, format!("Q{} {}", point(b), point(c))),
                    OutlineCurve::Cubic(a, b, c, d) => (a, d, format!("C{} {} {}", point(b), point(c), point(d))),
                };
                if last != Some(from) {
                    path += &format!("M{}", point(from))
                }
                path += &cmd;
                last = Some(to)
            }
        }
        pen += k * font.h_advance_unscaled(id);
    }
    Some(format!("<path fill=\"{color}\" d=\"{path}\"/>"))
}

pub(crate) fn publish_pair(
    svg: String,
    dir: &std::path::Path,
    name: &str,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let tree = resvg::usvg::Tree::from_data(svg.as_bytes(), &Default::default()).map_err(crate::engine::err)?;
    let size = tree.size().to_int_size();
    let mut pix = resvg::tiny_skia::Pixmap::new(size.width(), size.height()).ok_or("PNG")?;
    resvg::render(&tree, Default::default(), &mut pix.as_mut());
    let mut buf = std::io::Cursor::new(Vec::new());
    image::write_buffer_with_format(
        &mut buf,
        pix.data(),
        size.width(),
        size.height(),
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .map_err(crate::engine::err)?;
    let v = publish(dir, &format!("{name}.svg"), svg.as_bytes(), cancel)?;
    let p = publish(dir, &format!("{name}.png"), buf.get_ref(), cancel)?;
    Ok(format!("{v}\n{p}"))
}

pub fn chart(a: Action) -> bool {
    matches!(a, Bars | Line | Scatter | Histogram | Pie)
}
type Point = (f32, f32);
enum Mark {
    Polygon(Vec<Point>, Color32),
    Line(Point, Point),
    Label(Point, String),
}
fn scene(plan: &Plan, en: bool) -> Option<Vec<Mark>> {
    let a = plan.action;
    let rows = charts::values(a, plan.text.trim(), en)?;
    let mut marks = vec![];
    let min = rows.iter().map(|x| x.1).fold(0., f64::min);
    let max = rows.iter().map(|x| x.1).fold(0., f64::max);
    let total = rows.iter().map(|x| x.1).sum::<f64>();
    let y = |v: f64| 450. - 395. * ((v - min) / (max - min).max(1e-100)) as f32;
    let step = 525. / rows.len() as f32;
    let mut angle = -std::f32::consts::FRAC_PI_2;
    let mut last = None;
    let xs = rows.iter().filter_map(|r| number(&r.0)).collect::<Vec<_>>();
    let lo = xs.iter().copied().reduce(f64::min).unwrap_or(0.);
    let hi = xs.iter().copied().reduce(f64::max).unwrap_or(0.);
    if a != Pie {
        marks.push(Mark::Line((30., y(0.)), (565., y(0.))))
    }
    for (i, (label, value)) in rows.iter().enumerate() {
        let color = Color32::from(egui::ecolor::Hsva::new((0.59 + i as f32 * 0.382) % 1., 0.74, 0.82, 1.));
        let short = label.chars().take(17).collect::<String>();
        let text = if a == Pie {
            format!("{short}  {}%", fmt((value / total * 1000.).round() / 10., en)?)
        } else {
            format!("{short}  {}", fmt(*value, en)?)
        };
        let row = 35. + i as f32 * 28.;
        marks.push(Mark::Polygon(
            vec![(595., row - 12.), (608., row - 12.), (608., row + 1.), (595., row + 1.)],
            color,
        ));
        marks.push(Mark::Label((618., row), text.chars().take(32).collect()));
        if a == Pie {
            let end = angle + std::f32::consts::TAU * (value / total) as f32;
            let at = |t: f32| (280. + 203. * t.cos(), 250. + 203. * t.sin());
            let n = ((end - angle) * 22.).ceil() as usize;
            for j in 0..n {
                let q = |j| at(angle + (end - angle) * j as f32 / n as f32);
                marks.push(Mark::Polygon(vec![(280., 250.), q(j), q(j + 1)], color));
            }
            angle = end;
        } else {
            let x = if a == Scatter {
                40. + 505. * ((number(label)? - lo) / (hi - lo).max(1e-100)) as f32
            } else {
                30. + (i as f32 + 0.5) * step
            };
            let top = y(*value);
            if matches!(a, Line | Scatter) {
                if let Some(prev) = last.filter(|_| a == Line) {
                    marks.push(Mark::Line(prev, (x, top)))
                }
                last = Some((x, top));
                marks.push(Mark::Polygon(
                    vec![(x - 6., top), (x, top - 6.), (x + 6., top), (x, top + 6.)],
                    color,
                ))
            } else {
                let half = step * if a == Histogram { 0.49 } else { 0.35 };
                marks.push(Mark::Polygon(
                    vec![(x - half, y(0.)), (x - half, top), (x + half, top), (x + half, y(0.))],
                    color,
                ))
            }
        }
    }
    Some(marks)
}
pub fn draw(ui: &mut Ui, plan: &Plan, en: bool) {
    if chart(plan.action) {
        crate::form::picture(ui, (format!("{:?}", plan.action), &plan.text, en), || svg(plan, en));
    }
}
pub fn svg(plan: &Plan, en: bool) -> Option<String> {
    let mut svg = String::from(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"960\" height=\"500\"><rect width=\"960\" height=\"500\" fill=\"white\"/>",
    );
    let fonts = egui::FontDefinitions::default();
    let font = FontArc::try_from_vec(fonts.font_data.get("Ubuntu-Light")?.font.to_vec()).ok()?;
    for mark in scene(plan, en)? {
        svg += &match mark {
            Mark::Line((x, y), (u, v)) => {
                format!("<path stroke=\"#243550\" stroke-width=\"2\" d=\"M{x} {y}L{u} {v}\"/>")
            }
            Mark::Label((x, y), s) => lettering(&font, &s, x, y, 17., "#142032")?,
            Mark::Polygon(points, c) => {
                let xy = points
                    .iter()
                    .map(|(x, y)| format!("{x},{y}"))
                    .collect::<Vec<_>>()
                    .join(" ");
                format!("<polygon fill=\"rgb({},{},{})\" points=\"{xy}\"/>", c.r(), c.g(), c.b())
            }
        }
    }
    Some(svg + "</svg>")
}
