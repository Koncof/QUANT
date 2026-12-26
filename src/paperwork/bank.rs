use super::{Action::*, *};

pub fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())
}

pub fn ico(s: &str) -> bool {
    if s.len() != 8 || !digits(s) || s == "00000000" {
        return false;
    }
    let sum: u32 = s
        .bytes()
        .take(7)
        .enumerate()
        .map(|(i, b)| (8 - i as u32) * (b - b'0') as u32)
        .sum();
    (11 - sum % 11) % 10 == (s.as_bytes()[7] - b'0') as u32
}
fn modulo(s: &str) -> u32 {
    s.bytes().fold(0u32, |acc, b| {
        if b.is_ascii_digit() {
            (acc * 10 + (b - b'0') as u32) % 97
        } else {
            (acc * 100 + 10 + (b - b'A') as u32) % 97
        }
    })
}
fn valid_part(s: &str, max: usize) -> bool {
    digits(s)
        && s.len() <= max
        && s.bytes()
            .rev()
            .enumerate()
            .map(|(i, c)| ((c - b'0') as usize) << i)
            .sum::<usize>()
            % 11
            == 0
}
pub fn account(s: &str) -> Option<String> {
    let s = s.replace(char::is_whitespace, "");
    let (local, bank) = s.split_once('/')?;
    let (prefix, n) = local.split_once('-').unwrap_or(("0", local));
    if bank.len() != 4
        || !digits(bank)
        || bank == "0000"
        || !valid_part(prefix, 6)
        || !valid_part(n, 10)
        || n.bytes().filter(|b| *b != b'0').count() < 2
    {
        return None;
    }
    let bban = format!("{bank}{prefix:0>6}{n:0>10}");
    Some(format!("CZ{:02}{bban}", 98 - modulo(&format!("{bban}CZ00"))))
}
pub fn iban(s: &str) -> Option<String> {
    let v = s.replace(char::is_whitespace, "").to_ascii_uppercase();
    if !(15..=34).contains(&v.len())
        || !v.bytes().all(|b| b.is_ascii_alphanumeric())
        || !v[..2].bytes().all(|b| b.is_ascii_uppercase())
        || !digits(&v[2..4])
    {
        return None;
    }
    // SWIFT IBAN registry, and AO and CV that use the same form without being in it.
    let len = match &v[..2] {
        "NO" => 15,
        "BE" => 16,
        "DK" | "FI" | "FK" | "FO" | "GL" | "NL" | "SD" => 18,
        "MK" | "SI" => 19,
        "AT" | "BA" | "EE" | "KZ" | "LT" | "LU" | "MN" | "XK" => 20,
        "CH" | "HR" | "LI" | "LV" => 21,
        "BG" | "BH" | "CR" | "DE" | "GB" | "GE" | "IE" | "ME" | "RS" | "VA" => 22,
        "AE" | "GI" | "IL" | "IQ" | "OM" | "SO" | "TL" => 23,
        "AD" | "CZ" | "ES" | "MD" | "PK" | "RO" | "SA" | "SE" | "SK" | "TN" | "VG" => 24,
        "AO" | "CV" | "LY" | "PT" | "ST" => 25,
        "IS" | "TR" => 26,
        "BI" | "DJ" | "FR" | "GR" | "IT" | "MC" | "MR" | "SM" => 27,
        "AL" | "AZ" | "BY" | "CY" | "DO" | "GT" | "HN" | "HU" | "LB" | "NI" | "PL" | "SV" => 28,
        "BR" | "EG" | "PS" | "QA" | "UA" => 29,
        "JO" | "KW" | "MU" | "YE" => 30,
        "MT" | "SC" => 31,
        "LC" => 32,
        "RU" => 33,
        _ => return None,
    };
    if v.len() != len || modulo(&format!("{}{}", &v[4..], &v[..4])) != 1 {
        return None;
    }
    if v.starts_with("CZ") && account(&format!("{}-{}/{}", &v[8..14], &v[14..], &v[4..8]))? != v {
        return None;
    }
    Some(v)
}
pub fn solve(a: Action, s: &str, en: bool, _: &AtomicBool) -> Option<String> {
    match a {
        Ico if ico(s) => Some(format!(
            "{} · {s}",
            tr(en, "Kontrolní číslice souhlasí", "Checksum matches")
        )),
        Dic => super::vat::check(s, en),
        Iban => iban(s),
        Account => account(s),
        _ => None,
    }
}
