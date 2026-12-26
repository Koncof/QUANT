//! The screen of the Markdown tool, the same in both apps.
use super::{Action, LIMIT, Plan, apply, level, parser};
use crate::engine;
use eframe::egui::{
    Align, Color32, ComboBox, FontFamily, FontId, Frame, Grid, Label, Margin, RichText, ScrollArea, Stroke, TextEdit, TextFormat, Ui,
    text::LayoutJob, vec2,
};
use pulldown_cmark::{CodeBlockKind, Event, Tag, TagEnd};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const RED: Color32 = Color32::from_rgb(255, 116, 126);
const MUTED: Color32 = Color32::from_rgb(182, 182, 191);
const TEXT: Color32 = Color32::from_rgb(235, 235, 240);
const FIELD: Color32 = Color32::from_rgb(25, 25, 29);
const SHOWN: usize = 40_000;

const ACTIONS: [(Action, &str, &str, &str); 7] = [
    (Action::Preview, "Náhled", "Preview", "md"),
    (Action::Html, "Převést na HTML", "Convert to HTML", "html"),
    (Action::FromHtml, "Markdown z HTML", "Markdown from HTML", "md"),
    (Action::Contents, "Vytvořit obsah z nadpisů", "Make contents from headings", "md"),
    (Action::Tidy, "Srovnat zápis", "Tidy up", "md"),
    (Action::Links, "Vypsat odkazy", "List links", "txt"),
    (Action::Plain, "Obyčejný text", "Plain text", "txt"),
];

pub struct Panel {
    plan: Plan,
    done: Option<(Plan, bool)>,
    out: Result<String, String>,
    copied: Option<Instant>,
    saved: Option<Result<PathBuf, String>>,
}
impl Default for Panel {
    fn default() -> Self {
        Self { plan: Plan::default(), done: None, out: Ok(String::new()), copied: None, saved: None }
    }
}

fn save(text: &str, name: &str, extension: &str, output: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let path = temp.path().join(format!("{name}.{extension}"));
    fs::write(&path, text).map_err(engine::err)?;
    engine::publish(&path, output)
}

/// Czech and English names of the actions, in the order that `Panel::choose` takes.
pub fn actions() -> Vec<(&'static str, &'static str)> {
    ACTIONS.iter().map(|a| (a.1, a.2)).collect()
}

impl Panel {
    pub fn choose(&mut self, index: usize) {
        if let Some(action) = ACTIONS.get(index) {
            self.plan.action = action.0;
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        let dropped = ui.input(|i| i.raw.dropped_files.iter().find_map(|f| f.path.clone()));
        if let Some(path) = dropped
            && fs::metadata(&path).is_ok_and(|m| m.len() <= LIMIT as u64)
            && let Some(text) = fs::read(&path).ok().and_then(|d| crate::data_edit::decode(&d))
        {
            self.plan.text = text;
        }
        let now = |a: Action| ACTIONS.iter().find(|x| x.0 == a).unwrap_or(&ACTIONS[0]);
        ui.horizontal(|ui| {
            ui.label(t("Akce", "Action"));
            let (_, cs, text, _) = now(self.plan.action);
            ComboBox::from_id_salt("markdown-action").width(260.).height(360.).selected_text(t(cs, text)).show_ui(ui, |ui| {
                for (action, cs, text, _) in ACTIONS {
                    ui.selectable_value(&mut self.plan.action, action, t(cs, text));
                }
            });
            if self.plan.action == Action::Html {
                ui.checkbox(&mut self.plan.page, t("Celá stránka se vzhledem", "A whole page with a style"));
            }
        });
        ui.add_space(4.);
        let action = self.plan.action;
        let hint = if action == Action::FromHtml {
            t("Vlož HTML nebo sem přetáhni soubor", "Paste HTML or drop a file here")
        } else {
            t("Vlož Markdown nebo sem přetáhni soubor", "Paste Markdown or drop a file here")
        };
        ScrollArea::vertical().id_salt("markdown-in").max_height(210.).show(ui, |ui| {
            let hint = RichText::new(hint).color(Color32::from_rgb(110, 110, 120));
            let edit = TextEdit::multiline(&mut self.plan.text).hint_text(hint).margin(Margin::symmetric(9, 7));
            ui.add(edit.desired_rows(8).desired_width(f32::INFINITY));
        });
        if !matches!(&self.done, Some((plan, lang)) if *plan == self.plan && *lang == en) {
            self.out = apply(&self.plan, en);
            self.done = Some((self.plan.clone(), en));
            self.saved = None;
        }
        ui.add_space(6.);
        let out = match &self.out {
            Err(e) => {
                ui.colored_label(RED, e);
                return;
            }
            Ok(out) if out.trim().is_empty() => return,
            Ok(out) => out,
        };
        let mut again = false;
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(accent, t("Výsledek", "Result"));
            let done = self.copied.is_some_and(|at| at.elapsed() < Duration::from_secs(2));
            if ui.button(if done { t("Zkopírováno", "Copied") } else { t("Kopírovat", "Copy") }).clicked() {
                ui.ctx().copy_text(out.clone());
                self.copied = Some(Instant::now());
                ui.ctx().request_repaint_after(Duration::from_secs(2));
            }
            let extension = now(action).3;
            if ui.button(format!("{} {}", t("Uložit jako", "Save as"), extension.to_uppercase())).clicked() {
                self.saved = Some(save(out, "Markdown", extension, output));
            }
            again = matches!(action, Action::FromHtml | Action::Tidy) && ui.button(t("Pokračovat s výsledkem", "Continue with the result")).clicked();
        });
        match &self.saved {
            Some(Ok(path)) => {
                if ui.button(format!("✓  {}", path.file_name().unwrap_or_default().to_string_lossy())).clicked() {
                    let _ = crate::system::explore(path, true);
                }
            }
            Some(Err(e)) => {
                ui.colored_label(RED, e);
            }
            None => {}
        }
        let end = out.char_indices().nth(SHOWN).map_or(out.len(), |(i, _)| i);
        ScrollArea::vertical().id_salt("markdown-out").max_height(420.).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            if action == Action::Preview {
                preview(ui, &out[..end], accent);
            } else {
                ui.add(Label::new(RichText::new(&out[..end]).font(FontId::monospace(13.))).wrap().selectable(true));
            }
            if end < out.len() {
                ui.colored_label(MUTED, t("Zobrazen je začátek. Kopírování a uložení vezme vše.", "Only the start is shown. Copy and save take everything."));
            }
        });
        if again {
            self.plan.text = out.clone();
            self.plan.action = Action::Preview;
        }
    }
}

