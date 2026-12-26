//! The screen of the offline security tools (`security_check`), matching QUANT's panel contract.
use super::{Action, DerPemLabel, Out, Plan, apply};
use eframe::egui::{
    Color32, ComboBox, DragValue, FontId, Label, Margin, RichText, ScrollArea, TextEdit, Ui,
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

const ACTIONS: [(Action, &str, &str); 20] = [
    (Action::UrlAnalyze, "Rozbor podezřelého odkazu (URL)", "Suspicious URL analyzer"),
    (Action::HomoglyphCheck, "Zaměnitelné znaky (homoglyfy)", "Homoglyph / lookalike check"),
    (Action::EmailHeaders, "Hlavičky e-mailu (SPF/DKIM/DMARC)", "Email headers (SPF/DKIM/DMARC)"),
    (Action::SecurityHeaders, "Bezpečnostní hlavičky webu", "HTTP security headers"),
    (Action::CspBuild, "Sestavení CSP hlavičky", "CSP header builder"),
    (Action::HashIdentify, "Poznat druh otisku (hash)", "Identify hash format"),
    (Action::LuhnCheck, "Kontrola čísla podle Luhna", "Luhn card/number validator"),
    (Action::TextRedact, "Začernit osobní údaje v textu", "Redact PII in text"),
    (Action::OfficeMetaStrip, "Smazat metadata z DOCX/XLSX/PPTX/ODT", "Strip Office/ODT metadata"),
    (Action::BcryptHash, "Vytvořit otisk bcrypt", "Generate bcrypt hash"),
    (Action::BcryptVerify, "Ověřit heslo proti bcrypt", "Verify bcrypt hash"),
    (Action::Argon2Hash, "Vytvořit otisk Argon2id", "Generate Argon2id hash"),
    (Action::Argon2Verify, "Ověřit heslo proti Argon2id", "Verify Argon2id hash"),
    (Action::PemDerConvert, "Převod PEM ↔ DER", "Convert PEM ↔ DER"),
    (Action::JwkPemConvert, "Převod JWK ↔ PEM", "Convert JWK ↔ PEM"),
    (Action::CsrDecode, "Přečíst žádost o certifikát (CSR)", "Decode CSR"),
    (Action::CsrGenerate, "Vytvořit žádost o certifikát (CSR)", "Generate CSR"),
    (Action::SshKeyFingerprint, "Otisk veřejného SSH klíče", "SSH key fingerprint"),
    (Action::JwtGenerate, "Vytvořit JWT token (HS256)", "Generate JWT token (HS256)"),
    (Action::CryptoRecipe, "Recept na řetězení převodů a otisků", "Crypto recipe workbench"),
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

    fn pick(&mut self, office_only: bool) {
        if self.picking.is_some() { return; }
        let (tx, rx) = channel();
        thread::spawn(move || {
            let dlg = if office_only {
                rfd::FileDialog::new().add_filter("Office / ODT", &["docx", "xlsx", "pptx", "odt"])
            } else {
                rfd::FileDialog::new()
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
            ComboBox::from_id_salt("security-check-action")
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
        }

        ui.add_space(4.);
        let mut pick_req: Option<bool> = None;
        ui.add_enabled_ui(self.working.is_none(), |ui| {
            match self.plan.action {
                Action::OfficeMetaStrip => {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(t("Vybrat dokument…", "Select document…")).clicked() {
                            pick_req = Some(true);
                        }
                        if let Some(f) = self.plan.files.first() {
                            ui.label(f.file_name().unwrap_or_default().to_string_lossy().into_owned());
                        } else {
                            ui.label(RichText::new(t("Vyber nebo přetáhni DOCX, XLSX, PPTX nebo ODT", "Choose or drop DOCX, XLSX, PPTX or ODT")).color(HINT));
                        }
                    });
                }
                Action::CspBuild => {
                    for (lbl, val) in [
                        ("default-src", &mut self.plan.csp_default_src),
                        ("script-src", &mut self.plan.csp_script_src),
                        ("style-src", &mut self.plan.csp_style_src),
                        ("img-src", &mut self.plan.csp_img_src),
                        ("connect-src", &mut self.plan.csp_connect_src),
                        ("font-src", &mut self.plan.csp_font_src),
                        ("frame-ancestors", &mut self.plan.csp_frame_ancestors),
                    ] {
                        ui.horizontal(|ui| {
                            ui.label(format!("{lbl}:"));
                            ui.add(TextEdit::singleline(val).margin(eframe::egui::Margin::symmetric(8, 6)).desired_width(260.));
                        });
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut self.plan.csp_upgrade_insecure, "upgrade-insecure-requests");
                        ui.checkbox(&mut self.plan.csp_report_only, "Report-Only");
                    });
                }
                Action::CsrGenerate => {
                    for (lbl, val) in [
                        (t("CN (doména):", "CN (domain):"), &mut self.plan.csr_cn),
                        (t("Organizace (O):", "Organization (O):"), &mut self.plan.csr_org),
                        (t("Země (C):", "Country (C):"), &mut self.plan.csr_country),
                        (t("Město (L):", "City (L):"), &mut self.plan.csr_city),
                        (t("SAN (oddělené čárkou):", "SAN (comma-separated):"), &mut self.plan.csr_sans),
                    ] {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(lbl);
                            ui.add(TextEdit::singleline(val).margin(eframe::egui::Margin::symmetric(8, 6)).desired_width(250.));
                        });
                    }
                }
                Action::JwtGenerate => {
                    let fw = ui.available_width().clamp(200., 460.);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("Tajný klíč:", "Secret key:"));
                        ui.add(TextEdit::singleline(&mut self.plan.jwt_secret).margin(eframe::egui::Margin::symmetric(8, 6)).password(true).desired_width(fw.min(260.)));
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("sub:");
                        ui.add(TextEdit::singleline(&mut self.plan.jwt_sub).margin(eframe::egui::Margin::symmetric(8, 6)).desired_width(120.));
                        ui.label("iss:");
                        ui.add(TextEdit::singleline(&mut self.plan.jwt_iss).margin(eframe::egui::Margin::symmetric(8, 6)).desired_width(120.));
                        ui.label("aud:");
                        ui.add(TextEdit::singleline(&mut self.plan.jwt_aud).margin(eframe::egui::Margin::symmetric(8, 6)).desired_width(120.));
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t("Platnost (0 = bez exp):", "Expires in (0 = none):"));
                        ui.add(DragValue::new(&mut self.plan.jwt_exp_minutes).range(0..=525_600).suffix(" min"));
                    });
                    ui.label(RichText::new(t("Volitelný vlastní JSON payload (prázdné = použijí se pole výše):", "Optional custom JSON payload (empty = use fields above):")).color(HINT).size(11.5));
                    ui.add(TextEdit::multiline(&mut self.plan.input).margin(eframe::egui::Margin::symmetric(8, 6)).desired_rows(3).hint_text(crate::form::hint(r#"{"sub":"jan","role":"admin"}"#)).desired_width(fw));
                }
                Action::CryptoRecipe => {
                    let fw = ui.available_width().clamp(200., 460.);
                    ui.add(TextEdit::multiline(&mut self.plan.input).margin(eframe::egui::Margin::symmetric(8, 6)).desired_rows(3).hint_text(crate::form::hint(t("Vstupní text pro řetězení kroků…", "Input text for recipe steps…"))).desired_width(fw));
                    let op_name = |op: super::extras::RecipeOp| super::extras::RecipeOp::ALL.iter().find(|x| x.0 == op).map_or("", |x| t(x.1, x.2));
                    ui.horizontal_wrapped(|ui| {
                        ComboBox::from_id_salt("sec-recipe-add").selected_text(op_name(self.plan.recipe_next_op)).show_ui(ui, |ui| {
                            for &(op, cs, eng) in super::extras::RecipeOp::ALL {
                                ui.selectable_value(&mut self.plan.recipe_next_op, op, t(cs, eng));
                            }
                        });
                        if ui.button(t("+ Přidat krok", "+ Add step")).clicked() && self.plan.recipe_steps.len() < 16 {
                            self.plan.recipe_steps.push(self.plan.recipe_next_op);
                        }
                        if ui.button(t("Vymazat kroky", "Clear steps")).clicked() {
                            self.plan.recipe_steps.clear();
                        }
                    });
                    let mut remove_idx = None;
                    ui.horizontal_wrapped(|ui| {
                        for (i, &op) in self.plan.recipe_steps.iter().enumerate() {
                            if ui.button(format!("{}. {} ×", i + 1, op_name(op))).clicked() {
                                remove_idx = Some(i);
                            }
                        }
                    });
                    if let Some(i) = remove_idx {
                        self.plan.recipe_steps.remove(i);
                    }
                }
                _ => {
                    if matches!(self.plan.action, Action::PemDerConvert | Action::CsrDecode) {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(t("Vybrat soubor (volitelné)…", "Select file (optional)…")).clicked() {
                                pick_req = Some(false);
                            }
                            if let Some(f) = self.plan.files.first() {
                                ui.label(f.file_name().unwrap_or_default().to_string_lossy().into_owned());
                            }
                        });
                    }
                    let hint = match self.plan.action {
                        Action::UrlAnalyze => t("Vlož podezřelý odkaz…", "Paste suspicious URL…"),
                        Action::HomoglyphCheck => t("Text nebo doména (např. paypaI.com)…", "Text or domain to inspect…"),
                        Action::EmailHeaders => t("Vlož hlavičky e-mailu…", "Paste raw email headers…"),
                        Action::SecurityHeaders => t("Vlož HTTP hlavičky odpovědi…", "Paste HTTP response headers…"),
                        Action::HashIdentify => t("Vlož otisk (hex, bcrypt nebo Argon2)…", "Paste hash (hex, bcrypt or Argon2)…"),
                        Action::LuhnCheck => t("Číslo karty nebo identifikační číslo…", "Card or ID number to check…"),
                        Action::BcryptHash | Action::BcryptVerify | Action::Argon2Hash | Action::Argon2Verify => t("Heslo", "Password"),
                        _ => t("Vstupní text…", "Input text…"),
                    };
                    let rows = if matches!(self.plan.action, Action::EmailHeaders | Action::SecurityHeaders | Action::TextRedact | Action::JwkPemConvert | Action::PemDerConvert | Action::CsrDecode) { 5 } else { 2 };
                    let pw = matches!(self.plan.action, Action::BcryptHash | Action::BcryptVerify | Action::Argon2Hash | Action::Argon2Verify);
                    let field_w = ui.available_width().clamp(200., 460.);
                    if pw {
                        ui.add(TextEdit::singleline(&mut self.plan.input).margin(eframe::egui::Margin::symmetric(8, 6)).password(true).hint_text(crate::form::hint(hint)).desired_width(field_w.min(340.)));
                    } else {
                        ui.add(TextEdit::multiline(&mut self.plan.input).margin(eframe::egui::Margin::symmetric(8, 6)).desired_rows(rows).hint_text(crate::form::hint(hint)).desired_width(field_w));
                    }
                    if matches!(self.plan.action, Action::BcryptVerify | Action::Argon2Verify) {
                        ui.add(TextEdit::singleline(&mut self.plan.secondary).margin(eframe::egui::Margin::symmetric(8, 6)).hint_text(crate::form::hint(t("Otisk k ověření", "Hash to verify"))).desired_width(field_w));
                    }
                    if self.plan.action == Action::BcryptHash {
                        ui.horizontal(|ui| {
                            ui.label(t("Náročnost (cost):", "Cost:"));
                            ui.add(DragValue::new(&mut self.plan.bcrypt_cost).range(4..=14));
                        });
                    }
                    if self.plan.action == Action::Argon2Hash {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(t("Paměť:", "Memory:"));
                            ui.add(DragValue::new(&mut self.plan.argon2_mem_kib).range(1024..=131_072).suffix(" KiB"));
                            ui.label(t("Průchody:", "Iterations:"));
                            ui.add(DragValue::new(&mut self.plan.argon2_iterations).range(1..=10));
                            ui.label(t("Vlákna:", "Parallelism:"));
                            ui.add(DragValue::new(&mut self.plan.argon2_parallelism).range(1..=8));
                        });
                    }
                    if self.plan.action == Action::PemDerConvert {
                        ui.horizontal_wrapped(|ui| {
                            ui.selectable_value(&mut self.plan.pem_label, DerPemLabel::Auto, "Auto");
                            ui.selectable_value(&mut self.plan.pem_label, DerPemLabel::Certificate, "CERT");
                            ui.selectable_value(&mut self.plan.pem_label, DerPemLabel::CertificateRequest, "CSR");
                            ui.selectable_value(&mut self.plan.pem_label, DerPemLabel::PublicKey, "PUB");
                            ui.selectable_value(&mut self.plan.pem_label, DerPemLabel::PrivateKey, "PRIV");
                        });
                    }
                    if self.plan.action == Action::TextRedact {
                        ui.horizontal_wrapped(|ui| {
                            ui.checkbox(&mut self.plan.redact_email, "E-mail");
                            ui.checkbox(&mut self.plan.redact_phone, t("Telefon", "Phone"));
                            ui.checkbox(&mut self.plan.redact_rc, t("Rodné číslo", "Birth ID"));
                            ui.checkbox(&mut self.plan.redact_card, t("Karta (Luhn)", "Card (Luhn)"));
                            ui.checkbox(&mut self.plan.redact_bank, t("Účet / IBAN", "Bank / IBAN"));
                            ui.checkbox(&mut self.plan.redact_ip, "IPv4");
                        });
                        ui.add(TextEdit::multiline(&mut self.plan.redact_custom_terms).margin(eframe::egui::Margin::symmetric(8, 6)).desired_rows(2).hint_text(crate::form::hint(t("Vlastní slova k začernění (co řádek, to slovo)", "Custom terms to redact (one per line)"))).desired_width(ui.available_width().clamp(200., 460.)));
                    }
                }
            }
        });
        if let Some(office) = pick_req {
            self.pick(office);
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
