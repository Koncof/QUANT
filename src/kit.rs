//! The offline tools behind the menu entries of the type `kit`, and the search
//! that finds a single action in them.
use crate::form::{MUTED, say};
use eframe::egui::{self, Color32, RichText, Sense, Stroke, StrokeKind, Ui, vec2};
use std::{collections::HashMap, path::Path, sync::LazyLock};

macro_rules! modules {
    ($($name:ident)*; $($whole:ident)*) => {
        /// Modules with forms share the menu tools, the others have one of their own.
        #[derive(Default)]
        struct Panels {
            $($name: crate::$name::Panel,)*
            $($whole: crate::$whole::Panel,)*
        }
        impl Panels {
            /// Draws the open action of the module.
            fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path, module: &str) {
                match module {
                    $(stringify!($name) => self.$name.ui(ui, en, accent, output, ""),)*
                    $(stringify!($whole) => self.$whole.ui(ui, en, accent, output),)*
                    _ => {}
                }
            }
            fn open(&mut self, found: &Found) {
                match found.module {
                    $(stringify!($name) => self.$name.open(found.index),)*
                    $(stringify!($whole) => {
                        let _ = self.$whole.choose(found.index);
                    })*
                    _ => {}
                }
            }
            fn active(&self) -> bool {
                false $(|| self.$name.active())* $(|| self.$whole.active())*
            }
        }
        fn collect(all: &mut Vec<Found>) {
            $(for (index, i) in crate::$name::ITEMS.iter().enumerate() {
                all.push(Found { module: stringify!($name), index, tool: i.tool, group: i.group, name: [say(false, i.name), say(true, i.name)], tags: i.tags });
            })*
            $(for (index, (cs, text)) in crate::$whole::actions().into_iter().enumerate() {
                all.push(Found { module: stringify!($whole), index, tool: stringify!($whole), group: "", name: [cs, text], tags: "" });
            })*
        }
        const WHOLE: &[&str] = &[$(stringify!($whole)),*];
    };
}
modules!(calculate calc_plus code_tools code_plus css_design design_plus paperwork data_plus office_files clock_tools web_texts social_plus handy;
    file_tools image_edit media_edit qr_codes pdf_plus pdf_export image_plus security_check file_inspect sound_lab);

#[derive(Default)]
pub struct Kit {
    panels: Panels,
    /// The chosen action of each menu tool.
    chosen: HashMap<&'static str, &'static Found>,
    /// The action that each module has open.
    open: HashMap<&'static str, usize>,
    filter: String,
    focused: bool,
}
impl Kit {
    pub fn active(&self) -> bool {
        self.panels.active()
    }
    /// Prepares one action found by the search.
    pub fn open(&mut self, found: &'static Found) {
        self.chosen.insert(found.tool, found);
        self.panels.open(found);
        self.open.insert(found.module, found.index);
    }

    /// Draws the menu tool with this id.
    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path, tool: &str) {
        if WHOLE.contains(&tool) {
            return self.panels.ui(ui, en, accent, output, tool);
        }
        let list: Vec<&'static Found> = actions().filter(|f| f.tool == tool).collect();
        let Some(mut now) = self.chosen.get(tool).copied().or(list.first().copied()) else { return };
        if list.len() > 1
            && let Some(other) = self.choose(ui, en, now, &list)
        {
            now = other;
            self.open(now);
        }
        // Another tool may have used the same module in the meantime.
        if self.open.get(now.module) != Some(&now.index) {
            self.open(now);
        }
        self.panels.ui(ui, en, accent, output, now.module);
    }

    fn choose(&mut self, ui: &mut Ui, en: bool, now: &Found, list: &[&'static Found]) -> Option<&'static Found> {
        let mut chosen = None;
        ui.horizontal(|ui| {
            crate::form::title(ui, if en { "What to do" } else { "Co chceš udělat" });
            egui::ComboBox::from_id_salt("kit-action").width(330.).height(440.).selected_text(now.name[en as usize]).show_ui(ui, |ui| {
                let hint = crate::form::hint(if en { "Search" } else { "Hledat" });
                let search = ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text(hint).margin(egui::Margin::symmetric(9, 6)).char_limit(64));
                if !std::mem::replace(&mut self.focused, true) {
                    search.request_focus();
                }
                let query = plain(&self.filter);
                // Groups in the order in which they first appear.
                let mut groups: Vec<&str> = Vec::new();
                for f in list {
                    if !groups.contains(&f.group) {
                        groups.push(f.group);
                    }
                }
                for group in groups {
                    let mut shown = false;
                    for f in list.iter().filter(|f| f.group == group) {
                        let text = plain(&format!("{} {} {}", f.name[en as usize], f.tags, group));
                        if !query.split_whitespace().all(|w| text.contains(w)) {
                            continue;
                        }
                        if !std::mem::replace(&mut shown, true) && !group.is_empty() {
                            ui.add_space(4.);
                            ui.label(RichText::new(say(en, group)).size(12.).color(MUTED));
                        }
                        if ui.selectable_label(std::ptr::eq(*f, now), f.name[en as usize]).clicked() {
                            chosen = Some(*f);
                            ui.close_menu();
                        }
                    }
                }
            });
        });
        if !ui.memory(|m| m.any_popup_open()) {
            self.focused = false;
            self.filter.clear();
        }
        ui.add_space(10.);
        chosen
    }
}

