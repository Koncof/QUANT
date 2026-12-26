//! Figures from a receipt: the shop, the date, items and sums, each with the
//! line it comes from. The rules follow Open Jellykit (MIT), see THIRD_PARTY.md.
use super::*;
use crate::form::{MUTED, Value, board, button, hint, table, thousands};
use chrono::NaiveDate;
use eframe::egui::{self, Color32, ComboBox, RichText, TextEdit, Ui};
use regex::Regex;
use std::{
    path::PathBuf,
    sync::{Arc, LazyLock, atomic::Ordering, mpsc::{Receiver, TryRecvError, channel}},
};

/// Names of the values in the order of `Draft::values`.
pub const VALUES: [&str; 8] = ["Obchod|Shop", "Datum|Date", "Měna|Currency", "Základ|Subtotal", "Daň|Tax", "Spropitné|Tip", "Celkem|Total", "Platba|Payment"];
const ITEMS_HEAD: [&str; 3] = ["Věc|Item", "#Kusů|#Quantity", "#Cena|#Price"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    Item,
    Subtotal,
    Tax,
    TaxTotal,
    Tip,
    Rounding,
    Total,
    Tender,
    Ignore,
}
#[derive(Clone, Default, Debug)]
pub struct Draft {
    pub values: [String; 8],
    /// Lines that the values come from, counted from one.
    pub sources: [Vec<usize>; 8],
    /// Name, count and price.
    pub items: Vec<[String; 3]>,
    /// The day and the month could be the other way round.
    pub doubt: bool,
    /// Rounding above the total in hundredths.
    pub rounding: i64,
    pub tip_inside: bool,
}

struct Amount {
    cents: i64,
    start: usize,
    sign: String,
}
/// Letters that a reader takes for digits, next to a digit: `1O.5O`.
fn repair(line: &str) -> Vec<char> {
    let chars: Vec<char> = line.chars().collect();
    let digit = |i: Option<usize>| i.and_then(|i| chars.get(i)).is_some_and(char::is_ascii_digit);
    let dot = |i: Option<usize>| i.and_then(|i| chars.get(i)).is_some_and(|c| matches!(c, '.' | ','));
    chars.iter().enumerate().map(|(i, c)| {
        let fixed = match c { 'O' | 'o' => '0', 'I' | 'l' | '|' => '1', _ => return *c };
        let (before, after) = (i.checked_sub(1), Some(i + 1));
        let near = digit(before) || digit(after) || dot(before) && digit(i.checked_sub(2)) || dot(after) && digit(Some(i + 2));
        if near { fixed } else { *c }
    }).collect()
}
fn amounts(line: &str) -> Vec<Amount> {
    static AMOUNT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\()?(-)?((?:[$€£¥₹]|S|USD|EUR|GBP|CAD|AUD|NZD|CHF|CZK|PLN)\s?)?(-)?(\d{1,3}(?:[ \u{a0},.']\d{3})+|\d+)\s?([.,])\s?(\d{2})(-|\))?").unwrap());
    let chars = repair(line);
    let text: String = chars.iter().collect();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(m) = AMOUNT.captures_at(&text, from) {
        let all = m.get(0).unwrap();
        let before: Vec<char> = text[..all.start()].chars().rev().take(2).collect();
        let first = all.as_str().chars().next().unwrap_or(' ');
        let rest = &text[all.end()..];
        let mut next = rest.chars();
        let (n0, n1) = (next.next(), next.next());
        let digit = |c: Option<&char>| c.is_some_and(char::is_ascii_digit);
        let inside = digit(before.first())
            || before.first().is_some_and(|c| ".,/:".contains(*c)) && digit(before.get(1))
            || rest.trim_start().starts_with('%')
            || n0.is_some_and(|c| c.is_ascii_digit() || ".,/:-".contains(c) && n1.is_some_and(|c| c.is_ascii_digit()))
            || before.first().is_some_and(|c| c.is_alphabetic()) && first.is_alphabetic();
        if inside {
            // The next try begins after the first digit or sign.
            from = all.start() + first.len_utf8();
            continue;
        }
        let whole: String = m[5].chars().filter(char::is_ascii_digit).collect();
        let minus = m.get(2).or(m.get(4)).is_some() || m.get(8).is_some_and(|c| c.as_str() == "-" || m.get(1).is_some());
        if let Ok(units) = whole.parse::<i64>()
            && units < 1_000_000_000_000
        {
            let cents = units * 100 + m[7].parse::<i64>().unwrap_or(0);
            let sign = m.get(3).map_or("", |s| s.as_str().trim());
            out.push(Amount { cents: if minus { -cents } else { cents }, start: text[..all.start()].chars().count(), sign: if sign == "S" { "$".into() } else { sign.into() } });
        }
        from = all.end();
    }
    out
}
pub fn show(cents: i64) -> String {
    format!("{}{}.{:02}", if cents < 0 { "-" } else { "" }, cents.abs() / 100, cents.abs() % 100)
}
/// A typed amount in hundredths. Whole numbers are fine here.
fn cents(text: &str) -> Option<i64> {
    let clean: String = text.chars().filter(|c| !c.is_whitespace() && !"$€£¥₹".contains(*c)).collect::<String>().trim_end_matches("Kč").to_owned();
    let list = amounts(&clean);
    if let [one] = list.as_slice() {
        return Some(one.cents);
    }
    clean.parse::<i64>().ok().filter(|n| n.abs() < 1_000_000_000_000).map(|n| n * 100)
}

/// Capitals without accents, digits that look like letters turned back.
fn keys(text: &str) -> String {
    let plain = crate::text_edit::accents(text).to_uppercase();
    plain.split_whitespace().collect::<Vec<_>>().join(" ").replace('0', "O").replace(['1', '|', '!'], "I").replace('5', "S")
}
macro_rules! pattern {
    ($name:ident, $text:literal) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).unwrap());
    };
}
pattern!(TOTAL, r"\bTOTA[LI]\b|\bTOTA[LI][A-Z]|GRAND ?TOTA|\bCELKEM\b|\bCELKOM\b|\bSUMA\b|K UHRADE|K PLATBE|K ZAPLACENI|\bGESAMT|\bSUMME\b|\bRAZEM\b");
pattern!(TAX, r"\b(?:SALES ?)?TAX\b|\bVAT\b|\b[GHPQ]ST\b|\bMWST\b|\bIVA\b|\bTVA\b|\bDPH\b|\bDAN\b|\bPTU\b");
pattern!(TENDER, r"\bCHANGE\b|TENDER|CASH ?BACK|\bPAID\b|\bPAYMENT\b|\bRECEIVED\b|^CASH\b|\bVISA\b|MASTER ?CARD|\bAMEX\b|AMERICAN EXPRESS|\bDISCOVER\b|\bMAESTRO\b|\bDEBIT\b|\bCREDIT\b|\bCARD\b|APPLE ?PAY|GOOGLE ?PAY|HOTOV|\bKARTA\b|KARTOU|\bVRACENO\b|\bVRATIT\b|\bVYDAVOK\b|\bPLACENO\b|\bPRIJATO\b|ZAPLACENO|STRAVENK|\bBAR\b|GEGEBEN");
pattern!(IGNORE, r"SAVINGS|SAVED|\bPOINTS\b|REWARD|TAXABLE|\bBODY\b|USETRIL|USPORA|\bBALANCE\b");
pattern!(DUE, r"(?:TOTA[LI]|BALANCE|AMOUNT) ?DUE\b");
pattern!(COUNTS, r"\bITEMS?\b|\bQTY\b|\bCOUNT\b|\bUNITS\b|\bPOLOZEK\b|\bKUSU\b|\bKS\b");
pattern!(SUBTOTAL, r"SUB ?-? ?TOTA[LI]|\bNET ?(?:TOTA[LI]|AMOUNT|SALES)\b|TOTA[LI] ?NET\b|MEZISOUCET|MEDZISUCET|\bZAKLAD\b|BEZ DPH|ZWISCHENSUMME");
pattern!(BEFORE_TAX, r"\bEXCL|BEFORE ?TAX|PRE-? ?TAX");
pattern!(TIP, r"\bTIP\b|GRATUITY|SERVICE ?CHARGE|SPROPITN|TRINKGELD");
pattern!(ROUNDING, r"^(?:BILL )?ROUND(?:ING|ED| OFF| UP| DOWN)(?: (?:ADJ|ADJUSTMENT|AMOUNT|AMT|DIFF|DIFFERENCE))?$|^(?:HALEROVE )?(?:ZAOKROUHLENI|VYROVNANI|ZAOKRUHLENIE)$|^RUNDUNG$");
pattern!(DISCOUNT, r"(?i)\b(?:discounts?|coupons?|sleva|zľava|rabatt?)\b[\s\d%.,:#*()-]*$");

