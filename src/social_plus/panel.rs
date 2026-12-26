use super::*;
use crate::form::{Form, MUTED};
use eframe::egui::{Color32, Ui};

#[derive(Default)]
pub struct Panel {
    form: Form<Action>,
    /// The clipboard had no formatted text.
    empty: bool,
}
impl Panel {
    pub fn active(&self) -> bool {
        self.form.active()
    }
    pub fn open(&mut self, index: usize) {
        self.empty = false;
        self.form.open(ITEMS, ITEMS[index].action);
    }
    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path, tool: &str) {
        if self.form.action == Action::Rich {
            ui.horizontal(|ui| {
                if ui.button(tr(en, "Vložit formátovaný text ze schránky", "Paste formatted text")).clicked() {
                    let html = arboard::Clipboard::new().and_then(|mut c| c.get().html());
                    self.empty = html.is_err();
                    if let Ok(html) = html {
                        self.form.values = vec![vec![vec![html]]];
                    }
                }
                if self.empty {
                    ui.colored_label(MUTED, tr(en, "Ve schránce formátovaný text není.", "There is no formatted text in the clipboard."));
                }
            });
        }
        self.form.ui(ui, en, accent, output, &ENGINE, tool);
    }
}

#[test]
fn every_screen_draws() {
    crate::form::check(&ENGINE, &[Action::Zones]);
}