/// The interface may have no bold font, so bold text is only brighter.
#[derive(Default, Clone, Copy)]
struct Look {
    strong: u8,
    italic: u8,
    struck: u8,
    link: bool,
    size: f32,
}
struct Draw {
    job: LayoutJob,
    look: Look,
    /// Empty space for quotes and lists.
    indent: f32,
    quotes: usize,
}
impl Draw {
    fn put(&mut self, text: &str, code: bool, accent: Color32) {
        let size = if self.look.size > 0. { self.look.size } else { 14. };
        let mut format = TextFormat {
            font_id: FontId::new(if code { size - 1. } else { size }, if code { FontFamily::Monospace } else { FontFamily::Proportional }),
            color: if self.look.link {
                accent
            } else if self.look.strong > 0 || self.look.size > 0. {
                Color32::WHITE
            } else if self.quotes > 0 {
                MUTED
            } else {
                TEXT
            },
            italics: self.look.italic > 0,
            ..Default::default()
        };
        if code {
            format.background = FIELD;
        }
        if self.look.struck > 0 {
            format.strikethrough = Stroke::new(1.0_f32, MUTED);
        }
        if self.look.link {
            format.underline = Stroke::new(1.0_f32, accent);
        }
        self.job.append(text, 0., format);
    }
    fn flush(&mut self, ui: &mut Ui) {
        let mut job = std::mem::take(&mut self.job);
        if job.text.trim().is_empty() {
            return;
        }
        ui.horizontal_top(|ui| {
            ui.add_space(self.indent + self.quotes as f32 * 14.);
            job.wrap.max_width = (ui.available_width() - 8.).max(60.);
            let label = ui.add(Label::new(job).selectable(true));
            if self.quotes > 0 {
                let x = label.rect.left() - 9.;
                ui.painter().vline(x, label.rect.y_range(), Stroke::new(2.0_f32, MUTED));
            }
        });
    }
}

