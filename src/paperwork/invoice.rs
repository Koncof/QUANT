//! Invoices, quotes and similar papers: the data, the sums and the page.
use super::{
    pdf::{BLUE, INK, Paper, SOFT},
    *,
};
use crate::form::day;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
#[serde(default)]
pub struct Party {
    pub name: String,
    pub address: String,
    pub ico: String,
    pub dic: String,
    pub contact: String,
}
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    pub count: String,
    pub unit: String,
    pub price: String,
    pub rate: String,
}
#[derive(Clone, Debug)]
pub struct Sheet {
    pub kind: Action,
    pub number: String,
    /// The paper that a credit note corrects.
    pub original: String,
    pub issued: String,
    pub taxed: String,
    pub due: String,
    pub supplier: Party,
    pub customer: Party,
    pub payer: bool,
    /// Prices of the items already hold the tax.
    pub gross: bool,
    pub account: String,
    pub vs: String,
    pub rows: Vec<Row>,
    pub round: bool,
    pub qr: bool,
    pub note: String,
    pub logo: Option<PathBuf>,
}
impl Default for Sheet {
    fn default() -> Self {
        Self {
            kind: Action::Invoice,
            number: String::new(),
            original: String::new(),
            issued: String::new(),
            taxed: String::new(),
            due: String::new(),
            supplier: Party::default(),
            customer: Party::default(),
            payer: true,
            gross: false,
            account: String::new(),
            vs: String::new(),
            rows: vec![Row { count: "1".into(), rate: "21".into(), ..Default::default() }],
            round: false,
            qr: true,
            note: String::new(),
            logo: None,
        }
    }
}

/// Sums in hundredths of a crown.
#[derive(Default, Debug, PartialEq)]
pub struct Totals {
    /// Net, or the price as it was entered.
    pub rows: Vec<i128>,
    /// Rate in hundredths of a percent, net and tax.
    pub rates: Vec<(i128, i128, i128)>,
    pub net: i128,
    pub tax: i128,
    pub rounding: i128,
    pub total: i128,
}

pub fn has_prices(kind: Action) -> bool {
    kind != Action::Delivery
}
pub fn has_payment(kind: Action) -> bool {
    matches!(kind, Action::Invoice | Action::Proforma | Action::Timesheet)
}
pub fn title(kind: Action, payer: bool, en: bool) -> &'static str {
    let t = |cs: &'static str, text: &'static str| tr(en, cs, text);
    match kind {
        Action::Invoice | Action::Timesheet if payer => t("Faktura, daňový doklad", "Tax invoice"),
        Action::Invoice | Action::Timesheet => t("Faktura", "Invoice"),
        Action::Proforma => t("Zálohová faktura", "Pro forma invoice"),
        Action::Credit => t("Opravný daňový doklad", "Credit note"),
        Action::Quote => t("Nabídka", "Quote"),
        Action::Order => t("Objednávka", "Purchase order"),
        Action::Delivery => t("Dodací list", "Delivery note"),
        Action::Receipt => t("Účtenka", "Receipt"),
        _ => t("Vyúčtování výdajů", "Expense report"),
    }
}

/// A positive number with at most this many decimal places.
fn amount(s: &str, places: usize) -> Option<i128> {
    let part = s.trim().replace(',', ".");
    if part.split_once('.').is_some_and(|(_, p)| p.len() > places) {
        return None;
    }
    decimal(s, places).filter(|n| (0..1_000_000_000_000_000).contains(n))
}
pub fn money(cents: i128, en: bool) -> String {
    let v = cents.unsigned_abs();
    let digits = (v / 100).to_string();
    let mut whole = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            whole.push(if en { ',' } else { '\u{a0}' });
        }
        whole.push(c);
    }
    format!("{}{whole}{}{:02}", if cents < 0 { "-" } else { "" }, if en { '.' } else { ',' }, v % 100)
}
fn percent(rate: i128, en: bool) -> String {
    format!("{} %", fmt(rate as f64 / 100., en).unwrap_or_default())
}

