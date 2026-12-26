use super::*;
use crate::form::{Form, board};
use eframe::egui::{self, Color32, Ui};

#[derive(Default)]
pub struct Panel {
    form: Form<Action>,
    shown: Option<(String, Result<egui::TextureHandle, String>)>,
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
        if self.form.action != Action::Picture {
            return;
        }
        let text = self.form.input(ITEMS).text;
        if self.shown.as_ref().is_none_or(|s| s.0 != text) {
            let made = code_picture(&text, en).map(|img| {
                let size = [img.width() as usize, img.height() as usize];
                ui.ctx().load_texture("code", egui::ColorImage::from_rgba_unmultiplied(size, &img), egui::TextureOptions::LINEAR)
            });
            self.shown = Some((text, made));
        }
        match &self.shown {
            Some((_, Ok(texture))) => {
                let size = texture.size_vec2();
                let k = (ui.available_width() / size.x).min(0.5);
                board(ui, |ui| ui.add(egui::Image::new((texture.id(), size * k))));
            }
            Some((_, Err(why))) => {
                ui.colored_label(crate::form::RED, why);
            }
            None => {}
        }
    }
}

#[test]
fn every_screen_draws() {
    crate::form::check(&ENGINE, &[]);
}
