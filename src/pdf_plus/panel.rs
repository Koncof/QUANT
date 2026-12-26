//! The screen of the extended PDF tools (`pdf_plus`), matching QUANT's panel contract.
use super::{
    Action, Out, PdfBox, Plan, apply,
    draw::{Mark, PENS, Pen, head},
};
use eframe::egui::{
    Color32, ColorImage, ComboBox, DragValue, FontId, Label, Margin, RichText, ScrollArea, Sense, Slider,
    Stroke, TextEdit, TextureHandle, TextureOptions, Ui, pos2, vec2,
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
const MUTED: Color32 = Color32::from_rgb(182, 182, 191);
const HINT: Color32 = Color32::from_rgb(110, 110, 120);

const ACTIONS: [(Action, &str, &str); 19] = [
    (Action::Redact, "Bezpečné začernění (nevratné)", "True irreversible redaction"),
    (Action::Draw, "Psát a kreslit na stránky", "Write and draw on pages"),
    (Action::Compare, "Porovnat dvě PDF", "Compare two PDFs"),
    (Action::FormsInspect, "Formuláře: výpis polí", "Forms: inspect fields"),
    (Action::FormsFill, "Formuláře: vyplnit a zploštit", "Forms: fill and flatten"),
    (Action::SearchMulti, "Hledání ve více PDF", "Search across multiple PDFs"),
    (Action::BookmarksList, "Záložky: vypsat", "Bookmarks: list"),
    (Action::BookmarksEdit, "Záložky: upravit / vytvořit", "Bookmarks: edit / create"),
    (Action::SplitByBookmarks, "Rozdělit podle záložek", "Split by bookmarks"),
    (Action::SplitBySize, "Rozdělit podle velikosti", "Split by file size"),
    (Action::LinksComments, "Odkazy a komentáře", "Links and comments"),
    (Action::Grayscale, "Odstíny šedi", "Grayscale"),
    (Action::Invert, "Obrácené barvy", "Invert colors"),
    (Action::ScanEffect, "Vzhled skenu", "Flatbed scan look"),
    (Action::Rasterize, "Převést stránky na obrázky v PDF", "Rasterize pages into PDF"),
    (Action::LongImage, "Všechny stránky do jednoho obrázku", "Stitch all pages into long PNG"),
    (Action::Letterhead, "Hlavičkový papír pod obsah", "Letterhead beneath content"),
    (Action::RemoveBlank, "Odstranit prázdné stránky", "Remove blank pages"),
    (Action::TablesToCsv, "Tabulky z PDF do CSV", "Extract PDF tables to CSV"),
];

type Answer = Result<Out, String>;

struct About {
    pages: u32,
    fields: Vec<super::forms::FormField>,
    /// Level, title and page of each bookmark.
    marks: crate::form::Value,
    /// Values as they will be written, in the order of `fields`.
    values: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PickKind {
    MainFiles,
    OtherFile,
}

#[derive(Default)]
pub struct Panel {
    plan: Plan,
    working: Option<Receiver<Answer>>,
    picking: Option<Receiver<(PickKind, Vec<PathBuf>)>>,
    cancel: Arc<AtomicBool>,
    out: Option<Answer>,
    preview_tex: Option<TextureHandle>,
    drag_start: Option<(f32, f32)>,
    /// What the chosen file holds, for the fields on the screen.
    about: Option<Result<About, String>>,
    looking: Option<Receiver<Result<About, String>>>,
    /// The file and password that `about` belongs to.
    looked: Option<(PathBuf, String)>,
    /// Page shown for drawing the covered areas, from one.
    page: u32,
    shot: Option<(u32, TextureHandle)>,
    drawing: Option<(u32, Receiver<Result<ColorImage, String>>)>,
    last_action: Option<Action>,
    /// Tool, colour, size and text for the next mark.
    pen: Mark,
    path: Vec<(f32, f32)>,
}

fn poll<T>(slot: &mut Option<Receiver<T>>) -> Option<T> {
    match slot.as_ref()?.try_recv() {
        Ok(v) => {
            *slot = None;
            Some(v)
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
    ACTIONS.iter().map(|a| (a.1, a.2)).collect()
}

impl Panel {
    /// Reads the file again when it or its password changes.
    fn look(&mut self, ui: &Ui, en: bool) {
        let now = self.plan.files.first().map(|f| (f.clone(), self.plan.password.clone()));
        if self.looked != now {
            self.looked = now.clone();
            (self.about, self.looking, self.shot, self.drawing) = (None, None, None, None);
            self.page = 1;
            self.plan.redact_boxes.clear();
            self.plan.marks.clear();
            if let Some((file, password)) = now {
                let (tx, rx) = channel();
                thread::spawn(move || {
                    let _ = tx.send(super::open_pdf(&file, &password, en).map(|doc| {
                        let fields = super::forms::collect_fields(&doc);
                        let marks = super::outline::read_bookmarks(&doc).into_iter().map(|b| vec![b.level.to_string(), b.title, b.page.to_string()]).collect();
                        About { pages: doc.get_pages().len() as u32, marks, values: fields.iter().map(|f| f.value.clone()).collect(), fields }
                    }));
                });
                self.looking = Some(rx);
            }
        }
        if let Some(about) = poll(&mut self.looking) {
            self.about = Some(about);
        }
        if self.looking.is_some() || self.drawing.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(60));
        }
    }

    /// The page with areas that the mouse draws.
    fn page_view(&mut self, ui: &mut Ui, en: bool) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        let pages = match &self.about {
            Some(Ok(about)) => about.pages,
            Some(Err(why)) => {
                ui.colored_label(RED, why);
                return;
            }
            None => {
                if self.looking.is_some() {
                    ui.spinner();
                }
                return;
            }
        };
        self.page = self.page.clamp(1, pages.max(1));
        ui.horizontal(|ui| {
            if ui.add_enabled(self.page > 1, eframe::egui::Button::new("‹")).clicked() {
                self.page -= 1;
            }
            ui.label(format!("{} {} / {pages}", t("Stránka", "Page"), self.page));
            if ui.add_enabled(self.page < pages, eframe::egui::Button::new("›")).clicked() {
                self.page += 1;
            }
            if self.plan.action == Action::Redact {
                ui.colored_label(MUTED, t("Tažením myší označ místa, která mají zmizet.", "Drag the mouse over what has to disappear."));
            }
        });
        if self.plan.action == Action::Draw {
            self.pens(ui, en);
        }
        if let Some((page, done)) = self.drawing.as_ref().and_then(|d| Some((d.0, d.1.try_recv().ok()?))) {
            self.drawing = None;
            match done {
                Ok(image) => self.shot = Some((page, ui.ctx().load_texture("pdf-page", image, TextureOptions::LINEAR))),
                Err(why) => self.about = Some(Err(crate::document::explain(en, &why).map_or(why, str::to_owned))),
            }
        }
        let page = self.page;
        if self.drawing.is_none() && self.shot.as_ref().is_none_or(|s| s.0 != page) {
            let (tx, rx) = channel();
            let (file, password) = (self.plan.files[0].clone(), self.plan.password.clone());
            thread::spawn(move || {
                let made = super::open_pdf(&file, &password, en).and_then(|doc| {
                    let img = super::render::render_page(&file, &doc, page, 100, &AtomicBool::new(false))?;
                    Ok(ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], &img))
                });
                let _ = tx.send(made);
            });
            self.drawing = Some((page, rx));
        }
        let Some((shown, texture)) = &self.shot else {
            ui.spinner();
            return;
        };
        if *shown != page {
            ui.spinner();
            return;
        }
        let size = texture.size_vec2();
        let k = (ui.available_width().min(720.) / size.x).min(1.);
        let (rect, resp) = ui.allocate_exact_size(size * k, Sense::click_and_drag());
        let resp = resp.on_hover_cursor(eframe::egui::CursorIcon::Crosshair);
        let p = ui.painter_at(rect);
        p.image(texture.id(), rect, eframe::egui::Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)), Color32::WHITE);
        let part = |at: eframe::egui::Pos2| (((at.x - rect.left()) / rect.width()).clamp(0., 1.), ((at.y - rect.top()) / rect.height()).clamp(0., 1.));
        let place = |b: &PdfBox| eframe::egui::Rect::from_min_size(rect.min + vec2(b.x * rect.width(), b.y * rect.height()), vec2(b.w * rect.width(), b.h * rect.height()));
        if self.plan.action == Action::Draw {
            // Points of the paper on the screen: the picture has 100 of them for an inch.
            let unit = k * 100. / 72.;
            self.marks(ui, &resp, &p, rect, unit);
            return;
        }
        let mut gone = None;
        for (i, b) in self.plan.redact_boxes.iter().enumerate().filter(|(_, b)| b.page == page || b.page == 0) {
            let r = place(b);
            p.rect_filled(r, 0, Color32::from_black_alpha(215));
            let hot = ui.input(|i| i.pointer.hover_pos()).is_some_and(|at| r.contains(at));
            if hot {
                p.rect_stroke(r, 0, Stroke::new(2.0_f32, RED), eframe::egui::StrokeKind::Outside);
                if resp.clicked() {
                    gone = Some(i);
                }
            }
        }
        if let Some(i) = gone {
            self.plan.redact_boxes.remove(i);
        }
        if resp.drag_started() {
            self.drag_start = ui.input(|i| i.pointer.press_origin()).map(part);
        }
        if let (Some((sx, sy)), Some(at)) = (self.drag_start, resp.interact_pointer_pos()) {
            let (ex, ey) = part(at);
            let made = PdfBox { page, x: sx.min(ex), y: sy.min(ey), w: (ex - sx).abs(), h: (ey - sy).abs() };
            p.rect_filled(place(&made), 0, Color32::from_black_alpha(150));
            if resp.drag_stopped() {
                self.drag_start = None;
                if made.w * rect.width() > 3. && made.h * rect.height() > 3. {
                    self.plan.redact_boxes.push(made);
                }
            }
        }
        if !self.plan.redact_boxes.is_empty() {
            ui.horizontal(|ui| {
                ui.label(format!("{} {}", t("Označených míst:", "Marked places:"), self.plan.redact_boxes.len()));
                if ui.small_button(t("Zrušit všechna", "Clear all")).clicked() {
                    self.plan.redact_boxes.clear();
                }
                ui.colored_label(MUTED, t("Kliknutím na místo ho zrušíš.", "Click a place to remove it."));
            });
        }
    }

    fn pens(&mut self, ui: &mut Ui, en: bool) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        if self.pen.size == 0. {
            self.pen = Mark { color: [220, 38, 38], size: 14., ..Default::default() };
        }
        let old = self.pen.pen;
        ui.horizontal_wrapped(|ui| {
            for (pen, cs, name) in PENS {
                ui.selectable_value(&mut self.pen.pen, pen, t(cs, name));
            }
        });
        let pen = self.pen.pen;
        if pen != old {
            // Letters are measured by their height, lines by their width.
            match (old == Pen::Text, pen == Pen::Text) {
                (true, false) => self.pen.size = 2.,
                (false, true) => self.pen.size = 14.,
                _ => {}
            }
            if pen == Pen::Highlight {
                self.pen.color = [255, 214, 10];
            } else if old == Pen::Highlight {
                self.pen.color = [220, 38, 38];
            }
        }
        ui.horizontal_wrapped(|ui| {
            if pen != Pen::White {
                ui.color_edit_button_srgb(&mut self.pen.color);
            }
            if pen == Pen::Text {
                ui.add(DragValue::new(&mut self.pen.size).range(4.0..=200.0).speed(0.3).suffix(" b."));
                ui.add(TextEdit::multiline(&mut self.pen.text).margin(eframe::egui::Margin::symmetric(8, 6)).desired_rows(1).desired_width(300.).hint_text(crate::form::hint(t("Napiš text a klikni na stránku", "Type the text and click the page"))));
            } else if !matches!(pen, Pen::Highlight | Pen::White) {
                ui.add(DragValue::new(&mut self.pen.size).range(0.3..=40.0).speed(0.1).suffix(" b."));
            }
            let page = self.page;
            if ui.add_enabled(self.plan.marks.iter().any(|m| m.page == page), eframe::egui::Button::new(t("Vrátit poslední", "Undo the last"))).clicked()
                && let Some(i) = self.plan.marks.iter().rposition(|m| m.page == page)
            {
                self.plan.marks.remove(i);
            }
        });
        if pen == Pen::White {
            ui.colored_label(MUTED, t("Zabílení text jen zakryje, v souboru zůstane. Tajné věci patří do Bezpečného začernění.", "Whiteout only covers the text, it stays in the file. For secrets use the irreversible redaction."));
        }
    }

    /// Shows what is on the page and adds what the mouse draws.
    fn marks(&mut self, ui: &Ui, resp: &eframe::egui::Response, p: &eframe::egui::Painter, rect: eframe::egui::Rect, unit: f32) {
        let part = |at: eframe::egui::Pos2| (((at.x - rect.left()) / rect.width()).clamp(0., 1.), ((at.y - rect.top()) / rect.height()).clamp(0., 1.));
        let place = |b: &(f32, f32)| rect.min + vec2(b.0 * rect.width(), b.1 * rect.height());
        let show = |m: &Mark| {
            let [r, g, b] = m.color;
            let color = Color32::from_rgb(r, g, b);
            let points: Vec<_> = m.points.iter().map(place).collect();
            let (Some(&a), Some(&z)) = (points.first(), points.last()) else { return };
            let area = eframe::egui::Rect::from_two_pos(a, z);
            let line = Stroke::new((m.size * unit).max(0.5), color);
            match m.pen {
                Pen::Text => {
                    for (i, row) in m.text.lines().enumerate() {
                        // The font of the app has its baseline at 0.95 of the size as well.
                        p.text(a + vec2(0., i as f32 * 1.25 * m.size * unit), eframe::egui::Align2::LEFT_TOP, row, FontId::proportional(m.size * unit), color);
                    }
                }
                Pen::Highlight => _ = p.rect_filled(area, 0, color.gamma_multiply(0.38)),
                Pen::White => _ = p.rect_filled(area, 0, Color32::WHITE),
                Pen::Frame => _ = p.rect_stroke(area, 0, line, eframe::egui::StrokeKind::Middle),
                Pen::Circle => _ = p.add(eframe::egui::epaint::EllipseShape::stroke(area.center(), area.size() / 2., line)),
                Pen::Free | Pen::Line => _ = p.add(eframe::egui::Shape::line(points, line)),
                Pen::Arrow => {
                    let [l, r] = head((a.x, a.y), (z.x, z.y), (m.size * 4.).max(9.) * unit);
                    p.line_segment([a, z], line);
                    p.add(eframe::egui::Shape::line(vec![pos2(l.0, l.1), z, pos2(r.0, r.1)], line));
                }
            }
        };
        for mark in self.plan.marks.iter().filter(|m| m.page == self.page) {
            show(mark);
        }
        let now = |points: Vec<(f32, f32)>, pen: &Mark, page| Mark { page, points, ..pen.clone() };
        if self.pen.pen == Pen::Text {
            if let Some(at) = resp.hover_pos().map(part).filter(|_| !self.pen.text.trim().is_empty()) {
                let mark = now(vec![at], &self.pen, self.page);
                show(&mark);
                if resp.clicked() || resp.drag_stopped() {
                    self.plan.marks.push(mark);
                }
            }
            return;
        }
        if resp.drag_started() {
            self.path = ui.input(|i| i.pointer.press_origin()).map(part).into_iter().collect();
        }
        let Some(at) = resp.interact_pointer_pos().map(part) else { return };
        if self.path.is_empty() {
            if self.pen.pen == Pen::Free && resp.clicked() {
                self.plan.marks.push(now(vec![at], &self.pen, self.page));
            }
            return;
        }
        if self.pen.pen == Pen::Free {
            if self.path.last() != Some(&at) && self.path.len() < 20_000 {
                self.path.push(at);
            }
        } else {
            self.path.truncate(1);
            self.path.push(at);
        }
        let mark = now(self.path.clone(), &self.pen, self.page);
        show(&mark);
        if resp.drag_stopped() {
            self.path.clear();
            let (a, z) = (mark.points[0], mark.points[mark.points.len() - 1]);
            if self.pen.pen == Pen::Free || (a.0 - z.0).abs() + (a.1 - z.1).abs() > 0.004 {
                self.plan.marks.push(mark);
            }
        }
    }

    /// The form of the PDF with a field for each of its fields.
    fn form_view(&mut self, ui: &mut Ui, en: bool) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        let about = match &mut self.about {
            Some(Ok(about)) => about,
            Some(Err(why)) => {
                ui.colored_label(RED, why.as_str());
                return;
            }
            None => return,
        };
        if about.fields.is_empty() {
            ui.colored_label(MUTED, t("Tohle PDF nemá žádná pole k vyplnění.", "This PDF has no fields to fill in."));
            return;
        }
        for (i, (field, value)) in about.fields.iter().zip(&mut about.values).enumerate() {
            ui.add_enabled_ui(!field.read_only && field.field_type != "Sig", |ui| {
                ui.horizontal(|ui| {
                    crate::form::title(ui, &field.name);
                    if field.is_checkbox {
                        let mut on = super::forms::is_truthy(value) || !value.is_empty() && value != "Off";
                        if ui.checkbox(&mut on, "").changed() {
                            *value = if on { "true" } else { "false" }.into();
                        }
                    } else if !field.options.is_empty() {
                        ComboBox::from_id_salt(("pdf-field", i)).width(260.).selected_text(value.as_str()).show_ui(ui, |ui| {
                            for option in &field.options {
                                ui.selectable_value(value, option.clone(), option);
                            }
                        });
                    } else {
                        ui.add(TextEdit::singleline(value).margin(Margin::symmetric(9, 6)).desired_width(ui.available_width().min(360.) - 12.));
                    }
                });
            });
        }
        self.plan.form_fields = about.fields.iter().zip(&about.values).filter(|(f, v)| !f.read_only && f.field_type != "Sig" && f.value != **v).map(|(f, v)| (f.name.clone(), v.clone())).collect();
    }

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

    fn pick(&mut self, kind: PickKind, multi: bool, allow_images: bool) {
        if self.picking.is_some() {
            return;
        }
        let (tx, rx) = channel();
        thread::spawn(move || {
            let mut dlg = rfd::FileDialog::new();
            dlg = if allow_images {
                dlg.add_filter("PDF / Images", &["pdf", "png", "jpg", "jpeg", "webp", "bmp"])
            } else {
                dlg.add_filter("PDF", &["pdf"])
            };
            let picked = if multi {
                dlg.pick_files().unwrap_or_default()
            } else {
                dlg.pick_file().into_iter().collect()
            };
            let _ = tx.send((kind, picked));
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

        if let Some((kind, paths)) = poll(&mut self.picking)
            && !paths.is_empty()
        {
            match kind {
                PickKind::MainFiles => self.plan.files = paths,
                PickKind::OtherFile => self.plan.other_file = paths.into_iter().next(),
            }
            self.out = None;
        }
        if let Some(dropped) = ui.input(|i| i.raw.dropped_files.iter().find_map(|f| f.path.clone()))
            && self.working.is_none()
        {
            if matches!(self.plan.action, Action::Compare | Action::Letterhead) && !self.plan.files.is_empty() {
                self.plan.other_file = Some(dropped);
            } else if self.plan.action == Action::SearchMulti {
                self.plan.files.push(dropped);
            } else {
                self.plan.files = vec![dropped];
            }
            self.out = None;
        }
        if let Some(ans) = poll(&mut self.working) {
            if let Ok(ref o) = ans
                && let Some(ref img) = o.preview
            {
                let ci = ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                self.preview_tex = Some(ui.ctx().load_texture("pdf-plus-preview", ci, TextureOptions::LINEAR));
            }
            self.out = Some(ans);
        }
        if self.active() {
            ui.ctx().request_repaint_after(Duration::from_millis(70));
        }

        let title = |a: Action| ACTIONS.iter().find(|x| x.0 == a).map_or("", |x| t(x.1, x.2));
        ui.horizontal(|ui| {
            crate::form::title(ui, t("Co chceš udělat", "What to do"));
            ComboBox::from_id_salt("pdf-plus-action")
                .width(310.)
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

        self.look(ui, en);
        ui.add_space(4.);
        let mut pick_req: Option<(PickKind, bool, bool)> = None;
        ui.add_enabled_ui(self.working.is_none(), |ui| {
            // File selectors
            ui.horizontal_wrapped(|ui| {
                let multi = self.plan.action == Action::SearchMulti;
                if ui.button(if multi { t("Vybrat PDF soubory…", "Select PDF files…") } else { t("Vybrat PDF…", "Select PDF…") }).clicked() {
                    pick_req = Some((PickKind::MainFiles, multi, false));
                }
                if self.plan.files.is_empty() {
                    ui.label(RichText::new(t("Vyber nebo sem přetáhni PDF", "Choose or drop a PDF file")).color(HINT));
                } else if self.plan.files.len() == 1 {
                    ui.label(self.plan.files[0].file_name().unwrap_or_default().to_string_lossy().into_owned());
                } else {
                    ui.label(format!("{} {}", self.plan.files.len(), t("souborů", "files")));
                }
            });

            if matches!(self.plan.action, Action::Compare | Action::Letterhead) {
                ui.horizontal_wrapped(|ui| {
                    let is_lh = self.plan.action == Action::Letterhead;
                    let label = if is_lh {
                        t("Hlavičkový papír (PDF/obrázek)…", "Letterhead (PDF/image)…")
                    } else {
                        t("Druhé PDF k porovnání…", "Second PDF to compare…")
                    };
                    if ui.button(label).clicked() {
                        pick_req = Some((PickKind::OtherFile, false, is_lh));
                    }
                    if let Some(ref other) = self.plan.other_file {
                        ui.label(other.file_name().unwrap_or_default().to_string_lossy().into_owned());
                    }
                });
            }

            ui.horizontal_wrapped(|ui| {
                ui.label(t("Heslo (volitelné):", "Password (optional):"));
                ui.add(TextEdit::singleline(&mut self.plan.password).margin(eframe::egui::Margin::symmetric(8, 6)).password(true).desired_width(140.));
                if !matches!(
                    self.plan.action,
                    Action::Draw | Action::SearchMulti | Action::FormsInspect | Action::FormsFill | Action::BookmarksList | Action::BookmarksEdit | Action::SplitByBookmarks | Action::SplitBySize | Action::LinksComments | Action::Compare
                ) {
                    ui.label(t("Stránky:", "Pages:"));
                    ui.add(TextEdit::singleline(&mut self.plan.pages).margin(eframe::egui::Margin::symmetric(8, 6)).desired_width(110.).hint_text(crate::form::hint(t("vše (1-3, 5)", "all (1-3, 5)"))));
                }
            });

            match self.plan.action {
                Action::Redact => {
                    ui.label(RichText::new(t("Stránky se převedou na obrázek, metadata, komentáře, přílohy i formuláře se smažou.", "Pages are rasterized to pixels; metadata, comments, attachments and forms are stripped.")).color(MUTED).size(12.));
                    ui.label(t("Text k začernění (každý řádek zvlášť):", "Text to redact (one phrase per line):"));
                    ui.add(TextEdit::multiline(&mut self.plan.redact_query).margin(eframe::egui::Margin::symmetric(8, 6)).desired_rows(2).hint_text(crate::form::hint(t("např. rodné číslo nebo tajné slovo", "e.g. confidential phrase"))).desired_width(ui.available_width().clamp(200., 460.)));
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut self.plan.redact_case_sensitive, t("Rozlišovat velikost", "Case sensitive"));
                        ui.checkbox(&mut self.plan.redact_all_pages, t("Převést všechny stránky na obrázek", "Rasterize all pages"));
                        ui.label("DPI:");
                        ui.add(DragValue::new(&mut self.plan.render_dpi).range(96..=300));
                    });
                }
                Action::SearchMulti => {
                    ui.horizontal(|ui| {
                        ui.label(t("Hledat:", "Search:"));
                        ui.add(TextEdit::singleline(&mut self.plan.search_query).margin(eframe::egui::Margin::symmetric(8, 6)).desired_width(260.));
                    });
                }
                Action::FormsFill => {
                    ui.checkbox(&mut self.plan.form_flatten, t("Vyplněné hodnoty už nepůjde změnit", "Filled values cannot be changed later"));
                }
                Action::BookmarksEdit => {
                }
                Action::SplitByBookmarks => {
                    ui.horizontal(|ui| {
                        ui.label(t("Rozdělit podle úrovně:", "Split at level:"));
                        ui.add(DragValue::new(&mut self.plan.split_level).range(1..=6));
                    });
                }
                Action::SplitBySize => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("Cílová velikost části:", "Target part size:"));
                        ui.add(DragValue::new(&mut self.plan.target_size_kb).range(10..=500_000).suffix(" kB"));
                    });
                }
                Action::Letterhead => {
                    ui.horizontal(|ui| {
                        ui.label(t("Průhlednost hlavičky:", "Letterhead opacity:"));
                        ui.add(Slider::new(&mut self.plan.letterhead_opacity, 0.1..=1.0));
                    });
                }
                Action::RemoveBlank => {
                    ui.horizontal(|ui| {
                        ui.label(t("Práh bílé plochy:", "White ratio threshold:"));
                        ui.add(Slider::new(&mut self.plan.blank_threshold, 0.85..=0.999));
                    });
                }
                Action::Compare | Action::Grayscale | Action::Invert | Action::ScanEffect | Action::Rasterize | Action::LongImage => {
                    ui.horizontal(|ui| {
                        ui.label("DPI:");
                        ui.add(Slider::new(&mut self.plan.render_dpi, 72..=240));
                    });
                }
                _ => {}
            }
        });
        if !self.plan.files.is_empty() && self.working.is_none() {
            match self.plan.action {
                Action::FormsFill => self.form_view(ui, en),
                Action::BookmarksEdit | Action::SplitByBookmarks => {
                    if let Some(Ok(about)) = &mut self.about {
                        if about.marks.is_empty() {
                            about.marks.push(vec!["1".into(), String::new(), "1".into()]);
                        }
                        let columns = ["#Úroveň|Level", "Název|Title", "#Stránka|Page"];
                        crate::form::table(ui, en, eframe::egui::Id::new("pdf-marks"), &columns, &mut about.marks);
                        let rows = about.marks.iter().filter(|m| !m[1].trim().is_empty()).map(|m| format!("{}|{}|{}", m[0].trim(), m[1].trim().replace('|', "/"), m[2].trim()));
                        self.plan.bookmarks_text = rows.collect::<Vec<_>>().join("\n");
                    } else if let Some(Err(why)) = &self.about {
                        ui.colored_label(RED, why.as_str());
                    }
                }
                _ => {}
            }
        }
        if let Some((kind, multi, allow_img)) = pick_req {
            self.pick(kind, multi, allow_img);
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
                        eframe::egui::Frame::new()
                            .fill(Color32::from_rgba_unmultiplied(245, 190, 88, 28))
                            .inner_margin(Margin::same(8))
                            .show(ui, |ui| {
                                ui.add(Label::new(RichText::new(warn).color(AMBER).size(12.5)).wrap());
                            });
                        ui.add_space(4.);
                    }
                    if !out.note.is_empty() {
                        ui.label(RichText::new(&out.note).color(accent).strong());
                    }
                    if !out.text.is_empty() {
                        ScrollArea::vertical().max_height(180.).show(ui, |ui| {
                            let mut buf = out.text.clone();
                            ui.add(TextEdit::multiline(&mut buf).margin(eframe::egui::Margin::symmetric(8, 6)).font(FontId::monospace(12.)).desired_width(f32::INFINITY));
                        });
                    }
                    if !out.files.is_empty() {
                        ui.label(RichText::new(t("Uložené soubory:", "Saved files:")).color(MUTED).size(12.));
                        for f in out.files.iter().take(8) {
                            let name = f.file_name().unwrap_or_default().to_string_lossy();
                            if ui.button(format!("{} {name}", t("Otevřít:", "Open:"))).clicked() {
                                let _ = crate::system::explore(f, true);
                            }
                        }
                    }
                }
                Err(e) => {
                    ui.add(Label::new(RichText::new(e).color(RED)).wrap());
                }
            }
        }

        // The page is long, so the buttons stay above it.
        if matches!(self.plan.action, Action::Redact | Action::Draw) && !self.plan.files.is_empty() && self.working.is_none() {
            ui.add_space(4.);
            self.page_view(ui, en);
            return;
        }
        if let Some(ref tex) = self.preview_tex {
            ui.add_space(6.);
            let max_w = ui.available_width().clamp(120., 460.);
            let sz = tex.size_vec2();
            let scale = (max_w / sz.x.max(1.)).min(300. / sz.y.max(1.));
            let img_sz = vec2(sz.x * scale, sz.y * scale);
            let (rect, resp) = ui.allocate_exact_size(img_sz, Sense::click_and_drag());
            ui.painter().image(tex.id(), rect, eframe::egui::Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)), Color32::WHITE);
            let _ = resp;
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
