//! One screen for every offline tool that turns a few values into a result.
//!
//! A tool lists its fields and the screen draws itself: each value has its own
//! labelled field with a unit, and the result follows every change.
//! Texts are written as `Czech|English`, or once when both are the same.
use crate::calculate::common::{Input, number, tr};
use eframe::egui::{
    self, Color32, ComboBox, CornerRadius, FontId, Frame, Margin, RichText, ScrollArea, Stroke, TextEdit, Ui, vec2,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, TryRecvError, channel},
    },
    thread,
    time::Duration,
};

pub const RED: Color32 = Color32::from_rgb(255, 116, 126);
pub const MUTED: Color32 = Color32::from_rgb(182, 182, 191);
const FAINT: Color32 = Color32::from_rgb(110, 110, 120);
const EDGE: Margin = Margin::symmetric(9, 6);
const LABEL: f32 = 190.;
/// Longer text is kept, but not laid out in an editor.
const EDITABLE: usize = 65_536;

/// Picks the language of a `Czech|English` text.
pub fn say(en: bool, both: &'static str) -> &'static str {
    both.split_once('|').map_or(both, |(cs, text)| if en { text } else { cs })
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Number,
    Line,
    /// A key or a password, hidden until asked for.
    Secret,
    /// Longer text with this many visible rows.
    Text(usize),
    /// Value for the engine and its label.
    Choice(&'static [(&'static str, &'static str)]),
    Color,
    /// Starts this many days from today.
    Date(i64),
    Time,
    Zone,
    /// A file with one of these extensions.
    File(&'static [&'static str]),
    /// Values of the same meaning, as many as needed.
    List,
    /// A table with these columns. A column name starting with `#` holds numbers.
    Rows(&'static [&'static str]),
}