fn role(label: &str, cents: i64) -> Role {
    if label.chars().filter(|c| c.is_alphabetic()).count() < 2 {
        return Role::Ignore;
    }
    static NUMBERED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(TAX|VAT|GST|HST|PST|QST|DPH)(\d)").unwrap());
    let k = keys(&NUMBERED.replace_all(label, "$1 $2"));
    let is = |r: &LazyLock<Regex>| r.is_match(&k);
    let discount = k.contains("DISCOUNT") || k.contains("COUPON");
    if is(&DUE) && !(is(&IGNORE) && !k.contains("BALANCE")) {
        return Role::Total;
    }
    if is(&IGNORE) || is(&TOTAL) && discount && !["AFTER", "LESS", "NET"].iter().any(|w| k.contains(w)) {
        return Role::Ignore;
    }
    // „Celkem k úhradě kartou" is the total, not the payment.
    if is(&TENDER) && !["K UHRADE", "K PLATBE", "CELKEM", "CELKOM"].iter().any(|w| k.contains(w)) {
        return Role::Tender;
    }
    if is(&TOTAL) && is(&COUNTS) {
        return Role::Ignore;
    }
    if is(&SUBTOTAL) || is(&TOTAL) && is(&BEFORE_TAX) {
        return Role::Subtotal;
    }
    if is(&TIP) {
        return Role::Tip;
    }
    let at = |r: &LazyLock<Regex>| r.find(&k).map(|m| m.start());
    let with = k.contains("INCL") || k.contains("VCETNE") || k.contains("S DPH") || k.contains("VRATANE");
    if let (Some(tax), Some(total)) = (at(&TAX), at(&TOTAL)) {
        return if k.contains("INCLUDES") || tax < total && !k.contains("INCL ") && !k.contains("INCL.") { Role::TaxTotal } else if with { Role::Total } else { Role::TaxTotal };
    }
    if is(&TAX) {
        return Role::Tax;
    }
    if is(&TOTAL) {
        return Role::Total;
    }
    if ROUNDING.is_match(k.trim_matches(|c: char| !c.is_alphabetic())) && cents.abs() <= 50 {
        return Role::Rounding;
    }
    Role::Item
}

