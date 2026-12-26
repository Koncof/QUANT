//! VAT numbers of the EU, the United Kingdom and Northern Ireland.
//! The rules follow Open Jellykit (MIT), see THIRD_PARTY.md.
use super::tr;

fn digit(s: &str, i: usize) -> u64 {
    s.as_bytes().get(i).map_or(0, |b| u64::from(b.wrapping_sub(b'0') % 10))
}
fn sum(s: &str, weights: &[u64]) -> u64 {
    weights.iter().enumerate().map(|(i, w)| w * digit(s, i)).sum()
}
fn whole(s: &str) -> u64 {
    s.parse().unwrap_or(0)
}
fn both(n: u64) -> u64 {
    n / 10 + n % 10
}
fn luhn(s: &str) -> bool {
    s.bytes().rev().enumerate().map(|(i, b)| { let d = u64::from(b - b'0'); if i % 2 == 1 { both(d * 2) } else { d } }).sum::<u64>() % 10 == 0
}
/// ISO 7064 MOD 11,10.
fn mod11_10(s: &str) -> bool {
    let n = s.len() - 1;
    let p = (0..n).fold(10, |p, i| { let a = (p + digit(s, i)) % 10; (if a == 0 { 10 } else { a }) * 2 % 11 });
    (11 - p) % 10 == digit(s, n)
}

const LETTERS: &[u8] = b"TRWAGMYFPDXBNJZSQVHLCKE";
fn spain(s: &str) -> bool {
    let b = s.as_bytes();
    let (first, last) = (b[0], b[8]);
    let letter = |n: u64| LETTERS[(n % 23) as usize] == last;
    let middle = whole(&s[1..8]);
    match first {
        b'0'..=b'9' => letter(whole(&s[..8])),
        b'X' | b'Y' | b'Z' => letter(u64::from(first - b'X') * 10_000_000 + middle),
        b'K' | b'L' | b'M' => letter(middle),
        b'A'..=b'H' | b'J' | b'N' | b'P'..=b'S' | b'U' | b'V' | b'W' => {
            let total: u64 = (1..=7).map(|i| if i % 2 == 1 { both(digit(s, i) * 2) } else { digit(s, i) }).sum();
            let check = (10 - total % 10) % 10;
            let (number, sign) = (b'0' + check as u8, b"JABCDEFGHI"[check as usize]);
            match first {
                b'A' | b'B' | b'E' | b'H' => last == number,
                b'N' | b'P' | b'Q' | b'R' | b'S' | b'W' => last == sign,
                _ => last == number || last == sign,
            }
        }
        _ => false,
    }
}
fn ireland(s: &str) -> bool {
    let new = if s.as_bytes()[1].is_ascii_digit() { s.to_owned() } else { format!("0{}{}{}", &s[2..7], &s[..1], &s[7..8]) };
    let ninth = new.as_bytes().get(8).map_or(0, |c| if *c == b'W' { 0 } else { u64::from(c - b'A') + 1 });
    let total = sum(&new[..7], &[8, 7, 6, 5, 4, 3, 2]) + 9 * ninth;
    b"WABCDEFGHIJKLMNOPQRSTUV"[(total % 23) as usize] == new.as_bytes()[7]
}
fn lithuania(s: &str) -> bool {
    let n = s.len() - 1;
    let total = |shift: usize| (0..n).map(|i| digit(s, i) * (1 + (i + shift) as u64 % 9)).sum::<u64>() % 11;
    let first = total(0);
    (if first == 10 { total(2) % 10 } else { first }) == digit(s, n)
}
fn bulgaria(s: &str) -> bool {
    if s.len() == 9 {
        let r = sum(s, &[1, 2, 3, 4, 5, 6, 7, 8]) % 11;
        return (if r == 10 { sum(s, &[3, 4, 5, 6, 7, 8, 9, 10]) % 11 % 10 } else { r }) == digit(s, 8);
    }
    let last = digit(s, 9);
    let other = 11 - sum(s, &[4, 3, 2, 7, 6, 5, 4, 3, 2]) % 11;
    sum(s, &[2, 4, 8, 5, 10, 9, 7, 3, 6]) % 11 % 10 == last || sum(s, &[21, 19, 17, 13, 11, 9, 7, 3, 1]) % 10 == last || other != 10 && other % 11 == last
}
fn czechia(s: &str) -> Option<bool> {
    Some(match s.len() {
        8 => { let c = (11 - sum(s, &[8, 7, 6, 5, 4, 3, 2]) % 11) % 11; (if c == 0 { 1 } else { c }) % 10 == digit(s, 7) }
        9 if s.starts_with('6') => 9 - (11 - sum(&s[1..], &[8, 7, 6, 5, 4, 3, 2]) % 11) % 10 == digit(s, 8),
        10 => whole(&s[..9]) % 11 % 10 == digit(s, 9),
        // Birth numbers of nine digits are older than the check digit.
        _ => return None,
    })
}