#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub label: &'static str,
    pub unit: &'static str,
    pub kind: Kind,
    pub start: &'static str,
    pub optional: bool,
}
impl Field {
    const fn new(label: &'static str, kind: Kind, unit: &'static str, start: &'static str) -> Self {
        Self { label, unit, kind, start, optional: false }
    }
    /// The tool works without this value too.
    pub const fn maybe(mut self) -> Self {
        self.optional = true;
        self
    }
}
pub const fn num(label: &'static str, unit: &'static str, start: &'static str) -> Field {
    Field::new(label, Kind::Number, unit, start)
}
pub const fn line(label: &'static str, start: &'static str) -> Field {
    Field::new(label, Kind::Line, "", start)
}
pub const fn text(label: &'static str, rows: usize, start: &'static str) -> Field {
    Field::new(label, Kind::Text(rows), "", start)
}
pub const fn pick(label: &'static str, options: &'static [(&'static str, &'static str)], start: &'static str) -> Field {
    Field::new(label, Kind::Choice(options), "", start)
}
pub const fn color(label: &'static str, start: &'static str) -> Field {
    Field::new(label, Kind::Color, "", start)
}
pub const fn date(label: &'static str, from_today: i64, start: &'static str) -> Field {
    Field::new(label, Kind::Date(from_today), "", start)
}
pub const fn time(label: &'static str, start: &'static str) -> Field {
    Field::new(label, Kind::Time, "", start)
}
pub const fn zone(label: &'static str, start: &'static str) -> Field {
    Field::new(label, Kind::Zone, "", start)
}
pub const fn secret(label: &'static str, start: &'static str) -> Field {
    Field::new(label, Kind::Secret, "", start)
}
/// Nothing is chosen at first, `example` is for tests.
pub const fn file(label: &'static str, types: &'static [&'static str], example: &'static str) -> Field {
    Field::new(label, Kind::File(types), "", example)
}
/// The starting values are separated by `;`.
pub const fn list(label: &'static str, unit: &'static str, start: &'static str) -> Field {
    Field::new(label, Kind::List, unit, start)
}
/// The starting rows are separated by a line break and their cells by `;`.
pub const fn rows(label: &'static str, columns: &'static [&'static str], start: &'static str) -> Field {
    Field::new(label, Kind::Rows(columns), "", start)
}

/// What stands in a field. Everything but lists and tables has one row of one cell.
pub type Value = Vec<Vec<String>>;

/// How the values become the input of the engine.
#[derive(Clone, Copy)]
pub enum Join {
    /// `a;b;c`
    Semicolons,
    /// Each value on its own line.
    Lines,
    With(fn(&[Value]) -> String),
}

/// When the result is worked out.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum When {
    /// After every change.
    Live,
    /// After every change and each second, for clocks.
    Second,
    /// After every change, and again by a button with this label.
    Again(&'static str),
    /// Only by a button with this label, for work with files.
    Button(&'static str),
    /// The module draws everything below the fields itself.
    Own,
}

/// What the result looks like.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Look {
    /// The first line is the answer, with this caption and unit.
    Answer(&'static str, &'static str),
    /// Text to copy.
    Text,
    /// Rows with cells separated by `;` or by two spaces.
    Table,
    /// The preview shows it all.
    Picture,
}

pub struct Item<A: 'static> {
    pub action: A,
    /// The tool in the menu that holds this action.
    pub tool: &'static str,
    pub group: &'static str,
    pub name: &'static str,
    /// More words for the search, in both languages.
    pub tags: &'static str,
    pub fields: &'static [Field],
    pub join: Join,
    pub when: When,
    pub look: Look,
    pub note: &'static str,
    /// The button that saves the result. Empty means that there is nothing to save.
    pub saves: &'static str,
}
impl<A> Item<A> {
    pub const fn new(action: A, tool: &'static str, group: &'static str, name: &'static str, fields: &'static [Field], look: Look) -> Self {
        let saves = if matches!(look, Look::Answer(..)) { "" } else { "Uložit do souboru|Save to a file" };
        Self { action, tool, group, name, fields, look, tags: "", join: Join::Semicolons, when: When::Live, note: "", saves }
    }
    pub const fn saves(mut self, label: &'static str) -> Self {
        self.saves = label;
        self
    }
    pub const fn lines(mut self) -> Self {
        self.join = Join::Lines;
        self
    }
    pub const fn with(mut self, join: fn(&[Value]) -> String) -> Self {
        self.join = Join::With(join);
        self
    }
    pub const fn when(mut self, when: When) -> Self {
        self.when = when;
        self
    }
    pub const fn tags(mut self, tags: &'static str) -> Self {
        self.tags = tags;
        self
    }
    pub const fn note(mut self, note: &'static str) -> Self {
        self.note = note;
        self
    }
    /// The input that the starting values make.
    pub fn example(&self) -> String {
        let values: Vec<Value> = self.fields.iter().map(|f| start(f, false)).collect();
        join(self, &values)
    }
}

/// The value of a simple field.
pub fn one(value: &Value) -> &str {
    value.first().and_then(|r| r.first()).map_or("", String::as_str)
}
/// Joins values that may hold any text, `unpack` divides them again.
pub fn packed(values: &[Value]) -> String {
    values.iter().map(|v| if v.len() == 1 && v[0].len() == 1 { one(v).to_owned() } else { filled(v).join("\n") }).collect::<Vec<_>>().join("\u{1f}")
}
pub fn unpack(text: &str) -> Vec<&str> {
    text.split('\u{1f}').collect()
}

/// Rows of a table or a list that hold something, cells joined by `;`.
pub fn filled(value: &Value) -> Vec<String> {
    value.iter().filter(|r| r.iter().any(|c| !c.trim().is_empty())).map(|r| r.iter().map(|c| c.trim()).collect::<Vec<_>>().join(";")).collect()
}

fn start(field: &Field, live: bool) -> Value {
    match field.kind {
        Kind::List => field.start.split(';').map(|v| vec![v.to_owned()]).collect(),
        Kind::Rows(columns) => field
            .start
            .lines()
            .map(|l| {
                let mut row: Vec<String> = l.split(';').map(str::to_owned).collect();
                row.resize(columns.len(), String::new());
                row
            })
            .collect(),
        Kind::Date(days) if live => {
            let day = chrono::Local::now().date_naive() + chrono::Duration::days(days);
            vec![vec![day.format("%Y-%m-%d").to_string()]]
        }
        Kind::File(_) if live => vec![vec![String::new()]],
        _ => vec![vec![field.start.to_owned()]],
    }
}

fn join<A>(item: &Item<A>, values: &[Value]) -> String {
    let mut parts: Vec<String> = Vec::new();
    match item.join {
        Join::With(make) => return make(values),
        Join::Semicolons | Join::Lines => {
            for (field, value) in item.fields.iter().zip(values) {
                match field.kind {
                    Kind::Rows(columns) => {
                        let mut value = value.clone();
                        for row in &mut value {
                            for (cell, name) in row.iter_mut().zip(columns) {
                                if name.starts_with('@') {
                                    *cell = iso(cell);
                                }
                            }
                        }
                        parts.extend(filled(&value));
                    }
                    Kind::List => parts.extend(filled(value)),
                    // Czech dates reach the engines in the form that all of them read.
                    Kind::Date(_) => parts.push(iso(one(value))),
                    // `200 000` is one number.
                    Kind::Number => parts.push(one(value).split_whitespace().collect()),
                    _ => parts.push(one(value).to_owned()),
                }
            }
        }
    }
    while parts.last().is_some_and(|p| p.trim().is_empty()) && item.fields.last().is_some_and(|f| f.optional) && parts.len() > 1 {
        parts.pop();
    }
    parts.join(if matches!(item.join, Join::Lines) { "\n" } else { ";" })
}

/// Why a value cannot be used, before the engine sees it.
fn problem<A>(item: &Item<A>, field: &Field, value: &Value) -> Option<&'static str> {
    let divided = |cell: &str| cell.contains([';', '\n']) && !matches!(item.join, Join::With(_));
    let cell = one(value).trim();
    match field.kind {
        Kind::List => return value.iter().flatten().any(|c| divided(c)).then_some("Středník sem nepatří|No semicolons here"),
        Kind::Rows(columns) => {
            let wrong = value.iter().any(|r| r.iter().zip(columns).any(|(c, name)| name.starts_with('#') && !c.trim().is_empty() && number(c).is_none()));
            let undated = value.iter().any(|r| r.iter().zip(columns).any(|(c, name)| name.starts_with('@') && !c.trim().is_empty() && day(c).is_none()));
            return if undated {
                Some("Datum, třeba 24. 12. 2026|A date like 2026-12-24")
            } else if wrong {
                Some("Ve sloupci s čísly je něco jiného|A number column holds something else")
            } else {
                value.iter().flatten().any(|c| c.contains([';', '\n'])).then_some("Středník sem nepatří|No semicolons here")
            };
        }
        _ => {}
    }
    if cell.is_empty() {
        return (!field.optional).then_some("Vyplň|Fill in");
    }
    match field.kind {
        Kind::Number if number(cell).is_none() => Some("Číslo|A number"),
        Kind::Date(_) if day(cell).is_none() => Some("Datum, třeba 24. 12. 2026|A date like 2026-12-24"),
        Kind::Time if clock(cell).is_none() => Some("Čas, třeba 7:30|A time like 7:30"),
        Kind::Color if hex(cell).is_none() => Some("Barva, třeba #3366FF|A colour like #3366FF"),
        Kind::Line if divided(cell) && matches!(item.join, Join::Semicolons) => Some("Středník sem nepatří|No semicolons here"),
        _ => None,
    }
}

