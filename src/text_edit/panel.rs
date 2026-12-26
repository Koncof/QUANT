//! The screen of the text tools, the same in both apps.
use super::{Action, Cipher, LIMIT, Name, Plan, Style, What, apply};
use crate::engine;
use eframe::egui::{Color32, ComboBox, DragValue, FontId, Label, Margin, RichText, ScrollArea, TextEdit, Ui};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const RED: Color32 = Color32::from_rgb(255, 116, 126);
const MUTED: Color32 = Color32::from_rgb(182, 182, 191);
/// The whole result is copied and saved, but drawing more would be slow.
const SHOWN: usize = 40_000;

type Group = (&'static str, &'static str, &'static [(Action, &'static str, &'static str)]);
const GROUPS: &[Group] = &[
    ("Hledání", "Search", &[
        (Action::Replace, "Najít a nahradit", "Find and replace"),
        (Action::Extract, "Vytáhnout z textu", "Extract from text"),
        (Action::Compare, "Porovnat dva texty", "Compare two texts"),
        (Action::Stats, "Rozbor textu", "Text statistics"),
        (Action::Repeats, "Opakovaná slova", "Repeated words"),
        (Action::Frequency, "Četnost písmen", "Letter frequency"),
    ]),
    ("Čištění", "Cleaning", &[
        (Action::Clean, "Přebytečné mezery a řádky", "Extra spaces and lines"),
        (Action::Accents, "Odstranit háčky a čárky", "Remove accents"),
        (Action::Html, "Text z HTML", "Text from HTML"),
        (Action::Quotes, "Rovné uvozovky a pomlčky", "Straight quotes and dashes"),
    ]),
    ("Řádky", "Lines", &[
        (Action::Number, "Očíslovat řádky", "Number the lines"),
        (Action::Unnumber, "Odstranit čísla řádků", "Remove the numbering"),
        (Action::Reverse, "Obrátit pořadí řádků", "Reverse the lines"),
        (Action::Shuffle, "Zamíchat řádky", "Shuffle the lines"),
        (Action::Around, "Přidat text k řádkům", "Add text to lines"),
        (Action::Join, "Spojit řádky", "Join the lines"),
        (Action::Wrap, "Zalomit na šířku", "Wrap to a width"),
        (Action::Mirror, "Text pozpátku", "Text backwards"),
        (Action::Repeat, "Zopakovat text", "Repeat the text"),
    ]),
    ("Názvy a kódy", "Names and codes", &[
        (Action::Names, "Zápis názvů (camelCase…)", "Naming style (camelCase…)"),
        (Action::Slug, "Text do adresy webu", "Text for a web address"),
        (Action::Morse, "Text do morseovky", "Text to Morse code"),
        (Action::FromMorse, "Morseovka na text", "Morse code to text"),
        (Action::Rot13, "Šifra ROT13", "ROT13 cipher"),
        (Action::Cipher, "Zašifrovat (Caesar, Vigenère)", "Encipher (Caesar, Vigenère)"),
        (Action::Decipher, "Rozluštit šifru", "Decipher"),
        (Action::Braille, "Text do Braillova písma", "Text to Braille"),
        (Action::FromBraille, "Braillovo písmo na text", "Braille to text"),
        (Action::Spell, "Hláskovací abeceda", "Spelling alphabet"),
        (Action::Lorem, "Výplňový text Lorem ipsum", "Lorem ipsum"),
    ]),
    ("Ozdobné písmo", "Decorated letters", &[
        (Action::Style, "Tučné, psací a další", "Bold, script and more"),
        (Action::Plain, "Zpět na obyčejný text", "Back to common letters"),
    ]),
];

pub struct Panel {
    plan: Plan,
    /// The plan that `out` belongs to.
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

fn load(path: &Path) -> Option<String> {
    let size = fs::metadata(path).ok()?.len();
    if size > LIMIT as u64 {
        return None;
    }
    let data = fs::read(path).ok()?;
    (!data.contains(&0)).then(|| String::from_utf8_lossy(&data).trim_start_matches('\u{feff}').to_owned())
}

fn save(text: &str, name: &str, output: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let path = temp.path().join(format!("{name}.txt"));
    fs::write(&path, text).map_err(engine::err)?;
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

    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        let dropped = ui.input(|i| i.raw.dropped_files.iter().find_map(|f| f.path.clone()));
        if let Some(text) = dropped.and_then(|p| load(&p)) {
            self.plan.text = text;
        }
        let all = || GROUPS.iter().flat_map(|g| g.2);
        let title = |a: Action| all().find(|x| x.0 == a).map_or("", |x| t(x.1, x.2));
        ui.horizontal(|ui| {
            ui.label(t("Akce", "Action"));
            let list = ComboBox::from_id_salt("text-action").width(280.).height(420.);
            list.selected_text(title(self.plan.action)).show_ui(ui, |ui| {
                for (cs, text, actions) in GROUPS {
                    ui.label(RichText::new(t(cs, text)).size(12.).color(MUTED));
                    for (action, cs, text) in *actions {
                        ui.selectable_value(&mut self.plan.action, *action, t(cs, text));
                    }
                }
            });
        });
        let action = self.plan.action;
        self.options(ui, en);
        ui.add_space(4.);
        if action != Action::Lorem {
            let hint = match action {
                Action::Compare => t("Původní text", "Original text"),
                Action::FromMorse => "... --- ...",
                _ => t("Vlož text nebo sem přetáhni textový soubor", "Paste text or drop a text file here"),
            };
            edit(ui, "text-in", &mut self.plan.text, hint);
        }
        if action == Action::Compare {
            ui.add_space(4.);
            edit(ui, "text-other", &mut self.plan.other, t("Upravený text", "Changed text"));
        }
        let fresh = matches!(&self.done, Some((plan, lang)) if *plan == self.plan && *lang == en);
        if !fresh {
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
            Ok(out) if out.is_empty() => {
                if action == Action::Extract && !self.plan.text.trim().is_empty() {
                    ui.colored_label(MUTED, t("Nic takového v textu není.", "There is nothing like that in the text."));
                }
                return;
            }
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
            if ui.button(t("Uložit jako TXT", "Save as TXT")).clicked() {
                self.saved = Some(save(out, title(action), output));
            }
            let hint = t("Výsledek se stane vstupem další akce", "The result becomes the input of the next action");
            again = !matches!(action, Action::Compare | Action::Stats | Action::Repeats)
                && ui.button(t("Pokračovat s výsledkem", "Continue with the result")).on_hover_text(hint).clicked();
            if action == Action::Extract {
                ui.colored_label(MUTED, format!("{} {}", t("Nalezeno:", "Found:"), out.lines().count()));
            }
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
        let end = out.char_indices().nth(SHOWN).map_or(out.len(), |(i, _)| i);
        ScrollArea::vertical().id_salt("text-out").max_height(320.).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            if action == Action::Compare {
                for line in out[..end].lines() {
                    let color = match line.as_bytes().first() {
                        Some(b'+') => accent,
                        Some(b'-') => RED,
                        _ => MUTED,
                    };
                    ui.add(Label::new(RichText::new(line).font(FontId::monospace(13.)).color(color)).wrap());
                }
            } else {
                ui.add(Label::new(RichText::new(&out[..end]).font(FontId::monospace(13.))).wrap().selectable(true));
            }
            if end < out.len() {
                ui.colored_label(MUTED, t("Zobrazen je začátek. Kopírování a uložení vezme vše.", "Only the start is shown. Copy and save take everything."));
            }
        });
        if again {
            self.plan.text = out.clone();
        }
    }

    fn options(&mut self, ui: &mut Ui, en: bool) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        let p = &mut self.plan;
        let line = |ui: &mut Ui, label: &str, value: &mut String| {
            ui.label(label);
            ui.add(TextEdit::singleline(value).margin(Margin::symmetric(9, 6)).desired_width(180.));
        };
        ui.horizontal_wrapped(|ui| match p.action {
            Action::Replace => {
                line(ui, t("Najít", "Find"), &mut p.find);
                line(ui, t("Nahradit za", "Replace with"), &mut p.replace);
                ui.end_row();
                ui.checkbox(&mut p.case, t("Rozlišit velikost písmen", "Match case"));
                ui.checkbox(&mut p.words, t("Celá slova", "Whole words"));
                ui.checkbox(&mut p.regex, t("Regulární výraz", "Regular expression"));
            }
            Action::Extract => {
                for (what, cs, text) in [
                    (What::Emails, "E-maily", "Emails"),
                    (What::Links, "Odkazy", "Links"),
                    (What::Phones, "Telefony", "Phone numbers"),
                    (What::Numbers, "Čísla", "Numbers"),
                    (What::Hashtags, "Hashtagy", "Hashtags"),
                    (What::Mentions, "Zmínky @", "Mentions @"),
                ] {
                    ui.selectable_value(&mut p.what, what, t(cs, text));
                }
            }
            Action::Names => {
                for (name, label) in [
                    (Name::Camel, "camelCase"),
                    (Name::Pascal, "PascalCase"),
                    (Name::Snake, "snake_case"),
                    (Name::Kebab, "kebab-case"),
                    (Name::Constant, "CONSTANT_CASE"),
                    (Name::Dot, "dot.case"),
                    (Name::Path, "path/case"),
                    (Name::Sentence, t("Jako ve větě", "Sentence case")),
                ] {
                    ui.selectable_value(&mut p.name, name, label);
                }
            }
            Action::Around => {
                line(ui, t("Před řádek", "Before"), &mut p.before);
                line(ui, t("Za řádek", "After"), &mut p.after);
            }
            Action::Join => line(ui, t("Mezi řádky vložit", "Put between lines"), &mut p.before),
            Action::Wrap => {
                ui.label(t("Znaků na řádek", "Characters per line"));
                ui.add(DragValue::new(&mut p.width).range(1..=1000));
            }
            Action::Number => {
                ui.label(t("Začít od", "Start at"));
                ui.add(DragValue::new(&mut p.start).range(-1_000_000..=1_000_000));
            }
            Action::Lorem => {
                ui.label(t("Odstavců", "Paragraphs"));
                ui.add(DragValue::new(&mut p.count).range(1..=100));
            }
            Action::Repeat => {
                ui.label(t("Kolikrát", "How many times"));
                ui.add(DragValue::new(&mut p.count).range(1..=1000));
                line(ui, t("Mezi vložit", "Put between"), &mut p.before);
            }
            Action::Cipher | Action::Decipher => {
                for (cipher, label) in [(Cipher::Caesar, "Caesar"), (Cipher::Vigenere, "Vigenère"), (Cipher::Atbash, "Atbash")] {
                    ui.selectable_value(&mut p.cipher, cipher, label);
                }
                match p.cipher {
                    Cipher::Caesar => {
                        ui.label(t("Posun", "Shift"));
                        ui.add(DragValue::new(&mut p.shift).range(-25..=25));
                    }
                    Cipher::Vigenere => line(ui, t("Klíč", "Key"), &mut p.key),
                    Cipher::Atbash => {}
                }
                ui.end_row();
                ui.colored_label(MUTED, t("Jen pro zábavu. Tajemství takhle nechráň.", "Just for fun. Don't protect secrets this way."));
            }
            Action::Style => {
                for (style, cs, text) in [
                    (Style::Bold, "Tučné", "Bold"),
                    (Style::Italic, "Kurzíva", "Italic"),
                    (Style::Script, "Psací", "Script"),
                    (Style::Mono, "Strojové", "Typewriter"),
                    (Style::Double, "Dvojité", "Double"),
                    (Style::Circles, "V kroužcích", "Circles"),
                    (Style::Capitals, "Kapitálky", "Small capitals"),
                    (Style::Wide, "Široké", "Wide"),
                    (Style::Struck, "Přeškrtnuté", "Struck"),
                    (Style::Flipped, "Vzhůru nohama", "Upside down"),
                ] {
                    ui.selectable_value(&mut p.style, style, t(cs, text));
                }
                ui.end_row();
                ui.colored_label(MUTED, t("Některé znaky tu nejsou vidět, zkopírují se ale správně.", "Some letters are not visible here, but they are copied correctly."));
            }
            Action::Shuffle => {
                if ui.button(t("Zamíchat znovu", "Shuffle again")).clicked() {
                    p.seed += 1;
                }
            }
            _ => {}
        });
    }
}

fn edit(ui: &mut Ui, id: &str, text: &mut String, hint: &str) {
    ScrollArea::vertical().id_salt(id).max_height(190.).show(ui, |ui| {
        let hint = RichText::new(hint).color(Color32::from_rgb(110, 110, 120));
        let edit = TextEdit::multiline(text).hint_text(hint).margin(Margin::symmetric(9, 7));
        ui.add(edit.desired_rows(6).desired_width(f32::INFINITY));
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
            for text in ["", "Ahoj @jan, a@b.cz\n\n1 2"] {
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
