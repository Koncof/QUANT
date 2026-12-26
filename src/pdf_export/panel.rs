//! The screen of the PDF export, optimization and inspection module (`pdf_export`),
//! matching QUANT's panel contract.
use super::{Action, OddEvenMode, Out, Plan, SpreadOrder, SpreadWhich, apply};
use eframe::egui::{
    Color32, ComboBox, DragValue, FontId, Frame, Label, Margin, RichText, ScrollArea, Slider,
    TextEdit, Ui,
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
const AMBER: Color32 = Color32::from_rgb(245, 190, 88);
const HINT: Color32 = Color32::from_rgb(110, 110, 120);

const ACTIONS: [(Action, &str, &str); 13] = [
    (Action::PdfToDocx, "PDF na DOCX (Word)", "PDF to DOCX (Word)"),
    (Action::PdfToHtml, "PDF na HTML (jedna stránka)", "PDF to HTML (single file)"),
    (Action::PdfToMarkdown, "PDF na Markdown (.md)", "PDF to Markdown (.md)"),
    (Action::PdfToEpub, "PDF na EPUB 3 (e-kniha)", "PDF to EPUB 3 (e-book)"),
    (Action::PdfToPptx, "PDF na PPTX (snímky + poznámky)", "PDF to PPTX (slides + notes)"),
    (Action::PdfToPictures, "PDF na obrázky JPG, PNG nebo WebP", "PDF to JPG, PNG or WebP pictures"),
    (Action::CompressToSize, "Zmenšit PDF na cílovou velikost", "Compress PDF to target size"),
    (Action::CsvToPdf, "CSV tabulka na PDF", "CSV table to PDF"),
    (Action::ExtractOddEven, "Vybrat liché nebo sudé stránky", "Extract odd or even pages"),
    (Action::SplitSpreads, "Rozdělit dvoustrany na půl", "Split two-page spreads"),
    (Action::RestrictPermissions, "Omezit tisk a kopírování (prosba)", "Restrict print / copy (request)"),
    (Action::StructureInspect, "Prohlídka struktury PDF", "PDF structure inspector"),
    (Action::AccessibilityCheck, "Rychlá kontrola přístupnosti", "PDF accessibility quick check"),
];

type Answer = Result<Out, String>;

#[derive(Default)]
pub struct Panel {
    plan: Plan,
    working: Option<Receiver<Answer>>,
    picking: Option<Receiver<Option<PathBuf>>>,
    cancel: Arc<AtomicBool>,
    out: Option<Answer>,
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

    fn pick(&mut self, csv: bool) {
        if self.picking.is_some() { return; }
        let (tx, rx) = channel();
        thread::spawn(move || {
            let dlg = if csv {
                rfd::FileDialog::new().add_filter("CSV / TSV", &["csv", "tsv", "txt"])
            } else {
                rfd::FileDialog::new().add_filter("PDF", &["pdf"])
            };
            let _ = tx.send(dlg.pick_file());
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
            self.out = Some(ans);
        }
        if self.active() {
            ui.ctx().request_repaint_after(Duration::from_millis(70));
        }

        let title = |a: Action| ACTIONS.iter().find(|x| x.0 == a).map_or("", |x| t(x.1, x.2));
        ui.horizontal(|ui| {
            crate::form::title(ui, t("Co chceš udělat", "What to do"));
            ComboBox::from_id_salt("pdf-export-action")
                .width(300.)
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
        }

        ui.add_space(4.);
        let mut pick_req: Option<bool> = None;
        let is_csv = self.plan.action == Action::CsvToPdf;
        ui.add_enabled_ui(self.working.is_none(), |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button(if is_csv { t("Vybrat CSV…", "Select CSV…") } else { t("Vybrat PDF…", "Select PDF…") }).clicked() {
                    pick_req = Some(is_csv);
                }
                if let Some(f) = self.plan.files.first() {
                    ui.label(f.file_name().unwrap_or_default().to_string_lossy().into_owned());
                } else {
                    ui.label(RichText::new(if is_csv {
                        t("Vyber CSV nebo vlož tabulku níže", "Choose CSV or paste table below")
                    } else {
                        t("Vyber nebo sem přetáhni PDF", "Choose or drop a PDF file")
                    }).color(HINT));
                }
            });

            if !is_csv {
                ui.horizontal_wrapped(|ui| {
                    ui.label(t("Heslo (volitelné):", "Password (optional):"));
                    ui.add(TextEdit::singleline(&mut self.plan.password).margin(eframe::egui::Margin::symmetric(8, 6)).password(true).desired_width(140.));
                    if matches!(self.plan.action, Action::PdfToDocx | Action::PdfToHtml | Action::PdfToMarkdown | Action::PdfToEpub | Action::PdfToPptx | Action::PdfToPictures) {
                        ui.label(t("Stránky:", "Pages:"));
                        ui.add(TextEdit::singleline(&mut self.plan.pages).margin(eframe::egui::Margin::symmetric(8, 6)).hint_text(crate::form::hint(t("vše (1-3, 5)", "all (1-3, 5)"))).desired_width(110.));
                    }
                });
            }

            match self.plan.action {
                Action::PdfToDocx | Action::PdfToHtml | Action::PdfToMarkdown => {
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut self.plan.detect_headings, t("Odhadnout nadpisy", "Detect headings"));
                        ui.checkbox(&mut self.plan.include_images, t("Zahrnout obrázky", "Include images"));
                        ui.checkbox(&mut self.plan.page_breaks, t("Oddělovat stránky", "Page breaks"));
                    });
                }
                Action::PdfToEpub => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("Název:", "Title:"));
                        ui.add(TextEdit::singleline(&mut self.plan.epub_title).margin(eframe::egui::Margin::symmetric(8, 6)).hint_text(crate::form::hint(t("podle PDF", "from PDF"))).desired_width(160.));
                        ui.label(t("Autor:", "Author:"));
                        ui.add(TextEdit::singleline(&mut self.plan.epub_author).margin(eframe::egui::Margin::symmetric(8, 6)).desired_width(140.));
                        ui.label(t("Jazyk:", "Lang:"));
                        ui.add(TextEdit::singleline(&mut self.plan.epub_lang).margin(eframe::egui::Margin::symmetric(8, 6)).desired_width(55.));
                    });
                    ui.checkbox(&mut self.plan.detect_headings, t("Rozdělit kapitoly podle nadpisů", "Split chapters by headings"));
                }
                Action::PdfToPptx => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("Rozlišení obrázku:", "Slide resolution:"));
                        ui.add(Slider::new(&mut self.plan.pptx_dpi, 72..=240).suffix(" DPI"));
                    });
                    ui.label(RichText::new(t("Stránky se vloží jako obrázky a text do poznámek řečníka.", "Pages are placed as images with extracted text in speaker notes.")).color(HINT).size(12.));
                }
                Action::PdfToPictures => {
                    ui.horizontal_wrapped(|ui| {
                        for (format, name) in [("jpg", "JPG"), ("png", "PNG"), ("webp", "WebP")] {
                            ui.selectable_value(&mut self.plan.picture_format, format, name);
                        }
                        ui.add_space(8.);
                        ui.label(t("Rozlišení:", "Resolution:"));
                        ui.add(Slider::new(&mut self.plan.pptx_dpi, 72..=300).suffix(" DPI"));
                        if self.plan.picture_format != "png" {
                            ui.label(t("Kvalita:", "Quality:"));
                            ui.add(Slider::new(&mut self.plan.picture_quality, 10..=100).suffix(" %"));
                        }
                    });
                    ui.label(RichText::new(t("Každá stránka se uloží jako jeden obrázek.", "Each page is saved as one picture.")).color(HINT).size(12.));
                }
                Action::CompressToSize => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("Cílová velikost:", "Target size:"));
                        ui.add(DragValue::new(&mut self.plan.target_kb).range(10..=500_000).suffix(" kB"));
                        ui.checkbox(&mut self.plan.allow_rasterize_pages, t("Povolit převod stránek na obrázky", "Allow page rasterization"));
                    });
                    ui.label(RichText::new(t("Výsledný soubor nikdy nebude větší než originál.", "Output will never be larger than the original file.")).color(HINT).size(12.));
                }
                Action::CsvToPdf => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("Oddělovač:", "Delimiter:"));
                        ui.selectable_value(&mut self.plan.csv_delimiter, ';', ";");
                        ui.selectable_value(&mut self.plan.csv_delimiter, ',', ",");
                        ui.selectable_value(&mut self.plan.csv_delimiter, '\t', "Tab");
                        ui.checkbox(&mut self.plan.csv_landscape, t("Na šířku (A4)", "Landscape (A4)"));
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("Nadpis tabulky:", "Table title:"));
                        ui.add(TextEdit::singleline(&mut self.plan.csv_title).margin(eframe::egui::Margin::symmetric(8, 6)).hint_text(crate::form::hint(t("volitelný", "optional"))).desired_width(220.));
                    });
                    ui.add(TextEdit::multiline(&mut self.plan.csv_text).margin(eframe::egui::Margin::symmetric(8, 6)).desired_rows(5).hint_text(crate::form::hint("Jméno;Město;Částka\nJan Novák;Praha;1 250 Kč")).desired_width(ui.available_width().clamp(220., 560.)));
                }
                Action::ExtractOddEven => {
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut self.plan.odd_even, OddEvenMode::Odd, t("Liché stránky (1, 3, 5…)", "Odd pages (1, 3, 5…)"));
                        ui.selectable_value(&mut self.plan.odd_even, OddEvenMode::Even, t("Sudé stránky (2, 4, 6…)", "Even pages (2, 4, 6…)"));
                    });
                }
                Action::SplitSpreads => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("Místo řezu:", "Cut position:"));
                        ui.add(Slider::new(&mut self.plan.spread_cut_pct, 10..=90).suffix(" %"));
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut self.plan.spread_which, SpreadWhich::WideOnly, t("Jen stránky na šířku", "Wide pages only"));
                        ui.selectable_value(&mut self.plan.spread_which, SpreadWhich::AllPages, t("Všechny stránky", "All pages"));
                        ui.selectable_value(&mut self.plan.spread_order, SpreadOrder::LeftThenRight, t("Levá pak pravá", "Left then right"));
                        ui.selectable_value(&mut self.plan.spread_order, SpreadOrder::RightThenLeft, t("Pravá pak levá", "Right then left"));
                    });
                }
                Action::RestrictPermissions => {
                    Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(245, 190, 88, 28))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.add(Label::new(RichText::new(t(
                                "POZOR: Omezení v PDF je pouze prosba na čtečku, NE skutečná ochrana! Kdokoli jej snadno odstraní nebo udělá snímek obrazovky.",
                                "WARNING: PDF restrictions are only a polite request to the viewer, NOT real security! Anyone can strip them or take a screenshot.",
                            )).color(AMBER).size(12.)).wrap());
                        });
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut self.plan.perm_allow_print, t("Povolit tisk", "Allow print"));
                        ui.checkbox(&mut self.plan.perm_allow_copy, t("Povolit kopírování", "Allow copy"));
                        ui.checkbox(&mut self.plan.perm_allow_modify, t("Povolit úpravy", "Allow edit"));
                        ui.checkbox(&mut self.plan.perm_allow_annotate, t("Povolit poznámky", "Allow annotate"));
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("Heslo vlastníka (volitelné):", "Owner password (optional):"));
                        ui.add(TextEdit::singleline(&mut self.plan.perm_owner_password).margin(eframe::egui::Margin::symmetric(8, 6)).password(true).desired_width(180.));
                    });
                }
                Action::StructureInspect | Action::AccessibilityCheck => {}
            }
        });
        if let Some(csv) = pick_req {
            self.pick(csv);
        }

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
                    if let Some(ref warn) = out.warning {
                        Frame::new()
                            .fill(Color32::from_rgba_unmultiplied(245, 190, 88, 28))
                            .inner_margin(Margin::same(8))
                            .show(ui, |ui| {
                                ui.add(Label::new(RichText::new(warn).color(AMBER).size(12.)).wrap());
                            });
                        ui.add_space(4.);
                    }
                    if !out.note.is_empty() {
                        ui.label(RichText::new(&out.note).color(accent).strong());
                    }
                    if !out.text.is_empty() {
                        ScrollArea::vertical().max_height(240.).show(ui, |ui| {
                            let mut buf = out.text.clone();
                            ui.add(TextEdit::multiline(&mut buf).margin(eframe::egui::Margin::symmetric(8, 6)).font(FontId::monospace(12.)).desired_width(f32::INFINITY));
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
