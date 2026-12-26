use super::*;
use crate::form::{Form, MUTED, board};
use eframe::egui::{self, Color32, RichText, Ui};

#[derive(Default)]
pub struct Panel {
    form: Form<Action>,
    pressed: Vec<String>,
    receipt: super::receipt::Screen,
    speech: super::speech::Screen,
    aloud: super::speech::Screen,
    browser: super::browser::Screen,
    css: super::css::Screen,
}
impl Panel {
    pub fn active(&self) -> bool {
        self.form.active() || self.receipt.active() || self.speech.active() || self.aloud.active() || self.css.active()
    }
    pub fn open(&mut self, index: usize) {
        self.form.open(ITEMS, ITEMS[index].action);
    }
    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path, tool: &str) {
        self.form.ui(ui, en, accent, output, &ENGINE, tool);
        match self.form.action {
            Action::Keys => {}
            Action::Receipt => return self.receipt.ui(ui, en, accent, output),
            Action::Speak => return self.speech.ui(ui, en, accent, output, false),
            Action::SpeakPdf => return self.aloud.ui(ui, en, accent, output, true),
            Action::Browser => return self.browser.ui(ui, en, accent, output),
            Action::Css => return self.css.ui(ui, en, accent, output),
            _ => return,
        }
        for event in ui.input(|i| i.events.clone()) {
            let text = match event {
                egui::Event::Key { key, physical_key, pressed: true, repeat, modifiers } => {
                    let mut names: Vec<&str> = [(modifiers.ctrl, "Ctrl"), (modifiers.alt, "Alt"), (modifiers.shift, "Shift"), (modifiers.mac_cmd, "Cmd")].iter().filter(|m| m.0).map(|m| m.1).collect();
                    names.push(key.name());
                    let place = physical_key.filter(|p| *p != key).map(|p| format!("   {} {}", tr(en, "místo na klávesnici", "place on the keyboard"), p.name())).unwrap_or_default();
                    format!("{}{place}{}", names.join(" + "), if repeat { tr(en, "   držená", "   held") } else { "" })
                }
                egui::Event::Text(s) => format!("{} „{s}“   {}", tr(en, "znak", "character"), s.chars().map(|c| format!("U+{:04X}", c as u32)).collect::<Vec<_>>().join(" ")),
                _ => continue,
            };
            self.pressed.insert(0, text);
            self.pressed.truncate(12);
        }
        board(ui, |ui| match self.pressed.split_first() {
            None => {
                ui.label(RichText::new(tr(en, "Stiskni klávesu nebo zkratku.", "Press a key or a shortcut.")).size(20.).color(MUTED));
            }
            Some((last, older)) => {
                ui.label(RichText::new(last).size(24.).strong().color(accent));
                for line in older {
                    ui.colored_label(MUTED, line);
                }
            }
        });
        ui.colored_label(MUTED, tr(en, "Některé zkratky si vezme systém dřív a sem nedojdou.", "The system takes some shortcuts first and they never get here."));
    }
}

#[test]
fn every_screen_draws() {
    crate::form::check(&ENGINE, &[]);
}