/// Adds the items up. The tax is worked out from the sum for each rate.
pub fn totals(sheet: &Sheet, en: bool) -> Result<Totals, String> {
    let sign = if sheet.kind == Action::Credit { -1 } else { 1 };
    let mut out = Totals::default();
    let mut sums: std::collections::BTreeMap<i128, i128> = Default::default();
    for (i, row) in sheet.rows.iter().enumerate() {
        let wrong = |what: &str| format!("{} {}: {what}", tr(en, "Položka", "Item"), i + 1);
        if row.name.trim().is_empty() {
            return Err(wrong(tr(en, "chybí název", "the name is missing")));
        }
        let count = amount(&row.count, 3).filter(|n| *n > 0).ok_or_else(|| wrong(tr(en, "zkontroluj množství", "check the quantity")))?;
        if !has_prices(sheet.kind) {
            continue;
        }
        let price = amount(&row.price, 2).ok_or_else(|| wrong(tr(en, "zkontroluj cenu", "check the price")))?;
        let rate = if sheet.payer { amount(&row.rate, 2).filter(|r| *r <= 10_000).ok_or_else(|| wrong(tr(en, "zkontroluj sazbu DPH", "check the VAT rate")))? } else { 0 };
        let sum = sign * divide(count * price, 1000);
        out.rows.push(sum);
        *sums.entry(rate).or_default() += sum;
    }
    if sheet.rows.is_empty() {
        return Err(tr(en, "Přidej aspoň jednu položku.", "Add at least one item.").into());
    }
    for (rate, sum) in sums.into_iter().rev() {
        let (net, tax) = if sheet.gross && sheet.payer {
            let net = divide(sum * 10_000, 10_000 + rate);
            (net, sum - net)
        } else {
            (sum, divide(sum * rate, 10_000))
        };
        out.net += net;
        out.tax += tax;
        out.rates.push((rate, net, tax));
    }
    out.total = out.net + out.tax;
    if sheet.round {
        let whole = divide(out.total, 100) * 100;
        out.rounding = whole - out.total;
        out.total = whole;
    }
    Ok(out)
}

/// The account for a transfer. Empty means none, a wrong one is an error.
fn account(sheet: &Sheet, en: bool) -> Result<Option<String>, String> {
    let s = sheet.account.trim();
    if s.is_empty() {
        return Ok(None);
    }
    bank::account(s).or_else(|| bank::iban(s)).map(Some).ok_or_else(|| tr(en, "Číslo účtu nesouhlasí, nejspíš je v něm překlep.", "The account number does not add up, it may have a typo.").into())
}
fn plain_ascii(s: &str, most: usize) -> String {
    let s = crate::text_edit::accents(s).to_uppercase();
    s.chars().filter(|c| c.is_ascii_alphanumeric() || " -/.".contains(*c)).take(most).collect::<String>().trim().into()
}
/// The text of the payment QR code, or why there is none.
pub fn payment(sheet: &Sheet, totals: &Totals, en: bool) -> Result<Option<String>, String> {
    let Some(iban) = account(sheet, en)? else { return Ok(None) };
    let vs = sheet.vs.trim();
    if !vs.is_empty() && (!bank::digits(vs) || vs.len() > 10) {
        return Err(tr(en, "Variabilní symbol má nejvýš 10 číslic.", "The variable symbol has at most 10 digits.").into());
    }
    if !sheet.qr || totals.total <= 0 || !has_payment(sheet.kind) {
        return Ok(None);
    }
    let sum = format!("{}.{:02}", totals.total / 100, totals.total % 100);
    // The standard for QR payments has only ten characters for the amount.
    if sum.len() > 10 {
        return Ok(None);
    }
    let mut out = format!("SPD*1.0*ACC:{iban}*AM:{sum}*CC:CZK");
    if let Some(due) = day(&sheet.due) {
        out += &format!("*DT:{}", due.format("%Y%m%d"));
    }
    if !vs.is_empty() {
        out += &format!("*X-VS:{vs}");
    }
    let message = plain_ascii(&format!("{} {}", title(sheet.kind, false, false), sheet.number), 60);
    if !message.is_empty() {
        out += &format!("*MSG:{message}");
    }
    Ok(Some(out))
}