pub fn day(s: &str) -> Option<chrono::NaiveDate> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    s.parse().ok().or_else(|| chrono::NaiveDate::parse_from_str(&s, "%d.%m.%Y").ok())
}
fn iso(s: &str) -> String {
    day(s).map_or_else(|| s.trim().to_owned(), |d| d.to_string())
}
/// A date the way people write it.
pub fn written(d: chrono::NaiveDate, en: bool) -> String {
    if en { d.to_string() } else { d.format("%-d. %-m. %Y").to_string() }
}
fn clock(s: &str) -> Option<(u32, u32)> {
    let (h, m) = s.split_once(':')?;
    let (h, m): (u32, u32) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (m < 60).then_some((h, m))
}
pub fn hex(s: &str) -> Option<Color32> {
    let s = s.trim().trim_start_matches('#');
    if !s.is_ascii() || !matches!(s.len(), 3 | 6) {
        return None;
    }
    let full: String = if s.len() == 3 { s.chars().flat_map(|c| [c, c]).collect() } else { s.into() };
    let n = u32::from_str_radix(&full, 16).ok()?;
    Some(Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

type Answer = Result<String, String>;
type Run<A> = fn(&Input<A>, bool, &AtomicBool) -> Answer;
type Save<A> = fn(&Input<A>, bool, &AtomicBool, &Path, &str) -> Answer;
type Draw<A> = fn(&mut Ui, &Input<A>, bool);

struct Job {
    cancel: Arc<AtomicBool>,
    rx: Receiver<Answer>,
    saving: bool,
}

/// The state of one screen. `A` is the action of the module.
pub struct Form<A: 'static> {
    pub action: A,
    pub values: Vec<Value>,
    ready: bool,
    /// The starting dates still wait for the language.
    fresh: bool,
    job: Option<Job>,
    /// The input of the shown result.
    asked: Option<(String, bool)>,
    pub result: Option<Answer>,
    saved: Option<Answer>,
    filter: String,
    zones: String,
    shown: bool,
    second: i64,
    picking: Option<(usize, Receiver<Option<PathBuf>>)>,
    reading: Option<(usize, Receiver<Option<String>>)>,
    unread: bool,
}
impl<A: Default> Default for Form<A> {
    fn default() -> Self {
        Self {
            action: A::default(),
            values: Vec::new(),
            ready: false,
            fresh: false,
            job: None,
            asked: None,
            result: None,
            saved: None,
            filter: String::new(),
            zones: String::new(),
            shown: false,
            second: 0,
            picking: None,
            reading: None,
            unread: false,
        }
    }
}

/// How the module works. All of it stays the same between frames.
pub struct Engine<A: 'static> {
    pub items: &'static [Item<A>],
    pub run: Run<A>,
    pub draw: Draw<A>,
    pub save: Option<Save<A>>,
}

