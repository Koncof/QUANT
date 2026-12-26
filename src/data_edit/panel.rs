//! The screen of the table and JSON tools, the same in both apps.
use super::{Action, Dialect, LIMIT, Out, Plan, Source, Target, apply, decode, table::Table};
use crate::engine;
use eframe::egui::{
    Button, Color32, ComboBox, DragValue, FontId, Grid, Label, Margin, RichText, ScrollArea, TextEdit, Ui, vec2,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, TryRecvError, channel},
    thread,
    time::{Duration, Instant},
};

const RED: Color32 = Color32::from_rgb(255, 116, 126);
const MUTED: Color32 = Color32::from_rgb(182, 182, 191);
const HINT: Color32 = Color32::from_rgb(110, 110, 120);
/// Longer text is not put into the editor, which would slow the window down.
const EDITED: usize = 200_000;
/// The whole result is copied and saved, but drawing more would be slow.
const SHOWN: usize = 40_000;
const ROWS: usize = 200;
const COLUMNS: usize = 30;

type Group = (&'static str, &'static str, &'static [(Action, &'static str, &'static str)]);
const GROUPS: &[Group] = &[
    ("Převody", "Converting", &[
        (Action::Convert, "Převést na jiný formát", "Convert to another format"),
    ]),
    ("Tabulky", "Tables", &[
        (Action::Sort, "Seřadit", "Sort"),
        (Action::Filter, "Filtrovat řádky", "Filter rows"),
        (Action::Columns, "Vybrat a přeházet sloupce", "Pick and reorder columns"),
        (Action::Split, "Rozdělit sloupec", "Split a column"),
        (Action::Merge, "Sloučit sloupce", "Merge columns"),
        (Action::Unique, "Odstranit duplicity", "Remove duplicates"),
        (Action::Clean, "Vyčistit mezery a prázdné řádky", "Clean spaces and empty rows"),
        (Action::Transpose, "Prohodit řádky a sloupce", "Swap rows and columns"),
        (Action::Profile, "Přehled a statistika sloupců", "Column overview and statistics"),
    ]),
    ("JSON", "JSON", &[
        (Action::Check, "Zkontrolovat data", "Check the data"),
        (Action::Find, "Najít podle cesty", "Find by path"),
        (Action::Compare, "Porovnat dvoje data", "Compare two sets of data"),
        (Action::Keys, "Seřadit klíče", "Sort keys"),
        (Action::Flatten, "Zploštit", "Flatten"),
        (Action::Unflatten, "Složit zploštěný", "Unflatten"),
        (Action::Escape, "Text do JSON řetězce", "Text to a JSON string"),
        (Action::Unescape, "JSON řetězec na text", "JSON string to text"),
    ]),
    ("Zkoušení", "Testing", &[
        (Action::Sample, "Vytvořit zkušební data", "Make sample data"),
    ]),
];

type Answer = Result<Out, String>;

#[derive(Default)]
pub struct Panel {
    plan: Plan,
    /// Text in the editors. A large file is only in the plan.
    input: String,
    other: String,
    file: Option<String>,
    done: Option<(Plan, bool)>,
    working: Option<(Plan, bool, Receiver<Answer>)>,
    out: Option<Answer>,
    /// Shows the table instead of its text.
    plain: bool,
    picking: Option<Receiver<Option<PathBuf>>>,
    reading: Option<Receiver<Result<(String, String), PathBuf>>>,
    problem: bool,
    copied: Option<Instant>,
    saved: Option<Result<PathBuf, String>>,
}

fn poll<T>(slot: &mut Option<Receiver<T>>) -> Option<T> {
    match slot.as_ref()?.try_recv() {
        Ok(value) => {
            *slot = None;
            Some(value)
        }
        Err(TryRecvError::Disconnected) => {
            *slot = None;
            None
        }
        Err(TryRecvError::Empty) => None,
    }
}

fn read(path: &Path) -> Option<(String, String)> {
    if fs::metadata(path).ok()?.len() > LIMIT as u64 {
        return None;
    }
    let text = decode(&fs::read(path).ok()?)?;
    Some((path.file_name()?.to_string_lossy().into_owned(), text))
}

fn save(out: &Out, name: &str, output: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let path = temp.path().join(format!("{name}.{}", out.extension));
    // Excel needs the mark at the start to read accents.
    let mark = if out.extension == "csv" { "\u{feff}" } else { "" };
    fs::write(&path, format!("{mark}{}", out.text)).map_err(engine::err)?;
    engine::publish(&path, output)
}

/// Czech and English names of the actions, in the order that `Panel::choose` takes.
pub fn actions() -> Vec<(&'static str, &'static str)> {
    GROUPS.iter().flat_map(|g| g.2).map(|a| (a.1, a.2)).collect()
}

impl Panel {
    pub fn choose(&mut self, index: usize) {
        if let Some(action) = GROUPS.iter().flat_map(|g| g.2).nth(index) {
            self.plan.action = action.0;
        }
    }

    pub fn active(&self) -> bool {
        self.working.is_some() || self.picking.is_some() || self.reading.is_some()
    }

    fn set(&mut self, text: String, file: Option<String>) {
        self.plan.text = text.as_str().into();
        (self.input, self.file) = if text.len() > EDITED { (String::new(), Some(file.unwrap_or_default())) } else { (text, None) };
    }

    fn open(&mut self, path: PathBuf) {
        let (tx, rx) = channel();
        thread::spawn(move || {
            let _ = tx.send(read(&path).ok_or(path));
        });
        self.reading = Some(rx);
    }

    /// Works in the background, so a large file never stops the window. Only
    /// the last change matters; older ones are skipped.
    fn compute(&mut self, en: bool) {
        if let Some((plan, lang, rx)) = self.working.take() {
            match rx.try_recv() {
                Ok(answer) => {
                    self.out = Some(answer);
                    self.done = Some((plan, lang));
                    self.saved = None;
                }
                Err(TryRecvError::Empty) => self.working = Some((plan, lang, rx)),
                Err(TryRecvError::Disconnected) => {
                    self.out = Some(Err(if en { "This data could not be processed." } else { "Tahle data nejde zpracovat." }.into()));
                    self.done = Some((plan, lang));
                }
            }
        }
        let fresh = matches!(&self.done, Some((plan, lang)) if *plan == self.plan && *lang == en);
        if self.working.is_none() && !fresh {
            let (tx, rx) = channel();
            let plan = self.plan.clone();
            thread::spawn(move || {
                let _ = tx.send(apply(&plan, en));
            });
            self.working = Some((self.plan.clone(), en, rx));
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        if let Some(Some(path)) = poll(&mut self.picking) {
            self.open(path);
        }
        if let Some(found) = poll(&mut self.reading) {
            self.problem = found.is_err();
            if let Ok((name, text)) = found {
                self.set(text, Some(name));
            }
        }
        if let Some(path) = ui.input(|i| i.raw.dropped_files.iter().find_map(|f| f.path.clone())) {
            self.open(path);
        }
        let title = |a: Action| GROUPS.iter().flat_map(|g| g.2).find(|x| x.0 == a).map_or("", |x| t(x.1, x.2));
        ui.horizontal(|ui| {
            ui.label(t("Akce", "Action"));
            let list = ComboBox::from_id_salt("data-action").width(280.).height(420.);
            list.selected_text(title(self.plan.action)).show_ui(ui, |ui| {
                for (cs, text, actions) in GROUPS {
                    ui.label(RichText::new(t(cs, text)).size(12.).color(MUTED));
                    for (action, cs, text) in *actions {
                        ui.selectable_value(&mut self.plan.action, *action, t(cs, text));
                    }
                }
            });
        });
        self.options(ui, en);
        let action = self.plan.action;
        ui.add_space(4.);
        if action != Action::Sample {
            ui.horizontal(|ui| {
                if ui.button(t("Otevřít soubor…", "Open a file…")).clicked() && self.picking.is_none() {
                    let (tx, rx) = channel();
                    thread::spawn(move || {
                        let kinds = ["csv", "tsv", "txt", "json", "yaml", "yml"];
                        let _ = tx.send(rfd::FileDialog::new().add_filter("CSV, JSON, YAML", &kinds).pick_file());
                    });
                    self.picking = Some(rx);
                }
                if let Some(name) = &self.file {
                    ui.label(format!("{name} · {:.1} MB", self.plan.text.len() as f64 / 1e6));
                }
                if !self.plan.text.is_empty() && ui.button("×").on_hover_text(t("Vymazat", "Clear")).clicked() {
                    self.set(String::new(), None);
                }
                if self.problem {
                    ui.colored_label(RED, t("Tenhle soubor nejde otevřít. Musí to být text do 50 MB.", "This file can't be opened. It must be text up to 50 MB."));
                }
            });
            if self.file.is_none() {
                let hint = match action {
                    Action::Escape | Action::Unescape => t("Vlož text", "Paste text"),
                    _ => t("Vlož CSV, JSON nebo YAML, nebo sem přetáhni soubor", "Paste CSV, JSON or YAML, or drop a file here"),
                };
                if edit(ui, "data-in", &mut self.input, hint) {
                    self.plan.text = self.input.as_str().into();
                }
            }
            if action == Action::Compare {
                ui.add_space(4.);
                if edit(ui, "data-other", &mut self.other, t("Upravená data", "Changed data")) {
                    self.plan.other = self.other.as_str().into();
                }
            }
        }
        self.compute(en);
        if self.active() {
            ui.ctx().request_repaint_after(Duration::from_millis(60));
        }
        ui.add_space(6.);
        let slow = self.working.is_some() && self.plan.text.len() > EDITED;
        if slow {
            ui.spinner();
        }
        let out = match &self.out {
            Some(Ok(out)) if !out.text.is_empty() => out,
            Some(Err(e)) => {
                ui.colored_label(RED, e);
                return;
            }
            _ => return,
        };
        let mut again = false;
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(accent, t("Výsledek", "Result"));
            let done = self.copied.is_some_and(|at| at.elapsed() < Duration::from_secs(2));
            if ui.button(if done { t("Zkopírováno", "Copied") } else { t("Kopírovat", "Copy") }).clicked() {
                ui.ctx().copy_text(out.text.clone());
                self.copied = Some(Instant::now());
                ui.ctx().request_repaint_after(Duration::from_secs(2));
            }
            if ui.button(format!("{} {}", t("Uložit jako", "Save as"), out.extension.to_uppercase())).clicked() {
                self.saved = Some(save(out, title(action), output));
            }
            if !matches!(action, Action::Compare | Action::Check | Action::Profile) {
                let hint = t("Výsledek se stane vstupem další akce", "The result becomes the input of the next action");
                again = ui.button(t("Pokračovat s výsledkem", "Continue with the result")).on_hover_text(hint).clicked();
            }
            if out.table.is_some() {
                ui.checkbox(&mut self.plain, t("Jako text", "As text"));
            }
            ui.colored_label(MUTED, &out.note);
        });
        match &self.saved {
            Some(Ok(path)) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                if ui.button(format!("✓  {name}")).clicked() {
                    let _ = crate::system::explore(path, true);
                }
            }
            Some(Err(e)) => {
                ui.colored_label(RED, e);
            }
            None => {}
        }
        match &out.table {
            Some(table) if !self.plain => grid(ui, table, en),
            _ => {
                let end = out.text.char_indices().nth(SHOWN).map_or(out.text.len(), |(i, _)| i);
                ScrollArea::vertical().id_salt("data-out").max_height(340.).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    if action == Action::Compare {
                        for line in out.text[..end].lines() {
                            let color = match line.as_bytes().first() {
                                Some(b'+') => accent,
                                Some(b'-') => RED,
                                _ => MUTED,
                            };
                            ui.add(Label::new(RichText::new(line).font(FontId::monospace(13.)).color(color)).wrap());
                        }
                    } else {
                        ui.add(Label::new(RichText::new(&out.text[..end]).font(FontId::monospace(13.))).wrap().selectable(true));
                    }
                    if end < out.text.len() {
                        ui.colored_label(MUTED, t("Zobrazen je začátek. Kopírování a uložení vezme vše.", "Only the start is shown. Copy and save take everything."));
                    }
                });
            }
        }
        if again {
            let text = out.text.clone();
            self.plan.source = Source::Auto;
            self.set(text, Some(t("výsledek", "result").into()));
        }
    }

    fn options(&mut self, ui: &mut Ui, en: bool) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        let p = &mut self.plan;
        let line = |ui: &mut Ui, label: &str, value: &mut String, hint: &str| {
            ui.label(label);
            let hint = RichText::new(hint).color(HINT);
            ui.add(TextEdit::singleline(value).hint_text(hint).margin(Margin::symmetric(9, 6)).desired_width(200.));
        };
        let some = t("název nebo číslo, třeba 1, 3", "name or number, like 1, 3");
        ui.horizontal_wrapped(|ui| match p.action {
            Action::Convert => {
                ui.label(t("Na", "To"));
                for (target, label) in [
                    (Target::Json, "JSON"),
                    (Target::Csv, "CSV"),
                    (Target::Yaml, "YAML"),
                    (Target::Sql, "SQL"),
                    (Target::Markdown, "Markdown"),
                    (Target::Html, "HTML"),
                    (Target::TypeScript, "TypeScript"),
                    (Target::Schema, "JSON Schema"),
                ] {
                    ui.selectable_value(&mut p.target, target, label);
                }
                if p.target == Target::Sql {
                    ui.end_row();
                    line(ui, t("Tabulka", "Table"), &mut p.query, t("tabulka", "data"));
                    for (dialect, label) in [(Dialect::Standard, "PostgreSQL, SQLite"), (Dialect::MySql, "MySQL"), (Dialect::SqlServer, "SQL Server")] {
                        ui.selectable_value(&mut p.dialect, dialect, label);
                    }
                }
            }
            Action::Sort => {
                line(ui, t("Podle sloupce", "By column"), &mut p.columns, some);
                ui.checkbox(&mut p.down, t("Sestupně", "Descending"));
            }
            Action::Filter => {
                line(ui, t("Sloupec", "Column"), &mut p.columns, t("prázdné = všechny", "empty means all"));
                line(ui, t("Podmínka", "Condition"), &mut p.query, t("text, > 100 nebo = Brno", "text, > 100 or = London"));
            }
            Action::Columns => line(ui, t("Sloupce v novém pořadí", "Columns in the new order"), &mut p.columns, some),
            Action::Split => {
                line(ui, t("Sloupec", "Column"), &mut p.columns, some);
                line(ui, t("Rozdělit podle", "Split by"), &mut p.query, t("mezera", "space"));
            }
            Action::Merge => {
                line(ui, t("Sloupce", "Columns"), &mut p.columns, some);
                line(ui, t("Vložit mezi", "Put between"), &mut p.query, t("mezera", "space"));
            }
            Action::Unique => line(ui, t("Porovnat sloupce", "Compare columns"), &mut p.columns, t("prázdné = všechny", "empty means all")),
            Action::Find => line(ui, t("Cesta", "Path"), &mut p.query, "$.items[0].price"),
            Action::Sample => {
                ui.label(t("Řádků", "Rows"));
                ui.add(DragValue::new(&mut p.count).range(1..=100_000));
                if ui.button(t("Jiná data", "Other data")).clicked() {
                    p.seed += 1;
                }
            }
            _ => {}
        });
        if matches!(p.action, Action::Escape | Action::Unescape | Action::Sample) {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            let name = |s: Source| match s {
                Source::Auto => t("Poznat formát", "Detect the format"),
                Source::Csv => "CSV",
                Source::Json => "JSON",
                Source::Yaml => "YAML",
            };
            ComboBox::from_id_salt("data-source").width(130.).selected_text(name(p.source)).show_ui(ui, |ui| {
                for s in [Source::Auto, Source::Csv, Source::Json, Source::Yaml] {
                    ui.selectable_value(&mut p.source, s, name(s));
                }
            });
            let mark = |s: Option<char>| match s {
                None => t("Oddělovač: poznat", "Separator: detect"),
                Some(',') => t("Čárka ,", "Comma ,"),
                Some(';') => t("Středník ;", "Semicolon ;"),
                Some('\t') => t("Tabulátor", "Tab"),
                _ => t("Svislítko |", "Pipe |"),
            };
            ComboBox::from_id_salt("data-separator").width(160.).selected_text(mark(p.separator)).show_ui(ui, |ui| {
                for s in [None, Some(','), Some(';'), Some('\t'), Some('|')] {
                    ui.selectable_value(&mut p.separator, s, mark(s));
                }
            });
            ui.checkbox(&mut p.header, t("První řádek je hlavička", "The first row is a header"));
            if !p.action.table() {
                ui.checkbox(&mut p.types, t("Poznat čísla", "Detect numbers"));
            }
        });
    }
}

