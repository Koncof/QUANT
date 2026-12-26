//! The screen of the image editing tools with live preview, interactive mouse
//! crop/redact dragging, and batch processing for multiple files.
use super::{
    Blend,
    Action, AsciiRamp, BalanceMethod, CanvasKind, FilterKind, FrameKind, IdSpec, NormRect, Out,
    OutputFormat, Plan, RedactMode, ResizeMode, SocialPreset, TextPos, apply,
};
use eframe::egui::{
    Color32, ColorImage, ComboBox, DragValue, FontId, Label, Margin, RichText, ScrollArea,
    Sense, Slider, Stroke, TextEdit, TextureHandle, TextureOptions, Ui, pos2,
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
const MUTED: Color32 = Color32::from_rgb(182, 182, 191);
const HINT: Color32 = Color32::from_rgb(110, 110, 120);

type Group = (&'static str, &'static str, &'static [(Action, &'static str, &'static str)]);
const GROUPS: &[Group] = &[
    ("Velikost a ořez", "Size and crop", &[
        (Action::ResizeCrop, "Ořez, velikost, cílová velikost, doklad", "Crop, size, target KB, ID"),
    ]),
    ("Text a vodoznak", "Text and watermark", &[
        (Action::AddText, "Přidat text", "Add text"),
        (Action::Caption, "Popisek pod obrázkem", "Caption bar"),
        (Action::WatermarkText, "Vodoznak textem", "Text watermark"),
        (Action::WatermarkLogo, "Vodoznak logem", "Logo watermark"),
        (Action::Meme, "Meme generátor", "Meme generator"),
    ]),
    ("Úpravy a filtry", "Adjustments and filters", &[
        (Action::Adjust, "Jas, kontrast, křivky, efekty, pozadí", "Tone, curves, effects, bg"),
        (Action::AutoWhiteBalance, "Automatické vyvážení bílé", "Auto white balance"),
    ]),
    ("Skládání", "Compositing", &[
        (Action::Collage, "Koláž", "Collage"),
        (Action::StitchHorizontal, "Spojit vedle sebe", "Stitch horizontally"),
        (Action::StitchVertical, "Spojit pod sebe", "Stitch vertically"),
        (Action::ContactSheet, "Arch náhledů", "Contact sheet"),
        (Action::SplitTiles, "Rozdělit na dílky", "Split into tiles"),
        (Action::SpriteSheet, "Sprite sheet + JSON", "Sprite sheet + JSON"),
        (Action::CompareBeforeAfter, "Porovnání před a po", "Before / after compare"),
    ]),
    ("Rámečky", "Frames", &[
        (Action::Frame, "Okna, zařízení, polaroid, okraj, rohy", "Windows, devices, polaroid, corners"),
    ]),
    ("Soukromí a metadata", "Privacy and metadata", &[
        (Action::Redact, "Začernění a rozmazání oblasti", "Redact and blur region"),
        (Action::ExifView, "Zobrazit EXIF metadata", "View EXIF metadata"),
        (Action::StripMetadata, "Odstranit všechna metadata", "Strip all metadata"),
        (Action::StripGps, "Odstranit pouze GPS", "Strip GPS only"),
    ]),
    ("Ikony a GIF", "Icons and GIF", &[
        (Action::FaviconIco, "Favicon / ICO (více velikostí)", "Favicon / ICO (multi-size)"),
        (Action::AppIcons, "Sada ikon aplikace", "App icon pack"),
        (Action::GifFromImages, "GIF z obrázků", "GIF from images"),
        (Action::GifExtractFrames, "Snímky z GIFu", "Extract GIF frames"),
        (Action::GifEdit, "Rychlost a velikost GIFu", "GIF speed and size"),
    ]),
    ("Vytvoření a převod", "Generate and convert", &[
        (Action::GenerateCanvas, "Pozadí, přechod a vzor", "Background, gradient, pattern"),
        (Action::SvgToPng, "SVG na PNG", "SVG to PNG"),
        (Action::ImageToBase64, "Obrázek na Base64", "Image to Base64"),
        (Action::Base64ToImage, "Base64 na obrázek", "Base64 to image"),
        (Action::ImageToAscii, "Obrázek ze znaků (ASCII)", "Image to ASCII art"),
    ]),
];

type Answer = Result<Out, String>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PickKind {
    Main,
    Logo,
    Second,
}

#[derive(Default)]
pub struct Panel {
    plan: Plan,
    working: Option<(bool, Receiver<Answer>)>, // (is_save, rx)
    picking: Option<Receiver<(PickKind, Vec<PathBuf>)>>,
    cancel: Arc<AtomicBool>,
    done_plan: Option<(Plan, bool)>,
    out: Option<Answer>,
    preview_tex: Option<TextureHandle>,
    drag_start: Option<eframe::egui::Pos2>,
    saved_msg: Option<Result<Vec<PathBuf>, String>>,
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
    GROUPS.iter().flat_map(|g| g.2).map(|a| (a.1, a.2)).collect()
}

impl Panel {
    pub fn active(&self) -> bool {
        self.working.is_some() || self.picking.is_some()
    }

    /// Chooses an action by its place in `actions`.
    pub fn choose(&mut self, idx: usize) -> Option<&'static str> {
        let (a, _, en) = GROUPS.iter().flat_map(|g| g.2).nth(idx)?;
        self.plan.action = *a;
        self.done_plan = None;
        self.out = None;
        self.preview_tex = None;
        Some(en)
    }

    fn pick(&mut self, kind: PickKind, multi: bool) {
        if self.picking.is_some() {
            return;
        }
        let (tx, rx) = channel();
        thread::spawn(move || {
            let dlg = rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "webp", "bmp", "gif", "svg"]);
            let res = if multi { dlg.pick_files().unwrap_or_default() } else { dlg.pick_file().map(|p| vec![p]).unwrap_or_default() };
            let _ = tx.send((kind, res));
        });
        self.picking = Some(rx);
    }

    fn kick(&mut self, output: &Path, save: bool, en: bool) {
        self.cancel = Arc::default();
        let (plan, out_dir, cancel) = (self.plan.clone(), output.to_owned(), self.cancel.clone());
        let (tx, rx) = channel();
        thread::spawn(move || {
            let _ = tx.send(apply(&plan, &out_dir, save, en, &cancel));
        });
        self.working = Some((save, rx));
    }

    fn needs_preview_refresh(&self, en: bool) -> bool {
        let has_input = !self.plan.files.is_empty()
            || matches!(self.plan.action, Action::GenerateCanvas | Action::SvgToPng | Action::Base64ToImage);
        if !has_input {
            return false;
        }
        !matches!(&self.done_plan, Some((p, lang)) if *p == self.plan && *lang == en)
    }

    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        if let Some((kind, paths)) = poll(&mut self.picking)
            && !paths.is_empty()
        {
            match kind {
                PickKind::Main => {
                    if self.plan.action.supports_multi() {
                        self.plan.files.extend(paths);
                    } else {
                        self.plan.files = paths[..1].to_vec();
                    }
                }
                PickKind::Logo => self.plan.logo_file = paths.into_iter().next(),
                PickKind::Second => self.plan.second_file = paths.into_iter().next(),
            }
            self.done_plan = None;
            self.saved_msg = None;
        }
        let dropped: Vec<PathBuf> = ui.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() && self.working.is_none() {
            if self.plan.action.supports_multi() {
                self.plan.files.extend(dropped);
            } else {
                self.plan.files = dropped[..1].to_vec();
            }
            self.done_plan = None;
            self.saved_msg = None;
        }
        if let Some((is_save, rx)) = self.working.take() {
            match rx.try_recv() {
                Ok(ans) => {
                    if is_save {
                        self.saved_msg = Some(ans.as_ref().map(|o| o.files.clone()).map_err(Clone::clone));
                    }
                    if let Ok(ref o) = ans
                        && let Some(ref img) = o.preview
                    {
                        let ci = ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                        self.preview_tex = Some(ui.ctx().load_texture("image-edit-preview", ci, TextureOptions::LINEAR));
                    }
                    self.done_plan = Some((self.plan.clone(), en));
                    self.out = Some(ans);
                }
                Err(TryRecvError::Empty) => self.working = Some((is_save, rx)),
                Err(TryRecvError::Disconnected) => {
                    self.done_plan = Some((self.plan.clone(), en));
                }
            }
        }
        if self.active() {
            ui.ctx().request_repaint_after(Duration::from_millis(70));
        }

        let title = |a: Action| GROUPS.iter().flat_map(|g| g.2).find(|x| x.0 == a).map_or("", |x| t(x.1, x.2));
        ui.horizontal(|ui| {
            crate::form::title(ui, t("Co chceš udělat", "What to do"));
            ComboBox::from_id_salt("img-edit-action")
                .width(300.)
                .height(440.)
                .selected_text(title(self.plan.action))
                .show_ui(ui, |ui| {
                    for (cs, text, actions) in GROUPS {
                        ui.label(RichText::new(t(cs, text)).size(12.).color(MUTED));
                        for (action, cs, text) in *actions {
                            ui.selectable_value(&mut self.plan.action, *action, t(cs, text));
                        }
                    }
                });
        });

        ui.add_space(4.);
        self.draw_inputs(ui, en);
        self.draw_options(ui, en);

        // Live preview refreshes automatically whenever the plan changes (skip empty SVG/Base64 on initial open).
        let skip_empty_auto = matches!(self.plan.action, Action::SvgToPng | Action::Base64ToImage)
            && self.plan.text.trim().is_empty()
            && self.plan.files.is_empty();
        if self.working.is_none() && !skip_empty_auto && self.needs_preview_refresh(en) {
            self.kick(output, false, en);
        }

        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            if self.working.is_some() {
                ui.spinner();
                if ui.button(t("Zrušit", "Cancel")).clicked() {
                    self.cancel.store(true, SeqCst);
                }
            } else {
                let save_lbl = match self.plan.action {
                    Action::ExifView => t("Zobrazit EXIF", "View EXIF"),
                    Action::ImageToBase64 => t("Převést na Base64", "Convert to Base64"),
                    Action::ImageToAscii => t("Převést na znaky", "Convert to ASCII"),
                    _ if self.plan.files.len() > 1 => t("Uložit všechny", "Save all"),
                    _ => t("Uložit výsledek", "Save result"),
                };
                if crate::form::button(ui, save_lbl, accent, true) {
                    self.kick(output, true, en);
                }
                if !matches!(self.plan.action, Action::ExifView | Action::ImageToBase64 | Action::ImageToAscii | Action::FaviconIco | Action::AppIcons | Action::GifFromImages | Action::GifExtractFrames | Action::GifEdit | Action::SvgToPng) {
                    for (fmt, lbl) in [(OutputFormat::Png, "PNG"), (OutputFormat::Jpg, "JPG"), (OutputFormat::Webp, "WebP"), (OutputFormat::Bmp, "BMP")] {
                        ui.selectable_value(&mut self.plan.output_format, fmt, lbl);
                    }
                }
            }
        });

        if let Some(res) = &self.saved_msg {
            match res {
                Ok(files) => {
                    for p in files.iter().take(6) {
                        let name = p.file_name().unwrap_or_default().to_string_lossy();
                        if ui.button(format!("{} {name}", t("Otevřít:", "Open:"))).clicked() {
                            let _ = crate::system::explore(p, true);
                        }
                    }
                    if files.len() > 6 {
                        ui.colored_label(MUTED, format!("+ {}", files.len() - 6));
                    }
                }
                Err(e) => { ui.colored_label(RED, e); }
            }
        }
        if let Some(Err(e)) = &self.out {
            ui.colored_label(RED, e);
        } else if let Some(Ok(o)) = &self.out {
            if !o.note.is_empty() {
                ui.colored_label(MUTED, &o.note);
            }
            if !o.text.is_empty() && matches!(self.plan.action, Action::ExifView | Action::ImageToBase64 | Action::ImageToAscii | Action::SpriteSheet) {
                ui.horizontal(|ui| {
                    if ui.button(t("Kopírovat text", "Copy text")).clicked() {
                        ui.ctx().copy_text(o.text.clone());
                    }
                });
                ScrollArea::vertical().id_salt("img-edit-txt").max_height(180.).show(ui, |ui| {
                    let end = o.text.char_indices().nth(20_000).map_or(o.text.len(), |(i, _)| i);
                    ui.add(Label::new(RichText::new(&o.text[..end]).font(FontId::monospace(11.5))).wrap().selectable(true));
                });
            }
        }

        // Live preview image with interactive drag box for Crop and Redact.
        if let Some(tex) = &self.preview_tex {
            let size = tex.size_vec2();
            let max_w = ui.available_width().clamp(120., 680.);
            let max_h = 340.;
            let scale = (max_w / size.x.max(1.)).min(max_h / size.y.max(1.)).min(1.);
            let draw_sz = size * scale;
            let interactive = matches!(self.plan.action, Action::ResizeCrop if self.plan.resize_mode == ResizeMode::Crop)
                || self.plan.action == Action::Redact;
            let (rect, resp) = ui.allocate_exact_size(draw_sz, if interactive { Sense::drag() } else { Sense::hover() });
            ui.painter().image(tex.id(), rect, eframe::egui::Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)), Color32::WHITE);
            if interactive {
                if resp.drag_started()
                    && let Some(p) = resp.interact_pointer_pos()
                {
                    self.drag_start = Some(p);
                }
                if resp.dragged()
                    && let (Some(a), Some(b)) = (self.drag_start, resp.interact_pointer_pos())
                {
                    let x0 = ((a.x.min(b.x) - rect.left()) / rect.width().max(1.)).clamp(0., 1.);
                    let y0 = ((a.y.min(b.y) - rect.top()) / rect.height().max(1.)).clamp(0., 1.);
                    let x1 = ((a.x.max(b.x) - rect.left()) / rect.width().max(1.)).clamp(0., 1.);
                    let y1 = ((a.y.max(b.y) - rect.top()) / rect.height().max(1.)).clamp(0., 1.);
                    let nr = NormRect { x: x0, y: y0, w: (x1 - x0).max(0.02), h: (y1 - y0).max(0.02) };
                    let sel = eframe::egui::Rect::from_min_max(
                        pos2(rect.left() + nr.x * rect.width(), rect.top() + nr.y * rect.height()),
                        pos2(rect.left() + (nr.x + nr.w) * rect.width(), rect.top() + (nr.y + nr.h) * rect.height()),
                    );
                    ui.painter().rect_stroke(sel, 0., Stroke::new(2_f32, accent), eframe::egui::StrokeKind::Inside);
                }
                if resp.drag_stopped()
                    && let (Some(a), Some(b)) = (self.drag_start.take(), resp.interact_pointer_pos())
                {
                    let x0 = ((a.x.min(b.x) - rect.left()) / rect.width().max(1.)).clamp(0., 1.);
                    let y0 = ((a.y.min(b.y) - rect.top()) / rect.height().max(1.)).clamp(0., 1.);
                    let x1 = ((a.x.max(b.x) - rect.left()) / rect.width().max(1.)).clamp(0., 1.);
                    let y1 = ((a.y.max(b.y) - rect.top()) / rect.height().max(1.)).clamp(0., 1.);
                    if x1 - x0 > 0.02 && y1 - y0 > 0.02 {
                        let nr = NormRect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }.clamped();
                        if self.plan.action == Action::Redact {
                            self.plan.redact_rects.push(nr);
                        } else {
                            self.plan.crop_rect = nr;
                        }
                        self.done_plan = None;
                    }
                }
            }
        }
    }

    fn draw_inputs(&mut self, ui: &mut Ui, en: bool) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        let action = self.plan.action;
        if !matches!(action, Action::GenerateCanvas | Action::Base64ToImage) {
            ui.horizontal_wrapped(|ui| {
                if ui.button(if action.supports_multi() { t("Přidat obrázky…", "Add images…") } else { t("Vybrat obrázek…", "Choose image…") }).clicked() {
                    self.pick(PickKind::Main, action.supports_multi());
                }
                if action == Action::WatermarkLogo && ui.button(t("Vybrat logo…", "Choose logo…")).clicked() {
                    self.pick(PickKind::Logo, false);
                }
                if action == Action::CompareBeforeAfter && ui.button(t("Druhý obrázek…", "Second image…")).clicked() {
                    self.pick(PickKind::Second, false);
                }
                if !self.plan.files.is_empty() && ui.button(t("Vymazat", "Clear")).clicked() {
                    self.plan.files.clear();
                    self.preview_tex = None;
                    self.out = None;
                }
                if !self.plan.files.is_empty() {
                    ui.colored_label(MUTED, format!("{} {}", self.plan.files.len(), t("souborů", "files")));
                } else if !matches!(action, Action::SvgToPng | Action::Base64ToImage) {
                    ui.label(RichText::new(t("Vyber nebo sem přetáhni obrázek", "Choose or drop an image here")).color(HINT));
                }
            });
        }
        if matches!(action, Action::SvgToPng | Action::Base64ToImage) {
            let hint = if action == Action::SvgToPng {
                t("Vlož SVG kód nebo vyber soubor .svg", "Paste SVG code or pick an .svg file")
            } else {
                t("Vlož Base64 nebo data:image/png;base64,...", "Paste Base64 or data:image/png;base64,...")
            };
            ScrollArea::vertical().id_salt("img-edit-code").max_height(100.).show(ui, |ui| {
                ui.add(TextEdit::multiline(&mut self.plan.text).code_editor().hint_text(RichText::new(hint).color(HINT)).margin(Margin::symmetric(8, 6)).desired_rows(3).desired_width(f32::INFINITY));
            });
        }
    }

    fn draw_options(&mut self, ui: &mut Ui, en: bool) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        let p = &mut self.plan;
        let hex_edit = |ui: &mut Ui, label: &str, value: &mut String| {
            ui.label(label);
            crate::form::swatch(ui, value);
        };
        ui.horizontal_wrapped(|ui| match p.action {
            Action::ResizeCrop => {
                for (m, cs, eng) in [
                    (ResizeMode::Crop, "Ořez myší", "Crop"),
                    (ResizeMode::Exact, "Rozměry", "Exact"),
                    (ResizeMode::Percent, "%", "%"),
                    (ResizeMode::TargetKb, "Cíl kB", "Target KB"),
                    (ResizeMode::Social, "Sítě", "Social"),
                    (ResizeMode::SquareCrop, "Čtverec (ořez)", "Square crop"),
                    (ResizeMode::SquarePad, "Čtverec (okraj)", "Square pad"),
                    (ResizeMode::IdPhoto, "Doklad", "ID photo"),
                ] {
                    ui.selectable_value(&mut p.resize_mode, m, t(cs, eng));
                }
                ui.end_row();
                match p.resize_mode {
                    ResizeMode::Crop => {
                        ui.label(t("Táhni myší na náhledu pro výběr oblasti.", "Drag on the preview to select a region."));
                        if ui.button(t("Celý obrázek", "Reset")).clicked() {
                            p.crop_rect = NormRect { x: 0., y: 0., w: 1., h: 1. };
                        }
                    }
                    ResizeMode::Exact => {
                        ui.add(DragValue::new(&mut p.width).range(1..=16384).prefix(t("š ", "w ")).suffix(" px"));
                        ui.add(DragValue::new(&mut p.height).range(1..=16384).prefix(t("v ", "h ")).suffix(" px"));
                        ui.checkbox(&mut p.keep_aspect, t("Poměr stran", "Keep ratio"));
                    }
                    ResizeMode::Percent => {
                        ui.add(Slider::new(&mut p.percent, 5.0..=400.0).suffix(" %"));
                    }
                    ResizeMode::TargetKb => {
                        ui.add(DragValue::new(&mut p.target_kb).range(5..=20000).suffix(" kB"));
                        ui.add(DragValue::new(&mut p.min_quality).range(5..=95).prefix(t("min. kvalita ", "min q ")));
                    }
                    ResizeMode::Social => {
                        let sp_label = |sp: SocialPreset| match sp {
                            SocialPreset::IgSquare => t("IG čtverec 1080×1080", "IG square 1080×1080"),
                            SocialPreset::IgPortrait => t("IG portrét 1080×1350", "IG portrait 1080×1350"),
                            SocialPreset::IgStory => "IG/TikTok Story 1080×1920",
                            SocialPreset::XPost => "X post 1600×900",
                            SocialPreset::XHeader => t("X hlavička 1500×500", "X header 1500×500"),
                            SocialPreset::FbPost => "FB post 1200×630",
                            SocialPreset::FbCover => t("FB obálka 1640×624", "FB cover 1640×624"),
                            SocialPreset::LiPost => "LinkedIn 1200×627",
                            SocialPreset::LiBanner => "LinkedIn banner 1584×396",
                            SocialPreset::YtThumb => t("YouTube náhled 1280×720", "YouTube thumbnail 1280×720"),
                            SocialPreset::Pinterest => "Pinterest 1000×1500",
                            SocialPreset::OpenGraph => "Open Graph 1200×630",
                            SocialPreset::YtBanner => "YouTube banner 2560×1440",
                        };
                        ComboBox::from_id_salt("img-social").selected_text(sp_label(p.social_preset)).show_ui(ui, |ui| {
                            for sp in [
                                SocialPreset::IgSquare, SocialPreset::IgPortrait, SocialPreset::IgStory,
                                SocialPreset::XPost, SocialPreset::XHeader, SocialPreset::FbPost,
                                SocialPreset::FbCover, SocialPreset::LiPost, SocialPreset::LiBanner,
                                SocialPreset::YtThumb, SocialPreset::Pinterest, SocialPreset::OpenGraph, SocialPreset::YtBanner,
                            ] {
                                ui.selectable_value(&mut p.social_preset, sp, sp_label(sp));
                            }
                        });
                    }
                    ResizeMode::IdPhoto => {
                        ui.selectable_value(&mut p.id_spec, IdSpec::EuCzPassport, "EU/CZ 35×45 mm");
                        ui.selectable_value(&mut p.id_spec, IdSpec::UsPassport, "US 2×2 in");
                        ui.selectable_value(&mut p.id_spec, IdSpec::CustomMm, t("Vlastní mm", "Custom mm"));
                        if p.id_spec == IdSpec::CustomMm {
                            ui.add(DragValue::new(&mut p.id_mm_w).range(10.0..=200.0).suffix(" mm"));
                            ui.add(DragValue::new(&mut p.id_mm_h).range(10.0..=200.0).suffix(" mm"));
                        }
                    }
                    ResizeMode::SquarePad => hex_edit(ui, t("Pozadí", "Background"), &mut p.bg_hex),
                    ResizeMode::SquareCrop => {}
                }
                ui.end_row();
                ui.label(t("Otočit", "Turn"));
                for (quarters, name) in [(0, "0°"), (1, "90°"), (2, "180°"), (3, "270°")] {
                    ui.selectable_value(&mut p.quarters, quarters, name);
                }
                ui.checkbox(&mut p.mirror, t("Zrcadlit", "Mirror"));
                ui.checkbox(&mut p.upside, t("Převrátit", "Flip"));
            }
            Action::AddText | Action::Caption | Action::WatermarkText => {
                ui.label("Text");
                ui.add(TextEdit::singleline(&mut p.text).margin(eframe::egui::Margin::symmetric(8, 6)).desired_width(210.));
                ui.add(DragValue::new(&mut p.font_size).range(8.0..=240.0).suffix(" px"));
                hex_edit(ui, t("Barva", "Color"), &mut p.color_hex);
                ui.end_row();
                if p.action == Action::Caption {
                    hex_edit(ui, t("Pozadí", "BG"), &mut p.bg_hex);
                } else {
                    ui.add(Slider::new(&mut p.opacity, 0.05..=1.0).text(t("Krytí", "Opacity")));
                    if p.action == Action::WatermarkText {
                        ui.checkbox(&mut p.tiled, t("Dlaždice", "Tiled"));
                    }
                }
                ui.end_row();
                ui.label(t("Umístění:", "Position:"));
                for (pos, cs, eng) in [
                    (TextPos::TopLeft, "Vlevo n.", "Top L"),
                    (TextPos::TopCenter, "Střed n.", "Top C"),
                    (TextPos::TopRight, "Vpravo n.", "Top R"),
                    (TextPos::Center, "Střed", "Center"),
                    (TextPos::BottomLeft, "Vlevo d.", "Bot L"),
                    (TextPos::BottomCenter, "Střed d.", "Bot C"),
                    (TextPos::BottomRight, "Vpravo d.", "Bot R"),
                ] {
                    ui.selectable_value(&mut p.pos, pos, t(cs, eng));
                }
            }
            Action::WatermarkLogo => {
                ui.add(Slider::new(&mut p.logo_scale, 0.05..=0.7).text(t("Velikost", "Scale")));
                ui.add(Slider::new(&mut p.opacity, 0.05..=1.0).text(t("Krytí", "Opacity")));
                ui.checkbox(&mut p.tiled, t("Dlaždice", "Tiled"));
                ui.end_row();
                ui.label(t("Prolnutí", "Blend"));
                for (blend, name) in [(Blend::Normal, t("Obyčejné", "Normal")), (Blend::Multiply, t("Násobit", "Multiply")), (Blend::Screen, t("Zesvětlit", "Screen")), (Blend::Overlay, t("Překrýt", "Overlay"))] {
                    ui.selectable_value(&mut p.blend, blend, name);
                }
            }
            Action::Meme => {
                ui.label(t("Nahoře", "Top"));
                ui.add(TextEdit::singleline(&mut p.text).margin(eframe::egui::Margin::symmetric(8, 6)).desired_width(160.));
                ui.label(t("Dole", "Bottom"));
                ui.add(TextEdit::singleline(&mut p.text_bottom).margin(eframe::egui::Margin::symmetric(8, 6)).desired_width(160.));
                ui.checkbox(&mut p.uppercase, t("VELKÁ", "CAPS"));
            }
            Action::Adjust => {
                ui.add(Slider::new(&mut p.brightness, -100.0..=100.0).text(t("Jas", "Bright")));
                ui.add(Slider::new(&mut p.contrast, -100.0..=100.0).text(t("Kontrast", "Contrast")));
                ui.end_row();
                ui.add(Slider::new(&mut p.saturation, -100.0..=100.0).text(t("Sytost", "Sat")));
                ui.add(Slider::new(&mut p.temperature, -100.0..=100.0).text(t("Teplota", "Temp")));
                ui.end_row();
                ui.add(DragValue::new(&mut p.curve_shadows).range(0..=255).prefix(t("stíny ", "shd ")));
                ui.add(DragValue::new(&mut p.curve_midtones).range(0..=255).prefix(t("středy ", "mid ")));
                ui.add(DragValue::new(&mut p.curve_highlights).range(0..=255).prefix(t("světla ", "hlt ")));
                let filter_label = |f: FilterKind| match f {
                    FilterKind::None => t("Žádný efekt", "None"),
                    FilterKind::Sepia => t("Sépie", "Sepia"),
                    FilterKind::Duotone => "Duotone",
                    FilterKind::Threshold => t("Prahování", "Threshold"),
                    FilterKind::Posterize => t("Posterizace", "Posterize"),
                    FilterKind::Noise => t("Šum / zrno", "Noise / grain"),
                    FilterKind::Vignette => t("Vinětace", "Vignette"),
                    FilterKind::Edges => t("Hrany (Sobel)", "Edges (Sobel)"),
                    FilterKind::Emboss => t("Reliéf", "Emboss"),
                    FilterKind::Sketch => t("Kresba", "Sketch"),
                    FilterKind::Hue => t("Posun odstínu", "Hue shift"),
                    FilterKind::Tint => t("Přebarvit jednou barvou", "Tint with a colour"),
                    FilterKind::ReplaceColor => t("Nahradit barvu", "Replace color"),
                    FilterKind::RemoveSolidBg => t("Odstranit pozadí", "Remove solid bg"),
                };
                ComboBox::from_id_salt("img-filter").selected_text(filter_label(p.filter)).show_ui(ui, |ui| {
                    for f in [
                        FilterKind::None, FilterKind::Sepia, FilterKind::Duotone, FilterKind::Threshold,
                        FilterKind::Posterize, FilterKind::Noise, FilterKind::Vignette, FilterKind::Edges,
                        FilterKind::Emboss, FilterKind::Sketch, FilterKind::Hue, FilterKind::Tint, FilterKind::ReplaceColor, FilterKind::RemoveSolidBg,
                    ] {
                        ui.selectable_value(&mut p.filter, f, filter_label(f));
                    }
                });
                if p.filter != FilterKind::None {
                    ui.add(Slider::new(&mut p.filter_amount, 0.0..=100.0).text(t("Síla", "Amount")));
                }
                if p.filter == FilterKind::Tint {
                    hex_edit(ui, t("Barva", "Color"), &mut p.color_hex);
                }
                if matches!(p.filter, FilterKind::ReplaceColor | FilterKind::RemoveSolidBg) {
                    hex_edit(ui, t("Barva 1", "Color 1"), &mut p.color_hex);
                    if p.filter == FilterKind::ReplaceColor {
                        hex_edit(ui, t("Barva 2", "Color 2"), &mut p.color2_hex);
                    }
                    ui.add(Slider::new(&mut p.tolerance, 0.0..=100.0).text(t("Tolerance", "Tolerance")));
                    ui.add(Slider::new(&mut p.softness, 0.0..=100.0).text(t("Přechod", "Softness")));
                }
            }
            Action::AutoWhiteBalance => {
                ui.selectable_value(&mut p.balance_method, BalanceMethod::GrayWorld, t("Šedý svět", "Gray world"));
                ui.selectable_value(&mut p.balance_method, BalanceMethod::WhitePatch, t("Bílý bod", "White patch"));
                ui.selectable_value(&mut p.balance_method, BalanceMethod::Neutral, t("Neutrální", "Neutral"));
                ui.add(Slider::new(&mut p.balance_strength, 0.0..=100.0).suffix(" %"));
                if p.balance_method == BalanceMethod::Neutral {
                    hex_edit(ui, t("Vzorek", "Sample"), &mut p.color_hex);
                }
            }
            Action::Collage | Action::ContactSheet | Action::SpriteSheet => {
                ui.add(DragValue::new(&mut p.cols).range(1..=16).prefix(t("sloupců ", "cols ")));
                ui.add(DragValue::new(&mut p.gap).range(0..=64).prefix(t("mezera ", "gap ")).suffix(" px"));
                hex_edit(ui, t("Pozadí", "BG"), &mut p.bg_hex);
            }
            Action::StitchHorizontal | Action::StitchVertical => {
                ui.add(DragValue::new(&mut p.gap).range(0..=128).prefix(t("mezera ", "gap ")).suffix(" px"));
                hex_edit(ui, t("Pozadí", "BG"), &mut p.bg_hex);
            }
            Action::SplitTiles => {
                ui.add(DragValue::new(&mut p.cols).range(1..=16).prefix(t("sloupců ", "cols ")));
                ui.add(DragValue::new(&mut p.rows).range(1..=16).prefix(t("řádků ", "rows ")));
            }
            Action::CompareBeforeAfter => {
                ui.add(Slider::new(&mut p.compare_split, 0.05..=0.95).text(t("Dělení", "Split")));
            }
            Action::Frame => {
                for (fk, cs, eng) in [
                    (FrameKind::MacWindow, "macOS", "macOS"),
                    (FrameKind::WindowsWindow, "Windows", "Windows"),
                    (FrameKind::Browser, "Prohlížeč", "Browser"),
                    (FrameKind::Phone, "Telefon", "Phone"),
                    (FrameKind::Laptop, "Notebook", "Laptop"),
                    (FrameKind::Polaroid, "Polaroid", "Polaroid"),
                    (FrameKind::Border, "Okraj", "Border"),
                    (FrameKind::RoundedCorners, "Zaoblené rohy", "Corners"),
                ] {
                    ui.selectable_value(&mut p.frame_kind, fk, t(cs, eng));
                }
                ui.end_row();
                ui.checkbox(&mut p.frame_dark, t("Tmavý", "Dark"));
                ui.label(t("Titulek", "Title"));
                ui.add(TextEdit::singleline(&mut p.frame_title).margin(eframe::egui::Margin::symmetric(8, 6)).desired_width(140.));
                ui.add(DragValue::new(&mut p.frame_padding).range(0..=200).prefix(t("okraj ", "pad ")).suffix(" px"));
                hex_edit(ui, t("Pozadí", "BG"), &mut p.bg_hex);
                if p.frame_kind == FrameKind::RoundedCorners {
                    ui.add(DragValue::new(&mut p.corner_radius).range(0..=512).prefix("r ").suffix(" px"));
                }
            }
            Action::Redact => {
                ui.selectable_value(&mut p.redact_mode, RedactMode::Blackout, t("Začernit", "Blackout"));
                ui.selectable_value(&mut p.redact_mode, RedactMode::Blur, t("Rozmazat", "Blur"));
                ui.selectable_value(&mut p.redact_mode, RedactMode::Pixelate, t("Pixelizace", "Pixelate"));
                if ui.button(t("Odebrat poslední", "Undo region")).clicked() {
                    p.redact_rects.pop();
                }
                if ui.button(t("Smazat všechny", "Clear regions")).clicked() {
                    p.redact_rects.clear();
                }
                ui.label(format!("{} {} ({})", t("Označených oblastí:", "Regions:"), p.redact_rects.len(), t("táhni myší na náhledu", "drag on preview")));
            }
            Action::GifFromImages => {
                ui.add(DragValue::new(&mut p.gif_delay_ms).range(20..=5000).prefix(t("prodleva ", "delay ")).suffix(" ms"));
                ui.add(DragValue::new(&mut p.gif_max_width).range(0..=1600).prefix(t("max. šířka (0 = původní) ", "max w (0 = orig) ")).suffix(" px"));
            }
            Action::GifEdit => {
                ui.add(Slider::new(&mut p.gif_speed, 0.25..=4.0).text(t("rychlost", "speed")).suffix("×"));
                ui.add(DragValue::new(&mut p.gif_max_width).range(0..=1600).prefix(t("max. šířka (0 = původní) ", "max w (0 = orig) ")).suffix(" px"));
            }
            Action::GenerateCanvas => {
                for (ck, cs, eng) in [
                    (CanvasKind::Solid, "Barva", "Solid"),
                    (CanvasKind::LinearGradient, "Lineární", "Linear"),
                    (CanvasKind::RadialGradient, "Radiální", "Radial"),
                    (CanvasKind::Checkerboard, "Šachovnice", "Checker"),
                    (CanvasKind::Dots, "Tečky", "Dots"),
                    (CanvasKind::Stripes, "Pruhy", "Stripes"),
                    (CanvasKind::Grid, "Mřížka", "Grid"),
                ] {
                    ui.selectable_value(&mut p.canvas_kind, ck, t(cs, eng));
                }
                ui.end_row();
                ui.add(DragValue::new(&mut p.width).range(16..=4096).prefix(t("š ", "w ")).suffix(" px"));
                ui.add(DragValue::new(&mut p.height).range(16..=4096).prefix(t("v ", "h ")).suffix(" px"));
                hex_edit(ui, t("Barva 1", "Color 1"), &mut p.bg_hex);
                hex_edit(ui, t("Barva 2", "Color 2"), &mut p.color2_hex);
            }
            Action::SvgToPng => {
                ui.add(DragValue::new(&mut p.width).range(16..=4096).prefix(t("š ", "w ")).suffix(" px"));
                ui.add(DragValue::new(&mut p.height).range(16..=4096).prefix(t("v ", "h ")).suffix(" px"));
            }
            Action::ImageToAscii => {
                ui.add(DragValue::new(&mut p.ascii_cols).range(12..=240).prefix(t("sloupců ", "cols ")));
                ui.selectable_value(&mut p.ascii_ramp, AsciiRamp::Ascii, "ASCII");
                ui.selectable_value(&mut p.ascii_ramp, AsciiRamp::Blocks, t("Bloky", "Blocks"));
            }
            _ => {}
        });
    }
}

impl Action {
    fn supports_multi(self) -> bool {
        matches!(
            self,
            Action::ResizeCrop
                | Action::AddText
                | Action::Caption
                | Action::WatermarkText
                | Action::WatermarkLogo
                | Action::Meme
                | Action::Adjust
                | Action::AutoWhiteBalance
                | Action::Collage
                | Action::StitchHorizontal
                | Action::StitchVertical
                | Action::ContactSheet
                | Action::SpriteSheet
                | Action::Frame
                | Action::StripMetadata
                | Action::StripGps
                | Action::GifFromImages
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_screen_draws() {
        let ctx = eframe::egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        for en in [false, true] {
            for (action, ..) in GROUPS.iter().flat_map(|g| g.2) {
                let mut panel = Panel::default();
                panel.plan.action = *action;
                for _ in 0..2 {
                    let out = ctx.run(Default::default(), |ctx| {
                        eframe::egui::CentralPanel::default()
                            .show(ctx, |ui| panel.ui(ui, en, Color32::GREEN, dir.path()));
                    });
                    assert!(!out.shapes.is_empty(), "{action:?} en={en}");
                }
            }
        }
    }
}