struct Rule {
    code: &'static str,
    cs: &'static str,
    en: &'static str,
    shape: &'static str,
    pattern: &'static str,
    /// `None` when the number has no public check digit.
    check: fn(&str) -> Option<bool>,
}
macro_rules! rule {
    ($code:literal, $cs:literal, $en:literal, $shape:literal, $pattern:literal, $check:expr) => {
        Rule { code: $code, cs: $cs, en: $en, shape: $shape, pattern: $pattern, check: $check }
    };
}
fn british(s: &str) -> Option<bool> {
    if s.starts_with(['G', 'H']) {
        return None;
    }
    let total = sum(s, &[8, 7, 6, 5, 4, 3, 2]) + whole(&s[7..9]);
    Some(total % 97 == 0 || (total + 55) % 97 == 0)
}
const RULES: [Rule; 29] = [
    rule!("AT", "Rakousko", "Austria", "U12345678", r"^U\d{8}$", |s| { let d = &s[1..]; let t: u64 = (0..7).map(|i| if i % 2 == 0 { digit(d, i) } else { both(digit(d, i) * 2) }).sum(); Some((10 - (t + 4) % 10) % 10 == digit(d, 7)) }),
    rule!("BE", "Belgie", "Belgium", "0123456789", r"^[01]\d{9}$", |s| Some(97 - whole(&s[..8]) % 97 == whole(&s[8..]))),
    rule!("BG", "Bulharsko", "Bulgaria", "123456789", r"^\d{9,10}$", |s| Some(bulgaria(s))),
    rule!("CY", "Kypr", "Cyprus", "12345678X", r"^[013-59]\d{7}[A-Z]$", |s| { let t: u64 = (0..8).map(|i| if i % 2 == 0 { [1, 0, 5, 7, 9, 13, 15, 17, 19, 21][digit(s, i) as usize] } else { digit(s, i) }).sum(); Some(b'A' + (t % 26) as u8 == s.as_bytes()[8]) }),
    rule!("CZ", "Česko", "Czechia", "12345678", r"^\d{8,10}$", czechia),
    rule!("DE", "Německo", "Germany", "123456789", r"^[1-9]\d{8}$", |s| Some(mod11_10(s))),
    rule!("DK", "Dánsko", "Denmark", "12345678", r"^[1-9]\d{7}$", |s| Some(sum(s, &[2, 7, 6, 5, 4, 3, 2, 1]) % 11 == 0)),
    rule!("EE", "Estonsko", "Estonia", "101234567", r"^10\d{7}$", |s| Some(sum(s, &[3, 7, 1, 3, 7, 1, 3, 7, 1]) % 10 == 0)),
    rule!("EL", "Řecko", "Greece", "123456789", r"^\d{9}$", |s| Some(sum(s, &[256, 128, 64, 32, 16, 8, 4, 2]) % 11 % 10 == digit(s, 8))),
    rule!("ES", "Španělsko", "Spain", "X1234567X", r"^[A-Z0-9]\d{7}[A-Z0-9]$", |s| Some(spain(s))),
    rule!("FI", "Finsko", "Finland", "12345678", r"^\d{8}$", |s| { let r = sum(s, &[7, 9, 10, 5, 8, 4, 2]) % 11; Some(r != 1 && (11 - r) % 11 == digit(s, 7)) }),
    rule!("FR", "Francie", "France", "12345678901", r"^[0-9A-HJ-NP-Z]{2}\d{9}$", |s| s[..2].parse::<u64>().ok().map(|key| (12 + 3 * (whole(&s[2..]) % 97)) % 97 == key)),
    rule!("HR", "Chorvatsko", "Croatia", "12345678901", r"^\d{11}$", |s| Some(mod11_10(s))),
    rule!("HU", "Maďarsko", "Hungary", "12345678", r"^\d{8}$", |s| Some((10 - sum(s, &[9, 7, 3, 1, 9, 7, 3]) % 10) % 10 == digit(s, 7))),
    rule!("IE", "Irsko", "Ireland", "1234567T", r"^(\d{7}[A-W][A-IW]?|\d[A-Z+*]\d{5}[A-W])$", |s| Some(ireland(s))),
    rule!("IT", "Itálie", "Italy", "12345678901", r"^\d{11}$", |s| Some(luhn(s))),
    rule!("LT", "Litva", "Lithuania", "123456715", r"^(\d{7}1\d|\d{10}1\d)$", |s| Some(lithuania(s))),
    rule!("LU", "Lucembursko", "Luxembourg", "12345678", r"^\d{8}$", |s| Some(whole(&s[..6]) % 89 == whole(&s[6..]))),
    rule!("LV", "Lotyšsko", "Latvia", "12345678901", r"^\d{11}$", |s| (digit(s, 0) > 3).then(|| sum(s, &[9, 1, 4, 8, 3, 10, 2, 5, 7, 6, 1]) % 11 == 3)),
    rule!("MT", "Malta", "Malta", "12345678", r"^[1-9]\d{7}$", |s| Some(37 - sum(s, &[3, 4, 6, 7, 8, 9]) % 37 == whole(&s[6..]))),
    rule!("NL", "Nizozemsko", "Netherlands", "123456789B01", r"^\d{9}B\d{2}$", |s| { let r = sum(s, &[9, 8, 7, 6, 5, 4, 3, 2]) % 11; Some(r != 10 && r == digit(s, 8) || format!("NL{s}").chars().fold(0, |n, c| { let v = c.to_digit(36).unwrap_or(0); (if v > 9 { n * 100 } else { n * 10 } + v) % 97 }) == 1) }),
    rule!("PL", "Polsko", "Poland", "1234567890", r"^\d{10}$", |s| Some(sum(s, &[6, 5, 7, 2, 3, 4, 5, 6, 7]) % 11 == digit(s, 9))),
    rule!("PT", "Portugalsko", "Portugal", "123456789", r"^[1-9]\d{8}$", |s| { let c = 11 - sum(s, &[9, 8, 7, 6, 5, 4, 3, 2]) % 11; Some((if c > 9 { 0 } else { c }) == digit(s, 8)) }),
    rule!("RO", "Rumunsko", "Romania", "12345678", r"^[1-9]\d{1,9}$", |s| Some(sum(s, &[7, 5, 3, 2, 1, 7, 5, 3, 2][10 - s.len()..]) * 10 % 11 % 10 == digit(s, s.len() - 1))),
    rule!("SE", "Švédsko", "Sweden", "123456789001", r"^\d{10}01$", |s| Some(luhn(&s[..10]))),
    rule!("SI", "Slovinsko", "Slovenia", "12345678", r"^[1-9]\d{7}$", |s| { let c = 11 - sum(s, &[8, 7, 6, 5, 4, 3, 2]) % 11; Some(c != 11 && c % 10 == digit(s, 7)) }),
    rule!("SK", "Slovensko", "Slovakia", "1234567890", r"^[1-9]\d[2-47-9]\d{7}$", |s| Some(whole(s) % 11 == 0)),
    rule!("GB", "Spojené království", "United Kingdom", "123456789", r"^(\d{9}|\d{12}|GD[0-4]\d{2}|HA[5-9]\d{2})$", british),
    rule!("XI", "Severní Irsko", "Northern Ireland", "123456789", r"^(\d{9}|\d{12}|GD[0-4]\d{2}|HA[5-9]\d{2})$", british),
];

