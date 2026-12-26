//! Hash identifier, Luhn card/number validator with issuer prefix hints, and
//! PII text redactor (emails, phones, Czech birth numbers / rodná čísla, Luhn
//! payment cards, Czech bank accounts & IBANs, IPv4, custom terms).
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Action, Out, Plan, safety_disclaimer, tr};
use regex::Regex;
use std::sync::LazyLock;

static RE_EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[a-z0-9._%+\-]+@[a-z0-9.\-]+\.[a-z]{2,24}").expect("valid regex")
});
static RE_RC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(\d{2})(\d{2})(\d{2})/(\d{3,4})\b").expect("valid regex")
});
static RE_CZ_BANK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:\d{1,6}-)?\d{2,10}/\d{4}\b").expect("valid regex")
});
static RE_IBAN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b[A-Z]{2}\d{2}(?:[ ]?[A-Z0-9]{4}){2,7}(?:[ ]?[A-Z0-9]{1,4})?\b").expect("valid regex")
});
static RE_CARD_CAND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:\d[ \-]?){13,19}\b").expect("valid regex")
});
static RE_PHONE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:\+?\d{1,3}[\s\-]?)?(?:\(\d{2,4}\)[\s\-]?)?\d{3}[\s\-]?\d{3}[\s\-]?\d{3,4}\b").expect("valid regex")
});
static RE_IPV4: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)\b").expect("valid regex")
});

pub fn luhn_valid(raw: &str) -> bool {
    let digits: Vec<u32> = raw.chars().filter_map(|c| c.to_digit(10)).collect();
    if digits.len() < 2 {
        return false;
    }
    let mut sum = 0u32;
    for (i, &d) in digits.iter().rev().enumerate() {
        let v = if i % 2 == 1 {
            let x = d * 2;
            if x > 9 { x - 9 } else { x }
        } else {
            d
        };
        sum += v;
    }
    sum.is_multiple_of(10)
}

pub fn luhn_check_digit(payload: &str) -> Option<u32> {
    let digits: Vec<u32> = payload.chars().filter_map(|c| c.to_digit(10)).collect();
    if digits.is_empty() {
        return None;
    }
    let mut sum = 0u32;
    for (i, &d) in digits.iter().rev().enumerate() {
        let v = if i % 2 == 0 {
            let x = d * 2;
            if x > 9 { x - 9 } else { x }
        } else {
            d
        };
        sum += v;
    }
    Some((10 - (sum % 10)) % 10)
}

fn card_network(digits: &str) -> &'static str {
    if digits.starts_with('4') && matches!(digits.len(), 13 | 16 | 19) {
        "Visa"
    } else if (digits.starts_with("34") || digits.starts_with("37")) && digits.len() == 15 {
        "American Express"
    } else if digits.len() == 16
        && (digits.get(..2).and_then(|s| s.parse::<u32>().ok()).is_some_and(|n| (51..=55).contains(&n))
            || digits.get(..4).and_then(|s| s.parse::<u32>().ok()).is_some_and(|n| (2221..=2720).contains(&n)))
    {
        "Mastercard"
    } else if digits.starts_with("6011") || digits.starts_with("65") {
        "Discover"
    } else {
        "Neznámá / jiná"
    }
}

pub fn valid_czech_rc(yy: &str, mm: &str, dd: &str, tail: &str) -> bool {
    let (Ok(m), Ok(d)) = (mm.parse::<u32>(), dd.parse::<u32>()) else {
        return false;
    };
    let month_base = match m {
        1..=12 => m,
        21..=32 => m - 20,
        51..=62 => m - 50,
        71..=82 => m - 70,
        _ => return false,
    };
    if !(1..=12).contains(&month_base) || !(1..=31).contains(&d) {
        return false;
    }
    if tail.len() == 3 {
        return true; // pre-1954 Czech birth numbers had 9 digits without mod-11 check
    }
    let full = format!("{yy}{mm}{dd}{tail}");
    let Ok(num) = full.parse::<u64>() else {
        return false;
    };
    if num.is_multiple_of(11) {
        return true;
    }
    // Historical 1954-1985 edge case: remainder 10 became check digit 0.
    let first9 = format!("{yy}{mm}{dd}{}", &tail[..3]).parse::<u64>().unwrap_or(1);
    first9 % 11 == 10 && tail.ends_with('0')
}