/// One action that the search can open.
pub struct Found {
    pub module: &'static str,
    pub index: usize,
    /// Id of the menu tool that holds it.
    pub tool: &'static str,
    /// `Czech|English`
    pub group: &'static str,
    /// Czech and English.
    pub name: [&'static str; 2],
    pub tags: &'static str,
}

static ALL: LazyLock<Vec<(Found, String, String)>> = LazyLock::new(|| {
    let mut all = Vec::new();
    collect(&mut all);
    for (tool, actions) in [
        ("pdfedit", crate::pdf_edit::actions()),
        ("textedit", crate::text_edit::actions()),
        ("dataedit", crate::data_edit::actions()),
        ("markdown", crate::markdown::actions()),
    ] {
        all.extend(actions.into_iter().enumerate().map(|(index, (cs, text))| Found { module: tool, index, tool, group: "", name: [cs, text], tags: "" }));
    }
    all.into_iter()
        .map(|f| {
            let name = plain(&format!("{} {}", f.name[0], f.name[1]));
            let rest = plain(f.tags);
            (f, name, rest)
        })
        .collect()
});

pub fn actions() -> impl Iterator<Item = &'static Found> {
    ALL.iter().map(|a| &a.0)
}
fn plain(s: &str) -> String {
    crate::text_edit::accents(s).to_lowercase()
}
/// Actions that hold every searched word, the ones with it in their name first.
pub fn find(query: &str) -> Vec<&'static Found> {
    let query = plain(query);
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() || query.chars().count() < 2 {
        return Vec::new();
    }
    let starts = |text: &str, w: &str| text.split(|c: char| !c.is_alphanumeric()).any(|t| t.starts_with(w));
    let mut hits: Vec<(i32, &Found)> = ALL
        .iter()
        .filter_map(|(f, name, tags)| {
            // A name that starts with the query is the likely one.
            let mut score = if f.name.iter().any(|n| plain(n).starts_with(query.trim())) { -1 } else { 0 };
            for w in &words {
                score += if starts(name, w) {
                    0
                } else if starts(tags, w) {
                    2
                } else if name.contains(w) {
                    3
                } else if w.len() > 3 && tags.contains(w) {
                    5
                } else {
                    return None;
                };
            }
            Some((score, f))
        })
        .collect();
    hits.sort_by_key(|h| h.0);
    hits.into_iter().map(|h| h.1).collect()
}

