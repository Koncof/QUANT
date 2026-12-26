//! The screen of the read-only file inspector (`file_inspect`), matching QUANT's panel contract.
use super::{Action, DummyFill, Out, Plan, apply};
use eframe::egui::{
    Color32, ColorImage, ComboBox, DragValue, FontId, Label, RichText, ScrollArea, Slider,
    TextEdit, TextureHandle, TextureOptions, Ui, vec2,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::SeqCst},
        mpsc::{Receiver, TryRecvError, channel},
    },
    thread,
    time::Duration,
};

const RED: Color32 = Color32::from_rgb(255, 116, 126);
const HINT: Color32 = Color32::from_rgb(110, 110, 120);

const ACTIONS: [(Action, &str, &str); 12] = [
    (Action::ExecInspect, "Spustitelné soubory PE / ELF", "PE / ELF executable inspector"),
    (Action::ApkInspect, "Android balíček (APK)", "APK package inspector"),
    (Action::PlistInspect, "Soubor plist (XML / binární)", "plist viewer (XML / binary)"),
    (Action::TorrentInspect, "Torrent (.torrent)", "Torrent file inspector"),
    (Action::SqliteInspect, "Databáze SQLite (jen pro čtení)", "SQLite viewer (read-only)"),
    (Action::FontInspect, "Písmo TTF / OTF s ukázkou češtiny", "TTF / OTF font with Czech preview"),
    (Action::GzipInspect, "Archiv GZIP (hlavička, CRC, náhled)", "GZIP inspector"),
    (Action::TarInspect, "Archiv TAR (obsah)", "TAR archive viewer"),
    (Action::DummyFile, "Vytvořit zkušební soubor", "Generate dummy test file"),
    (Action::StringsExtract, "Řetězce textu v binárním souboru", "Extract strings from binary"),
    (Action::EntropyGraph, "Entropie souboru po částech (graf)", "File entropy graph by chunk"),
    (Action::ParquetInspect, "Tabulka Apache Parquet (schéma + 200 řádků)", "Parquet viewer (schema + 200 rows)"),
];

type Answer = Result<Out, String>;

#[derive(Default)]
pub struct Panel {
    plan: Plan,
    working: Option<Receiver<Answer>>,
    picking: Option<Receiver<Option<PathBuf>>>,
    cancel: Arc<AtomicBool>,
    out: Option<Answer>,
    preview_tex: Option<TextureHandle>,
    last_action: Option<Action>,
}

fn poll<T>(slot: &mut Option<Receiver<T>>) -> Option<T> {
    match slot.as_ref()?.try_recv() {
        Ok(v) => { *slot = None; Some(v) }
        Err(TryRecvError::Disconnected) => { *slot = None; None }
        Err(TryRecvError::Empty) => None,
    }
}

/// Czech and English names of the actions, in the order that `Panel::choose` takes.
pub fn actions() -> Vec<(&'static str, &'static str)> {
    ACTIONS.iter().map(|a| (a.1, a.2)).collect()
}

impl Panel {
    pub fn active(&self) -> bool {
        self.working.is_some() || self.picking.is_some()
    }