pub fn identify_hash(raw: &str, en: bool) -> String {
    let val = raw.trim().strip_prefix("0x").or_else(|| raw.trim().strip_prefix("0X")).unwrap_or(raw.trim());
    if val.is_empty() {
        return tr(en, "Zadej otisk (hash).", "Enter a hash string.");
    }
    let mut cands: Vec<(&str, &str)> = Vec::new();
    if val.starts_with("$argon2id$") { cands.push(("Argon2id", "vysoká")); }
    else if val.starts_with("$argon2i$") { cands.push(("Argon2i", "vysoká")); }
    else if val.starts_with("$argon2d$") { cands.push(("Argon2d", "vysoká")); }
    else if val.starts_with("$2a$") || val.starts_with("$2b$") || val.starts_with("$2y$") { cands.push(("bcrypt", "vysoká")); }
    else if val.starts_with("$6$") { cands.push(("SHA-512 crypt", "vysoká")); }
    else if val.starts_with("$5$") { cands.push(("SHA-256 crypt", "vysoká")); }
    else if val.starts_with("$1$") { cands.push(("MD5 crypt", "vysoká")); }
    else if val.starts_with("$scrypt$") { cands.push(("scrypt", "vysoká")); }
    else if val.starts_with("{SSHA}") || val.starts_with("{SHA}") { cands.push(("LDAP SHA", "vysoká")); }
    else if val.split('.').count() == 3 && val.starts_with("eyJ") { cands.push(("JWT token (není hash)", "vysoká")); }
    else if val.bytes().all(|b| b.is_ascii_hexdigit()) {
        let bits = val.len() * 4;
        match val.len() {
            8 => cands.push(("CRC32 / Adler-32", "střední")),
            32 => { cands.push(("MD5", "vysoká")); cands.push(("NTLM", "střední")); cands.push(("MD4", "nízká")); }
            40 => { cands.push(("SHA-1", "vysoká")); cands.push(("RIPEMD-160", "střední")); }
            56 => { cands.push(("SHA-224", "vysoká")); cands.push(("SHA3-224", "střední")); }
            64 => { cands.push(("SHA-256", "vysoká")); cands.push(("SHA3-256", "střední")); cands.push(("BLAKE2s-256", "nízká")); }
            96 => { cands.push(("SHA-384", "vysoká")); cands.push(("SHA3-384", "střední")); }
            128 => { cands.push(("SHA-512", "vysoká")); cands.push(("BLAKE2b-512", "střední")); cands.push(("SHA3-512", "střední")); }
            _ => cands.push(("Neznámá délka hex řetězce", "nízká")),
        }
        return format!(
            "{}: {} znaků ({bits} bitů hex)\n{}",
            tr(en, "Délka", "Length"),
            val.len(),
            cands.iter().map(|(n, l)| format!("- {n} ({l})")).collect::<Vec<_>>().join("\n")
        );
    } else if val.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=') && val.ends_with('=') {
        cands.push(("Base64 zakódovaný otisk nebo data", "nízká"));
    }
    if cands.is_empty() {
        tr(en, "Formát otisku nebyl rozpoznán.", "Hash format not recognized.")
    } else {
        cands.iter().map(|(n, l)| format!("- {n} ({l})")).collect::<Vec<_>>().join("\n")
    }
}

