use super::*;
use crate::form::Form;
use eframe::egui::{Color32, Ui};
use std::path::Path;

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
    }
}

#[test]
fn every_screen_draws() {
    crate::form::check(&ENGINE, &[]);
}