impl<A: Copy + PartialEq + Send + 'static> Form<A> {
    pub fn active(&self) -> bool {
        self.job.is_some() || self.picking.is_some() || self.reading.is_some()
    }

    /// Opens an action with its starting values.
    pub fn open(&mut self, items: &[Item<A>], action: A) {
        if let Some(job) = &self.job {
            job.cancel.store(true, Ordering::Relaxed);
        }
        self.action = action;
        self.values = items.iter().find(|i| i.action == action).map(|i| i.fields.iter().map(|f| start(f, true)).collect()).unwrap_or_default();
        self.ready = true;
        self.fresh = true;
        self.job = None;
        self.forget();
        self.filter.clear();
        self.shown = false;
    }
    fn forget(&mut self) {
        self.asked = None;
        self.result = None;
        self.saved = None;
    }

    pub fn input(&self, items: &[Item<A>]) -> Input<A> {
        let item = items.iter().find(|i| i.action == self.action);
        Input { action: self.action, text: item.map(|i| join(i, &self.values)).unwrap_or_default() }
    }

    fn begin(&mut self, engine: &Engine<A>, plan: Input<A>, en: bool, saving: Option<(&Path, String)>) {
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let (tx, rx) = channel();
        let (run, save) = (engine.run, engine.save);
        let is_saving = saving.is_some();
        let saving = saving.map(|(dir, shown)| (dir.to_owned(), shown));
        if !is_saving {
            self.asked = Some((plan.text.clone(), en));
        }
        thread::spawn(move || {
            let answer = match (saving, save) {
                (Some((dir, shown)), Some(save)) => save(&plan, en, &flag, &dir, &shown),
                _ => run(&plan, en, &flag),
            };
            let _ = tx.send(answer);
        });
        self.job = Some(Job { cancel, rx, saving: is_saving });
    }

    /// Takes over what the background work finished.
    fn collect(&mut self, ctx: &egui::Context, en: bool, fields: &[Field]) {
        if let Some(job) = &self.job {
            match job.rx.try_recv() {
                Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(30)),
                answer => {
                    let stopped = job.cancel.load(Ordering::Relaxed);
                    let answer = answer.unwrap_or_else(|_| Err(tr(en, "Výpočet selhal.", "Processing failed.").into()));
                    if job.saving {
                        self.saved = (!stopped).then_some(answer);
                    } else {
                        self.result = (!stopped).then_some(answer);
                    }
                    self.job = None;
                }
            }
        }
        if let Some((i, rx)) = &self.picking {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
                answer => {
                    let i = *i;
                    self.picking = None;
                    if let Ok(Some(path)) = answer {
                        self.put(fields, i, path);
                    }
                }
            }
        }
        if let Some((i, rx)) = &self.reading {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(50)),
                answer => {
                    let i = *i;
                    self.reading = None;
                    match answer {
                        Ok(Some(text)) => {
                            if let Some(v) = self.values.get_mut(i) {
                                *v = vec![vec![text]];
                            }
                            self.saved = None;
                        }
                        _ => self.unread = true,
                    }
                }
            }
        }
    }
    /// Puts a chosen or dropped file in a field: the path, or the text in it.
    fn put(&mut self, fields: &[Field], i: usize, path: PathBuf) {
        self.unread = false;
        self.saved = None;
        if i >= self.values.len() {
            return;
        }
        if matches!(fields[i].kind, Kind::File(_)) {
            self.values[i] = vec![vec![path.display().to_string()]];
            self.forget();
            return;
        }
        let (tx, rx) = channel();
        thread::spawn(move || {
            let small = std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= 8_000_000);
            let text = small.then(|| std::fs::read(&path).ok()).flatten().and_then(|b| crate::data_edit::decode(&b));
            let _ = tx.send(text);
        });
        self.reading = Some((i, rx));
    }

    /// `tool` is the menu tool that is open, it limits the list of actions.
    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path, engine: &Engine<A>, tool: &str) {
        let t = |cs: &'static str, text: &'static str| tr(en, cs, text);
        // The menu tool may hold actions of more modules, then its list is above.
        let here = || engine.items.iter().filter(move |i| tool.is_empty() || i.tool == tool);
        if !self.ready || !here().any(|i| i.action == self.action) {
            let Some(first) = here().next() else { return };
            self.open(engine.items, first.action);
        }
        let Some(item) = here().find(|i| i.action == self.action) else { return };
        self.collect(ui.ctx(), en, item.fields);
        if std::mem::take(&mut self.fresh) {
            for (field, value) in item.fields.iter().zip(&mut self.values) {
                let dated = |k: usize| matches!(field.kind, Kind::Date(_)) || matches!(field.kind, Kind::Rows(c) if c[k].starts_with('@'));
                for row in value {
                    for (k, cell) in row.iter_mut().enumerate() {
                        if let Some(d) = day(cell).filter(|_| dated(k)) {
                            *cell = written(d, en);
                        }
                    }
                }
            }
        }

        if !tool.is_empty() && here().nth(1).is_some() {
            if let Some(action) = self.actions(ui, en, item, here()) {
                self.open(engine.items, action);
                ui.ctx().request_repaint();
                return;
            }
            ui.add_space(10.);
        }
        let dropped = ui.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()));
        if let Some(path) = dropped.filter(|_| !self.active()) {
            let target = item.fields.iter().position(|f| matches!(f.kind, Kind::File(_))).or_else(|| item.fields.iter().position(|f| matches!(f.kind, Kind::Text(_))));
            if let Some(i) = target {
                self.put(item.fields, i, path);
            }
        }
        let mut wrong = false;
        for i in 0..item.fields.len() {
            let trouble = problem(item, &item.fields[i], &self.values[i]);
            wrong |= trouble.is_some();
            self.field(ui, en, i, &item.fields[i], trouble);
        }
        if self.unread {
            ui.colored_label(RED, t("Soubor nejde přečíst nebo má přes 8 MB.", "The file cannot be read or is over 8 MB."));
        }
        if !item.note.is_empty() {
            ui.add_space(2.);
            ui.colored_label(MUTED, say(en, item.note));
        }

        if item.when == When::Own {
            return;
        }
        let plan = Input { action: item.action, text: join(item, &self.values) };
        let working = self.job.is_some();
        let second = chrono::Utc::now().timestamp();
        let due = item.when == When::Second && self.second != second;
        let stale = self.asked.as_ref().is_none_or(|(text, lang)| *text != plan.text || *lang != en);
        if stale && !working {
            self.saved = None;
            if matches!(item.when, When::Button(_)) || wrong {
                self.result = None;
                self.asked = None;
            }
        }
        if !wrong && !working && !matches!(item.when, When::Button(_)) && (stale || due) {
            self.second = second;
            self.begin(engine, plan.clone(), en, None);
            ui.ctx().request_repaint();
        }
        if item.when == When::Second {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        ui.add_space(8.);
        if let When::Button(label) | When::Again(label) = item.when {
            if button(ui, say(en, label), accent, !wrong && !working) {
                self.begin(engine, plan.clone(), en, None);
            }
            ui.add_space(8.);
        }
        let slow = matches!(item.when, When::Button(_)) || self.job.as_ref().is_some_and(|j| j.saving);
        if working && slow {
            ui.horizontal(|ui| {
                ui.spinner();
                if ui.button(t("Zrušit", "Cancel")).clicked()
                    && let Some(job) = &self.job
                {
                    job.cancel.store(true, Ordering::Relaxed);
                }
            });
            return;
        }
        if wrong {
            return;
        }
        (engine.draw)(ui, &plan, en);
        match &self.result {
            Some(Ok(text)) => {
                let text = text.clone();
                let mut copy = false;
                let mut save = false;
                ui.horizontal(|ui| {
                    if item.look != Look::Picture {
                        copy = ui.button(t("Kopírovat výsledek", "Copy result")).clicked();
                    }
                    if engine.save.is_some() && !item.saves.is_empty() {
                        save = ui.button(say(en, item.saves)).clicked();
                    }
                });
                if copy {
                    ui.ctx().copy_text(text.clone());
                }
                if save {
                    self.begin(engine, plan, en, Some((output, text.clone())));
                }
                self.saved_files(ui, en, accent);
                ui.add_space(6.);
                if item.look != Look::Picture {
                    let money = item.tool == "finance" || matches!(item.look, Look::Answer(_, "Kč|"));
                    let text = if money { thousands(&text, en) } else { text };
                    show(ui, en, accent, item.look, &text);
                }
            }
            Some(Err(why)) => {
                ui.colored_label(RED, why);
            }
            None => {}
        }
    }

    fn saved_files(&self, ui: &mut Ui, en: bool, accent: Color32) {
        match &self.saved {
            Some(Ok(paths)) => {
                ui.colored_label(accent, tr(en, "Hotovo · kliknutím zobrazíš ve složce", "Done · click to show in folder"));
                for path in paths.lines().take(8) {
                    let path = Path::new(path);
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    if ui.button(format!("✓  {name}")).clicked() {
                        let _ = crate::system::explore(path, true);
                    }
                }
                let more = paths.lines().count().saturating_sub(8);
                if more > 0 {
                    ui.colored_label(MUTED, format!("+ {more}"));
                }
            }
            Some(Err(why)) => {
                ui.colored_label(RED, why);
            }
            None => {}
        }
    }

    /// The list of actions with a search above them.
    fn actions<'a>(&mut self, ui: &mut Ui, en: bool, item: &Item<A>, items: impl Iterator<Item = &'a Item<A>>) -> Option<A> {
        let mut chosen = None;
        ui.horizontal(|ui| {
            title(ui, tr(en, "Co chceš udělat", "What to do"));
            ComboBox::from_id_salt("form-action").width(330.).height(440.).selected_text(say(en, item.name)).show_ui(ui, |ui| {
                let search = ui.add(TextEdit::singleline(&mut self.filter).hint_text(hint(tr(en, "Hledat", "Search"))).margin(EDGE).char_limit(64));
                if !self.shown {
                    search.request_focus();
                    self.shown = true;
                }
                let mut group = "";
                for i in items.filter(|i| matches(en, i, &self.filter)) {
                    if i.group != group {
                        group = i.group;
                        ui.add_space(4.);
                        ui.label(RichText::new(say(en, group)).size(12.).color(MUTED));
                    }
                    if ui.selectable_label(i.action == item.action, say(en, i.name)).clicked() {
                        chosen = Some(i.action);
                        ui.close_menu();
                    }
                }
            });
        });
        if !ui.memory(|m| m.any_popup_open()) {
            self.shown = false;
            self.filter.clear();
        }
        chosen
    }

    fn field(&mut self, ui: &mut Ui, en: bool, i: usize, field: &Field, trouble: Option<&'static str>) {
        let t = |cs: &'static str, text: &'static str| tr(en, cs, text);
        let (label, unit) = (say(en, field.label), say(en, field.unit));
        let id = ui.id().with(("field", i));
        match field.kind {
            Kind::Text(lines) => {
                ui.horizontal(|ui| {
                    ui.label(label);
                    if lines > 3 && ui.small_button(t("Otevřít soubor", "Open a file")).clicked() && self.picking.is_none() {
                        self.picking = Some((i, choose(None)));
                    }
                    if lines > 3 && !one(&self.values[i]).is_empty() && ui.small_button(t("Vyčistit", "Clear")).clicked() {
                        self.values[i] = vec![vec![String::new()]];
                    }
                    if self.reading.is_some() {
                        ui.spinner();
                    }
                    trouble_mark(ui, en, trouble);
                });
                let value = cell(&mut self.values[i]);
                if value.len() > EDITABLE {
                    let start: String = value.lines().take(4).map(|l| l.chars().take(120).collect::<String>() + "\n").collect();
                    ui.colored_label(MUTED, format!("{} kB", value.len() / 1000));
                    ui.monospace(start + "…");
                } else {
                    // A tall text scrolls in its own place.
                    ScrollArea::vertical().id_salt(id).max_height(260.).show(ui, |ui| {
                        let edit = TextEdit::multiline(value).id(id).font(FontId::monospace(13.5)).margin(EDGE).desired_rows(lines).desired_width(f32::INFINITY);
                        ui.add(edit);
                    });
                }
                ui.add_space(6.);
            }
            Kind::Rows(columns) => {
                ui.horizontal(|ui| {
                    ui.label(label);
                    trouble_mark(ui, en, trouble);
                });
                table(ui, en, id, columns, &mut self.values[i]);
                ui.add_space(6.);
            }
            Kind::List => {
                ui.horizontal_top(|ui| {
                    title(ui, label);
                    ui.horizontal_wrapped(|ui| {
                    let mut gone = None;
                    let many = self.values[i].len() > 1;
                    for (n, row) in self.values[i].iter_mut().enumerate() {
                        let value = &mut row[0];
                        // The cross stays with its value when the row breaks.
                        ui.allocate_ui_with_layout(vec2(if many { 128. } else { 92. }, 30.), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 3.;
                            ui.add(TextEdit::singleline(value).id(id.with(n)).margin(EDGE).desired_width(74.));
                            if many && ui.small_button("×").on_hover_text(t("Odebrat", "Remove")).clicked() {
                                gone = Some(n);
                            }
                        });
                    }
                    if let Some(n) = gone {
                        self.values[i].remove(n);
                    }
                    if self.values[i].len() < 200 && ui.button(t("+ Přidat", "+ Add")).clicked() {
                        self.values[i].push(vec![String::new()]);
                    }
                    if !unit.is_empty() {
                        ui.colored_label(MUTED, unit);
                    }
                    trouble_mark(ui, en, trouble);
                    });
                });
            }
            Kind::File(types) => {
                ui.horizontal(|ui| {
                    title(ui, label);
                    if ui.button(t("Vybrat soubor", "Choose a file")).clicked() && self.picking.is_none() {
                        self.picking = Some((i, choose(Some(types))));
                    }
                    let path = one(&self.values[i]);
                    if path.is_empty() {
                        ui.colored_label(MUTED, t("nebo ho sem přetáhni", "or drop it here"));
                    } else {
                        let name = Path::new(path).file_name().unwrap_or_default().to_string_lossy().into_owned();
                        ui.add(egui::Label::new(RichText::new(name).strong()).truncate()).on_hover_text(path);
                    }
                });
            }
            Kind::Choice(options) if options.len() <= 5 => {
                ui.horizontal_wrapped(|ui| {
                    title(ui, label);
                    let value = cell(&mut self.values[i]);
                    for (key, name) in options {
                        if ui.selectable_label(value == key, say(en, name)).clicked() {
                            *value = (*key).into();
                        }
                    }
                });
            }
            Kind::Choice(options) => {
                ui.horizontal(|ui| {
                    title(ui, label);
                    let value = cell(&mut self.values[i]);
                    let name = options.iter().find(|o| o.0 == value).map_or("", |o| say(en, o.1));
                    ComboBox::from_id_salt(id).width(230.).height(320.).selected_text(name).show_ui(ui, |ui| {
                        for (key, name) in options {
                            ui.selectable_value(value, (*key).to_owned(), say(en, name));
                        }
                    });
                });
            }
            Kind::Zone => {
                ui.horizontal(|ui| {
                    title(ui, label);
                    zone_box(ui, en, id, cell(&mut self.values[i]), &mut self.zones);
                });
            }
            Kind::Color => {
                ui.horizontal(|ui| {
                    title(ui, label);
                    let value = cell(&mut self.values[i]);
                    let mut shown = hex(value).unwrap_or(Color32::GRAY);
                    if ui.color_edit_button_srgba(&mut shown).changed() {
                        *value = format!("#{:02X}{:02X}{:02X}", shown.r(), shown.g(), shown.b());
                    }
                    ui.add(TextEdit::singleline(value).id(id).margin(EDGE).desired_width(100.));
                    trouble_mark(ui, en, trouble);
                });
            }
            _ => {
                ui.horizontal(|ui| {
                    title(ui, label);
                    let width = match field.kind {
                        Kind::Number => 130.,
                        Kind::Date(_) => 130.,
                        Kind::Time => 80.,
                        _ => (ui.available_width() - 130.).clamp(140., 420.),
                    };
                    let value = cell(&mut self.values[i]);
                    let seen = id.with("seen");
                    let mut open = ui.data(|d| d.get_temp::<bool>(seen).unwrap_or(false));
                    let edit = TextEdit::singleline(value).id(id).margin(EDGE).desired_width(width);
                    ui.add(edit.password(field.kind == Kind::Secret && !open));
                    if field.kind == Kind::Secret && ui.checkbox(&mut open, t("Ukázat", "Show")).changed() {
                        ui.data_mut(|d| d.insert_temp(seen, open));
                    }
                    if let Kind::Date(_) = field.kind {
                        if ui.small_button(t("Dnes", "Today")).clicked() {
                            *value = written(chrono::Local::now().date_naive(), en);
                        }
                        // The weekday shows at a glance that the date is right.
                        if let Some(d) = day(value) {
                            use chrono::Datelike;
                            let days = if en { ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] } else { ["po", "út", "st", "čt", "pá", "so", "ne"] };
                            ui.colored_label(MUTED, days[d.weekday().num_days_from_monday() as usize]);
                        }
                    }
                    if !unit.is_empty() {
                        ui.colored_label(MUTED, unit);
                    }
                    if field.optional && value.is_empty() {
                        ui.colored_label(FAINT, t("nepovinné", "optional"));
                    }
                    trouble_mark(ui, en, trouble);
                });
            }
        }
    }
}