pub fn redact_pii(text: &str, plan: &Plan) -> (String, usize) {
    let mut out = text.to_owned();
    let mut count = 0usize;

    let replace_re = |s: &mut String, re: &Regex, tag: &str, cnt: &mut usize| {
        let mut found = 0usize;
        let replaced = re.replace_all(s, |_: &regex::Captures| {
            found += 1;
            tag.to_owned()
        }).into_owned();
        *s = replaced;
        *cnt += found;
    };

    if plan.redact_email {
        replace_re(&mut out, &RE_EMAIL, "[EMAIL]", &mut count);
    }
    if plan.redact_rc {
        let mut found = 0usize;
        out = RE_RC.replace_all(&out, |caps: &regex::Captures| {
            if valid_czech_rc(&caps[1], &caps[2], &caps[3], &caps[4]) {
                found += 1;
                "[RODNÉ ČÍSLO]".to_owned()
            } else {
                caps[0].to_owned()
            }
        }).into_owned();
        count += found;
    }
    if plan.redact_card {
        let mut found = 0usize;
        out = RE_CARD_CAND.replace_all(&out, |caps: &regex::Captures| {
            let digits: String = caps[0].chars().filter(|c| c.is_ascii_digit()).collect();
            if (13..=19).contains(&digits.len()) && luhn_valid(&digits) {
                found += 1;
                "[KARTA]".to_owned()
            } else {
                caps[0].to_owned()
            }
        }).into_owned();
        count += found;
    }
    if plan.redact_bank {
        replace_re(&mut out, &RE_IBAN, "[IBAN]", &mut count);
        replace_re(&mut out, &RE_CZ_BANK, "[ÚČET]", &mut count);
    }
    if plan.redact_phone {
        let mut found = 0usize;
        out = RE_PHONE.replace_all(&out, |caps: &regex::Captures| {
            let dcount = caps[0].chars().filter(|c| c.is_ascii_digit()).count();
            if (9..=15).contains(&dcount) {
                found += 1;
                "[TELEFON]".to_owned()
            } else {
                caps[0].to_owned()
            }
        }).into_owned();
        count += found;
    }
    if plan.redact_ip {
        replace_re(&mut out, &RE_IPV4, "[IP]", &mut count);
    }
    for term in plan.redact_custom_terms.lines().map(str::trim).filter(|t| !t.is_empty()) {
        let mut pos = 0;
        let mut rebuilt = String::with_capacity(out.len());
        let low_out = out.to_lowercase();
        let low_t = term.to_lowercase();
        if low_out.len() == out.len() {
            while let Some(rel) = low_out[pos..].find(&low_t) {
                rebuilt.push_str(&out[pos..pos + rel]);
                rebuilt.push_str("[SKRYTO]");
                count += 1;
                pos += rel + low_t.len();
            }
            rebuilt.push_str(&out[pos..]);
            out = rebuilt;
        }
    }
    (out, count)
}

pub fn run(plan: &Plan, en: bool) -> Result<Out, String> {
    match plan.action {
        Action::HashIdentify => Ok(Out {
            text: identify_hash(&plan.input, en),
            note: tr(en, "Typ otisku odhadnut", "Hash type estimated"),
            ..Default::default()
        }),
        Action::LuhnCheck => {
            let mut lines = Vec::new();
            let mut valid = 0usize;
            for raw_line in plan.input.lines().map(str::trim).filter(|l| !l.is_empty()) {
                let digits: String = raw_line.chars().filter(|c| c.is_ascii_digit()).collect();
                if digits.is_empty() {
                    continue;
                }
                let ok = luhn_valid(&digits);
                if ok { valid += 1; }
                let net = card_network(&digits);
                let status = if ok { "PLATNÉ (Luhn OK)" } else { "NEPLATNÉ" };
                let hint = if !ok && digits.len() >= 12 {
                    luhn_check_digit(&digits[..digits.len() - 1])
                        .map(|d| format!(" (poslední číslice by měla být {d})"))
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                lines.push(format!("{raw_line} → {status} | {net}{hint}"));
            }
            if lines.is_empty() {
                return Err(tr(en, "Zadej číslo karty nebo jiného identifikátoru.", "Enter a card or Luhn number."));
            }
            Ok(Out {
                text: lines.join("\n"),
                note: format!("{valid}/{} OK", lines.len()),
                warning: Some(tr(
                    en,
                    "Luhn jen ověřuje kontrolní číslici proti překlepu — nepotvrzuje existenci účtu ani karty.",
                    "Luhn only checks for typos — it does not prove a card or account exists.",
                )),
                ..Default::default()
            })
        }
        Action::TextRedact => {
            let (out, cnt) = redact_pii(&plan.input, plan);
            Ok(Out {
                text: out,
                note: format!("{cnt} {}", tr(en, "skrytých údajů", "redacted items")),
                warning: Some(safety_disclaimer(en)),
                ..Default::default()
            })
        }
        _ => Err(tr(en, "Neznámá textová akce.", "Unknown text action.")),
    }
}