struct Line {
    number: usize,
    text: String,
    amount: Option<i64>,
    count: usize,
    label: String,
    sign: String,
}
struct Entry {
    lines: Vec<usize>,
    label: String,
    cents: i64,
    count: usize,
    role: Role,
}
fn tidy(text: &str) -> String {
    static LEADERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[.\-_·•…:]{3,}").unwrap());
    let text = LEADERS.replace_all(text, " ").split_whitespace().collect::<Vec<_>>().join(" ");
    text.trim_start_matches(|c: char| " -–—:*#|".contains(c)).trim_end_matches(|c: char| " -–—:*#|$€£@".contains(c)).to_owned()
}
fn lines(text: &str) -> Vec<Line> {
    text.chars().take(200_000).collect::<String>().lines().enumerate().filter_map(|(i, raw)| {
        let text = raw.chars().take(400).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            return None;
        }
        // The last amount on a line is its price. Czech receipts write the rate of tax after it.
        let found = amounts(&text);
        let last = found.last();
        let label = tidy(&last.map_or(text.clone(), |a| text.chars().take(a.start).collect()));
        Some(Line { number: i + 1, amount: last.map(|a| a.cents), count: found.len(), label, sign: last.map_or(String::new(), |a| a.sign.clone()), text })
    }).collect()
}
/// Words with their amount, also when the reader took columns one after another.
fn pairs(all: &[Line]) -> Vec<Entry> {
    let letters = |l: &Line| l.label.chars().filter(|c| c.is_alphabetic()).count();
    let words = |l: &Line| l.amount.is_none() && letters(l) >= 2;
    let price = |l: &Line| l.amount.is_some() && letters(l) == 0;
    let entry = |lines: Vec<usize>, label: &str, cents: i64, count: usize| Entry { lines, label: label.into(), cents, count, role: role(label, cents) };
    let mut out = Vec::new();
    let mut i = 0;
    while i < all.len() {
        if !words(&all[i]) {
            if let Some(cents) = all[i].amount {
                out.push(entry(vec![all[i].number], &all[i].label, cents, all[i].count));
            }
            i += 1;
            continue;
        }
        let names = i + all[i..].iter().take_while(|l| words(l)).count();
        let prices = all[names..].iter().take_while(|l| price(l)).count();
        if prices > 0 && prices <= names - i {
            for (name, price) in all[names - prices..names].iter().zip(&all[names..]) {
                out.push(entry(vec![name.number, price.number], &name.label, price.amount.unwrap_or(0), price.count));
            }
            i = names + prices;
        } else {
            i = names;
        }
    }
    out
}

fn full(year: &str) -> i32 {
    let y: i32 = year.parse().unwrap_or(0);
    if year.len() != 2 { y } else if y < 70 { 2000 + y } else { 1900 + y }
}
fn valid(y: i32, m: u32, d: u32) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(y, m, d).filter(|_| (1990..=2100).contains(&y))
}
fn month(word: &str) -> Option<u32> {
    let w = crate::text_edit::accents(word).to_lowercase();
    const EN: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
    const CS: [&str; 12] = ["ledna", "unora", "brezna", "dubna", "kvetna", "cervna", "cervence", "srpna", "zari", "rijna", "listopadu", "prosince"];
    let at = CS.iter().position(|m| *m == w).or_else(|| EN.iter().position(|m| w.len() >= 3 && (m.starts_with(&w) || w == "sept" && *m == "september")))?;
    Some(at as u32 + 1)
}
/// Dates of a line: the date and whether the day comes first, second or can't be told.
fn dates(line: &str, day_first: bool) -> Vec<(NaiveDate, Option<bool>, bool)> {
    pattern!(YEAR, r"\b(\d{4})[-/.](\d{1,2})[-/.](\d{1,2})\b");
    pattern!(DIGITS, r"\b(\d{1,2})[-/.] ?(\d{1,2})[-/.] ?(\d{4}|\d{2})\b");
    pattern!(NAMED, r"\b(\d{1,2})(?:st|nd|rd|th|\.)?[\s.\-/]*(\p{L}{3,9})\.?[\s.\-/,]*(\d{4}|\d{2})\b");
    pattern!(MONTH, r"\b(\p{L}{3,9})\.?[\s.\-/]*(\d{1,2})(?:st|nd|rd|th)?,?[\s.\-/]+(\d{4}|\d{2})\b");
    let n = |t: &str| t.parse::<u32>().unwrap_or(0);
    let mut out = Vec::new();
    out.extend(YEAR.captures_iter(line).filter_map(|m| Some((valid(full(&m[1]), n(&m[2]), n(&m[3]))?, None, false))));
    for m in DIGITS.captures_iter(line) {
        let (a, b, y) = (n(&m[1]), n(&m[2]), full(&m[3]));
        // Dots stand only in dates with the day first.
        let dots = m[0].contains('.');
        match (valid(y, b, a), valid(y, a, b)) {
            (Some(d), Some(other)) if d != other && !dots => out.push((if day_first { d } else { other }, None, true)),
            (Some(d), _) => out.push((d, (a > 12 || dots).then_some(true), false)),
            (None, Some(d)) => out.push((d, Some(false), false)),
            _ => {}
        }
    }
    out.extend(NAMED.captures_iter(line).filter_map(|m| Some((valid(full(&m[3]), month(&m[2])?, n(&m[1]))?, None, false))));
    out.extend(MONTH.captures_iter(line).filter_map(|m| Some((valid(full(&m[3]), month(&m[1])?, n(&m[2]))?, None, false))));
    out
}