    /// Chooses an action by its place in `actions`.
    pub fn choose(&mut self, idx: usize) -> Option<&'static str> {
        let (a, _, en) = *ACTIONS.get(idx)?;
        self.plan.action = a;
        self.last_action = None;
        Some(en)
    }

    fn pick(&mut self) {
        if self.picking.is_some() { return; }
        let (tx, rx) = channel();
        thread::spawn(move || {
            let _ = tx.send(rfd::FileDialog::new().pick_file());
        });
        self.picking = Some(rx);
    }

    fn start(&mut self, output: &Path, en: bool) {
        self.cancel = Arc::default();
        let (plan, out_dir, cancel) = (self.plan.clone(), output.to_owned(), self.cancel.clone());
        let (tx, rx) = channel();
        thread::spawn(move || {
            let _ = tx.send(apply(&plan, &out_dir, en, &cancel));
        });
        self.working = Some(rx);
    }

    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };

        if let Some(Some(path)) = poll(&mut self.picking) {
            self.plan.files = vec![path];
            self.out = None;
        }
        if let Some(dropped) = ui.input(|i| i.raw.dropped_files.iter().find_map(|f| f.path.clone()))
            && self.working.is_none()
        {
            self.plan.files = vec![dropped];
            self.out = None;
        }
        if let Some(ans) = poll(&mut self.working) {
            if let Ok(ref o) = ans
                && let Some(ref img) = o.preview
            {
                let ci = ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                self.preview_tex = Some(ui.ctx().load_texture("file-inspect-preview", ci, TextureOptions::LINEAR));
            }
            self.out = Some(ans);
        }
        if self.active() {
            ui.ctx().request_repaint_after(Duration::from_millis(70));
        }

        let title = |a: Action| ACTIONS.iter().find(|x| x.0 == a).map_or("", |x| t(x.1, x.2));
        ui.horizontal(|ui| {
            crate::form::title(ui, t("Co chceš udělat", "What to do"));
            ComboBox::from_id_salt("file-inspect-action")
                .width(320.)
                .selected_text(title(self.plan.action))
                .show_ui(ui, |ui| {
                    for (a, cs, eng) in ACTIONS {
                        ui.selectable_value(&mut self.plan.action, a, t(cs, eng));
                    }
                });
        });
        if self.last_action != Some(self.plan.action) {
            self.last_action = Some(self.plan.action);
            self.out = None;
            self.preview_tex = None;
        }

        ui.add_space(4.);
        let mut pick_req = false;
        ui.add_enabled_ui(self.working.is_none(), |ui| {
            if self.plan.action == Action::DummyFile {
                ui.horizontal_wrapped(|ui| {
                    ui.label(t("Velikost:", "Size:"));
                    ui.add(DragValue::new(&mut self.plan.dummy_size_kb).range(1..=524_288).suffix(" kB"));
                    ui.selectable_value(&mut self.plan.dummy_fill, DummyFill::Zeros, t("Nuly", "Zeros"));
                    ui.selectable_value(&mut self.plan.dummy_fill, DummyFill::Pattern, t("Vzor", "Pattern"));
                    ui.selectable_value(&mut self.plan.dummy_fill, DummyFill::Random, t("Náhodná data", "Random"));
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    if ui.button(t("Vybrat soubor…", "Select file…")).clicked() {
                        pick_req = true;
                    }
                    if let Some(f) = self.plan.files.first() {
                        ui.label(f.file_name().unwrap_or_default().to_string_lossy().into_owned());
                    } else {
                        ui.label(RichText::new(t("Vyber nebo sem přetáhni soubor", "Choose or drop a file here")).color(HINT));
                    }
                });
                if self.plan.action == Action::StringsExtract {
                    ui.horizontal(|ui| {
                        ui.label(t("Min. délka řetězce:", "Min string length:"));
                        ui.add(Slider::new(&mut self.plan.min_string_len, 3..=32).suffix(t(" znaků", " chars")));
                    });
                } else if self.plan.action == Action::EntropyGraph {
                    ui.horizontal(|ui| {
                        ui.label(t("Počet částí:", "Chunks:"));
                        ui.add(Slider::new(&mut self.plan.entropy_chunks, 16..=256));
                    });
                }
            }
        });
        if pick_req { self.pick(); }

        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            if self.working.is_some() {
                ui.spinner();
                if ui.button(t("Zrušit", "Cancel")).clicked() {
                    self.cancel.store(true, SeqCst);
                }
            } else if ui.add(eframe::egui::Button::new(RichText::new(t("Spustit", "Run")).color(Color32::BLACK)).fill(accent)).clicked() {
                self.start(output, en);
            }
        });

        ui.add_space(6.);
        if let Some(ref res) = self.out {
            match res {
                Ok(out) => {
                    if !out.note.is_empty() {
                        ui.label(RichText::new(&out.note).color(accent).strong());
                    }
                    if !out.text.is_empty() {
                        ScrollArea::vertical().max_height(240.).show(ui, |ui| {
                            let mut buf = out.text.clone();
                            ui.add(TextEdit::multiline(&mut buf).font(FontId::monospace(12.)).desired_width(f32::INFINITY));
                        });
                    }
                    for f in out.files.iter().take(8) {
                        let name = f.file_name().unwrap_or_default().to_string_lossy();
                        if ui.button(format!("{} {name}", t("Otevřít:", "Open:"))).clicked() {
                            let _ = crate::system::explore(f, true);
                        }
                    }
                }
                Err(e) => {
                    ui.add(Label::new(RichText::new(e).color(RED)).wrap());
                }
            }
        }
        if let Some(ref tex) = self.preview_tex {
            ui.add_space(6.);
            let max_w = ui.available_width().clamp(160., 520.);
            let sz = tex.size_vec2();
            let scale = (max_w / sz.x.max(1.)).min(240. / sz.y.max(1.));
            ui.image((tex.id(), vec2(sz.x * scale, sz.y * scale)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Context;

    #[test]
    fn every_screen_draws() {
        let ctx = Context::default();
        let out = std::env::temp_dir();
        for en in [false, true] {
            for (action, _, _) in ACTIONS {
                let mut panel = Panel::default();
                panel.plan.action = action;
                let _ = ctx.run(Default::default(), |ctx| {
                    eframe::egui::CentralPanel::default().show(ctx, |ui| {
                        panel.ui(ui, en, Color32::from_rgb(100, 180, 255), &out);
                    });
                });
            }
        }
    }
}
