//! Screens of the papers. Invoices have a real form with parties and items.
use super::{
    invoice::{Own, Party, Row, Sheet, following, forget, has_payment, has_prices, load, money, pdf, remarks, store, totals},
    *,
};
use crate::form::{Form, MUTED, RED, board, button, day, hint, title};
use chrono::{Datelike, Duration, Local};
use eframe::egui::{self, Color32, Margin, RichText, TextEdit, Ui, vec2};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, TryRecvError, channel},
};

const EDGE: Margin = Margin::symmetric(9, 6);

#[derive(Default)]
pub struct Panel {
    form: Form<Action>,
    sheet: Sheet,
    ready: bool,
    kept: Own,
    /// The saved number is offered again for the next paper.
    notice: Option<Result<String, String>>,
    working: Option<Receiver<Result<String, String>>>,
    picking: Option<Receiver<Option<PathBuf>>>,
}

fn line(ui: &mut Ui, label: &str, value: &mut String, width: f32, example: &str) {
    ui.horizontal(|ui| {
        title(ui, label);
        let width = width.min(ui.available_width() - 8.);
        ui.add(TextEdit::singleline(value).margin(EDGE).desired_width(width).hint_text(hint(example)));
    });
}
fn date(ui: &mut Ui, en: bool, label: &str, value: &mut String) {
    ui.horizontal(|ui| {
        title(ui, label);
        ui.add(TextEdit::singleline(value).margin(EDGE).desired_width(130.));
        if day(value).is_none() && !value.trim().is_empty() {
            ui.colored_label(RED, tr(en, "Datum, třeba 24. 12. 2026", "A date like 2026-12-24"));
        }
    });
}
fn party(ui: &mut Ui, en: bool, who: &mut Party, name: &str) {
    let t = |cs: &'static str, text: &'static str| tr(en, cs, text);
    ui.label(RichText::new(name).strong());
    let wide = ui.available_width() - 8.;
    ui.add(TextEdit::singleline(&mut who.name).margin(EDGE).desired_width(wide).hint_text(hint(t("Jméno nebo firma", "Name or company"))));
    ui.add(TextEdit::multiline(&mut who.address).margin(EDGE).desired_rows(2).desired_width(wide).hint_text(hint(t("Ulice a číslo\nPSČ a město", "Street and number\nPostcode and city"))));
    ui.horizontal(|ui| {
        let half = (wide - 8.) / 2.;
        ui.add(TextEdit::singleline(&mut who.ico).margin(EDGE).desired_width(half - 18.).hint_text(hint(t("IČO", "Company ID"))));
        ui.add(TextEdit::singleline(&mut who.dic).margin(EDGE).desired_width(half - 18.).hint_text(hint(t("DIČ", "VAT number"))));
    });
    ui.add(TextEdit::singleline(&mut who.contact).margin(EDGE).desired_width(wide).hint_text(hint(t("E-mail nebo telefon", "Email or phone"))));
    let ico = who.ico.trim();
    if !ico.is_empty() && !bank::ico(ico) {
        ui.colored_label(RED, t("IČO nesouhlasí", "The company ID does not add up"));
    }
}