/// Notes about what the paper will not have, shown before it is made.
pub fn remarks(sheet: &Sheet, totals: &Totals, en: bool) -> Vec<String> {
    let t = |cs: &str, text: &str| if en { text.to_owned() } else { cs.to_owned() };
    let mut out = vec![];
    if sheet.qr && has_payment(sheet.kind) && !sheet.account.trim().is_empty() && totals.total >= 1_000_000_000 {
        out.push(t("QR platba umí nejvýš 9 999 999,99 Kč, doklad bude bez ní.", "A QR payment holds up to CZK 9,999,999.99, the paper will go without it."));
    }
    for (party, cs, text) in [(&sheet.supplier, "dodavatele", "supplier"), (&sheet.customer, "odběratele", "customer")] {
        let ico = party.ico.trim();
        if !ico.is_empty() && !bank::ico(ico) {
            out.push(t(&format!("IČO {cs} nesouhlasí, nejspíš je v něm překlep."), &format!("The company ID of the {text} does not add up, it may have a typo.")));
        }
    }
    if sheet.kind == Action::Credit && sheet.original.trim().is_empty() {
        out.push(t("Doplň číslo původního dokladu.", "Add the number of the original paper."));
    }
    if sheet.payer && matches!(sheet.kind, Action::Invoice | Action::Timesheet) && sheet.supplier.dic.trim().is_empty() {
        out.push(t("Plátce DPH má mít na dokladu DIČ.", "A VAT payer needs a VAT number on the paper."));
    }
    out
}

fn date(s: &str, en: bool) -> String {
    let show = |d: NaiveDate| if en { d.to_string() } else { d.format("%-d. %-m. %Y").to_string() };
    day(s).map_or_else(|| s.trim().to_owned(), show)
}
/// `CZ65 0800 0000 1920 0014 5399`
fn grouped(iban: &str) -> String {
    iban.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c)).collect::<Vec<_>>().join(" ")
}

