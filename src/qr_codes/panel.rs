//! The screen of the QR code and barcode tools, matching QUANT's panel contract.
use super::{
    Action, BarcodeFormat, EcLevel, ExportFormat, Out, Plan, QrKind, WifiAuth, apply,
};
use eframe::egui::{
    Color32, ColorImage, ComboBox, DragValue, FontId, Label, Margin, RichText, ScrollArea, Slider,
    TextEdit, TextureHandle, TextureOptions, Ui, pos2,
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

const ACTIONS: [(Action, &str, &str); 3] = [
    (Action::QrGenerate, "Vytvořit QR kód", "Generate QR code"),
    (Action::QrScan, "Přečíst QR kódy z obrázku", "Scan QR codes from image"),
    (Action::Barcode, "Čárové kódy (EAN, UPC, Code 128)", "Barcodes (EAN, UPC, Code 128)"),
];

type Answer = Result<Out, String>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PickKind {
    Image,
    Logo,
}

#[derive(Default)]
pub struct Panel {
    plan: Plan,
    working: Option<Receiver<Answer>>,
    picking: Option<Receiver<(PickKind, Option<PathBuf>)>>,
    cancel: Arc<AtomicBool>,
    out: Option<Answer>,
    preview_tex: Option<TextureHandle>,
    last_action: Option<Action>,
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
        if self.picking.is_some() {
            return;
        }
        let (tx, rx) = channel();
        thread::spawn(move || {
            let p = rfd::FileDialog::new()
                .add_filter("Images", &["png", "jpg", "jpeg", "webp", "bmp", "gif"])
                .pick_file();
            let _ = tx.send((kind, p));
        });
        self.picking = Some(rx);
    }

    fn start(&mut self, output: &Path, save: bool, en: bool) {
        self.cancel = Arc::default();
        let (plan, out_dir, cancel) = (self.plan.clone(), output.to_owned(), self.cancel.clone());
        let (tx, rx) = channel();
        thread::spawn(move || {
            let _ = tx.send(apply(&plan, &out_dir, save, en, &cancel));
        });
        self.working = Some(rx);
    }

    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        if let Some((kind, Some(path))) = poll(&mut self.picking) {
            match kind {
                PickKind::Image => self.plan.files = vec![path],
                PickKind::Logo => self.plan.logo_file = Some(path),
            }
            self.out = None;
        }
        if let Some(dropped) = ui.input(|i| i.raw.dropped_files.iter().find_map(|f| f.path.clone()))
            && self.working.is_none()
        {
            if self.plan.action == Action::QrScan {
                self.plan.files = vec![dropped];
            } else {
                self.plan.logo_file = Some(dropped);
            }
            self.out = None;
        }
        if let Some(ans) = poll(&mut self.working) {
            if let Ok(ref o) = ans
                && let Some(ref img) = o.preview
            {
                let ci = ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                self.preview_tex = Some(ui.ctx().load_texture("qr-codes-preview", ci, TextureOptions::NEAREST));
            }
            self.out = Some(ans);
        }
        if self.active() {
            ui.ctx().request_repaint_after(Duration::from_millis(70));
        }

        let title = |a: Action| ACTIONS.iter().find(|x| x.0 == a).map_or("", |x| t(x.1, x.2));
        ui.horizontal(|ui| {
            crate::form::title(ui, t("Co chceš udělat", "What to do"));
            ComboBox::from_id_salt("qr-action")
                .width(280.)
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
        ui.add_enabled_ui(self.working.is_none(), |ui| {
            self.draw_fields(ui, en);
        });
        ui.add_space(6.);

        ui.horizontal_wrapped(|ui| {
            if self.working.is_some() {
                ui.spinner();
                if ui.button(t("Zrušit", "Cancel")).clicked() {
                    self.cancel.store(true, SeqCst);
                }
            } else if self.plan.action == Action::QrScan {
                if crate::form::button(ui, t("Přečíst QR kódy", "Scan QR codes"), accent, true) {
                    self.start(output, false, en);
                }
            } else {
                if ui.button(t("Náhled a ověření", "Preview & verify")).clicked() {
                    self.start(output, false, en);
                }
                if crate::form::button(ui, t("Uložit", "Save"), accent, true) {
                    self.start(output, true, en);
                }
                for (ef, lbl) in [(ExportFormat::Png, "PNG"), (ExportFormat::Svg, "SVG"), (ExportFormat::Both, "PNG + SVG")] {
                    ui.selectable_value(&mut self.plan.export, ef, lbl);
                }
            }
        });

        if let Some(ans) = &self.out {
            match ans {
                Err(e) => { ui.colored_label(RED, e); }
                Ok(o) => {
                    let note_col = if o.verified == Some(false) { RED } else { accent };
                    if !o.note.is_empty() {
                        ui.colored_label(note_col, &o.note);
                    }
                    for p in o.files.iter().take(8) {
                        let name = p.file_name().unwrap_or_default().to_string_lossy();
                        if ui.button(format!("{} {name}", t("Otevřít:", "Open:"))).clicked() {
                            let _ = crate::system::explore(p, true);
                        }
                    }
                    if o.files.len() > 8 {
                        ui.colored_label(MUTED, format!("+ {}", o.files.len() - 8));
                    }
                    if !o.text.is_empty() && self.plan.action == Action::QrScan {
                        ScrollArea::vertical().id_salt("qr-scan-out").max_height(200.).show(ui, |ui| {
                            ui.add(Label::new(RichText::new(&o.text).font(FontId::monospace(12.5))).wrap().selectable(true));
                        });
                    }
                }
            }
        }
        if let Some(tex) = &self.preview_tex {
            let sz = tex.size_vec2();
            let scale = (300. / sz.x.max(1.)).min(300. / sz.y.max(1.)).min(1.);
            let draw = sz * scale;
            let (rect, _) = ui.allocate_exact_size(draw, eframe::egui::Sense::hover());
            ui.painter().image(
                tex.id(),
                rect,
                eframe::egui::Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
        }
    }

    fn draw_fields(&mut self, ui: &mut Ui, en: bool) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        let mut pick_req = None;
        let p = &mut self.plan;
        let field = |ui: &mut Ui, lbl: &str, val: &mut String, hint: &str| {
            ui.label(lbl);
            ui.add(TextEdit::singleline(val).hint_text(RichText::new(hint).color(HINT)).margin(Margin::symmetric(8, 5)).desired_width(220.));
        };
        match p.action {
            Action::QrScan => {
                ui.horizontal(|ui| {
                    if ui.button(t("Vybrat obrázek…", "Choose image…")).clicked() {
                        pick_req = Some(PickKind::Image);
                    }
                    if let Some(f) = p.files.first() {
                        ui.label(f.file_name().unwrap_or_default().to_string_lossy());
                    } else {
                        ui.label(RichText::new(t("Vyber nebo sem přetáhni obrázek s QR kódem", "Choose or drop an image with a QR code")).color(HINT));
                    }
                });
            }
            Action::QrGenerate => {
                ui.horizontal_wrapped(|ui| {
                    for (k, cs, eng) in [
                        (QrKind::Text, "Text", "Text"),
                        (QrKind::Url, "Odkaz", "URL"),
                        (QrKind::Wifi, "Wi-Fi", "Wi-Fi"),
                        (QrKind::VCard, "Kontakt", "vCard"),
                        (QrKind::Email, "E-mail", "E-mail"),
                        (QrKind::Phone, "Telefon", "Phone"),
                        (QrKind::Sms, "SMS", "SMS"),
                        (QrKind::Geo, "Poloha", "Geo"),
                        (QrKind::Event, "Událost", "Event"),
                    ] {
                        ui.selectable_value(&mut p.qr_kind, k, t(cs, eng));
                    }
                });
                ui.horizontal_wrapped(|ui| match p.qr_kind {
                    QrKind::Text => field(ui, "Text", &mut p.text, t("libovolný text", "any text")),
                    QrKind::Url => field(ui, "URL", &mut p.text, "https://example.com"),
                    QrKind::Wifi => {
                        field(ui, "SSID", &mut p.wifi_ssid, t("název sítě", "network name"));
                        field(ui, t("Heslo", "Password"), &mut p.wifi_password, "");
                        for (auth, lbl) in [(WifiAuth::Wpa, "WPA/WPA2"), (WifiAuth::Wep, "WEP"), (WifiAuth::NoPass, t("Bez hesla", "Open"))] {
                            ui.selectable_value(&mut p.wifi_auth, auth, lbl);
                        }
                        ui.checkbox(&mut p.wifi_hidden, t("Skrytá", "Hidden"));
                    }
                    QrKind::VCard => {
                        field(ui, t("Jméno", "Name"), &mut p.vc_name, "Jan Novák");
                        field(ui, t("Firma", "Org"), &mut p.vc_org, "");
                        field(ui, "Tel", &mut p.vc_phone, "+420...");
                        field(ui, "E-mail", &mut p.vc_email, "jan@example.com");
                        field(ui, "URL", &mut p.vc_url, "");
                    }
                    QrKind::Email => {
                        field(ui, "E-mail", &mut p.text, "jan@example.com");
                        field(ui, t("Předmět", "Subject"), &mut p.subject, "");
                        field(ui, t("Text", "Body"), &mut p.body, "");
                    }
                    QrKind::Phone => field(ui, "Tel", &mut p.text, "+420 123 456 789"),
                    QrKind::Sms => {
                        field(ui, "Tel", &mut p.text, "+420 123 456 789");
                        field(ui, t("Zpráva", "Message"), &mut p.body, "");
                    }
                    QrKind::Geo => {
                        field(ui, t("Šířka", "Lat"), &mut p.latitude, "50.0755");
                        field(ui, t("Délka", "Lon"), &mut p.longitude, "14.4378");
                    }
                    QrKind::Event => {
                        field(ui, t("Název", "Title"), &mut p.ev_title, "");
                        field(ui, t("Od", "Start"), &mut p.ev_start, "20261226T100000Z");
                        field(ui, t("Do", "End"), &mut p.ev_end, "20261226T110000Z");
                        field(ui, t("Místo", "Location"), &mut p.ev_location, "");
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(t("Barva", "FG"));
                    crate::form::swatch(ui, &mut p.fg_hex);
                    ui.label(t("Pozadí", "BG"));
                    crate::form::swatch(ui, &mut p.bg_hex);
                    ui.add(DragValue::new(&mut p.margin).range(1..=12).prefix(t("okraj ", "margin ")));
                    ui.label(t("Velikost:", "Size:"));
                    ui.add(DragValue::new(&mut p.size_px).range(128..=2048).suffix(" px"));
                    ui.end_row();
                    ui.label(t("Oprava chyb:", "Error corr.:"));
                    for (ec, lbl) in [(EcLevel::L, "L"), (EcLevel::M, "M"), (EcLevel::Q, "Q"), (EcLevel::H, "H")] {
                        ui.selectable_value(&mut p.ec_level, ec, lbl);
                    }
                    if ui.button(t("Logo…", "Logo…")).clicked() {
                        pick_req = Some(PickKind::Logo);
                    }
                    if p.logo_file.is_some() {
                        ui.add(Slider::new(&mut p.logo_scale, 0.08..=0.28).text(t("velikost loga", "logo size")));
                        if ui.button("×").clicked() {
                            p.logo_file = None;
                        }
                    }
                });
            }
            Action::Barcode => {
                ui.horizontal_wrapped(|ui| {
                    for (f, lbl) in [(BarcodeFormat::Code128, "Code 128"), (BarcodeFormat::Ean13, "EAN-13"), (BarcodeFormat::Ean8, "EAN-8"), (BarcodeFormat::UpcA, "UPC-A")] {
                        ui.selectable_value(&mut p.barcode_format, f, lbl);
                    }
                    ui.add(DragValue::new(&mut p.bar_module_w).range(1..=10).prefix(t("šířka ", "w ")).suffix(" px"));
                    ui.add(DragValue::new(&mut p.bar_height).range(30..=400).prefix(t("výška ", "h ")).suffix(" px"));
                    ui.checkbox(&mut p.bar_show_text, t("Popisek", "Label"));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(t("Barva", "FG"));
                    crate::form::swatch(ui, &mut p.fg_hex);
                    ui.label(t("Pozadí", "BG"));
                    crate::form::swatch(ui, &mut p.bg_hex);
                });
                ScrollArea::vertical().id_salt("barcode-list").max_height(110.).show(ui, |ui| {
                    let hint = t("Jeden kód na řádek (např. 590123412345)", "One code per line (e.g. 590123412345)");
                    ui.add(TextEdit::multiline(&mut p.barcode_list).margin(eframe::egui::Margin::symmetric(8, 6)).code_editor().hint_text(RichText::new(hint).color(HINT)).desired_rows(3).desired_width(f32::INFINITY));
                });
            }
        }
        if let Some(kind) = pick_req {
            self.pick(kind);
        }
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
            for (action, ..) in ACTIONS {
                let mut panel = Panel::default();
                panel.plan.action = action;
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
