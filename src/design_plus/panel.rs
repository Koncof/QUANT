use super::*;
use crate::form::Form;
use eframe::egui::{Color32, Sense, Ui, vec2};

#[derive(Default)]
pub struct Panel {
    form: Form<Action>,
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
        // Random colours are known only after the work is done.
        if self.form.action == Action::Random
            && let Some(Ok(text)) = &self.form.result
        {
            let list: Vec<Color32> = text.lines().filter_map(crate::form::hex).collect();
            ui.add_space(8.);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().min(620.), 80.), Sense::hover());
            preview::swatches(&ui.painter_at(r), r, &list);
        }
    }
}

#[test]
fn every_screen_draws() {
    crate::form::check(&ENGINE, &[]);
}