/// One number: how it is written, its country and what the check says.
fn one(text: &str, en: bool) -> [String; 3] {
    let t = |cs: &str, text: &str| if en { text.to_owned() } else { cs.to_owned() };
    let mut s: String = text.to_uppercase().chars().filter(|c| !(c.is_whitespace() || "-._/,:".contains(*c) || ('\u{200b}'..='\u{200f}').contains(c) || matches!(c, '\u{2060}' | '\u{feff}'))).collect();
    for start in ["VAT", "DIČ", "DIC"] {
        s = s.strip_prefix(start).map_or(s.clone(), str::to_owned);
    }
    if !s.is_ascii() || s.len() < 3 || !s.as_bytes()[..2].iter().all(u8::is_ascii_uppercase) {
        return [text.trim().into(), String::new(), t("chybí zkratka země, třeba CZ", "the country code is missing, for example CZ")];
    }
    if s.starts_with("GR") {
        s.replace_range(..2, "EL");
    }
    let Some(rule) = RULES.iter().find(|r| s.starts_with(r.code)) else {
        let hint = if s.starts_with("UK") { t("Británie má zkratku GB", "Britain uses the code GB") } else { t("tahle země v seznamu není", "this country is not in the list") };
        return [s, String::new(), hint];
    };
    if rule.code == "BE" && s.len() == 11 {
        s.insert(2, '0');
    }
    let country = if en { rule.en } else { rule.cs }.to_owned();
    let body = &s[2..];
    if !regex::Regex::new(rule.pattern).is_ok_and(|r| r.is_match(body)) {
        let shape = format!("{}{}", rule.code, rule.shape);
        return [s, country, format!("{} {shape}", t("špatný tvar, má být jako", "wrong shape, it should look like"))];
    }
    let result = match (rule.check)(body) {
        Some(true) => t("v pořádku, kontrolní číslice souhlasí", "fine, the check digit matches"),
        Some(false) => t("CHYBA, kontrolní číslice nesouhlasí", "WRONG, the check digit does not match"),
        None => t("tvar je v pořádku, kontrolní číslici nemá", "the shape is fine, it has no check digit"),
    };
    [s, country, result]
}

