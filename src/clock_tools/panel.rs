use super::*;
use chrono::{Local, NaiveDate};
use crate::form::Form;
use eframe::egui::{self, Color32, RichText, Ui};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

struct Session {
    config: [u64; 3],
    end: Instant,
    rest: bool,
    cycles: u32,
}
impl Session {
    fn advance(&mut self, now: Instant) -> u64 {
        let mut completed = 0;
        for _ in 0..1440 {
            if self.end > now {
                break;
            }
            if !self.rest {
                completed += self.config[0];
                self.cycles += 1;
            }
            self.rest = !self.rest;
            let index = if !self.rest {
                0
            } else if self.cycles % 4 == 0 {
                2
            } else {
                1
            };
            self.end += Duration::from_secs(self.config[index] * 60);
        }
        completed
    }
}

#[derive(Default)]
pub struct Panel {
    form: Form<Action>,
    session: Option<Session>,
    day: Option<NaiveDate>,
    minutes: u64,
    reading: Option<Receiver<Option<Plan>>>,
    problem: bool,
}
impl Panel {
    pub fn active(&self) -> bool {
        self.form.active() || self.reading.is_some() || self.session.is_some()
    }
    pub fn open(&mut self, index: usize) {
        self.form.open(ITEMS, ITEMS[index].action);
    }

    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path, tool: &str) {
        let t = |cs: &'static str, e: &'static str| tr(en, cs, e);
        if plans::is_project(self.form.action) {
            self.plans(ui, en);
        }
        self.form.ui(ui, en, accent, output, &ENGINE, tool);
        if plans::is_project(self.form.action) {
            ui.add_space(4.);
            ui.horizontal(|ui| {
                if ui.button(t("Otevřít uložený plán", "Open a saved plan")).clicked() && self.reading.is_none() {
                    let (tx, rx) = mpsc::channel();
                    std::thread::spawn(move || {
                        let path = rfd::FileDialog::new().add_filter("QUANT", &["quantplan"]).pick_file();
                        // Closing the dialog is not a problem to report.
                        if let Some(path) = path {
                            let _ = tx.send(plans::read(&path));
                        }
                    });
                    self.reading = Some(rx);
                }
                ui.colored_label(crate::form::MUTED, t("Ukládá se jako obrázek PNG, SVG a plán k dalším úpravám.", "Saves as a PNG, an SVG and a plan for later editing."));
            });
            if self.problem {
                ui.colored_label(crate::form::RED, t("Plán nejde otevřít.", "Cannot open the plan."));
            }
        }
        if self.form.action == Action::Pomodoro {
            self.pomodoro(ui, en, accent);
        }
    }

    /// Takes over a saved plan that was chosen or dropped.
    fn plans(&mut self, ui: &mut Ui, _: bool) {
        let ours = |f: &egui::DroppedFile| f.path.clone().filter(|p| p.extension().is_some_and(|e| e == "quantplan"));
        if let Some(path) = ui.input(|i| i.raw.dropped_files.first().and_then(ours)) {
            ui.input_mut(|i| i.raw.dropped_files.clear());
            let (tx, rx) = mpsc::channel();
            self.reading = Some(rx);
            std::thread::spawn(move || tx.send(plans::read(&path)));
        }
        let Some(rx) = &self.reading else { return };
        match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => ui.ctx().request_repaint_after(Duration::from_millis(100)),
            Ok(Some(plan)) => {
                self.form.open(ITEMS, plan.action);
                self.form.values = if plan.action == Action::Gantt {
                    vec![plan.text.lines().map(|l| l.split(';').map(str::to_owned).collect()).collect()]
                } else {
                    plan.text.split('\n').map(|c| vec![vec![c.replace("\\n", "\n")]]).collect()
                };
                self.problem = false;
                self.reading = None;
            }
            answer => {
                self.problem = answer.is_ok();
                self.reading = None;
            }
        }
    }

    fn pomodoro(&mut self, ui: &mut Ui, en: bool, accent: Color32) {
        let t = |cs: &'static str, e: &'static str| tr(en, cs, e);
        let today = Local::now().date_naive();
        if self.day != Some(today) {
            self.minutes = 0;
            self.day = Some(today)
        }
        let config = zones::config(&self.form.input(ITEMS).text);
        ui.add_space(8.);
        crate::form::board(ui, |ui| {
            ui.vertical_centered(|ui| {
                let (name, left) = match self.session.as_mut() {
                    Some(session) => {
                        let now = Instant::now();
                        self.minutes += session.advance(now);
                        ui.ctx().request_repaint_after(Duration::from_millis(250));
                        let left = session.end.saturating_duration_since(now).as_secs_f64().ceil() as i64;
                        (if session.rest { t("Pauza", "Break") } else { t("Práce", "Focus") }, left)
                    }
                    None => (t("Připraveno", "Ready"), config.map_or(0, |c| c[0] as i64 * 60)),
                };
                ui.colored_label(crate::form::MUTED, name);
                let clock = if left >= 3600 { zones::duration(left) } else { format!("{:02}:{:02}", left / 60, left % 60) };
                ui.label(RichText::new(clock).size(52.).strong().color(accent));
                if self.session.is_some() {
                    if crate::form::button(ui, t("Zastavit", "Stop"), accent, true) {
                        self.session = None;
                    }
                } else if crate::form::button(ui, t("Spustit", "Start"), accent, config.is_some())
                    && let Some(config) = config
                {
                    self.session = Some(Session { config, end: Instant::now() + Duration::from_secs(config[0] * 60), rest: false, cycles: 0 });
                }
                ui.add_space(4.);
                ui.colored_label(crate::form::MUTED, format!("{} {} min", t("Dnes odpracováno", "Focused today"), self.minutes));
                if config.is_none() {
                    ui.colored_label(crate::form::RED, t("Každá doba má mít 1 až 180 minut.", "Each time takes 1 to 180 minutes."));
                }
            });
        });
    }
}

#[test]
fn every_screen_draws() {
    crate::form::check(&ENGINE, &[]);
    let ctx = egui::Context::default();
    for en in [false, true] {
        for (index, item) in ITEMS.iter().enumerate() {
            let mut panel = Panel::default();
            panel.open(index);
            for _ in 0..3 {
                let _ = ctx.run(Default::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| panel.ui(ui, en, Color32::GREEN, Path::new("/nowhere"), item.tool));
                });
            }
        }
    }
}
#[test]
fn work_and_breaks() {
    let now = Instant::now();
    let mut timer = Session {
        config: [25, 5, 15],
        end: now + Duration::from_secs(1500),
        cycles: 0,
        rest: false,
    };
    assert_eq!(timer.advance(now + Duration::from_secs(115 * 60)), 100);
    assert!(timer.rest);
    assert_eq!(timer.end, now + Duration::from_secs(130 * 60));
}