pub fn pdf(sheet: &Sheet, en: bool) -> Result<Vec<u8>, String> {
    let t = |cs: &'static str, text: &'static str| tr(en, cs, text);
    let sums = totals(sheet, en)?;
    let qr = payment(sheet, &sums, en)?;
    let iban = account(sheet, en)?;
    let (left, right) = (42., 553.);
    let mut p = Paper::new(595., 842., en)?;
    p.fill(0., 0., 595., 5., BLUE);
    if let Some(logo) = &sheet.logo {
        p.logo(logo, right, 26., 150., 50.)?;
    }
    p.text(left, 48., 20., BLUE, true, title(sheet.kind, sheet.payer, en))?;
    let mut y = 68.;
    if !sheet.number.trim().is_empty() {
        p.text(left, y, 12., INK, false, &format!("{} {}", t("Číslo", "No."), sheet.number.trim()))?;
        y += 16.;
    }
    if !sheet.original.trim().is_empty() && sheet.kind == Action::Credit {
        p.text(left, y, 10., SOFT, false, &format!("{} {}", t("K původnímu dokladu", "Corrects"), sheet.original.trim()))?;
        y += 16.;
    }
    y = y.max(92.) + 14.;

    // Both parties side by side.
    let names = match sheet.kind {
        Action::Order => (t("Odběratel", "Buyer"), t("Dodavatel", "Supplier")),
        Action::Expense => (t("Předkládá", "Submitted by"), t("Zaměstnavatel", "Employer")),
        _ => (t("Dodavatel", "Supplier"), t("Odběratel", "Customer")),
    };
    let mut bottom = y;
    for (x, name, party) in [(left, names.0, &sheet.supplier), (308., names.1, &sheet.customer)] {
        if *party == Party::default() {
            continue;
        }
        let mut at = y;
        p.text(x, at, 9., SOFT, false, name)?;
        at += 16.;
        for row in p.wrap(party.name.trim(), 12., 240.) {
            p.text(x, at, 12., INK, true, &row)?;
            at += 15.;
        }
        let ids = [(t("IČO", "Company ID"), &party.ico), (t("DIČ", "VAT ID"), &party.dic)];
        let ids = ids.iter().filter(|i| !i.1.trim().is_empty()).map(|(k, v)| format!("{k} {}", v.trim()));
        let lines: Vec<String> = party.address.lines().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).chain(ids).chain(party.contact.lines().map(str::to_owned)).collect();
        for line in lines {
            for row in p.wrap(&line, 10., 240.) {
                p.text(x, at, 10., INK, false, &row)?;
                at += 13.5;
            }
        }
        if x == left && !sheet.payer && has_prices(sheet.kind) && !matches!(sheet.kind, Action::Order | Action::Expense) {
            p.text(x, at, 10., SOFT, false, t("Neplátce DPH", "Not a VAT payer"))?;
            at += 13.5;
        }
        bottom = bottom.max(at);
    }
    y = bottom + 10.;

    // Dates and payment in two columns.
    let mut facts: Vec<(&str, String)> = vec![];
    let mut fact = |name: &'static str, value: String| {
        if !value.is_empty() {
            facts.push((name, value));
        }
    };
    fact(t("Vystaveno", "Issued"), date(&sheet.issued, en));
    if sheet.payer && matches!(sheet.kind, Action::Invoice | Action::Credit | Action::Timesheet) {
        fact(t("Datum zdanitelného plnění", "Date of supply"), date(&sheet.taxed, en));
    }
    let due = if sheet.kind == Action::Quote { t("Platí do", "Valid until") } else { t("Splatnost", "Due date") };
    if has_payment(sheet.kind) || sheet.kind == Action::Quote {
        fact(due, date(&sheet.due, en));
    }
    if has_payment(sheet.kind) {
        if let Some(iban) = &iban {
            let own = sheet.account.trim();
            if own.contains('/') {
                fact(t("Číslo účtu", "Account"), own.split_whitespace().collect());
            }
            fact("IBAN", grouped(iban));
        }
        fact(t("Variabilní symbol", "Variable symbol"), sheet.vs.trim().into());
    }
    if !facts.is_empty() {
        let height = facts.len().div_ceil(2) as f32 * 17. + 12.;
        p.fill(left, y, right - left, height, [0.945, 0.957, 0.98]);
        for (i, (name, value)) in facts.iter().enumerate() {
            let (x, at) = (if i % 2 == 0 { left + 10. } else { 308. }, y + 19. + (i / 2) as f32 * 17.);
            p.text(x, at, 9.5, SOFT, false, name)?;
            let start = (x + p.measure(name, 9.5) + 8.).max(x + 92.);
            p.text(start, at, 10., INK, false, value)?;
        }
        y += height;
    }
    y += 22.;

    let prices = has_prices(sheet.kind);
    let taxed = prices && sheet.payer;
    let head = |p: &mut Paper, y: f32| -> Result<(), String> {
        p.text(left, y, 9., SOFT, false, if sheet.kind == Action::Timesheet { t("Práce", "Work") } else { t("Položka", "Item") })?;
        p.right(if prices { 345. } else { right }, y, 9., SOFT, false, if sheet.kind == Action::Timesheet { t("Hodiny", "Hours") } else { t("Množství", "Quantity") })?;
        if prices {
            p.right(425., y, 9., SOFT, false, t("Cena za jednotku", "Unit price"))?;
            if taxed {
                p.right(468., y, 9., SOFT, false, t("DPH", "VAT"))?;
            }
            p.right(right, y, 9., SOFT, false, match (taxed, sheet.gross) {
                (true, false) => t("Celkem bez DPH", "Total net"),
                (true, true) => t("Celkem s DPH", "Total gross"),
                _ => t("Celkem", "Total"),
            })?;
        }
        p.fill(left, y + 5., right - left, 0.8, [0.75, 0.79, 0.86]);
        Ok(())
    };
    let next = |p: &mut Paper| p.pages.push(String::new());
    head(&mut p, y)?;
    y += 20.;
    let wide = if prices { 250. } else { 400. };
    for (i, row) in sheet.rows.iter().enumerate() {
        let lines = p.wrap(row.name.trim(), 10., wide);
        if y + lines.len() as f32 * 13. > 800. {
            next(&mut p);
            y = 50.;
            head(&mut p, y)?;
            y += 20.;
        }
        let count = fmt(amount(&row.count, 3).unwrap_or(0) as f64 / 1000., en).unwrap_or_default();
        p.right(if prices { 345. } else { right }, y, 10., INK, false, format!("{count} {}", row.unit.trim()).trim())?;
        if prices {
            p.right(425., y, 10., INK, false, &money(amount(&row.price, 2).unwrap_or(0), en))?;
            if taxed {
                p.right(468., y, 10., INK, false, &percent(amount(&row.rate, 2).unwrap_or(0), en))?;
            }
            p.right(right, y, 10., INK, false, &money(sums.rows[i], en))?;
        }
        for line in lines {
            p.text(left, y, 10., INK, false, &line)?;
            y += 13.;
        }
        y += 6.;
    }

    // The sums, the payment code and the note stay together on one page.
    let note = p.wrap(&sheet.note.replace('\n', " \u{1}"), 10., right - left).len().max(sheet.note.lines().count()) as f32 * 13.5;
    let below = if prices { 74. + sums.rates.len() as f32 * 15. } else { 10. };
    let below = below.max(if qr.is_some() { 136. } else { 0. }) + note + 20.;
    if y + below > 806. {
        next(&mut p);
        y = 50.;
    }
    let top = y;
    if prices {
        p.fill(left, y - 4., right - left, 0.8, [0.75, 0.79, 0.86]);
        y += 14.;
        if taxed {
            for (x, name) in [(368., t("Sazba", "Rate")), (460., t("Základ", "Net")), (right, t("DPH", "VAT"))] {
                p.right(x, y, 9., SOFT, false, name)?;
            }
            y += 15.;
            for (rate, net, tax) in &sums.rates {
                p.right(368., y, 10., INK, false, &percent(*rate, en))?;
                p.right(460., y, 10., INK, false, &money(*net, en))?;
                p.right(right, y, 10., INK, false, &money(*tax, en))?;
                y += 15.;
            }
        }
        if sums.rounding != 0 {
            p.text(320., y, 10., SOFT, false, t("Zaokrouhlení", "Rounding"))?;
            p.right(right, y, 10., INK, false, &money(sums.rounding, en))?;
            y += 15.;
        }
        y += 12.;
        let last = match sheet.kind {
            Action::Credit => t("K vrácení", "To be returned"),
            kind if has_payment(kind) => t("K úhradě", "To pay"),
            _ => t("Celkem", "Total"),
        };
        p.text(320., y, 13., BLUE, true, last)?;
        p.right(right, y, 16., BLUE, true, &if en { format!("CZK {}", money(sums.total, en)) } else { format!("{} Kč", money(sums.total, en)) })?;
        y += 14.;
    }
    if let Some(qr) = &qr {
        p.qr(left - 6., top + 4., 112., qr)?;
        p.text(left + 4., top + 124., 9., SOFT, false, t("QR platba", "QR payment"))?;
        y = y.max(top + 136.);
    }
    if sheet.kind == Action::Proforma {
        y += 14.;
        p.text(left, y, 9.5, SOFT, false, t("Tohle není daňový doklad.", "This is not a tax document."))?;
    }
    y += 16.;
    for line in sheet.note.lines() {
        for row in p.wrap(line, 10., right - left) {
            if y > 812. {
                next(&mut p);
                y = 50.;
            }
            p.text(left, y, 10., INK, false, &row)?;
            y += 13.5;
        }
    }
    p.finish()
}