/// Whether the action matches all searched words, without accents.
pub fn matches<A>(en: bool, item: &Item<A>, query: &str) -> bool {
    let plain = |s: &str| crate::text_edit::accents(s).to_lowercase();
    let text = plain(&format!("{} {} {}", say(en, item.name), item.tags, say(en, item.group)));
    plain(query).split_whitespace().all(|w| text.contains(w))
}

fn cell(value: &mut Value) -> &mut String {
    if value.is_empty() {
        value.push(Vec::new());
    }
    if value[0].is_empty() {
        value[0].push(String::new());
    }
    &mut value[0][0]
}

thread_local! {
    static ENGLISH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
/// Sets the language of `tell` for the thread that does the work.
pub(crate) fn speak(en: bool) {
    ENGLISH.set(en);
}
/// Messages from deep inside, where nothing carries the language.
pub(crate) fn tell(cs: &'static str, en: &'static str) -> &'static str {
    if ENGLISH.get() { en } else { cs }
}
/// The same with values: Czech, English and the values.
macro_rules! told {
    ($cs:literal, $en:literal $($rest:tt)*) => {
        if crate::form::tell("", "e") == "e" { format!($en $($rest)*) } else { format!($cs $($rest)*) }
    };
}
pub(crate) use told;


/// The label in front of a field, all of them end at the same place.
pub fn title(ui: &mut Ui, text: &str) {
    let width = LABEL.min(ui.max_rect().width() * 0.34);
    ui.allocate_ui_with_layout(vec2(width, 30.), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_width(width);
        ui.add(egui::Label::new(text).wrap());
    });
}
/// A hint has to look different from a filled in value.
pub fn hint(text: &str) -> RichText {
    RichText::new(text).color(FAINT)
}
fn trouble_mark(ui: &mut Ui, en: bool, trouble: Option<&'static str>) {
    if let Some(why) = trouble {
        ui.label(RichText::new(say(en, why)).size(13.).color(RED));
    }
}
pub fn button(ui: &mut Ui, label: &str, accent: Color32, enabled: bool) -> bool {
    let text = RichText::new(label).color(Color32::from_rgb(12, 12, 14)).strong();
    ui.add_enabled(enabled, egui::Button::new(text).fill(accent).min_size(vec2(120., 32.))).clicked()
}

