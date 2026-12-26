use super::{Action::*, *};
use crate::data_plus::preview::{lettering, publish_pair};
use ab_glyph::FontArc;
use chrono::NaiveDate;
use std::path::Path;
pub fn is_project(a: Action) -> bool {
    matches!(a, Gantt | Swot | Canvas)
}
type Task<'a> = (&'a str, NaiveDate, NaiveDate);
fn tasks(s: &str) -> Option<Vec<Task<'_>>> {
    let mut list = vec![];
    for line in s.lines() {
        let mut p = line.split(';').map(str::trim);
        let name = p.next()?;
        let (start, end) = (
            p.next()?.parse::<NaiveDate>().ok()?,
            p.next()?.parse::<NaiveDate>().ok()?,
        );
        if p.next().is_some() || start > end || name.is_empty() || name.chars().count() > 26 || list.len() >= 24 {
            return None;
        }
        list.push((name, start, end));
    }
    Some(list)
}
fn titles(a: Action, en: bool) -> Vec<&'static str> {
    match (a, en) {
        (Swot, true) => vec!["Strengths", "Weaknesses", "Opportunities", "Threats"],
        (Swot, false) => vec!["Silné stránky", "Slabé stránky", "Příležitosti", "Hrozby"],
        (_, true) => vec![
            "Partners",
            "Activities",
            "Resources",
            "Value proposition",
            "Relationships",
            "Channels",
            "Customers",
            "Costs",
            "Revenue",
        ],
        (_, false) => vec![
            "Partneři",
            "Činnosti",
            "Zdroje",
            "Přínos zákazníkovi",
            "Vztahy",
            "Kanály",
            "Zákazníci",
            "Náklady",
            "Příjmy",
        ],
    }
}
pub fn solve(a: Action, s: &str, en: bool, _: &AtomicBool) -> Option<String> {
    match a {
        Gantt => Some(
            tasks(s)?
                .iter()
                .map(|(name, x, y)| {
                    format!(
                        "{name}  {x} – {y}  ({} {})",
                        (*y - *x).num_days() + 1,
                        tr(en, "dní", "days")
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        Swot | Canvas => {
            let names = titles(a, en);
            if s.split('\n').count() != names.len() || s.split('\n').any(|v| v.chars().count() > 1200) {
                return None;
            }
            Some(
                names
                    .iter()
                    .zip(s.split('\n'))
                    .map(|(title, cell)| format!("{title}\n{}\n", cell.replace("\\n", "\n")))
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        }
        Flow | Worth => {
            let mut rows = s.lines();
            let mut sum = if a == Flow { number(rows.next()?)? } else { 0. };
            let mut out = vec![];
            for (i, line) in rows.enumerate() {
                let (x, y) = line.split_once(';')?;
                let (x, y) = (number(x)?, number(y)?);
                if x < 0. || y < 0. {
                    return None;
                }
                sum += x - y;
                out.push(format!("{}. {}", i + 1, fmt(sum, en)?));
            }
            if out.is_empty() {
                return None;
            }
            if a == Flow { Some(out.join("\n")) } else { fmt(sum, en) }
        }
        Cost => {
            let v = numbers(s)?;
            if v.len() < 2 || v.iter().any(|x| *x < 0.) {
                return None;
            }
            fmt(v[0] / 60. * v[1..].iter().sum::<f64>(), en)
        }
        _ => None,
    }
}
/// Breaks a cell into lines that fit the width.
fn wrap(font: &FontArc, cell: &str, size: f32, width: f32) -> Option<Vec<String>> {
    use ab_glyph::Font;
    let k = size / font.units_per_em()?;
    let long = |s: &str| s.chars().map(|c| k * font.h_advance_unscaled(font.glyph_id(c))).sum::<f32>();
    let mut out = vec![];
    for line in cell.split("\\n") {
        let mut row = String::new();
        for word in line.split_whitespace() {
            let joined = if row.is_empty() { word.to_owned() } else { format!("{row} {word}") };
            if long(&joined) <= width {
                row = joined;
                continue;
            }
            if !row.is_empty() {
                out.push(std::mem::take(&mut row));
            }
            for c in word.chars() {
                row.push(c);
                if long(&row) > width {
                    row.pop();
                    out.push(std::mem::replace(&mut row, c.into()));
                }
            }
        }
        out.push(row);
    }
    Some(out)
}
pub fn draw(ui: &mut eframe::egui::Ui, plan: &Plan, en: bool) {
    if is_project(plan.action) {
        crate::form::picture(ui, (format!("{:?}", plan.action), &plan.text, en), || diagram(plan, en));
    }
}
fn diagram(plan: &Plan, en: bool) -> Option<String> {
    let s = plan.text.trim();
    let a = plan.action;
    let fonts = eframe::egui::FontDefinitions::default();
    let font = FontArc::try_from_vec(fonts.font_data.get("Ubuntu-Light")?.font.to_vec()).ok()?;
    let cols = if a == Swot { 2 } else { 3 };
    let w = 1180. / cols as f32;
    // Each row of the board is as tall as its longest cell.
    let cells = if a == Gantt { vec![] } else { plan.text.split('\n').map(|c| wrap(&font, c, 17., w - 50.)).collect::<Option<Vec<_>>>()? };
    let rows: Vec<f32> = cells.chunks(cols).map(|r| (r.iter().map(Vec::len).max().unwrap_or(0) as f32 * 25. + 76.).max(190.)).collect();
    let height = if a == Gantt { s.lines().count() * 42 + 105 } else { rows.iter().sum::<f32>() as usize + 20 };
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="{height}"><rect width="100%" height="100%" fill="white"/>"#
    );
    if a == Gantt {
        let data = tasks(s)?;
        let first = data.iter().map(|x| x.1).min()?;
        let last = data.iter().map(|x| x.2).max()?;
        let scale = 590. / ((last - first).num_days() + 1) as f32;
        svg += &lettering(
            &font,
            &format!("{}  –  {}", crate::form::written(first, en), crate::form::written(last, en)),
            25.,
            43.,
            26.,
            "#132c54",
        )?;
        for (i, (name, start, end)) in data.into_iter().enumerate() {
            let y = 85. + i as f32 * 42.;
            let x = 570. + (start - first).num_days() as f32 * scale;
            let w = (((end - start).num_days() + 1) as f32 * scale).max(1.);
            svg += &lettering(&font, name, 25., y, 17., "#172745")?;
            svg += &lettering(&font, &format!("{}  –  {}", crate::form::written(start, en), crate::form::written(end, en)), 315., y, 16., "#38516a")?;
            svg += &format!(
                "<rect x=\"{x}\" y=\"{}\" width=\"{w}\" height=\"20\" rx=\"4\" fill=\"#416bc2\"/>",
                y - 17.
            );
        }
    } else {
        for (i, (title, lines)) in titles(a, en).iter().zip(&cells).enumerate() {
            let x = 12. + (i % cols) as f32 * w;
            let y = 12. + rows[..i / cols].iter().sum::<f32>();
            let h = rows[i / cols];
            svg += &format!("<rect x=\"{x}\" y=\"{y}\" width=\"{}\" height=\"{}\" rx=\"8\" fill=\"#edf3fc\"/>", w - 8., h - 8.);
            svg += &lettering(&font, title, x + 18., y + 38., 21., "#2554a3")?;
            for (k, line) in lines.iter().enumerate() {
                svg += &lettering(&font, line, x + 18., y + 68. + k as f32 * 25., 17., "#182c4e")?;
            }
        }
    }
    Some(svg + "</svg>")
}
pub fn save(plan: &Plan, en: bool, cancel: &AtomicBool, path: &Path) -> Result<String, String> {
    let svg = diagram(plan, en).ok_or("SVG")?;
    let name = format!("{:?}", plan.action);
    let source = publish(
        path,
        &format!("{name}.quantplan"),
        format!("{name}\n{}", plan.text).as_bytes(),
        cancel,
    )?;
    let images = publish_pair(svg, path, &name, cancel)?;
    Ok(format!("{source}\n{images}"))
}
pub fn read(path: &Path) -> Option<Plan> {
    use std::io::Read;
    if path.extension()? != "quantplan" || !path.is_file() {
        return None;
    }
    let mut s = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(65560)
        .read_to_string(&mut s)
        .ok()?;
    let (name, body) = s.split_once('\n')?;
    let action = match name {
        "Gantt" => Gantt,
        "Swot" => Swot,
        "Canvas" => Canvas,
        _ => return None,
    };
    let p = Plan {
        action,
        text: body.to_string(),
    };
    apply(&p, true).ok()?;
    Some(p)
}