fn edit(ui: &mut Ui, id: &str, text: &mut String, hint: &str) -> bool {
    let area = ScrollArea::vertical().id_salt(id).max_height(170.).show(ui, |ui| {
        let hint = RichText::new(hint).color(HINT);
        let edit = TextEdit::multiline(text).code_editor().hint_text(hint).margin(Margin::symmetric(9, 7));
        ui.add(edit.desired_rows(6).desired_width(f32::INFINITY)).changed()
    });
    area.inner
}

fn grid(ui: &mut Ui, table: &Table, en: bool) {
    let short = |s: &str| {
        let line = s.lines().next().unwrap_or_default();
        let cut: String = line.chars().take(60).collect();
        if cut.len() < s.len() { cut + "…" } else { cut }
    };
    ScrollArea::both().id_salt("data-grid").max_height(340.).show(ui, |ui| {
        Grid::new("data-table").striped(true).spacing(vec2(18., 6.)).show(ui, |ui| {
            for head in table.head.iter().take(COLUMNS) {
                ui.add(Button::new(RichText::new(short(head)).strong()).frame(false)).on_hover_text(head);
            }
            ui.end_row();
            for row in table.rows.iter().take(ROWS) {
                for cell in row.iter().take(COLUMNS) {
                    ui.add(Label::new(short(cell)).extend());
                }
                ui.end_row();
            }
        });
        if table.rows.len() > ROWS || table.head.len() > COLUMNS {
            let text = if en { "Only a part of the table is shown. Copy and save take everything." } else { "Zobrazena je část tabulky. Kopírování a uložení vezme vše." };
            ui.colored_label(MUTED, text);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws every action in both languages, empty and with data.
    #[test]
    fn every_screen_draws() {
        let ctx = eframe::egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        for en in [false, true] {
            for text in ["", "a;b\n1;x"] {
                for (action, ..) in GROUPS.iter().flat_map(|g| g.2) {
                    let mut panel = Panel::default();
                    panel.plan.action = *action;
                    panel.plan.text = text.into();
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
