//! The screen of the PDF page tools, the same in both apps.
use super::{Action, PICTURES, Paper, Plan, explain, extension, open, parts, run};
use eframe::egui::{Color32, ComboBox, DragValue, Margin, RichText, ScrollArea, TextEdit, Ui, vec2};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::SeqCst},
        mpsc::{Receiver, TryRecvError, channel},
    },
    thread,
};

const RED: Color32 = Color32::from_rgb(255, 116, 126);
const MUTED: Color32 = Color32::from_rgb(182, 182, 191);

const EDGE: Margin = Margin::symmetric(9, 6);

type Group = (&'static str, &'static str, &'static [(Action, &'static str, &'static str)]);
const GROUPS: &[Group] = &[
    ("Stránky", "Pages", &[
        (Action::Merge, "Spojit PDF a obrázky", "Merge PDFs and pictures"),
        (Action::Extract, "Vybrat stránky", "Extract pages"),
        (Action::Delete, "Smazat stránky", "Delete pages"),
        (Action::Order, "Změnit pořadí", "Reorder pages"),
        (Action::Rotate, "Otočit stránky", "Rotate pages"),
        (Action::Split, "Rozdělit na části", "Split into parts"),
        (Action::Blank, "Přidat prázdné stránky", "Add blank pages"),
    ]),
    ("Tisk a rozměry", "Print and size", &[
        (Action::Sheets, "Více stránek na list", "More pages per sheet"),
        (Action::Booklet, "Brožura k přeložení", "Booklet to fold"),
        (Action::Resize, "Změnit velikost papíru", "Change the paper size"),
        (Action::Crop, "Oříznout nebo přidat okraje", "Crop or add margins"),
    ]),
    ("Přidat na stránku", "Add to pages", &[
        (Action::Number, "Čísla stránek", "Page numbers"),
        (Action::Header, "Záhlaví, zápatí a razítka", "Headers, footers and stamps"),
        (Action::Mark, "Vodoznak", "Watermark"),
        (Action::Picture, "Podpis nebo logo", "Signature or logo"),
    ]),
    ("Obsah a údaje", "Content and details", &[
        (Action::Info, "Informace o PDF", "About the PDF"),
        (Action::About, "Upravit nebo smazat údaje", "Edit or remove details"),
        (Action::Text, "Vytáhnout text", "Extract text"),
        (Action::Images, "Vytáhnout obrázky", "Extract pictures"),
        (Action::Attached, "Vytáhnout přílohy", "Extract attachments"),
    ]),
    ("Heslo", "Password", &[
        (Action::Lock, "Zamknout heslem", "Add a password"),
        (Action::Unlock, "Odstranit heslo", "Remove the password"),
    ]),
];

/// What the screen shows about the chosen file.
struct Facts {
    pages: usize,
    about: [String; 4],
    /// Czech and English.
    text: [String; 2],
}

type Work = Result<Vec<PathBuf>, String>;

#[derive(Default)]
pub struct Panel {
    plan: Plan,
    picking: Option<Receiver<Vec<PathBuf>>>,
    /// About the first file, or why it does not open.
    count: Option<Result<Facts, String>>,
    counting: Option<Receiver<Result<Facts, String>>>,
    /// The next chosen file is a picture for the page.
    signing: bool,
    working: Option<Receiver<Work>>,
    cancel: Arc<AtomicBool>,
    done: Option<Work>,
}

fn poll<T>(slot: &mut Option<Receiver<T>>) -> Option<T> {
    match slot.as_ref()?.try_recv() {
        Ok(value) => {
            *slot = None;
            Some(value)
        }
        Err(TryRecvError::Disconnected) => {
            *slot = None;
            None
        }
        Err(TryRecvError::Empty) => None,
    }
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

    pub fn active(&self) -> bool {
        self.working.is_some() || self.picking.is_some() || self.counting.is_some()
    }

    pub fn add(&mut self, files: Vec<PathBuf>) {
        let merge = self.plan.action == Action::Merge;
        let fits = |p: &PathBuf| {
            let ext = extension(p);
            ext == "pdf" || merge && PICTURES.contains(&ext.as_str())
        };
        let files: Vec<_> = files.into_iter().filter(|p| p.is_file() && fits(p)).collect();
        if files.is_empty() {
            return;
        }
        if merge {
            self.plan.files.extend(files);
        } else {
            self.plan.files = files[..1].to_vec();
        }
        self.changed();
    }

    /// Reads the page count again after the file or the password changed.
    fn changed(&mut self) {
        self.done = None;
        self.count = None;
        self.counting = None;
        if self.plan.action == Action::Merge {
            return;
        }
        if let Some(path) = self.plan.files.first().cloned() {
            let password = self.plan.password.clone();
            let (tx, rx) = channel();
            thread::spawn(move || {
                let size = std::fs::metadata(&path).map_or(0, |m| m.len());
                let _ = tx.send(open(&path, &password).map(|d| Facts {
                    pages: d.get_pages().len(),
                    about: parts::about(&d),
                    text: [false, true].map(|en| parts::describe(&d, size, en)),
                }));
            });
            self.counting = Some(rx);
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path, primary: impl Fn(&mut Ui, &str) -> bool) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        if let Some(files) = poll(&mut self.picking) {
            if self.signing {
                self.plan.picture = files.into_iter().next().or(self.plan.picture.take());
                self.done = None;
            } else {
                self.add(files);
            }
        }
        if let Some(count) = poll(&mut self.counting) {
            if let Ok(facts) = &count {
                self.plan.about = facts.about.clone();
            }
            self.count = Some(count);
        }
        if let Some(done) = poll(&mut self.working) {
            self.done = Some(done);
        }
        let dropped: Vec<PathBuf> = ui.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() && self.working.is_none() {
            self.add(dropped);
        }
        if self.active() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }

        ui.add_enabled_ui(self.working.is_none(), |ui| self.fields(ui, en));
        ui.add_space(8.);
        if self.working.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                if ui.button(t("Zrušit", "Cancel")).clicked() {
                    self.cancel.store(true, SeqCst);
                }
            });
        } else if !self.plan.files.is_empty()
            && self.plan.action != Action::Info
            && primary(ui, if matches!(self.plan.action, Action::Text | Action::Images | Action::Attached) { t("Vytáhnout", "Extract") } else { t("Vytvořit PDF", "Create PDF") })
        {
            self.done = None;
            self.cancel = Arc::default();
            let (plan, output, cancel) = (self.plan.clone(), output.to_owned(), self.cancel.clone());
            let (tx, rx) = channel();
            thread::spawn(move || {
                let _ = tx.send(run(&plan, &output, en, &cancel));
            });
            self.working = Some(rx);
        }
        match &self.done {
            Some(Err(e)) => {
                ui.colored_label(RED, explain(en, e));
            }
            Some(Ok(files)) => {
                ui.colored_label(accent, t("Hotovo · kliknutím zobrazíš ve složce", "Done · click to show in folder"));
                for path in files.iter().take(8) {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    if ui.button(format!("✓  {name}")).clicked() {
                        let _ = crate::system::explore(path, true);
                    }
                }
                if files.len() > 8 {
                    ui.colored_label(MUTED, format!("+ {}", files.len() - 8));
                }
            }
            None => {}
        }
    }

    fn fields(&mut self, ui: &mut Ui, en: bool) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        let before = self.plan.action;
        let name = |a: Action| GROUPS.iter().flat_map(|g| g.2).find(|x| x.0 == a).map_or("", |x| t(x.1, x.2));
        ui.horizontal(|ui| {
            ui.label(t("Akce", "Action"));
            ComboBox::from_id_salt("pdf-action").width(260.).height(420.).selected_text(name(before)).show_ui(ui, |ui| {
                for (cs, text, actions) in GROUPS {
                    ui.label(RichText::new(t(cs, text)).size(12.).color(MUTED));
                    for (action, cs, text) in *actions {
                        ui.selectable_value(&mut self.plan.action, *action, t(cs, text));
                    }
                }
            });
        });
        let action = self.plan.action;
        if action != before {
            if action != Action::Merge {
                self.plan.files.retain(|p| extension(p) == "pdf");
                self.plan.files.truncate(1);
            }
            self.plan.pages.clear();
            self.changed();
        }
        ui.add_space(4.);
        self.files(ui, en);
        ui.add_space(4.);
        let pages = match action {
            Action::Extract | Action::Delete => Some(t("Stránky, třeba 1-3, 5", "Pages, for example 1-3, 5")),
            Action::Order => Some(t("Nové pořadí, třeba 3, 1, 2", "New order, for example 3, 1, 2")),
            Action::Blank => Some(t("Za které stránky, třeba 2, 4", "After which pages, for example 2, 4")),
            Action::Merge | Action::Split | Action::Lock | Action::Unlock | Action::Info | Action::About | Action::Images | Action::Attached => None,
            _ => {
                Some(t("Stránky, prázdné = všechny", "Pages, empty means all"))
            }
        };
        if let Some(hint) = pages {
            ui.horizontal(|ui| {
                ui.label(t("Stránky", "Pages"));
                let hint = RichText::new(hint).color(Color32::from_rgb(110, 110, 120));
                ui.add(TextEdit::singleline(&mut self.plan.pages).hint_text(hint).margin(EDGE).desired_width(260.));
            });
        }
        match action {
            Action::Merge => {
                if self.plan.files.len() == 2 {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.plan.mixed, t("Střídat stránky z obou souborů", "Take pages from both files in turns"));
                        if self.plan.mixed {
                            ui.checkbox(&mut self.plan.backwards, t("Druhý je pozpátku", "The second one is back to front"));
                        }
                    });
                }
                if self.plan.files.iter().any(|p| extension(p) != "pdf") {
                    ui.horizontal(|ui| {
                        ui.label(t("Stránka pro obrázky", "Page for pictures"));
                        for (paper, label) in [
                            (Paper::Picture, t("Podle obrázku", "Same as picture")),
                            (Paper::A4, "A4"),
                            (Paper::Letter, "Letter"),
                        ] {
                            ui.selectable_value(&mut self.plan.paper, paper, label);
                        }
                    });
                }
            }
            Action::Rotate => {
                if self.plan.angle == 0 {
                    self.plan.angle = 90;
                }
                ui.horizontal(|ui| {
                    for (angle, cs, text) in [(90, "Doprava", "Right"), (180, "Vzhůru nohama", "Upside down"), (270, "Doleva", "Left")] {
                        ui.selectable_value(&mut self.plan.angle, angle, t(cs, text));
                    }
                });
            }
            Action::Split => {
                self.plan.every = self.plan.every.max(1);
                ui.horizontal(|ui| {
                    ui.label(t("Stránek v jedné části", "Pages in each part"));
                    ui.add(DragValue::new(&mut self.plan.every).range(1..=10_000));
                });
            }
            Action::Number => {
                ui.horizontal(|ui| {
                    ui.label(t("Místo dole", "Place at the bottom"));
                    for (side, cs, text) in [(0, "Vlevo", "Left"), (1, "Uprostřed", "Middle"), (2, "Vpravo", "Right")] {
                        ui.selectable_value(&mut self.plan.side, side, t(cs, text));
                    }
                });
            }
            Action::Mark => {
                ui.horizontal(|ui| {
                    ui.label("Text");
                    ui.add(TextEdit::singleline(&mut self.plan.text).char_limit(80).margin(EDGE).desired_width(260.));
                });
            }
            Action::Sheets => {
                if self.plan.every != 4 {
                    self.plan.every = 2;
                }
                ui.horizontal(|ui| {
                    ui.label(t("Stránek na list", "Pages per sheet"));
                    for n in [2, 4] {
                        ui.selectable_value(&mut self.plan.every, n, n.to_string());
                    }
                });
                self.papers(ui, en, true);
            }
            Action::Booklet => {
                self.papers(ui, en, true);
                ui.colored_label(MUTED, t("Tiskni oboustranně s otočením podle kratší strany a listy přelož napůl.", "Print on both sides, flip on the short edge and fold the sheets in half."));
            }
            Action::Resize => self.papers(ui, en, false),
            Action::Crop => {
                ui.horizontal_wrapped(|ui| {
                    for (i, (cs, text)) in [("Vlevo", "Left"), ("Nahoře", "Top"), ("Vpravo", "Right"), ("Dole", "Bottom")].into_iter().enumerate() {
                        ui.label(t(cs, text));
                        ui.add(DragValue::new(&mut self.plan.edges[i]).range(-500.0..=2000.0).speed(0.5).max_decimals(1).suffix(" mm"));
                    }
                });
                ui.colored_label(MUTED, t("Záporné číslo okraj přidá. Oříznutá část zůstane v souboru, jen není vidět.", "A negative number adds space. The cut part stays in the file, it is only hidden."));
            }
            Action::Header => {
                ui.horizontal(|ui| {
                    ui.label("Text");
                    let hint = RichText::new(t("Strana {n} z {celkem}", "Page {n} of {total}")).color(Color32::from_rgb(110, 110, 120));
                    ui.add(TextEdit::singleline(&mut self.plan.text).hint_text(hint).char_limit(200).margin(EDGE).desired_width(320.));
                });
                ui.colored_label(MUTED, t("Doplní se {n}, {celkem}, {datum}, {soubor} a pořadové číslo jako {0001}.", "{n}, {total}, {date}, {file} and a counter such as {0001} are filled in."));
                self.places(ui, en, false);
            }
            Action::Picture => {
                ui.horizontal(|ui| {
                    if ui.button(t("Vybrat obrázek…", "Select a picture…")).clicked() && self.picking.is_none() {
                        let (tx, rx) = channel();
                        thread::spawn(move || {
                            let file = rfd::FileDialog::new().add_filter("PNG, JPG", PICTURES).pick_file();
                            let _ = tx.send(file.into_iter().collect());
                        });
                        (self.picking, self.signing) = (Some(rx), true);
                    }
                    if let Some(path) = &self.plan.picture {
                        ui.label(path.file_name().unwrap_or_default().to_string_lossy());
                    }
                });
                if self.plan.size < 1. {
                    self.plan.size = 25.;
                }
                ui.horizontal(|ui| {
                    ui.label(t("Šířka", "Width"));
                    ui.add(DragValue::new(&mut self.plan.size).range(1.0..=100.0).suffix(" %"));
                });
                self.places(ui, en, true);
                ui.colored_label(MUTED, t("Je to obrázek podpisu, ne ověřený elektronický podpis.", "This is a picture of a signature, not a verified electronic one."));
            }
            Action::Info => {
                if let Some(Ok(facts)) = &self.count {
                    let text = &facts.text[usize::from(en)];
                    ui.add(eframe::egui::Label::new(text).wrap().selectable(true));
                }
            }
            Action::About => {
                for (value, (cs, text)) in self.plan.about.iter_mut().zip([("Název", "Title"), ("Autor", "Author"), ("Předmět", "Subject"), ("Klíčová slova", "Keywords")]) {
                    ui.horizontal(|ui| {
                        ui.add_sized([110., 24.], eframe::egui::Label::new(t(cs, text)).halign(eframe::egui::Align::LEFT));
                        ui.add(TextEdit::singleline(value).char_limit(500).margin(EDGE).desired_width(320.));
                    });
                }
                if ui.button(t("Vymazat vše", "Clear all")).clicked() {
                    self.plan.about = Default::default();
                }
                ui.colored_label(MUTED, t("Zároveň zmizí údaje o programu a čase vytvoření.", "Details about the program and time of creation are removed too."));
            }
            Action::Lock => {
                ui.horizontal(|ui| {
                    ui.label(t("Nové heslo", "New password"));
                    ui.add(TextEdit::singleline(&mut self.plan.new_password).password(true).margin(EDGE).desired_width(200.));
                });
                ui.colored_label(MUTED, t("Heslo nejde obnovit. Poznamenej si ho.", "The password can't be recovered. Write it down."));
            }
            _ => {}
        }
        let locked = matches!(&self.count, Some(Err(e)) if e == "pdf-locked")
            || matches!(&self.done, Some(Err(e)) if e == "pdf-locked");
        if locked || action == Action::Unlock || !self.plan.password.is_empty() {
            ui.horizontal(|ui| {
                ui.label(t("Současné heslo", "Current password"));
                let edit = TextEdit::singleline(&mut self.plan.password).password(true).margin(EDGE).desired_width(200.);
                if ui.add(edit).changed() {
                    self.changed();
                }
            });
        }
    }

    fn papers(&mut self, ui: &mut Ui, en: bool, same: bool) {
        if !same && self.plan.paper == Paper::Picture {
            self.plan.paper = Paper::A4;
        }
        ui.horizontal(|ui| {
            ui.label(if en { "Paper" } else { "Papír" });
            if same {
                ui.selectable_value(&mut self.plan.paper, Paper::Picture, if en { "Keep the size" } else { "Nezmenšovat" });
            }
            ui.selectable_value(&mut self.plan.paper, Paper::A4, "A4");
            ui.selectable_value(&mut self.plan.paper, Paper::Letter, "Letter");
        });
    }

    fn places(&mut self, ui: &mut Ui, en: bool, middle: bool) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        if !middle && self.plan.place.1 == 1 {
            self.plan.place.1 = 2;
        }
        ui.horizontal(|ui| {
            ui.label(t("Místo", "Place"));
            for (row, cs, text) in [(0, "Nahoře", "Top"), (1, "Uprostřed", "Middle"), (2, "Dole", "Bottom")] {
                if middle || row != 1 {
                    ui.selectable_value(&mut self.plan.place.1, row, t(cs, text));
                }
            }
            ui.separator();
            for (column, cs, text) in [(0, "Vlevo", "Left"), (1, "Na střed", "Center"), (2, "Vpravo", "Right")] {
                ui.selectable_value(&mut self.plan.place.0, column, t(cs, text));
            }
        });
    }

    fn files(&mut self, ui: &mut Ui, en: bool) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        let merge = self.plan.action == Action::Merge;
        let label = if merge {
            t("Přidat soubory… nebo je sem přetáhni", "Add files… or drop them here")
        } else {
            t("Vybrat PDF… nebo ho sem přetáhni", "Select a PDF… or drop it here")
        };
        let pick = eframe::egui::Button::new(label).min_size(vec2(ui.available_width(), 46.));
        if ui.add(pick).clicked() && self.picking.is_none() {
            let (tx, rx) = channel();
            thread::spawn(move || {
                let mut kinds = vec!["pdf"];
                if merge {
                    kinds.extend(PICTURES);
                }
                let dialog = rfd::FileDialog::new().add_filter("PDF", &kinds);
                let files = if merge { dialog.pick_files() } else { dialog.pick_file().map(|p| vec![p]) };
                let _ = tx.send(files.unwrap_or_default());
            });
            (self.picking, self.signing) = (Some(rx), false);
        }
        let last = self.plan.files.len().saturating_sub(1);
        let (mut swap, mut gone) = (None, None);
        ScrollArea::vertical().id_salt("pdf-files").max_height(220.).show(ui, |ui| {
            for (i, path) in self.plan.files.iter().enumerate() {
                ui.horizontal(|ui| {
                    if merge {
                        if ui.add_enabled(i > 0, eframe::egui::Button::new("↑")).clicked() {
                            swap = Some((i - 1, i));
                        }
                        if ui.add_enabled(i < last, eframe::egui::Button::new("↓")).clicked() {
                            swap = Some((i, i + 1));
                        }
                    }
                    if ui.button("×").on_hover_text(t("Odebrat", "Remove")).clicked() {
                        gone = Some(i);
                    }
                    ui.label(path.file_name().unwrap_or_default().to_string_lossy());
                    match &self.count {
                        Some(Ok(facts)) if !merge => {
                            ui.colored_label(MUTED, format!("{} {}", t("stránek:", "pages:"), facts.pages));
                        }
                        Some(Err(e)) if !merge => {
                            ui.label(RichText::new(explain(en, e)).color(RED));
                        }
                        _ => {}
                    }
                });
            }
        });
        if let Some((a, b)) = swap {
            self.plan.files.swap(a, b);
            self.done = None;
        }
        if let Some(i) = gone {
            self.plan.files.remove(i);
            self.changed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws every action in both languages, without a file and with one.
    #[test]
    fn every_screen_draws() {
        let ctx = eframe::egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.pdf");
        super::super::tests::sample(&file, 2);
        for en in [false, true] {
            for files in [vec![], vec![file.clone()], vec![file.clone(), dir.path().join("none.pdf")]] {
                for (action, ..) in GROUPS.iter().flat_map(|g| g.2) {
                    let mut panel = Panel::default();
                    (panel.plan.action, panel.plan.files) = (*action, files.clone());
                    panel.changed();
                    for _ in 0..3 {
                        let out = ctx.run(Default::default(), |ctx| {
                            eframe::egui::CentralPanel::default().show(ctx, |ui| panel.ui(ui, en, Color32::GREEN, dir.path(), |_, _| false));
                        });
                        assert!(!out.shapes.is_empty(), "{action:?}");
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                }
            }
        }
    }
}