fn preview(ui: &mut Ui, text: &str, accent: Color32) {
    let mut d = Draw { job: LayoutJob::default(), look: Look::default(), indent: 0., quotes: 0 };
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut code: Option<String> = None;
    let mut table: Option<Vec<Vec<String>>> = None;
    let mut tables = 0;
    ui.spacing_mut().item_spacing.y = 6.;
    for event in parser(text) {
        if let Some(rows) = &mut table {
            match event {
                Event::Start(Tag::TableHead | Tag::TableRow) => rows.push(Vec::new()),
                Event::Start(Tag::TableCell) => {
                    if let Some(row) = rows.last_mut() {
                        row.push(String::new());
                    }
                }
                Event::Text(t) | Event::Code(t) => {
                    if let Some(cell) = rows.last_mut().and_then(|r| r.last_mut()) {
                        *cell += &t;
                    }
                }
                Event::End(TagEnd::Table) => {
                    let rows = table.take().unwrap_or_default();
                    tables += 1;
                    ScrollArea::horizontal().id_salt(("markdown-table", tables)).show(ui, |ui| {
                        Grid::new(("markdown-grid", tables)).striped(true).spacing(vec2(20., 6.)).show(ui, |ui| {
                            for (i, row) in rows.iter().enumerate() {
                                for cell in row {
                                    let cell = RichText::new(cell);
                                    ui.add(Label::new(if i == 0 { cell.color(Color32::WHITE).strong() } else { cell }).extend());
                                }
                                ui.end_row();
                            }
                        });
                    });
                }
                _ => {}
            }
            continue;
        }
        match event {
            Event::Start(Tag::Heading { level: l, .. }) => {
                d.flush(ui);
                ui.add_space(6.);
                d.look.size = [26., 22., 19., 17., 15.5, 15.][level(l) - 1];
            }
            Event::End(TagEnd::Heading(_)) => {
                d.flush(ui);
                d.look.size = 0.;
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                d.flush(ui);
                code = Some(String::new());
                if let CodeBlockKind::Fenced(name) = kind
                    && !name.is_empty()
                {
                    ui.label(RichText::new(name.to_string()).size(11.).color(MUTED));
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                let text = code.take().unwrap_or_default();
                Frame::new().fill(FIELD).corner_radius(6).inner_margin(9).show(ui, |ui| {
                    ui.set_min_width((ui.available_width() - 4.).max(40.));
                    ui.add(Label::new(RichText::new(text.trim_end()).font(FontId::monospace(13.))).wrap().selectable(true));
                });
            }
            Event::Text(t) if code.is_some() => {
                if let Some(code) = &mut code {
                    *code += &t;
                }
            }
            Event::Start(Tag::Table(_)) => {
                d.flush(ui);
                table = Some(Vec::new());
            }
            Event::Start(Tag::BlockQuote(_)) => {
                d.flush(ui);
                d.quotes += 1;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                d.flush(ui);
                d.quotes = d.quotes.saturating_sub(1);
            }
            Event::Start(Tag::List(first)) => {
                d.flush(ui);
                lists.push(first);
                // Very deep lists must not push the text out of the window.
                d.indent = (lists.len() as f32 * 18.).min(180.);
            }
            Event::End(TagEnd::List(_)) => {
                d.flush(ui);
                lists.pop();
                d.indent = (lists.len() as f32 * 18.).min(180.);
            }
            Event::Start(Tag::Item) => {
                d.flush(ui);
                let mark = match lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}.  ", *n - 1)
                    }
                    _ => "•  ".into(),
                };
                d.put(&mark, false, accent);
            }
            Event::TaskListMarker(done) => {
                // The mark replaces the dot.
                d.job = LayoutJob::default();
                d.put(if done { "☑  " } else { "☐  " }, false, accent);
            }
            Event::End(TagEnd::Paragraph | TagEnd::Item) => d.flush(ui),
            Event::Start(Tag::Strong) => d.look.strong += 1,
            Event::End(TagEnd::Strong) => d.look.strong = d.look.strong.saturating_sub(1),
            Event::Start(Tag::Emphasis) => d.look.italic += 1,
            Event::End(TagEnd::Emphasis) => d.look.italic = d.look.italic.saturating_sub(1),
            Event::Start(Tag::Strikethrough) => d.look.struck += 1,
            Event::End(TagEnd::Strikethrough) => d.look.struck = d.look.struck.saturating_sub(1),
            Event::Start(Tag::Link { .. }) => d.look.link = true,
            Event::End(TagEnd::Link) => d.look.link = false,
            // Pictures are never loaded, only named.
            Event::Start(Tag::Image { .. }) => d.put("🖼 ", false, accent),
            Event::Text(t) | Event::Html(t) | Event::InlineHtml(t) => d.put(&t, false, accent),
            Event::Code(t) => d.put(&t, true, accent),
            Event::SoftBreak => d.put(" ", false, accent),
            Event::HardBreak => d.put("\n", false, accent),
            Event::Rule => {
                d.flush(ui);
                ui.with_layout(eframe::egui::Layout::top_down(Align::Min), |ui| ui.separator());
            }
            _ => {}
        }
    }
    d.flush(ui);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws every action in both languages, empty and with every kind of text.
    #[test]
    fn every_screen_draws() {
        let ctx = eframe::egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let deep = format!("{}x", "> - ".repeat(60));
        let all = "# A\n###### B\n*a* **b** ~~c~~ `d` [e](f) ![g](h)  \ni\n\n- [ ] a\n- [x] b\n  1. c\n\n> q\n\n```rust\nx\n```\n\n|a|b|\n|-|-|\n|1|2|\n\n---\n<b>x</b>";
        for en in [false, true] {
            for text in ["", all, &deep, "|a|\n|-|\n", "```"] {
                for (action, ..) in ACTIONS {
                    let mut panel = Panel::default();
                    (panel.plan.action, panel.plan.text) = (action, text.into());
                    for _ in 0..2 {
                        let out = ctx.run(Default::default(), |ctx| {
                            eframe::egui::CentralPanel::default().show(ctx, |ui| panel.ui(ui, en, Color32::GREEN, dir.path()));
                        });
                        assert!(!out.shapes.is_empty(), "{action:?}");
                    }
                }
            }
        }
    }
}