/// `order` is `auto`, `dmy` or `mdy`. `None` when it doesn't look like a receipt.
pub fn parse(text: &str, order: &str, en: bool) -> Option<Draft> {
    let all = lines(text);
    let entries = pairs(&all);
    let of = |r: Role| entries.iter().filter(move |e| e.role == r);
    let begin = entries.iter().find(|e| !matches!(e.role, Role::Item | Role::Ignore)).and_then(|e| e.lines.iter().min().copied()).unwrap_or(usize::MAX);
    let items: Vec<&Entry> = of(Role::Item).filter(|e| e.lines.iter().all(|l| *l < begin)).collect();
    if ![Role::Total, Role::Subtotal, Role::Tax, Role::TaxTotal].iter().any(|r| of(*r).next().is_some()) && items.len() < 3 {
        return None;
    }
    let mut out = Draft { tip_inside: true, ..Default::default() };
    let mut put = |i: usize, value: String, lines: Vec<usize>| {
        out.values[i] = value;
        out.sources[i] = lines;
    };
    let total = of(Role::Total).rfind(|e| e.count == 1).or_else(|| of(Role::Total).last());
    if let Some(e) = total {
        put(6, show(e.cents), e.lines.clone());
    }
    let above = |e: &Entry| total.is_none_or(|t| e.lines.iter().max() < t.lines.iter().min());
    // The summary of taxes after a total has the base for each rate, they add up.
    let bases: Vec<&Entry> = of(Role::Subtotal).collect();
    let rates = bases.len() > 1 && bases.iter().all(|e| keys(&e.label).contains("ZAKLAD"));
    if rates {
        put(3, show(bases.iter().map(|e| e.cents).sum()), bases.iter().flat_map(|e| e.lines.clone()).collect());
    } else if let Some(e) = bases.last() {
        put(3, show(e.cents), e.lines.clone());
    }
    let taxes: Vec<&Entry> = match of(Role::TaxTotal).last() { Some(e) => vec![e], None => of(Role::Tax).collect() };
    if !taxes.is_empty() {
        put(4, show(taxes.iter().map(|e| e.cents).sum()), taxes.iter().flat_map(|e| e.lines.clone()).collect());
    }
    let tip = of(Role::Tip).last();
    if let Some(e) = tip {
        put(5, show(e.cents), e.lines.clone());
    }
    // Currency: a code, a sign, then a dollar before an amount.
    pattern!(CODE, r"\b(USD|EUR|GBP|CAD|AUD|NZD|CHF|JPY|INR|SEK|NOK|DKK|PLN|MXN|ZAR|SGD|HKD|CZK|HUF)\b");
    pattern!(CROWNS, r"(?i)\bK[čc¢]\b|\d ?K[čc¢]");
    let mut currency = String::new();
    let first = |f: &dyn Fn(&Line) -> Option<String>| all.iter().find_map(|l| Some((f(l)?, vec![l.number])));
    let found = first(&|l| Some(CODE.captures(&l.text)?[1].to_owned()))
        .or_else(|| first(&|l| CROWNS.is_match(&l.text).then(|| "Kč".into())))
        .or_else(|| first(&|l| l.text.chars().find(|c| "€£₹¥".contains(*c)).map(String::from)))
        .or_else(|| first(&|l| (l.sign == "$").then(|| "$".into())))
        .or_else(|| first(&|l| ["DPH", "CELKEM", "HOTOV", "ICO", "UCTENKA"].iter().any(|w| keys(&l.text).split(|c: char| !c.is_alphabetic()).any(|x| x == *w)).then(|| "Kč".into())));
    if let Some((value, lines)) = found {
        currency.clone_from(&value);
        put(2, value, lines);
    }
    // One date that can be read only one way decides about the others.
    let day_first = match order {
        "dmy" => true,
        "mdy" => false,
        _ => all.iter().flat_map(|l| dates(&l.text, true)).find_map(|d| d.1).unwrap_or(currency != "$" && currency != "USD" && !(currency.is_empty() && en)),
    };
    let dated: Vec<(usize, NaiveDate, bool, bool)> = all.iter().filter_map(|l| { let d = *dates(&l.text, day_first).first()?; let k = keys(&l.text); Some((l.number, d.0, d.2, k.contains("DATE") || k.contains("DATUM"))) }).collect();
    let doubt = if let Some(d) = dated.iter().find(|d| d.3).or(dated.first()) {
        put(1, d.1.to_string(), vec![d.0]);
        d.2
    } else {
        false
    };
    // The name stands above the figures and is mostly letters.
    let figure = entries.first().and_then(|e| e.lines.iter().min().copied()).unwrap_or(usize::MAX);
    pattern!(NOT_NAME, r"^(?:WELCOME|RECEIPT|SALES RECEIPT|CUSTOMER COPY|MERCHANT COPY|TAX INVOICE|INVOICE|THANK|ORDER|TABLE|SERVER|CASHIER|STORE|TEL|PHONE|FAX|WWW|HTTP|DATE|TIME|UCTENKA|DOKLAD|DANOVY|ZJEDNODUSENY|FAKTURA|VITEJTE|DEKUJEME|PRODEJNA|POKLADNA|PROVOZOVNA|DATUM|ICO|DIC|IC|STUL)\b");
    for l in all.iter().take(6).take_while(|l| l.number < figure) {
        let name = l.text.trim_start_matches(|c: char| !c.is_alphanumeric()).trim_end_matches(|c: char| !(c.is_alphanumeric() || ".)!'".contains(c)));
        let count = name.chars().filter(|c| c.is_alphabetic()).count();
        let solid = name.chars().filter(|c| !c.is_whitespace()).count();
        let web = ["@", ".com", ".net", ".org", "www."].iter().any(|w| name.to_lowercase().contains(w));
        if count < 3 || count * 10 < solid * 6 || l.amount.is_some() || web || name.starts_with(|c: char| c.is_ascii_digit()) || NOT_NAME.is_match(&keys(name)) {
            continue;
        }
        put(0, name.into(), vec![l.number]);
        break;
    }
    pattern!(VISA, r"\bVISA\b");
    pattern!(MASTER, r"MASTER ?CARD");
    pattern!(AMEX, r"\bAMEX\b|AMERICAN EXPRESS");
    pattern!(MAESTRO, r"\bMAESTRO\b");
    pattern!(APPLE, r"APPLE ?PAY");
    pattern!(GOOGLE, r"GOOGLE ?PAY");
    pattern!(MEAL, r"STRAVENK|\bEDENRED\b|\bSODEXO\b|\bPLUXEE\b");
    pattern!(GIFT, r"GIFT ?CARD|DARKOV");
    pattern!(CARD, r"\bDEBIT\b|\bCREDIT\b|\bDISCOVER\b|CONTACTLESS|BEZKONTAKT|\bKARTA\b|KARTOU|\bCARD\b");
    pattern!(CASH, r"\bCASH\b(?:$| ?[^ B])|HOTOV");
    let ways: [(&LazyLock<Regex>, &str); 10] = [(&VISA, "Visa"), (&MASTER, "Mastercard"), (&AMEX, "American Express"), (&MAESTRO, "Maestro"), (&APPLE, "Apple Pay"), (&GOOGLE, "Google Pay"), (&MEAL, "stravenky|meal vouchers"), (&GIFT, "dárková karta|gift card"), (&CARD, "karta|card"), (&CASH, "hotovost|cash")];
    if let Some((name, line)) = ways.iter().find_map(|(r, name)| Some((*name, all.iter().find(|l| r.is_match(&keys(&l.text)))?.number))) {
        put(7, crate::form::say(en, name).into(), vec![line]);
    }
    out.rounding = of(Role::Rounding).filter(|e| above(e)).map(|e| e.cents).sum();
    out.tip_inside = tip.is_none_or(above);
    out.doubt = doubt;
    out.items = items.into_iter().map(item).collect();
    Some(out)
}
fn item(e: &Entry) -> [String; 3] {
    pattern!(LEAD, r"^(\d{1,3}) ?(?:[xX×@]|ks) +");
    pattern!(UNIT, r" (\d{1,3})(?:[.,]0+)? ?(?:ks)? ?(?:@|[xX×*]) ?\S*\d(?:[.,]\d{2})?\S*$");
    pattern!(COUNT, r" [xX×] ?(\d{1,3})$");
    let mut name = e.label.clone();
    let mut count = String::new();
    if let Some(m) = LEAD.captures(&e.label) {
        count = m[1].into();
        name = e.label[m.get(0).unwrap().end()..].into();
    } else if let Some(m) = UNIT.captures(&e.label).or_else(|| COUNT.captures(&e.label)) {
        count = m[1].into();
        name = e.label[..m.get(0).unwrap().start()].into();
    }
    let cents = if DISCOUNT.is_match(&e.label) { -e.cents.abs() } else { e.cents };
    [name.trim().into(), count, show(cents)]
}