pub fn check(text: &str, en: bool) -> Option<String> {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() || lines.len() > 5000 {
        return None;
    }
    let mut out = vec![tr(en, "DIČ;Země;Výsledek", "VAT number;Country;Result").to_owned()];
    out.extend(lines.iter().map(|l| one(l, en).map(|c| c.replace(';', ",")).join(";")));
    Some(out.join("\n"))
}

#[test]
fn numbers_of_all_countries() {
    // Published examples and numbers of well-known companies.
    for good in [
        "ATU13585627", "BE0428759497", "BE 428.759.497", "BG175074752", "BG7523169263", "CY10259033P", "CZ25123891", "CZ27074358", "CZ640903926", "DE136695976", "DK13585628", "EE100931558", "EL094259216", "GR094259216",
        "ESB64717838", "ES54362315K", "ESX2482300W", "ESJ99216582", "FI20774740", "FR40303265045", "FR83404833048", "HR33392005961", "HU12892312", "IE6433435F", "IE6433435OA", "IE8D79739I", "IT00743110157", "LT119511515", "LT100001919017",
        "LU15027442", "LV40003521600", "MT11679112", "NL004495445B01", "NL123456789B13", "PL8567346215", "PT501964843", "RO18547290", "SE123456789701", "SI50223054", "SK2022749619", "GB980780684", "XI980780684",
    ] {
        let [_, country, result] = one(good, true);
        assert!(!country.is_empty() && result.starts_with("fine"), "{good}: {country} {result}");
    }
    for bad in ["ATU13585628", "BE0428759498", "CZ25123890", "DE136695978", "DK13585627", "ESB64717839", "FI20774741", "FR41303265045", "IT00743110158", "LU15027443", "NL123456789B14", "PL8567346216", "SK2022749618", "GB802311781", "SE123456789101", "HU12892313"] {
        assert!(one(bad, true)[2].starts_with("WRONG"), "{bad}: {:?}", one(bad, true));
    }
    assert!(one("CZ123", false)[2].contains("CZ12345678") && one("27074358", false)[2].contains("chybí") && one("UK980780684", false)[2].contains("GB") && one("FRK7399859412", false)[2].contains("nemá"));
    assert_eq!(check("CZ27074358\n\nDE1", false).unwrap().lines().count(), 3);
}