/// The found actions above the grid. `title` gives the name of a menu tool.
pub fn hits(ui: &mut Ui, en: bool, accent: Color32, query: &str, title: impl Fn(&str) -> Option<String>) -> Option<&'static Found> {
    let found: Vec<_> = find(query).into_iter().filter_map(|f| Some((f, title(f.tool)?))).take(9).collect();
    if found.is_empty() {
        return None;
    }
    let mut chosen = None;
    ui.label(RichText::new(if en { "Actions" } else { "Akce" }).size(13.).color(MUTED));
    let gap = 8.;
    let columns = ((ui.available_width() / 250.) as usize).clamp(1, 3);
    let w = (ui.available_width() - gap * (columns - 1) as f32) / columns as f32;
    for row in found.chunks(columns) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (f, tool) in row {
                let (rect, resp) = ui.allocate_exact_size(vec2(w, 44.), Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let name = f.name[en as usize];
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
                let edge = if resp.hovered() || resp.has_focus() { accent } else { Color32::from_rgb(44, 44, 50) };
                ui.painter().rect(rect, 9, Color32::from_rgb(19, 19, 22), Stroke::new(1.0_f32, edge), StrokeKind::Inside);
                for (y, text, size, color) in [(14., name, 14., Color32::from_rgb(235, 235, 240)), (31., tool.as_str(), 11.5, MUTED)] {
                    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), egui::FontId::proportional(size), color);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(w - 24.);
                    let line = ui.painter().layout_job(job);
                    ui.painter().galley(rect.min + vec2(12., y - line.size().y / 2.), line, color);
                }
                if resp.clicked() {
                    chosen = Some(*f);
                }
            }
        });
    }
    ui.add_space(6.);
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn search_finds_actions() {
        for (query, name) in [
            ("dph", "Přičíst DPH"), ("DPH odečíst", "Odečíst DPH"), ("vat", "Přičíst DPH"), ("faktura", "Faktura"), ("podpis", "Podpis nebo logo"), ("podpis", "Podpis do e-mailu"), ("velka cisla", "Velmi velká čísla"), ("typescript", "TypeScript na JavaScript"),
            ("iban", "Zkontrolovat IBAN"), ("hypoteka", "Hypotéka"), ("rimske", "Římské číslice"), ("gantt", "Harmonogram, Ganttův graf"), ("jwt", "Přečíst token JWT"),
            ("morse", "Text do morseovky"), ("kolik je hodin", "Kolik je hodin ve světě"), ("mortgage", "Hypotéka"), ("histogram", "Histogram"),
        ] {
            let hits = find(query);
            assert!(hits.iter().take(4).any(|f| f.name[0] == name), "{query}: {:?}", hits.iter().take(5).map(|f| f.name[0]).collect::<Vec<_>>());
        }
        assert!(find("").is_empty() && find("x").is_empty() && find("qqqq").is_empty());
    }

    /// Every action draws through the menu tool, also when tools share a module.
    #[test]
    fn tools_switch_between_modules() {
        let ctx = egui::Context::default();
        let mut kit = Kit::default();
        for en in [false, true] {
            for found in actions().filter(|f| !matches!(f.tool, "pdfedit" | "textedit" | "dataedit" | "markdown")) {
                kit.open(found);
                for _ in 0..2 {
                    let out = ctx.run(Default::default(), |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| kit.ui(ui, en, Color32::GREEN, Path::new("/nowhere"), found.tool));
                    });
                    assert!(!out.shapes.is_empty());
                }
                assert_eq!(kit.chosen[found.tool].name, found.name);
                assert_eq!(kit.open[found.module], found.index);
            }
        }
        // Coming back to the first tool brings its action again.
        let vat = actions().find(|f| f.name[1] == "Add VAT").unwrap();
        let bmi = actions().find(|f| f.name[1] == "BMI").unwrap();
        kit.open(vat);
        kit.open(bmi);
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| kit.ui(ui, true, Color32::GREEN, Path::new("/nowhere"), "finance"));
        });
        assert_eq!(kit.open["calculate"], vat.index);
    }

    #[test]
    fn every_action_is_in_the_menu_once() {
        let tools: Vec<serde_json::Value> = serde_json::from_str(include_str!("../ui/cs.json")).unwrap();
        let own = ["pdfedit", "textedit", "dataedit", "markdown"];
        let ids: HashSet<&str> = tools.iter().filter(|t| t["type"] == "kit" || own.iter().any(|o| t["id"] == *o)).filter_map(|t| t["id"].as_str()).collect();
        let mut names = HashSet::new();
        for f in actions() {
            assert!(ids.contains(f.tool), "{} is not in the menu", f.tool);
            assert!(names.insert((f.tool, f.name[0])), "{} {} twice", f.tool, f.name[0]);
            assert!(!f.name[1].is_empty());
        }
        let used: HashSet<&str> = actions().map(|f| f.tool).collect();
        for t in tools.iter().filter(|t| t["type"] == "kit") {
            assert!(used.contains(t["id"].as_str().unwrap()), "{} is empty", t["id"]);
        }
    }
}
