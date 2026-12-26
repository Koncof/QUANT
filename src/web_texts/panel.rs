use super::*;
use crate::form::{Form, MUTED, board};
use eframe::egui::{Color32, FontId, Margin, RichText, TextEdit, Ui, text::LayoutJob, TextFormat};
use std::{path::Path, time::Instant};

const SAMPLES: [[&str; 3]; 2] = [
    [
        "Příliš žluťoučký kůň úpěl ďábelské ódy. Řemeslo má zlaté dno.",
        "Na dvoře stála stará lípa a pod ní lavička, kde děda každé ráno četl noviny.",
        "Vlak do Brna odjíždí v 7:42 z třetího nástupiště. Kdo dřív přijde, ten si sedne k oknu.",
    ],
    [
        "The quick brown fox jumps over the lazy dog.",
        "An old lime tree stood in the yard, and grandpa read his paper under it every morning.",
        "The train to Brno leaves at 7:42 from platform three. Come early for a window seat.",
    ],
];

#[derive(Default)]
pub struct Panel {
    form: Form<Action>,
    sample: usize,
    started: Option<Instant>,
    typed: String,
    result: String,
}
impl Panel {
    pub fn active(&self) -> bool {
        self.form.active()
    }
    pub fn open(&mut self, index: usize) {
        self.form.open(ITEMS, ITEMS[index].action);
    }

    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path, tool: &str) {
        self.form.ui(ui, en, accent, output, &ENGINE, tool);
        if self.form.action == Action::Typing {
            self.typing(ui, en, accent);
        }
    }

    fn typing(&mut self, ui: &mut Ui, en: bool, accent: Color32) {
        let t = |cs: &'static str, e: &'static str| tr(en, cs, e);
        let target = SAMPLES[en as usize][self.sample % 3];
        // Typed letters turn green, wrong ones red.
        let mut job = LayoutJob::default();
        job.wrap.max_width = ui.available_width() - 30.;
        let typed: Vec<char> = self.typed.chars().collect();
        for (i, c) in target.chars().enumerate() {
            let color = match typed.get(i) {
                None => Color32::from_rgb(205, 205, 212),
                Some(x) if *x == c => accent,
                Some(_) => crate::form::RED,
            };
            job.append(&c.to_string(), 0., TextFormat { font_id: FontId::proportional(20.), color, ..Default::default() });
        }
        board(ui, |ui| ui.label(job));
        ui.add_space(8.);
        let done = typed.len() >= target.chars().count();
        let edit = TextEdit::singleline(&mut self.typed).margin(Margin::symmetric(9, 6)).desired_width(f32::INFINITY).hint_text(crate::form::hint(t("Opiš text nahoře", "Type the text above")));
        if ui.add_enabled(!done, edit).changed() {
            let start = self.started.get_or_insert_with(Instant::now);
            self.result = writing::speed(target, &self.typed, start.elapsed().as_secs_f64().max(1.), en).unwrap_or_default();
        }
        ui.add_space(6.);
        if !self.result.is_empty() {
            ui.label(RichText::new(&self.result).size(22.).strong().color(accent));
        }
        ui.horizontal_wrapped(|ui| {
            let next = ui.button(t("Jiný text", "Another text")).clicked();
            if ui.button(t("Znovu", "Again")).clicked() || next {
                self.sample += next as usize;
                self.started = None;
                self.typed.clear();
                self.result.clear();
            }
            ui.colored_label(MUTED, t("Čas běží od prvního písmene. WPM jsou slova po pěti znacích za minutu.", "The clock starts with the first letter. WPM counts five characters as a word."));
        });
    }
}

#[test]
fn every_screen_draws() {
    crate::form::check(&ENGINE, &[]);
}