fn choose(types: Option<&'static [&'static str]>) -> Receiver<Option<PathBuf>> {
    let (tx, rx) = channel();
    thread::spawn(move || {
        let mut dialog = rfd::FileDialog::new();
        if let Some(types) = types.filter(|t| !t.is_empty()) {
            // The Linux dialog tells capitals apart.
            let all: Vec<String> = types.iter().flat_map(|t| [t.to_string(), t.to_uppercase()]).collect();
            dialog = dialog.add_filter(types.join(", ").to_uppercase(), &all);
        }
        let _ = tx.send(dialog.pick_file());
    });
    rx
}

/// Cells to fill in, with buttons that add and remove a row.
pub fn table(ui: &mut Ui, en: bool, id: egui::Id, columns: &[&'static str], rows: &mut Value) {
    let full = ui.available_width() - 34.;
    let gap = ui.spacing().item_spacing.x;
    let weight = |c: &str| if c.starts_with(['#', '@']) { 1. } else { 2.2 };
    let total: f32 = columns.iter().map(|c| weight(c)).sum();
    let wide = |c: &str| ((full - gap * columns.len() as f32) * weight(c) / total).max(56.);
    ui.horizontal(|ui| {
        for c in columns {
            let name = RichText::new(say(en, c.trim_start_matches(['#', '@']))).size(12.5).color(MUTED);
            ui.allocate_ui(vec2(wide(c), 18.), |ui| {
                ui.set_min_width(wide(c));
                ui.add(egui::Label::new(name).truncate());
            });
        }
    });
    let mut gone = None;
    let many = rows.len() > 1;
    for (n, row) in rows.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            for (k, c) in columns.iter().enumerate() {
                let bad = c.starts_with('#') && !row[k].trim().is_empty() && number(&row[k]).is_none();
                let mut edit = TextEdit::singleline(&mut row[k]).id(id.with((n, k))).margin(EDGE);
                if bad {
                    edit = edit.text_color(RED);
                }
                ui.add_sized(vec2(wide(c), 30.), edit);
            }
            if many && ui.small_button("×").on_hover_text(tr(en, "Odebrat řádek", "Remove the row")).clicked() {
                gone = Some(n);
            }
        });
    }
    if let Some(n) = gone {
        rows.remove(n);
    }
    if rows.len() < 200 && ui.button(tr(en, "+ Přidat řádek", "+ Add a row")).clicked() {
        rows.push(vec![String::new(); columns.len()]);
    }
}