/// Own details that fill in every new paper. They stay in this computer.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Own {
    pub supplier: Party,
    pub account: String,
    pub payer: Option<bool>,
    pub logo: Option<PathBuf>,
    pub number: String,
}
fn own_file() -> Option<PathBuf> {
    // Tests must not read or change the details of the person who runs them.
    if cfg!(test) {
        return None;
    }
    #[cfg(windows)]
    let base = PathBuf::from(std::env::var_os("APPDATA")?).join("QUANT");
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))?.join("QUANT");
    Some(base.join("invoices.json"))
}
pub fn load() -> Own {
    own_file().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}
pub fn store(own: &Own) -> Result<(), String> {
    let Some(file) = own_file() else { return Ok(()) };
    let dir = file.parent().ok_or("?")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let temp = file.with_extension("new");
    std::fs::write(&temp, serde_json::to_vec_pretty(own).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::rename(temp, file).map_err(|e| e.to_string())
}
pub fn forget() -> Result<(), String> {
    match own_file().map(std::fs::remove_file) {
        Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}
/// `2026-001` is followed by `2026-002`, and a new year starts again.
pub fn following(last: &str, year: i32) -> String {
    let last = last.trim();
    let digits = last.len() - last.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let (head, tail) = last.split_at(last.len() - digits);
    let years = |s: &str| (2000..2200).find(|y| s.contains(&y.to_string()));
    if let Some(old) = years(head).filter(|y| *y != year) {
        return format!("{}{:0digits$}", head.replace(&old.to_string(), &year.to_string()), 1);
    }
    match tail.parse::<u64>() {
        Ok(n) if digits <= 18 => format!("{head}{:0digits$}", n + 1),
        _ => format!("{year}-001"),
    }
}