/// Sums that a good reading satisfies: whether it holds and what it says.
pub fn checks(d: &Draft, en: bool) -> Vec<(bool, String)> {
    let get = |i: usize| cents(&d.values[i]);
    let (subtotal, tax, total) = (get(3), get(4), get(6));
    let tip = get(5).filter(|_| d.tip_inside);
    let mut out = Vec::new();
    let money = |c: i64| { let s = thousands(&show(c), en); if en { s } else { s.replace('.', ",") } };
    let line = |ok: bool, cs: &str, text: &str, a: i64, b: i64| (ok, format!("{}: {} {} {}", if en { text } else { cs }, money(a), if ok { "=" } else { "≠" }, money(b)));
    if let (Some(s), Some(t)) = (subtotal, total)
        && (tax.is_some() || tip.is_some() || d.rounding != 0 || s != t)
    {
        let expected = s + tax.unwrap_or(0) + tip.unwrap_or(0) + d.rounding;
        let inside = tax.is_some() && s + tip.unwrap_or(0) + d.rounding == t;
        out.push(line(expected == t || inside, "Základ, daň a spropitné dají celek", "Subtotal, tax and tip give the total", if inside { t } else { expected }, t));
    }
    let prices: Option<Vec<i64>> = d.items.iter().filter(|i| !i[2].trim().is_empty()).map(|i| cents(&i[2])).collect();
    let against = subtotal.or(if tax.is_none() && tip.is_none() { total } else { None }).or(total);
    if let (Some(prices), Some(against)) = (prices.filter(|p| !p.is_empty()), against) {
        let sum: i64 = prices.iter().sum();
        let whole = total.is_some_and(|t| sum + tip.unwrap_or(0) + d.rounding == t);
        let by_total = subtotal.is_none() || Some(sum) != subtotal && whole;
        let ok = if by_total { whole } else { Some(sum) == subtotal };
        out.push(line(ok, "Součet věcí sedí", "The items add up", if by_total { sum + d.rounding } else { sum }, if by_total { total.unwrap_or(against) } else { against }));
    }
    out
}
fn csv_cell(text: &str) -> String {
    let flat = text.replace(['\r', '\n'], " ");
    // A spreadsheet would run this as a formula. Negative prices are fine.
    let safe = if flat.starts_with(['=', '+', '@']) || flat.starts_with('-') && cents(&flat).is_none() { format!("'{flat}") } else { flat };
    if safe.contains([';', '"', ',']) { format!("\"{}\"", safe.replace('"', "\"\"")) } else { safe }
}