fn zone_box(ui: &mut Ui, en: bool, id: egui::Id, value: &mut String, filter: &mut String) {
    ComboBox::from_id_salt(id).width(260.).height(320.).selected_text(value.replace('_', " ")).show_ui(ui, |ui| {
        ui.add(TextEdit::singleline(filter).hint_text(hint(tr(en, "Hledat město", "Search a city"))).margin(EDGE).char_limit(40));
        let key = filter.trim().replace(' ', "_").to_lowercase();
        let found = chrono_tz::TZ_VARIANTS.iter().map(|z| z.name()).filter(|n| n.contains('/') || *n == "UTC").filter(|n| n.to_lowercase().contains(&key));
        for name in found.take(80) {
            if ui.selectable_label(value == name, name.replace('_', " ")).clicked() {
                *value = name.into();
                filter.clear();
                ui.close_menu();
            }
        }
    });
}

/// The frame around a result.
pub fn board<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(Color32::from_rgb(12, 12, 14))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(44, 44, 50)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// `1234567,50` becomes `1 234 567,50`. Shorter numbers and other text stay.
pub fn thousands(text: &str, en: bool) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    let mut digits = String::new();
    let mut part = false;
    let flush = |digits: &mut String, part: bool, out: &mut String| {
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && !part && digits.len() > 4 && (digits.len() - i) % 3 == 0 {
                out.push(if en { ',' } else { '\u{a0}' });
            }
            out.push(c);
        }
        digits.clear();
    };
    for c in text.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        let had = !digits.is_empty();
        flush(&mut digits, part, &mut out);
        part = had && !part && c == if en { '.' } else { ',' };
        out.push(c);
    }
    flush(&mut digits, part, &mut out);
    out
}

fn show(ui: &mut Ui, en: bool, accent: Color32, look: Look, text: &str) {
    board(ui, |ui| match look {
        Look::Answer(caption, unit) => {
            let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
            if !caption.is_empty() {
                ui.colored_label(MUTED, say(en, caption));
            }
            let size = if first.chars().count() > 34 { 18. } else { 27. };
            let unit = say(en, unit);
            let shown = if unit.is_empty() { first.to_owned() } else { format!("{first} {unit}") };
            ui.add(egui::Label::new(RichText::new(shown).size(size).strong().color(accent)).wrap());
            if !rest.is_empty() {
                ui.add_space(6.);
                grid(ui, en, rest);
            }
        }
        Look::Table => grid(ui, en, text),
        Look::Text | Look::Picture => {
            // The joiner of emoji has no picture of its own.
            let part: String = text.chars().take(20_000).filter(|c| *c != '\u{fe0f}').collect();
            ScrollArea::both().id_salt("form-out").auto_shrink([false, true]).max_height(360.).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(&part).monospace().size(13.5)).extend());
            });
            if text.chars().nth(20_000).is_some() {
                ui.colored_label(MUTED, tr(en, "Ukázka začátku. Kopírování a uložení vezme všechno.", "Only the start is shown. Copying and saving take all of it."));
            }
        }
    });
}

