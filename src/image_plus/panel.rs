//! The screen of the extended image tools (`image_plus`), matching QUANT's panel contract.
use super::{
    PhotoFormat,
    Action, ColorVisionMode, DitherMethod, DitherPalette, GifLoopMode, GifMotion, LutPreset, Out,
    Plan, apply, pixel_art::DrawTool,
};
use eframe::egui::{
    Color32, ColorImage, ComboBox, DragValue, FontId, Label, Margin, Rect, RichText, ScrollArea,
    Sense, Slider, Stroke, TextEdit, TextureHandle, TextureOptions, Ui, pos2, vec2,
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

const ACTIONS: [(Action, &str, &str); 24] = [
    (Action::SvgTrace, "Jednobarevný obrázek na SVG", "Monochrome image to SVG"),
    (Action::CubeLut, "LUT barvení (.cube)", "LUT color grading (.cube)"),
    (Action::Dither, "Rozptylování barev (dithering)", "Color dithering"),
    (Action::Halftone, "Polotóny (tiskové tečky)", "Halftone dots"),
    (Action::Solarize, "Solarizace", "Solarize"),
    (Action::HistogramLevels, "Histogram a úrovně", "Histogram & levels"),
    (Action::Denoise, "Odšumění (medián)", "Denoise (median)"),
    (Action::SignatureExtract, "Vyříznout podpis z fotky", "Extract signature to PNG"),
    (Action::ColorBlindness, "Pohled očima barvoslepého", "Color-blindness preview"),
    (Action::ImageDiff, "Porovnat dva obrázky", "Compare two images"),
    (Action::PosterSplitter, "Plakát na více listů A4", "Poster splitter (A4 PDF)"),
    (Action::GifText, "GIF: přidat text", "GIF: add text"),
    (Action::GifOptimize, "GIF: zmenšit velikost", "GIF: optimize size"),
    (Action::GifReverseLoop, "GIF: obrátit a zacyklit", "GIF: reverse & loop"),
    (Action::PixelArt, "Pixel art editor (PNG / ICO)", "Pixel art editor (PNG / ICO)"),
    (Action::StegoHide, "Skrýt text v obrázku (steganografie)", "Hide text in image (stego)"),
    (Action::StegoReveal, "Najít text v obrázku (steganografie)", "Reveal text in image (stego)"),
    (Action::AddBackground, "Přidat pozadí pod obrázek", "Add background to image"),
    (Action::ExifEditor, "Upravit EXIF (datum, autor, GPS)", "Edit EXIF (date, artist, GPS)"),
    (Action::SignatureGenerator, "Nakreslit podpis (průhledné PNG)", "Draw signature (transparent PNG)"),
    (Action::ImageDpiChanger, "Změnit DPI (JPEG / PNG)", "Change DPI (JPEG / PNG)"),
    (Action::QuoteCardMaker, "Obrázek s citátem", "Quote card maker"),
    (Action::HeicToJpg, "HEIC na JPG, PNG, WebP nebo PDF", "HEIC to JPG, PNG, WebP or PDF"),
    (Action::AvifToJpg, "AVIF na JPG, PNG, WebP nebo PDF", "AVIF to JPG, PNG, WebP or PDF"),
];

type Answer = Result<Out, String>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PickKind {
    Main,
    Other,
    Lut,
}

#[derive(Default)]
pub struct Panel {
    plan: Plan,
    working: Option<Receiver<Answer>>,
    picking: Option<Receiver<(PickKind, Option<Vec<PathBuf>>)>>,
    cancel: Arc<AtomicBool>,
    out: Option<Answer>,
    preview_tex: Option<TextureHandle>,
    last_action: Option<Action>,
    pixel_stroke_active: bool,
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

    fn pick(&mut self, kind: PickKind) {
        if self.picking.is_some() { return; }
        let (tx, rx) = channel();
        let action = self.plan.action;
        thread::spawn(move || {
            let dlg = match kind {
                PickKind::Lut => rfd::FileDialog::new().add_filter("LUT", &["cube"]),
                _ if action == Action::HeicToJpg => rfd::FileDialog::new().add_filter("HEIC", &["heic", "heif", "HEIC", "HEIF"]),
                _ if action == Action::AvifToJpg => rfd::FileDialog::new().add_filter("AVIF", &["avif", "AVIF"]),
                _ => rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "webp", "bmp", "gif"]),
            };
            let many = matches!(action, Action::HeicToJpg | Action::AvifToJpg);
            let _ = tx.send((kind, if many { dlg.pick_files() } else { dlg.pick_file().map(|f| vec![f]) }));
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

        if let Some((kind, Some(files))) = poll(&mut self.picking)
            && let Some(path) = files.first().cloned()
        {
            match kind {
                PickKind::Main => self.plan.files = files,
                PickKind::Other => self.plan.other_file = Some(path),
                PickKind::Lut => { self.plan.lut_file = Some(path); self.plan.lut_preset = LutPreset::FromFile; }
            }
            self.out = None;
        }
        let all: Vec<PathBuf> = ui.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if let Some(dropped) = all.first().cloned()
            && self.working.is_none()
        {
            if self.plan.action == Action::ImageDiff && !self.plan.files.is_empty() {
                self.plan.other_file = Some(dropped);
            } else if matches!(self.plan.action, Action::HeicToJpg | Action::AvifToJpg) {
                self.plan.files = all;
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
                self.preview_tex = Some(ui.ctx().load_texture("image-plus-preview", ci, TextureOptions::NEAREST));
            }
            self.out = Some(ans);
        }
        if self.active() {
            ui.ctx().request_repaint_after(Duration::from_millis(70));
        }

        let title = |a: Action| ACTIONS.iter().find(|x| x.0 == a).map_or("", |x| t(x.1, x.2));
        ui.horizontal(|ui| {
            crate::form::title(ui, t("Co chceš udělat", "What to do"));
            ComboBox::from_id_salt("image-plus-action")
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

        ui.add_space(4.);
        let mut pick_req: Option<PickKind> = None;
        ui.add_enabled_ui(self.working.is_none(), |ui| {
            if !matches!(self.plan.action, Action::PixelArt | Action::SignatureGenerator | Action::QuoteCardMaker) {
                ui.horizontal_wrapped(|ui| {
                    if ui.button(t("Vybrat obrázek…", "Select image…")).clicked() {
                        pick_req = Some(PickKind::Main);
                    }
                    if let Some(f) = self.plan.files.first() {
                        let more = self.plan.files.len() - 1;
                        let name = f.file_name().unwrap_or_default().to_string_lossy();
                        ui.label(if more > 0 { format!("{name} + {more}") } else { name.into_owned() });
                    } else {
                        ui.label(RichText::new(t("Vyber nebo sem přetáhni obrázek", "Choose or drop an image")).color(HINT));
                    }
                });
            }

            match self.plan.action {
                Action::SvgTrace => {
                    ui.horizontal(|ui| {
                        ui.label(t("Práh:", "Threshold:"));
                        ui.add(Slider::new(&mut self.plan.threshold, 1..=254));
                    });
                    ui.horizontal(|ui| {
                        ui.label(t("Detail:", "Detail:"));
                        ui.add(Slider::new(&mut self.plan.trace_detail, 0.0..=100.0));
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut self.plan.invert_mask, t("Invertovat", "Invert"));
                        ui.checkbox(&mut self.plan.transparent_bg, t("Průhledné pozadí", "Transparent bg"));
                        ui.label(t("Barva:", "Color:"));
                        crate::form::swatch(ui, &mut self.plan.fg_hex);
                    });
                }
                Action::CubeLut => {
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut self.plan.lut_preset, LutPreset::WarmFilm, t("Teplý film", "Warm film"));
                        ui.selectable_value(&mut self.plan.lut_preset, LutPreset::TealOrange, "Teal & Orange");
                        ui.selectable_value(&mut self.plan.lut_preset, LutPreset::CoolFade, t("Chladný", "Cool fade"));
                        ui.selectable_value(&mut self.plan.lut_preset, LutPreset::CrispBw, t("Černobílý", "Crisp B&W"));
                        if ui.button(t("Načíst .cube…", "Load .cube…")).clicked() {
                            pick_req = Some(PickKind::Lut);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(t("Intenzita:", "Strength:"));
                        ui.add(Slider::new(&mut self.plan.lut_strength, 0.0..=1.0));
                    });
                }
                Action::Dither => {
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut self.plan.dither_method, DitherMethod::FloydSteinberg, "Floyd–Steinberg");
                        ui.selectable_value(&mut self.plan.dither_method, DitherMethod::Bayer4, "Bayer 4×4");
                        ui.selectable_value(&mut self.plan.dither_method, DitherMethod::Bayer8, "Bayer 8×8");
                        ui.selectable_value(&mut self.plan.dither_method, DitherMethod::Atkinson, "Atkinson");
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut self.plan.dither_palette, DitherPalette::Mono, t("Černobílá", "Mono"));
                        ui.selectable_value(&mut self.plan.dither_palette, DitherPalette::Gray4, t("4 šedé", "4 grays"));
                        ui.selectable_value(&mut self.plan.dither_palette, DitherPalette::Green4, t("4 zelené", "4 greens"));
                        ui.selectable_value(&mut self.plan.dither_palette, DitherPalette::Rgb8, "RGB 8");
                    });
                }
                Action::Halftone => {
                    ui.horizontal(|ui| {
                        ui.label(t("Velikost buňky:", "Cell size:"));
                        ui.add(Slider::new(&mut self.plan.halftone_cell, 3..=40).suffix(" px"));
                    });
                    ui.horizontal(|ui| {
                        ui.label(t("Úhel:", "Angle:"));
                        ui.add(Slider::new(&mut self.plan.halftone_angle, 0.0..=90.0).suffix(" °"));
                    });
                }
                Action::Solarize => {
                    ui.horizontal(|ui| {
                        ui.label(t("Práh solarizace:", "Solarize threshold:"));
                        ui.add(Slider::new(&mut self.plan.solarize_threshold, 1..=254));
                    });
                }
                Action::HistogramLevels => {
                    ui.checkbox(&mut self.plan.apply_levels, t("Použít úpravu úrovní (uloží obrázek)", "Apply levels (saves image)"));
                    if self.plan.apply_levels {
                        ui.horizontal(|ui| {
                            ui.label(t("Černý bod:", "Black:"));
                            ui.add(Slider::new(&mut self.plan.level_black, 0..=200));
                        });
                        ui.horizontal(|ui| {
                            ui.label(t("Bílý bod:", "White:"));
                            ui.add(Slider::new(&mut self.plan.level_white, 55..=255));
                        });
                        ui.horizontal(|ui| {
                            ui.label("Gamma:");
                            ui.add(Slider::new(&mut self.plan.level_gamma, 0.2..=3.0));
                        });
                    }
                }
                Action::Denoise => {
                    ui.horizontal(|ui| {
                        ui.label(t("Poloměr:", "Radius:"));
                        ui.add(Slider::new(&mut self.plan.denoise_radius, 1..=4).suffix(" px"));
                    });
                }
                Action::SignatureExtract => {
                    ui.horizontal(|ui| {
                        ui.label(t("Citlivost:", "Sensitivity:"));
                        ui.add(Slider::new(&mut self.plan.sig_sensitivity, 0.1..=0.95));
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut self.plan.sig_blue_ink, t("Modrý inkoust", "Blue ink"));
                        ui.checkbox(&mut self.plan.sig_trim, t("Oříznout okraje", "Trim margins"));
                        ui.label(t("Okraj:", "Pad:"));
                        ui.add(DragValue::new(&mut self.plan.sig_padding).range(0..=100).suffix(" px"));
                    });
                }
                Action::ColorBlindness => {
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut self.plan.vision_mode, ColorVisionMode::SheetAll, t("Přehled 2×2", "2×2 sheet"));
                        ui.selectable_value(&mut self.plan.vision_mode, ColorVisionMode::Protanopia, "Protanopie");
                        ui.selectable_value(&mut self.plan.vision_mode, ColorVisionMode::Deuteranopia, "Deuteranopie");
                        ui.selectable_value(&mut self.plan.vision_mode, ColorVisionMode::Tritanopia, "Tritanopie");
                        ui.selectable_value(&mut self.plan.vision_mode, ColorVisionMode::Achromatopsia, t("Bez barev", "Mono"));
                    });
                }
                Action::ImageDiff => {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(t("Druhý obrázek…", "Second image…")).clicked() {
                            pick_req = Some(PickKind::Other);
                        }
                        if let Some(ref p) = self.plan.other_file {
                            ui.label(p.file_name().unwrap_or_default().to_string_lossy().into_owned());
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(t("Tolerance (%):", "Tolerance (%):"));
                        ui.add(Slider::new(&mut self.plan.diff_tolerance_pct, 0.0..=50.0));
                    });
                }
                Action::PosterSplitter => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("Šířka plakátu:", "Poster width:"));
                        ui.add(DragValue::new(&mut self.plan.poster_width_mm).range(150.0..=3000.0).suffix(" mm"));
                        ui.checkbox(&mut self.plan.poster_landscape, t("A4 na šířku", "A4 landscape"));
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("Okraj:", "Margin:"));
                        ui.add(DragValue::new(&mut self.plan.poster_margin_mm).range(5.0..=25.0).suffix(" mm"));
                        ui.label(t("Přesah:", "Overlap:"));
                        ui.add(DragValue::new(&mut self.plan.poster_overlap_mm).range(0.0..=25.0).suffix(" mm"));
                    });
                }
                Action::GifText => {
                    ui.label(RichText::new(t("Bez vybraného GIFu vznikne nová animace jen z textu.", "Without a chosen GIF you get a new animation made of the text.")).color(HINT));
                    ui.horizontal(|ui| {
                        ui.label("Text:");
                        ui.add(TextEdit::singleline(&mut self.plan.gif_text).margin(eframe::egui::Margin::symmetric(8, 6)).desired_width(240.));
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut self.plan.gif_motion, GifMotion::ScrollLeft, t("Běžící", "Scroll"));
                        ui.selectable_value(&mut self.plan.gif_motion, GifMotion::Blink, t("Blikání", "Blink"));
                        ui.selectable_value(&mut self.plan.gif_motion, GifMotion::Static, t("Statický", "Static"));
                        ui.label("FPS:");
                        ui.add(DragValue::new(&mut self.plan.gif_fps).range(2..=24));
                    });
                }
                Action::GifOptimize => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("Max. šířka:", "Max width:"));
                        ui.add(DragValue::new(&mut self.plan.gif_max_width).range(64..=1920).suffix(" px"));
                        ui.label(t("Každý n-tý snímek:", "Keep 1 in n:"));
                        ui.add(DragValue::new(&mut self.plan.gif_drop_step).range(1..=6));
                    });
                }
                Action::GifReverseLoop => {
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut self.plan.gif_loop_mode, GifLoopMode::Reverse, t("Pozpátku", "Reverse"));
                        ui.selectable_value(&mut self.plan.gif_loop_mode, GifLoopMode::PingPong, "Ping-pong");
                        ui.selectable_value(&mut self.plan.gif_loop_mode, GifLoopMode::SetLoopCount, t("Jen smyčka", "Loop only"));
                        ui.label(t("Opakování (0=nekonečně):", "Loops (0=∞):"));
                        ui.add(DragValue::new(&mut self.plan.gif_loop_count).range(0..=100));
                    });
                }
                Action::PixelArt => {
                    let c = &mut self.plan.pixel_canvas;
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut c.tool, DrawTool::Pencil, t("Tužka", "Pencil"));
                        ui.selectable_value(&mut c.tool, DrawTool::Fill, t("Výplň", "Fill"));
                        ui.selectable_value(&mut c.tool, DrawTool::Eraser, t("Guma", "Eraser"));
                        ui.checkbox(&mut c.mirror_x, t("Zrcadlo", "Mirror"));
                        ui.checkbox(&mut c.show_grid, t("Mřížka", "Grid"));
                        if ui.button(t("Zpět", "Undo")).clicked() { c.undo(); }
                        if ui.button(t("Vyčistit", "Clear")).clicked() { c.clear(); }
                    });
                    ui.horizontal_wrapped(|ui| {
                        let palette: [[u8; 4]; 8] = [
                            [18, 18, 22, 255], [255, 255, 255, 255], [235, 65, 75, 255], [250, 190, 50, 255],
                            [55, 200, 110, 255], [40, 155, 255, 255], [150, 85, 240, 255], [245, 130, 55, 255],
                        ];
                        for sw in palette {
                            let col = Color32::from_rgb(sw[0], sw[1], sw[2]);
                            let (r, resp) = ui.allocate_exact_size(vec2(20., 20.), Sense::click());
                            ui.painter().rect_filled(r, 3., col);
                            if c.color == sw {
                                ui.painter().rect_stroke(r, 3., Stroke::new(2_f32, accent), eframe::egui::StrokeKind::Outside);
                            }
                            if resp.clicked() { c.color = sw; }
                        }
                        ui.checkbox(&mut self.plan.pixel_export_ico, t("Export ICO", "Export ICO"));
                    });
                    let cell = (256.0 / c.width.max(c.height) as f32).floor().max(6.0);
                    let (board, resp) = ui.allocate_exact_size(vec2(c.width as f32 * cell, c.height as f32 * cell), Sense::click_and_drag());
                    for y in 0..c.height {
                        for x in 0..c.width {
                            let r = Rect::from_min_size(pos2(board.left() + x as f32 * cell, board.top() + y as f32 * cell), vec2(cell, cell));
                            let px = c.pixels[(y * c.width + x) as usize];
                            let bg = if (x + y).is_multiple_of(2) { Color32::from_gray(46) } else { Color32::from_gray(58) };
                            ui.painter().rect_filled(r, 0., if px[3] > 0 { Color32::from_rgba_unmultiplied(px[0], px[1], px[2], px[3]) } else { bg });
                            if c.show_grid {
                                ui.painter().rect_stroke(r, 0., Stroke::new(0.5_f32, Color32::from_gray(75)), eframe::egui::StrokeKind::Inside);
                            }
                        }
                    }
                    if let Some(p) = resp.interact_pointer_pos()
                        && (resp.clicked() || resp.dragged())
                    {
                        let gx = ((p.x - board.left()) / cell).floor() as i32;
                        let gy = ((p.y - board.top()) / cell).floor() as i32;
                        if gx >= 0 && gy >= 0 && (gx as u32) < c.width && (gy as u32) < c.height {
                            let first = !self.pixel_stroke_active;
                            c.apply_at(gx as u32, gy as u32, first);
                            self.pixel_stroke_active = true;
                        }
                    }
                    if !resp.dragged() {
                        self.pixel_stroke_active = false;
                    }
                }
                Action::StegoHide | Action::StegoReveal => {
                    ui.label(RichText::new(t("POZOR: Steganografie NENÍ šifrování. Text lze vyčíst bez hesla; ukládej jako PNG.", "WARNING: Steganography is NOT encryption. Anyone can read it; keep file as PNG.")).color(AMBER).size(12.));
                    if self.plan.action == Action::StegoHide {
                        ui.label(t("Tajný text:", "Message to hide:"));
                        ui.add(TextEdit::multiline(&mut self.plan.stego_message).margin(eframe::egui::Margin::symmetric(8, 6)).desired_rows(3).desired_width(ui.available_width().clamp(200., 460.)));
                    }
                }
                Action::AddBackground => {
                    use super::extras::BgMode;
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut self.plan.bg_mode, BgMode::Solid, t("Barva", "Solid"));
                        ui.selectable_value(&mut self.plan.bg_mode, BgMode::Gradient, t("Přechod", "Gradient"));
                        ui.selectable_value(&mut self.plan.bg_mode, BgMode::BlurSelf, t("Rozmazaný obrázek", "Blurred self"));
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("Okraj:", "Padding:"));
                        ui.add(Slider::new(&mut self.plan.bg_padding_pct, 0.0..=50.0).suffix(" %"));
                    });
                    if self.plan.bg_mode != BgMode::BlurSelf {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(t("Barva 1:", "Color 1:"));
                            ui.add(TextEdit::singleline(&mut self.plan.bg_color1).margin(eframe::egui::Margin::symmetric(8, 6)).desired_width(76.));
                            if self.plan.bg_mode == BgMode::Gradient {
                                ui.label(t("Barva 2:", "Color 2:"));
                                ui.add(TextEdit::singleline(&mut self.plan.bg_color2).margin(eframe::egui::Margin::symmetric(8, 6)).desired_width(76.));
                            }
                        });
                    }
                }
                Action::ExifEditor => {
                    ui.label(RichText::new(t("JPEG: prázdné pole se z EXIF odstraní. Obrazová data se nepřekódují.", "JPEG: empty fields are omitted. Image pixels are untouched.")).color(HINT).size(11.5));
                    for (lbl, field, hint) in [
                        (t("Datum:", "Date:"), &mut self.plan.exif_date, "2026:12:26 12:00:00"),
                        (t("Autor:", "Artist:"), &mut self.plan.exif_artist, "Jan Novak"),
                        (t("Popis:", "Description:"), &mut self.plan.exif_description, t("Popis snímku", "Photo caption")),
                        (t("GPS šířka:", "GPS lat:"), &mut self.plan.exif_lat, "50.0755"),
                        (t("GPS délka:", "GPS lon:"), &mut self.plan.exif_lon, "14.4378"),
                    ] {
                        ui.horizontal_wrapped(|ui| {
                            ui.add_sized([76., 18.], Label::new(lbl));
                            ui.add(TextEdit::singleline(field).margin(eframe::egui::Margin::symmetric(8, 6)).hint_text(crate::form::hint(hint)).desired_width(240.));
                        });
                    }
                }
                Action::SignatureGenerator => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("Barva:", "Ink:"));
                        ui.add(TextEdit::singleline(&mut self.plan.sig_color).margin(eframe::egui::Margin::symmetric(8, 6)).desired_width(76.));
                        ui.label(t("Tloušťka:", "Width:"));
                        ui.add(Slider::new(&mut self.plan.sig_width, 1.5..=14.0).suffix(" px"));
                        ui.checkbox(&mut self.plan.sig_trim, t("Oříznout okraje", "Trim"));
                        if ui.button(t("Zpět", "Undo")).clicked() { self.plan.sig_strokes.pop(); }
                        if ui.button(t("Smazat", "Clear")).clicked() { self.plan.sig_strokes.clear(); }
                    });
                    let cw = ui.available_width().clamp(240., 540.);
                    let ch = (cw * 0.36).clamp(130., 200.);
                    let (rect, resp) = ui.allocate_exact_size(vec2(cw, ch), Sense::drag());
                    ui.painter().rect_filled(rect, 4., Color32::from_gray(242));
                    ui.painter().rect_stroke(rect, 4., Stroke::new(1_f32, Color32::from_gray(140)), eframe::egui::StrokeKind::Inside);
                    if resp.drag_started() {
                        self.plan.sig_strokes.push(Vec::new());
                    }
                    if resp.dragged()
                        && let Some(pos) = resp.interact_pointer_pos()
                    {
                        let nx = ((pos.x - rect.left()) / rect.width().max(1.)).clamp(0., 1.);
                        let ny = ((pos.y - rect.top()) / rect.height().max(1.)).clamp(0., 1.);
                        if let Some(last) = self.plan.sig_strokes.last_mut() {
                            last.push([nx, ny]);
                        }
                    }
                    let col_arr = super::parse_hex(&self.plan.sig_color, [18, 32, 72, 255]);
                    let ink = Color32::from_rgb(col_arr[0], col_arr[1], col_arr[2]);
                    for s in &self.plan.sig_strokes {
                        let pts: Vec<_> = s.iter().map(|p| pos2(rect.left() + p[0] * rect.width(), rect.top() + p[1] * rect.height())).collect();
                        if pts.len() >= 2 {
                            ui.painter().add(eframe::egui::Shape::line(pts, Stroke::new(self.plan.sig_width * 0.65, ink)));
                        }
                    }
                    if self.plan.sig_strokes.is_empty() {
                        ui.label(RichText::new(t("Podepiš se myší v bílém poli výše — uloží se průhledné PNG.", "Draw your signature in the box above — saves a transparent PNG.")).color(HINT).size(11.5));
                    }
                }
                Action::ImageDpiChanger => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("Cílové rozlišení:", "Target DPI:"));
                        ui.add(DragValue::new(&mut self.plan.target_dpi).range(1..=65535).suffix(" DPI"));
                        for preset in [72u32, 96, 150, 300, 600] {
                            ui.selectable_value(&mut self.plan.target_dpi, preset, format!("{preset}"));
                        }
                    });
                }
                Action::QuoteCardMaker => {
                    use super::extras::{QuoteSize, QuoteStyle};
                    ui.label(t("Citát:", "Quote:"));
                    ui.add(TextEdit::multiline(&mut self.plan.quote_text).margin(eframe::egui::Margin::symmetric(8, 6)).desired_rows(3).desired_width(ui.available_width().clamp(200., 480.)));
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("Autor:", "Author:"));
                        ui.add(TextEdit::singleline(&mut self.plan.quote_author).margin(eframe::egui::Margin::symmetric(8, 6)).desired_width(220.));
                    });
                    ui.horizontal_wrapped(|ui| {
                        for (sz, lbl) in [(QuoteSize::Square, "1080×1080"), (QuoteSize::Portrait, "1080×1350"), (QuoteSize::Story, "1080×1920"), (QuoteSize::Landscape, "1600×900"), (QuoteSize::Link, "1200×630")] {
                            ui.selectable_value(&mut self.plan.quote_size, sz, lbl);
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        for (st, cs, eng) in [(QuoteStyle::Classic, "Klasický", "Classic"), (QuoteStyle::Modern, "Moderní", "Modern"), (QuoteStyle::Editorial, "Novinový", "Editorial"), (QuoteStyle::Typewriter, "Stroj", "Typewriter"), (QuoteStyle::Poster, "Plakát", "Poster")] {
                            ui.selectable_value(&mut self.plan.quote_style, st, t(cs, eng));
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("Pozadí:", "BG:")); crate::form::swatch(ui, &mut self.plan.quote_bg);
                        ui.label(t("Text:", "FG:")); crate::form::swatch(ui, &mut self.plan.quote_fg);
                        ui.label(t("Akcent:", "Accent:")); crate::form::swatch(ui, &mut self.plan.quote_accent);
                    });
                }
                Action::HeicToJpg | Action::AvifToJpg => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("Uložit jako:", "Save as:"));
                        for (format, name) in [(PhotoFormat::Jpg, "JPG"), (PhotoFormat::Png, "PNG"), (PhotoFormat::Webp, "WebP"), (PhotoFormat::Pdf, "PDF")] {
                            ui.selectable_value(&mut self.plan.photo_format, format, name);
                        }
                        if self.plan.photo_format != PhotoFormat::Png {
                            ui.label(t("Kvalita:", "Quality:"));
                            ui.add(Slider::new(&mut self.plan.jpg_quality, 10..=100).suffix(" %"));
                        }
                    });
                    if self.plan.photo_format == PhotoFormat::Pdf {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(t("Stránka:", "Page:"));
                            ui.selectable_value(&mut self.plan.photo_a4, true, "A4");
                            ui.selectable_value(&mut self.plan.photo_a4, false, t("velká jako fotka", "as large as the photo"));
                        });
                    }
                    ui.label(RichText::new(t("Můžeš vybrat víc fotek najednou. Do PDF přijdou na stránky za sebou.", "You can choose several photos at once. In a PDF each gets its own page.")).color(HINT).size(12.));
                }
            }
        });
        if let Some(k) = pick_req {
            self.pick(k);
        }

        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            if self.working.is_some() {
                ui.spinner();
                if ui.button(t("Zrušit", "Cancel")).clicked() {
                    self.cancel.store(true, SeqCst);
                }
            } else if ui.add(eframe::egui::Button::new(RichText::new(t("Spustit / uložit", "Run / save")).color(Color32::BLACK)).fill(accent)).clicked() {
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
                                ui.add(Label::new(RichText::new(warn).color(AMBER).size(12.)).wrap());
                            });
                        ui.add_space(4.);
                    }
                    if !out.note.is_empty() {
                        ui.label(RichText::new(&out.note).color(accent).strong());
                    }
                    if !out.text.is_empty() {
                        ScrollArea::vertical().max_height(150.).show(ui, |ui| {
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
        if let Some(ref tex) = self.preview_tex {
            ui.add_space(6.);
            let max_w = ui.available_width().clamp(120., 460.);
            let sz = tex.size_vec2();
            let scale = (max_w / sz.x.max(1.)).min(280. / sz.y.max(1.));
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
