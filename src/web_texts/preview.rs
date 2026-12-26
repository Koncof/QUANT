use super::{Action::*, *};
use eframe::egui::{self, Color32, RichText, Ui};
pub fn draw(ui: &mut Ui, plan: &Plan, _: bool) {
    if plan.action == Cloud && plan.text.len() <= 4096 {
        let Some(words) = layout(&plan.text) else { return };
        let k = (ui.available_width() / 960.).clamp(0.1, 1.);
        let (r, _) = ui.allocate_exact_size(egui::vec2(960., 600.) * k, egui::Sense::hover());
        let p = ui.painter_at(r);
        p.rect_filled(r, 5., Color32::WHITE);
        for w in words {
            p.text(
                r.min + w.bounds.center().to_vec2() * k,
                egui::Align2::CENTER_CENTER,
                w.text,
                egui::FontId::proportional(w.size * k),
                w.color,
            );
        }
        return;
    }
    if !matches!(plan.action, Search | Share) || plan.text.len() > 4096 {
        return;
    }
    let Some((url, title, desc)) = social::card(&plan.text) else {
        return;
    };
    egui::Frame::group(ui.style()).fill(Color32::WHITE).show(ui, |ui| {
        ui.set_width(ui.available_width().min(540.));
        if plan.action == Share {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 85.), egui::Sense::hover());
            ui.painter().rect_filled(rect, 4., Color32::from_rgb(223, 233, 251));
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                url::Url::parse(&url)
                    .ok()
                    .and_then(|u| u.host_str().map(str::to_owned))
                    .unwrap_or_default(),
                egui::FontId::proportional(20.),
                Color32::DARK_BLUE,
            );
        }
        ui.label(RichText::new(url).small().color(Color32::DARK_GRAY));
        ui.label(RichText::new(title).size(20.).color(if plan.action == Search {
            Color32::from_rgb(28, 39, 161)
        } else {
            Color32::BLACK
        }));
        ui.label(RichText::new(desc).color(Color32::DARK_GRAY));
    });
}

struct Word {
    text: String,
    bounds: egui::Rect,
    size: f32,
    color: Color32,
}
fn layout(s: &str) -> Option<Vec<Word>> {
    use ab_glyph::{Font, FontArc};
    let fonts = egui::FontDefinitions::default();
    let font = FontArc::try_from_vec(fonts.font_data.get("Ubuntu-Light")?.font.to_vec()).ok()?;
    let counts = writing::words(s);
    let top = counts.first()?.1 as f32;
    let mut words: Vec<Word> = vec![];
    for (index, (text, n)) in counts
        .into_iter()
        .filter(|x| x.0.chars().count() <= 26)
        .take(36)
        .enumerate()
    {
        let units = text
            .chars()
            .map(|c| font.h_advance_unscaled(font.glyph_id(c)))
            .sum::<f32>()
            / font.units_per_em()?;
        if units <= 0. {
            continue;
        }
        let size = (16. + 62. * n as f32 / top).min(760. / units);
        let dims = egui::vec2(units * size + 14., size * 1.25);
        let color = [
            Color32::from_rgb(27, 65, 123),
            Color32::from_rgb(25, 118, 111),
            Color32::from_rgb(139, 65, 99),
            Color32::from_rgb(77, 84, 164),
        ][index % 4];
        for i in 0..380 {
            let t = i as f32 * 0.49;
            let center = egui::pos2(480. + t * 2.7 * t.cos(), 300. + t * 1.65 * t.sin());
            let bounds = egui::Rect::from_center_size(center, dims);
            if bounds.left() < 8.
                || bounds.top() < 8.
                || bounds.right() > 952.
                || bounds.bottom() > 592.
                || words.iter().any(|w| w.bounds.intersects(bounds))
            {
                continue;
            }
            words.push(Word {
                text,
                bounds,
                size,
                color,
            });
            break;
        }
    }
    (!words.is_empty()).then_some(words)
}
pub fn export(s: &str, path: &std::path::Path, cancel: &AtomicBool) -> Result<String, String> {
    use crate::data_plus::preview::{lettering, publish_pair};
    let fonts = egui::FontDefinitions::default();
    let font = ab_glyph::FontArc::try_from_vec(fonts.font_data.get("Ubuntu-Light").ok_or("Font")?.font.to_vec())
        .map_err(crate::engine::err)?;
    let mut svg = String::from(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"960\" height=\"600\"><rect width=\"960\" height=\"600\" fill=\"white\"/>",
    );
    for w in layout(s).ok_or("SVG")? {
        let color = format!("#{:02X}{:02X}{:02X}", w.color.r(), w.color.g(), w.color.b());
        svg += &lettering(
            &font,
            &w.text,
            w.bounds.left() + 7.,
            w.bounds.center().y + 0.31 * w.size,
            w.size,
            &color,
        )
        .ok_or("Font")?
    }
    publish_pair(svg + "</svg>", path, "words", cancel)
}