/// Lines with the same number of cells become a table, others stay as they are.
fn grid(ui: &mut Ui, en: bool, text: &str) {
    let cells = |l: &str| -> Vec<String> {
        let sep = if l.contains("  ") { "  " } else { ";" };
        l.split(sep).map(|c| c.trim().to_owned()).filter(|c| sep == ";" || !c.is_empty()).collect()
    };
    let lines: Vec<&str> = text.lines().collect();
    let shown = &lines[..lines.len().min(400)];
    ScrollArea::both().id_salt("form-grid").auto_shrink([false, true]).max_height(360.).show(ui, |ui| {
        let mut at = 0;
        while at < shown.len() {
            let n = cells(shown[at]).len();
            let same = if n < 2 { 1 } else { shown[at..].iter().take_while(|l| cells(l).len() == n).count() };
            if same < 2 {
                ui.label(shown[at]);
                at += 1;
                continue;
            }
            egui::Grid::new(("rows", at)).striped(true).num_columns(n).spacing(vec2(22., 5.)).show(ui, |ui| {
                for (k, l) in shown[at..at + same].iter().enumerate() {
                    for c in cells(l) {
                        let text = RichText::new(c);
                        ui.label(if k == 0 { text.color(MUTED) } else { text });
                    }
                    ui.end_row();
                }
            });
            at += same;
        }
    });
    if lines.len() > shown.len() {
        ui.colored_label(MUTED, format!("+ {} {}", lines.len() - shown.len(), tr(en, "řádků", "rows")));
    }
}

/// A colour as a sample to click and its code to type.
pub(crate) fn swatch(ui: &mut Ui, value: &mut String) {
    let mut color = hex(value).map_or([128; 3], |c| [c.r(), c.g(), c.b()]);
    if ui.color_edit_button_srgb(&mut color).changed() {
        *value = format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2]);
    }
    ui.add(egui::TextEdit::singleline(value).margin(egui::Margin::symmetric(8, 6)).desired_width(72.));
}


/// Shows the picture that will be saved. It is drawn again only when `key` changes.
pub fn picture(ui: &mut Ui, key: impl std::hash::Hash, svg: impl FnOnce() -> Option<String>) {
    use std::hash::{DefaultHasher, Hasher};
    let mut hash = DefaultHasher::new();
    key.hash(&mut hash);
    let hash = hash.finish();
    let id = egui::Id::new("form-picture");
    type Kept = (u64, Option<egui::TextureHandle>);
    let kept = ui.data(|d| d.get_temp::<Kept>(id)).filter(|k| k.0 == hash);
    let texture = kept.map(|k| k.1).unwrap_or_else(|| {
        let made = svg().and_then(|s| {
            let tree = resvg::usvg::Tree::from_data(s.as_bytes(), &Default::default()).ok()?;
            let size = tree.size().to_int_size();
            let mut map = resvg::tiny_skia::Pixmap::new(size.width(), size.height())?;
            resvg::render(&tree, Default::default(), &mut map.as_mut());
            let image = egui::ColorImage::from_rgba_premultiplied([size.width() as usize, size.height() as usize], map.data());
            Some(ui.ctx().load_texture("form-picture", image, egui::TextureOptions::LINEAR))
        });
        ui.data_mut(|d| d.insert_temp::<Kept>(id, (hash, made.clone())));
        made
    });
    if let Some(texture) = texture {
        let size = texture.size_vec2();
        // The buttons under the picture stay on the screen.
        let k = (ui.available_width() / size.x).min(330. / size.y).min(1.);
        ui.add(egui::Image::new((texture.id(), size * k)).corner_radius(8));
        ui.add_space(6.);
    }
}

/// Every action with the input that its starting values make.
#[cfg(test)]
pub fn examples<A: Copy>(items: &[Item<A>]) -> Vec<(A, String)> {
    items.iter().map(|i| (i.action, i.example())).collect()
}

/// Draws all screens in both languages, waits for the results and fails on an error.
#[cfg(test)]
pub fn check<A: Copy + PartialEq + Send + std::fmt::Debug + 'static>(engine: &Engine<A>, by_hand: &[A]) {
    let ctx = egui::Context::default();
    let dir = tempfile::tempdir().unwrap();
    for en in [false, true] {
        for item in engine.items {
            assert!(item.name.contains('|') || item.name.is_ascii() || !item.name.contains(' '), "{:?} needs both languages", item.action);
            for f in item.fields {
                assert!(problem(item, f, &start(f, true)).is_none() || matches!(f.kind, Kind::File(_)), "{:?} {}", item.action, f.label);
            }
            let mut form = Form::empty(item.action);
            form.open(engine.items, item.action);
            let mut frame = || {
                let out = ctx.run(Default::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| form.ui(ui, en, Color32::GREEN, dir.path(), engine, item.tool));
                });
                assert!(!out.shapes.is_empty());
                (form.job.is_some(), form.result.clone())
            };
            frame();
            let end = std::time::Instant::now() + Duration::from_secs(10);
            loop {
                let (busy, result) = frame();
                if !busy {
                    let live = !matches!(item.when, When::Button(_) | When::Own) && !by_hand.contains(&item.action);
                    assert!(!live || matches!(result, Some(Ok(_))), "{:?} {en}: {result:?}", item.action);
                    break;
                }
                assert!(std::time::Instant::now() < end, "{:?}", item.action);
                thread::sleep(Duration::from_millis(2));
            }
        }
    }
}
#[test]
fn groups_thousands() {
    assert_eq!(thousands("Splátka 21472,86  3995193,80 1100,00", false), "Splátka 21\u{a0}472,86  3\u{a0}995\u{a0}193,80 1100,00");
    assert_eq!(thousands("12345.123456 -100000", true), "12,345.123456 -100,000");
}
#[cfg(test)]
impl<A: Copy> Form<A> {
    fn empty(action: A) -> Self {
        Self { action, values: Vec::new(), ready: false, fresh: false, job: None, asked: None, result: None, saved: None, filter: String::new(), zones: String::new(), shown: false, second: 0, picking: None, reading: None, unread: false }
    }
}