impl Panel {
    pub fn active(&self) -> bool {
        self.form.active() || self.working.is_some() || self.picking.is_some()
    }
    pub fn open(&mut self, index: usize) {
        self.form.open(ITEMS, ITEMS[index].action);
    }

    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path, tool: &str) {
        self.form.ui(ui, en, accent, output, &ENGINE, tool);
        if ITEMS.iter().any(|i| i.tool == "invoices" && i.action == self.form.action) {
            self.invoice(ui, en, accent, output);
        }
    }

    /// A new paper with the kept details, today's date and the next number.
    fn fresh(&mut self) {
        let today = Local::now().date_naive();
        let date = |d: chrono::NaiveDate| d.format("%-d. %-m. %Y").to_string();
        self.sheet = Sheet {
            kind: self.form.action,
            number: following(&self.kept.number, today.year()),
            issued: date(today),
            taxed: date(today),
            due: date(today + Duration::days(14)),
            supplier: self.kept.supplier.clone(),
            account: self.kept.account.clone(),
            payer: self.kept.payer.unwrap_or(true),
            logo: self.kept.logo.clone(),
            ..Default::default()
        };
        self.notice = None;
    }

    fn invoice(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path) {
        let t = |cs: &'static str, text: &'static str| tr(en, cs, text);
        if !self.ready {
            self.kept = load();
            self.fresh();
            self.ready = true;
        }
        self.sheet.kind = self.form.action;
        if let Some(rx) = &self.picking {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => ui.ctx().request_repaint_after(std::time::Duration::from_millis(100)),
                answer => {
                    self.picking = None;
                    if let Ok(Some(path)) = answer {
                        self.sheet.logo = Some(path);
                    }
                }
            }
        }
        if let Some(rx) = &self.working {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => ui.ctx().request_repaint_after(std::time::Duration::from_millis(50)),
                answer => {
                    self.working = None;
                    self.notice = answer.ok();
                    if matches!(self.notice, Some(Ok(_))) && matches!(self.sheet.kind, Action::Invoice | Action::Timesheet) {
                        self.kept.number = self.sheet.number.clone();
                        // Only the number is added, and only to details that are already kept.
                        if self.kept.payer.is_some() {
                            let _ = store(&self.kept);
                        }
                    }
                }
            }
        }
        let kind = self.sheet.kind;
        let s = &mut self.sheet;
        line(ui, t("Číslo dokladu", "Paper number"), &mut s.number, 180., "");
        if kind == Action::Credit {
            line(ui, t("K původnímu dokladu", "Corrects the paper"), &mut s.original, 180., "2026-001");
        }
        if has_prices(kind) {
            ui.horizontal(|ui| {
                title(ui, t("DPH", "VAT"));
                ui.selectable_value(&mut s.payer, true, t("Jsem plátce", "I pay VAT"));
                ui.selectable_value(&mut s.payer, false, t("Nejsem plátce", "I do not pay VAT"));
            });
        }
        ui.add_space(8.);
        let names = match kind {
            Action::Order => (t("Odběratel (ty)", "Buyer (you)"), t("Dodavatel", "Supplier")),
            Action::Expense => (t("Předkládá (ty)", "Submitted by (you)"), t("Zaměstnavatel", "Employer")),
            _ => (t("Dodavatel (ty)", "Supplier (you)"), t("Odběratel", "Customer")),
        };
        if ui.available_width() > 560. {
            ui.columns(2, |c| {
                party(&mut c[0], en, &mut s.supplier, names.0);
                party(&mut c[1], en, &mut s.customer, names.1);
            });
        } else {
            ui.push_id("supplier", |ui| party(ui, en, &mut s.supplier, names.0));
            ui.add_space(6.);
            ui.push_id("customer", |ui| party(ui, en, &mut s.customer, names.1));
        }
        ui.add_space(8.);
        date(ui, en, t("Vystaveno", "Issued"), &mut s.issued);
        if s.payer && matches!(kind, Action::Invoice | Action::Credit | Action::Timesheet) {
            date(ui, en, t("Zdanitelné plnění", "Date of supply"), &mut s.taxed);
        }
        if has_payment(kind) || kind == Action::Quote {
            let label = if kind == Action::Quote { t("Platí do", "Valid until") } else { t("Splatnost", "Due date") };
            ui.horizontal(|ui| {
                date(ui, en, label, &mut s.due);
                for days in [7, 14, 30] {
                    if ui.small_button(format!("+{days}")).on_hover_text(t("dnů od vystavení", "days from issue")).clicked()
                        && let Some(from) = day(&s.issued)
                    {
                        s.due = (from + Duration::days(days)).format("%-d. %-m. %Y").to_string();
                    }
                }
            });
        }
        if has_payment(kind) {
            line(ui, t("Číslo účtu nebo IBAN", "Account or IBAN"), &mut s.account, 260., "19-2000145399/0800");
            line(ui, t("Variabilní symbol", "Variable symbol"), &mut s.vs, 130., "");
        }
        ui.add_space(8.);
        ui.label(RichText::new(if kind == Action::Timesheet { t("Odvedená práce", "Work done") } else { t("Položky", "Items") }).strong());
        items(ui, en, s);
        if has_prices(kind) {
            ui.horizontal_wrapped(|ui| {
                if s.payer {
                    ui.checkbox(&mut s.gross, t("Ceny jsou včetně DPH", "Prices include VAT"));
                }
                ui.checkbox(&mut s.round, t("Zaokrouhlit na celé koruny", "Round to whole crowns"));
                if has_payment(kind) {
                    ui.checkbox(&mut s.qr, t("QR platba", "QR payment"));
                }
            });
        }
        ui.add_space(4.);
        ui.label(t("Poznámka", "Note"));
        ui.add(TextEdit::multiline(&mut s.note).margin(EDGE).desired_rows(2).desired_width(f32::INFINITY));
        ui.horizontal(|ui| {
            title(ui, "Logo");
            if ui.button(t("Vybrat obrázek", "Choose a picture")).clicked() && self.picking.is_none() {
                let (tx, rx) = channel();
                std::thread::spawn(move || tx.send(rfd::FileDialog::new().add_filter("PNG, JPG", &["png", "PNG", "jpg", "JPG", "jpeg"]).pick_file()));
                self.picking = Some(rx);
            }
            if let Some(name) = s.logo.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()) {
                ui.label(name);
                if ui.small_button("×").clicked() {
                    s.logo = None;
                }
            }
        });

        ui.add_space(8.);
        let sums = totals(s, en);
        let mut ready = false;
        board(ui, |ui| match &sums {
            Ok(sums) => {
                ready = true;
                if has_prices(kind) {
                    if s.payer {
                        for (rate, net, tax) in &sums.rates {
                            let rate = fmt(*rate as f64 / 100., en).unwrap_or_default();
                            ui.colored_label(MUTED, format!("{} {rate} %:  {} {}  +  {} {}", t("Sazba", "Rate"), t("základ", "net"), money(*net, en), t("DPH", "VAT"), money(*tax, en)));
                        }
                    }
                    let label = if kind == Action::Credit { t("K vrácení", "To be returned") } else { t("Celkem", "Total") };
                    ui.label(RichText::new(format!("{label}  {} Kč", money(sums.total, en))).size(25.).strong().color(accent));
                } else {
                    ui.label(format!("{} {}", t("Položek:", "Items:"), s.rows.len()));
                }
                for remark in remarks(s, sums, en) {
                    ui.colored_label(Color32::from_rgb(240, 185, 119), remark);
                }
            }
            Err(why) => {
                ui.colored_label(MUTED, why);
            }
        });
        ui.add_space(8.);
        ui.horizontal_wrapped(|ui| {
            if button(ui, t("Vytvořit PDF", "Create PDF"), accent, ready && self.working.is_none()) {
                let (sheet, dir) = (self.sheet.clone(), output.to_owned());
                let (tx, rx) = channel();
                std::thread::spawn(move || {
                    let made = pdf(&sheet, en).and_then(|bytes| {
                        // The number becomes a part of the file name.
                        let number: String = sheet.number.chars().map(|c| if c.is_alphanumeric() || "-_".contains(c) { c } else { '-' }).take(60).collect();
                        let name = format!("{} {number}", invoice::title(sheet.kind, false, en));
                        publish(&dir, &format!("{}.pdf", name.trim()), &bytes, &AtomicBool::new(false))
                    });
                    let _ = tx.send(made);
                });
                self.working = Some(rx);
                self.notice = None;
            }
            if self.working.is_some() {
                ui.spinner();
            }
            if ui.button(t("Zapamatovat moje údaje", "Remember my details")).on_hover_text(t("Dodavatel, účet, DPH a logo. Uloží se jen v tomto počítači.", "Supplier, account, VAT and logo. Kept only in this computer.")).clicked() {
                self.kept = Own {
                    supplier: self.sheet.supplier.clone(),
                    account: self.sheet.account.clone(),
                    payer: Some(self.sheet.payer),
                    logo: self.sheet.logo.clone(),
                    number: self.kept.number.clone(),
                };
                self.notice = Some(store(&self.kept).map(|_| String::new()));
            }
            if self.kept.payer.is_some() && ui.button(t("Zapomenout údaje", "Forget my details")).clicked() {
                self.kept = Own::default();
                self.notice = Some(forget().map(|_| String::new()));
            }
            if ui.button(t("Nový doklad", "New paper")).clicked() {
                self.fresh();
            }
        });
        match &self.notice {
            Some(Ok(path)) if path.is_empty() => {
                ui.colored_label(accent, t("Hotovo", "Done"));
            }
            Some(Ok(path)) => {
                ui.colored_label(accent, t("Hotovo · kliknutím zobrazíš ve složce", "Done · click to show in folder"));
                let path = Path::new(path);
                if ui.button(format!("✓  {}", path.file_name().unwrap_or_default().to_string_lossy())).clicked() {
                    let _ = crate::system::explore(path, true);
                }
            }
            Some(Err(why)) => {
                ui.colored_label(RED, why);
            }
            None => {}
        }
    }
}