#[derive(Default)]
struct Receipt {
    name: String,
    text: String,
    draft: Draft,
    known: bool,
    items: Value,
    trouble: Option<String>,
}
impl Receipt {
    fn read(&mut self, order: &str, en: bool) {
        let draft = parse(&self.text, order, en);
        self.known = draft.is_some();
        self.draft = draft.unwrap_or_else(|| Draft { tip_inside: true, ..Default::default() });
        if !en {
            // Czech receipts have a comma, so the values have it too.
            self.draft.values[3..7].iter_mut().chain(self.draft.items.iter_mut().map(|i| &mut i[2])).for_each(|v| *v = v.replace('.', ","));
        }
        self.items = self.draft.items.iter().map(|i| i.to_vec()).collect();
    }
}
type Photo = (String, Result<String, String>);
#[derive(Default)]
pub struct Screen {
    all: Vec<Receipt>,
    now: usize,
    order: String,
    picking: Option<Receiver<Vec<PathBuf>>>,
    reading: Option<Receiver<Option<Photo>>>,
    cancel: Arc<AtomicBool>,
    saved: Option<Result<String, String>>,
}
const SAMPLE: &str = "POTRAVINY U KONĚ s.r.o.\nDlouhá 12, Brno\nIČO: 27074358   DIČ: CZ27074358\nDatum: 24.12.2026 14:32\n\nChléb kmínový            39,90\nMléko 2 x 24,50          49,00\nSýr eidam 30%            72,10\nSleva                   -10,00\n\nZaokrouhlení              0,00\nCELKEM Kč               151,00\nZáklad DPH 12%          134,82\nDPH 12%                  16,18\nPlatba kartou VISA      151,00\nDěkujeme za nákup";
impl Screen {
    pub fn active(&self) -> bool {
        self.picking.is_some() || self.reading.is_some()
    }
    /// Reads files in the background, one after another.
    pub fn start(&mut self, files: Vec<PathBuf>, en: bool) {
        self.cancel = Arc::default();
        let cancel = self.cancel.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for file in files.into_iter().take(100) {
                let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let text = photo(&file, en, &cancel);
                if cancel.load(Ordering::Relaxed) || tx.send(Some((name, text))).is_err() {
                    break;
                }
            }
            let _ = tx.send(None);
        });
        self.reading = Some(rx);
    }
    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path) {
        let t = |cs: &'static str, text: &'static str| tr(en, cs, text);
        if self.order.is_empty() {
            self.order = "auto".into();
            let mut first = Receipt { name: t("ukázka", "sample").into(), text: SAMPLE.into(), ..Default::default() };
            first.read(&self.order, en);
            self.all.push(first);
        }
        match self.picking.as_ref().map(Receiver::try_recv) {
            Some(Ok(files)) => {
                self.picking = None;
                if !files.is_empty() {
                    self.start(files, en);
                }
            }
            Some(Err(TryRecvError::Disconnected)) => self.picking = None,
            _ => {}
        }
        while let Some(got) = self.reading.as_ref().map(Receiver::try_recv) {
            match got {
                Ok(Some((name, text))) => {
                    if self.all.len() == 1 && self.all[0].text == SAMPLE {
                        self.all.clear();
                    }
                    let mut r = Receipt { name, ..Default::default() };
                    match text { Ok(text) => r.text = text, Err(why) => r.trouble = Some(why) }
                    r.read(&self.order, en);
                    self.all.push(r);
                    self.now = self.all.len() - 1;
                }
                Ok(None) | Err(TryRecvError::Disconnected) => { self.reading = None; break }
                Err(TryRecvError::Empty) => break,
            }
        }
        if self.active() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
        }
        let dropped: Vec<PathBuf> = ui.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() && !self.active() {
            self.start(dropped, en);
        }
        ui.horizontal_wrapped(|ui| {
            if self.reading.is_some() {
                ui.spinner();
                ui.label(t("Čtu účtenky…", "Reading receipts…"));
                if ui.button(t("Zrušit", "Cancel")).clicked() {
                    self.cancel.store(true, Ordering::Relaxed);
                }
            } else {
                if button(ui, t("Vybrat fotky…", "Choose photos…"), accent, self.picking.is_none()) {
                    let (tx, rx) = channel();
                    std::thread::spawn(move || {
                        let types = ["jpg", "jpeg", "png", "webp", "bmp", "gif", "heic", "heif", "avif", "pdf"];
                        let all: Vec<String> = types.iter().flat_map(|t| [t.to_string(), t.to_uppercase()]).collect();
                        let _ = tx.send(rfd::FileDialog::new().add_filter("JPG, PNG, HEIC, PDF", &all).pick_files().unwrap_or_default());
                    });
                    self.picking = Some(rx);
                }
                if ui.button(t("Vložit text", "Paste text")).clicked() {
                    self.all.push(Receipt { name: format!("{} {}", t("účtenka", "receipt"), self.all.len() + 1), ..Default::default() });
                    self.now = self.all.len() - 1;
                }
            }
            ui.label(t("Datum čti", "Read dates as"));
            let before = self.order.clone();
            let orders = [("auto", "podle účtenky|as the receipt does"), ("dmy", "den, měsíc|day, month"), ("mdy", "měsíc, den|month, day")];
            let name = orders.iter().find(|o| o.0 == self.order).map_or("", |o| crate::form::say(en, o.1));
            ComboBox::from_id_salt("receipt-order").width(170.).selected_text(name).show_ui(ui, |ui| {
                for (id, name) in orders {
                    ui.selectable_value(&mut self.order, id.into(), crate::form::say(en, name));
                }
            });
            if before != self.order {
                let order = self.order.clone();
                self.all.iter_mut().for_each(|r| r.read(&order, en));
            }
        });
        if self.all.len() > 1 {
            let mut gone = false;
            ui.horizontal_wrapped(|ui| {
                for (i, r) in self.all.iter().enumerate() {
                    ui.selectable_value(&mut self.now, i, format!("{}. {}", i + 1, r.name.chars().take(28).collect::<String>()));
                }
                gone = ui.small_button("×").on_hover_text(t("Odebrat tuhle účtenku", "Remove this receipt")).clicked();
            });
            if gone {
                self.all.remove(self.now);
                self.now = self.now.min(self.all.len() - 1);
            }
        }
        ui.add_space(6.);
        let order = self.order.clone();
        if let Some(r) = self.all.get_mut(self.now) {
            if let Some(why) = &r.trouble {
                ui.colored_label(Color32::from_rgb(255, 130, 130), why);
            }
            ui.label(t("Přečtený text, chyby v něm můžeš opravit", "Text that was read, you can fix mistakes in it"));
            let edit = TextEdit::multiline(&mut r.text).font(egui::TextStyle::Monospace).margin(egui::Margin::symmetric(9, 7)).desired_rows(7).desired_width(f32::INFINITY).hint_text(hint(t("Sem vlož text z účtenky", "Paste the text of a receipt here")));
            if egui::ScrollArea::vertical().id_salt("receipt-text").max_height(220.).show(ui, |ui| ui.add(edit)).inner.changed() {
                r.read(&order, en);
                r.trouble = None;
            }
            ui.add_space(8.);
            if !r.known {
                ui.colored_label(MUTED, t("V textu nejsou částky ani součet. Vyfoť účtenku rovně a z blízka.", "The text has no amounts or total. Take the photo straight and close."));
            }
            board(ui, |ui| {
                let wide = ui.available_width();
                let columns = if wide > 620. { 4 } else { 2 };
                let cell = (wide - 10. * (columns - 1) as f32) / columns as f32;
                egui::Grid::new("receipt-values").num_columns(columns).spacing([10., 8.]).show(ui, |ui| {
                    for (i, name) in VALUES.iter().enumerate() {
                        ui.vertical(|ui| {
                            ui.set_width(cell);
                            ui.label(RichText::new(crate::form::say(en, name)).size(12.5).color(MUTED));
                            let edit = ui.add(TextEdit::singleline(&mut r.draft.values[i]).margin(egui::Margin::symmetric(8, 6)).desired_width(cell));
                            let from: Vec<String> = r.draft.sources[i].iter().filter_map(|n| r.text.lines().nth(n - 1)).map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
                            if !from.is_empty() {
                                edit.on_hover_text(format!("{} {}", t("Z řádku:", "From the line:"), from.join("\n")));
                            }
                        });
                        if (i + 1) % columns == 0 {
                            ui.end_row();
                        }
                    }
                });
                if r.draft.doubt {
                    ui.colored_label(Color32::from_rgb(245, 190, 88), t("Den a měsíc by mohly být i obráceně.", "The day and the month could also be the other way round."));
                }
                ui.add_space(8.);
                ui.label(t("Co je na účtence", "What is on the receipt"));
                table(ui, en, egui::Id::new("receipt-items").with(self.now), &ITEMS_HEAD, &mut r.items);
                r.draft.items = r.items.iter().map(|i| [0, 1, 2].map(|k| i.get(k).cloned().unwrap_or_default())).collect();
                for (ok, line) in checks(&r.draft, en) {
                    let color = if ok { accent } else { Color32::from_rgb(255, 130, 130) };
                    ui.colored_label(color, format!("{} {line}", if ok { "✓" } else { "!" }));
                }
            });
        }
        ui.add_space(8.);
        ui.horizontal_wrapped(|ui| {
            for (items, label) in [(false, t("Uložit účtenky do CSV", "Save receipts as CSV")), (true, t("Uložit položky do CSV", "Save items as CSV"))] {
                if button(ui, label, accent, !self.all.is_empty()) {
                    self.saved = Some(self.save(items, output, en));
                }
            }
        });
        match &self.saved {
            Some(Ok(path)) if ui.button(format!("✓  {}", Path::new(path).file_name().unwrap_or_default().to_string_lossy())).on_hover_text(t("Ukázat ve složce", "Show in the folder")).clicked() => _ = crate::system::explore(Path::new(path), true),
            Some(Err(why)) => _ = ui.colored_label(Color32::from_rgb(255, 130, 130), why),
            _ => {}
        }
        ui.colored_label(MUTED, t("Všechno se čte v tomhle počítači. Hodnoty překontroluj, z pomačkané účtenky se můžou přečíst špatně.", "Everything is read on this computer. Check the values, a crumpled receipt can be read wrong."));
    }
    fn csv(&self, items: bool, en: bool) -> String {
        let say = |s: &'static str| crate::form::say(en, s).trim_start_matches('#').to_owned();
        let mut out = vec![[tr(en, "Účtenka", "Receipt").to_owned(), tr(en, "Soubor", "File").to_owned()].into_iter().chain(if items { ITEMS_HEAD.map(say).to_vec() } else { VALUES.map(say).to_vec() }).collect::<Vec<_>>().join(";")];
        for (n, r) in self.all.iter().enumerate() {
            let start = [(n + 1).to_string(), csv_cell(&r.name)];
            let row = |cells: &[String]| start.iter().cloned().chain(cells.iter().map(|c| csv_cell(c))).collect::<Vec<_>>().join(";");
            // Czech spreadsheets take a comma for the decimal point.
            let local = |s: &String| if !en && cents(s).is_some() && s.contains('.') && s.matches('-').count() < 2 { s.replace('.', ",") } else { s.clone() };
            if items {
                out.extend(r.draft.items.iter().filter(|i| i.iter().any(|c| !c.trim().is_empty())).map(|i| row(&i.iter().map(local).collect::<Vec<_>>())));
            } else {
                out.push(row(&r.draft.values.iter().map(local).collect::<Vec<_>>()));
            }
        }
        // The mark tells Excel that the text has accents.
        format!("\u{feff}{}\r\n", out.join("\r\n"))
    }
    fn save(&self, items: bool, output: &Path, en: bool) -> Result<String, String> {
        publish(output, if items { tr(en, "Polozky z uctenek.csv", "Receipt items.csv") } else { tr(en, "Uctenky.csv", "Receipts.csv") }, self.csv(items, en).as_bytes(), &AtomicBool::new(false))
    }
}
/// Text of one file: a photo, or all pages of a PDF.
fn photo(path: &Path, en: bool, cancel: &AtomicBool) -> Result<String, String> {
    let bad = || tr(en, "Obrázek nejde otevřít.", "The picture can't be opened.").to_owned();
    let kind = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let mut pictures = Vec::new();
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    if kind == "pdf" {
        let doc = lopdf::Document::load(path).map_err(|_| bad())?;
        let pages = doc.get_pages();
        let text: String = pages.values().map(|p| crate::pdf_text::text(&doc, *p) + "\n").collect();
        if amounts(&text.replace('\n', " ")).len() > 1 {
            return Ok(text);
        }
        for n in pages.keys().take(5) {
            pictures.push(image::DynamicImage::ImageRgba8(crate::pdf_plus::render::render_page(path, &doc, *n, 220, cancel)?));
        }
    } else if matches!(kind.as_str(), "heic" | "heif" | "avif") {
        use crate::image_plus::{Action, Plan, PhotoFormat};
        let plan = Plan { action: if kind == "avif" { Action::AvifToJpg } else { Action::HeicToJpg }, files: vec![path.into()], photo_format: PhotoFormat::Png, ..Default::default() };
        let out = crate::image_plus::apply(&plan, dir.path(), en, cancel)?;
        pictures.push(image::open(&out.files[0]).map_err(|_| bad())?);
    } else {
        pictures.push(crate::pictures::read(path, |size, _, _| 4. * size).map_err(|_| bad())?);
    }
    let mut out = String::new();
    for picture in &pictures {
        out += &crate::letters::read(picture, en, cancel)?.0;
        out.push('\n');
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_receipts() {
        let d = parse(SAMPLE, "auto", false).unwrap();
        assert_eq!(d.values, ["POTRAVINY U KONĚ s.r.o.", "2026-12-24", "Kč", "134.82", "16.18", "", "151.00", "Visa"].map(String::from));
        assert_eq!(d.items, [["Chléb kmínový", "", "39.90"], ["Mléko", "2", "49.00"], ["Sýr eidam 30%", "", "72.10"], ["Sleva", "", "-10.00"]].map(|i| i.map(String::from)));
        let checked = checks(&d, false);
        assert!(checked.len() == 2 && checked.iter().all(|c| c.0), "{checked:?}");
        // An American one with mistakes of the reader and columns apart.
        let text = "JOE'S DINER\n123 Main St\n03/04/2025 7:15 PM\nCoffee\nPancakes\n3.5O\n$8.00\nSUBT0TAL 11.50\nTAX 0.92\nTOTAL $12.42\nTIP 2.00\nVISA ****1234 14.42";
        let d = parse(text, "auto", true).unwrap();
        assert_eq!(d.values, ["JOE'S DINER", "2025-03-04", "$", "11.50", "0.92", "2.00", "12.42", "Visa"].map(String::from));
        assert!(d.doubt && !d.tip_inside && d.items.len() == 2 && d.items[0][2] == "3.50" && d.sources[6] == [10]);
        assert!(checks(&d, true).iter().all(|c| c.0), "{:?}", checks(&d, true));
        assert_eq!(parse(text, "dmy", true).unwrap().values[1], "2025-04-03");
        let wrong = parse("Tea 1.00\nBun 2.00\nTotal 4.00", "auto", true).unwrap();
        assert_eq!(checks(&wrong, true), [(false, "The items add up: 3.00 ≠ 4.00".to_owned())]);
        assert!(parse("Dobrý den, jak se máš?\nDatum 1. 2. 2026", "auto", false).is_none());
        for (label, want) in [("CELKEM K ÚHRADĚ", Role::Total), ("Mezisoučet", Role::Subtotal), ("DPH celkem", Role::TaxTotal), ("Celkem včetně DPH", Role::Total), ("HOTOVOST", Role::Tender), ("Vráceno", Role::Tender), ("TOTAL ITEMS", Role::Ignore), ("BALANCE DUE", Role::Total), ("Total discount", Role::Ignore), ("VAT2", Role::Tax), ("GST INCLUDED IN TOTAL", Role::TaxTotal), ("Roundup weed killer", Role::Item), ("Haléřové vyrovnání", Role::Rounding), ("Body navíc", Role::Ignore)] {
            assert_eq!(role(label, 10), want, "{label}");
        }
        let a = |s: &str| amounts(s).iter().map(|a| a.cents).collect::<Vec<_>>();
        assert_eq!(a("2 @ 3.00 6.00"), [300, 600]);
        assert_eq!(a("1 234,50 Kč"), [123_450]);
        assert_eq!(a("(1.00) 2.00- 14.03.26 12.50% ITEMS 3.00 14:30.00"), [-100, -200, 300]);
    }
    #[test]
    fn survives_any_text() {
        use rand::{Rng, SeedableRng};
        let mut rng = rand::rngs::StdRng::seed_from_u64(3);
        let bits = ["TOTAL", "1.00", "2,50", "(", ")", "-", "$", "S", "O", "l", " ", "\n", "Kč", "ž", "漢", "12/31/99", "DPH", "x", "3 x 4.00", "%", ".", ",", "0", "\u{a0}"];
        for _ in 0..3000 {
            let text: String = (0..rng.gen_range(0..40)).map(|_| bits[rng.gen_range(0..bits.len())]).collect();
            if let Some(d) = parse(&text, "auto", true) { checks(&d, true); }
        }
        let start = std::time::Instant::now();
        parse(&"1".repeat(200_000), "auto", true);
        parse(&"9.99 ".repeat(40_000), "auto", true);
        assert!(start.elapsed().as_secs() < 10);
    }
    #[test]
    fn saves_tables() {
        let mut s = Screen { order: "auto".into(), ..Default::default() };
        let mut r = Receipt { name: "=a;b.jpg".into(), text: SAMPLE.into(), ..Default::default() };
        r.read("auto", false);
        s.all.push(r);
        let csv = s.csv(false, false);
        assert!(csv.starts_with("\u{feff}Účtenka;Soubor;Obchod;Datum;") && csv.contains("1;\"'=a;b.jpg\";POTRAVINY U KONĚ s.r.o.;2026-12-24;Kč;\"134,82\""), "{csv}");
        assert!(s.csv(true, false).contains("Sleva;;\"-10,00\""), "{}", s.csv(true, false));
    }
}