fn items(ui: &mut Ui, en: bool, s: &mut Sheet) {
    let t = |cs: &'static str, text: &'static str| tr(en, cs, text);
    let (prices, taxed) = (has_prices(s.kind), has_prices(s.kind) && s.payer);
    let small = [62., 52., if prices { 92. } else { 0. }, if taxed { 66. } else { 0. }];
    let gap = ui.spacing().item_spacing.x;
    let name = (ui.available_width() - small.iter().sum::<f32>() - gap * 6. - 30.).max(110.);
    let hours = s.kind == Action::Timesheet;
    ui.horizontal(|ui| {
        let heads = [(name, t("Název", "Name")), (small[0], if hours { t("Hodiny", "Hours") } else { t("Počet", "Count") }), (small[1], t("Jedn.", "Unit")), (small[2], t("Cena", "Price")), (small[3], t("DPH %", "VAT %"))];
        for (w, text) in heads.into_iter().filter(|h| h.0 > 0.) {
            ui.allocate_ui(vec2(w, 18.), |ui| {
                ui.set_min_width(w);
                ui.label(RichText::new(text).size(12.5).color(MUTED));
            });
        }
    });
    let mut gone = None;
    let many = s.rows.len() > 1;
    for (i, row) in s.rows.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            ui.horizontal(|ui| {
                let mut cell = |w: f32, value: &mut String, example: &str, number: bool| {
                    let bad = number && !value.trim().is_empty() && crate::calculate::common::number(value).is_none();
                    let mut edit = TextEdit::singleline(value).margin(EDGE).hint_text(hint(example));
                    if bad {
                        edit = edit.text_color(RED);
                    }
                    ui.add_sized(vec2(w, 30.), edit);
                };
                cell(name, &mut row.name, t("Co prodáváš", "What you sell"), false);
                cell(small[0], &mut row.count, "1", true);
                cell(small[1], &mut row.unit, if hours { "h" } else { t("ks", "pcs") }, false);
                if prices {
                    cell(small[2], &mut row.price, "0,00", true);
                }
                if taxed {
                    egui::ComboBox::from_id_salt("rate").width(small[3] - 8.).selected_text(&row.rate).show_ui(ui, |ui| {
                        for rate in ["21", "12", "0"] {
                            ui.selectable_value(&mut row.rate, rate.into(), rate);
                        }
                        ui.add(TextEdit::singleline(&mut row.rate).desired_width(50.));
                    });
                }
                if many && ui.small_button("×").on_hover_text(t("Odebrat", "Remove")).clicked() {
                    gone = Some(i);
                }
            });
        });
    }
    if let Some(i) = gone {
        s.rows.remove(i);
    }
    if s.rows.len() < 200 && ui.button(t("+ Přidat položku", "+ Add an item")).clicked() {
        let rate = s.rows.last().map_or("21".into(), |r| r.rate.clone());
        s.rows.push(Row { count: "1".into(), rate, ..Default::default() });
    }
}

#[test]
fn every_screen_draws() {
    crate::form::check(&ENGINE, &[]);
    let ctx = egui::Context::default();
    for en in [false, true] {
        for (index, item) in ITEMS.iter().enumerate() {
            for width in [420., 900.] {
                let mut panel = Panel::default();
                panel.open(index);
                let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 900.))), ..Default::default() };
                for _ in 0..2 {
                    let _ = ctx.run(input.clone(), |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| panel.ui(ui, en, Color32::GREEN, Path::new("/nowhere"), item.tool));
                    });
                }
            }
        }
    }
}
