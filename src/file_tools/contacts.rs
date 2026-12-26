//! Contacts (VCF <-> CSV) and iCalendar (ICS) reader and exporter.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{IcsFormat, Out, Plan, tr};
use crate::engine;
use encoding_rs::{ISO_8859_2, UTF_8, WINDOWS_1250, WINDOWS_1252};
use std::{collections::HashSet, fs, path::Path};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Contact {
    pub full_name: String,
    pub family: String,
    pub given: String,
    pub additional: String,
    pub prefix: String,
    pub suffix: String,
    pub org: String,
    pub title: String,
    pub emails: Vec<(String, String)>,
    pub phones: Vec<(String, String)>,
    pub address: String,
    pub birthday: String,
    pub url: String,
    pub note: String,
}

/// Unfolds RFC 6350 / RFC 5545 folded lines across CRLF and LF continuations.
pub fn unfold_lines(raw: &str) -> Vec<String> {
    let text = raw.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    let mut out: Vec<String> = Vec::new();
    for line in text.split('\n') {
        if (line.starts_with(' ') || line.starts_with('\t')) && !out.is_empty() {
            if let Some(last) = out.last_mut() {
                last.push_str(&line[1..]);
            }
        } else {
            out.push(line.to_owned());
        }
    }
    out
}

/// Folds a line so no UTF-8 segment exceeds 75 bytes, preserving character boundaries.
pub fn fold_line(line: &str) -> String {
    if line.len() <= 75 {
        return line.to_owned();
    }
    let mut out = String::with_capacity(line.len() + line.len() / 20);
    let mut cur_bytes = 0usize;
    let mut limit = 75usize;
    for c in line.chars() {
        let len = c.len_utf8();
        if cur_bytes + len > limit && cur_bytes > 0 {
            out.push_str("\r\n ");
            cur_bytes = 1;
            limit = 75;
        }
        out.push(c);
        cur_bytes += len;
    }
    out
}

pub fn unescape_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push('\n'),
                Some(',') => out.push(','),
                Some(';') => out.push(';'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn escape_text(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('\r', "")
        .replace('\n', "\\n")
        .replace(';', "\\;")
        .replace(',', "\\,")
}

fn decode_quoted_printable(raw: &str, charset: Option<&str>) -> String {
    let cleaned = raw.replace("=\r\n", "").replace("=\n", "");
    let b = cleaned.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'='
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex_val(b[i + 1]), hex_val(b[i + 2]))
        {
            out.push((h << 4) | l);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    match charset.unwrap_or("UTF-8").to_ascii_uppercase().as_str() {
        "WINDOWS-1250" | "CP1250" => WINDOWS_1250.decode(&out).0.into_owned(),
        "WINDOWS-1252" | "CP1252" => WINDOWS_1252.decode(&out).0.into_owned(),
        "ISO-8859-2" | "LATIN2" => ISO_8859_2.decode(&out).0.into_owned(),
        "ISO-8859-1" | "LATIN1" => out.into_iter().map(char::from).collect(),
        _ => UTF_8.decode(&out).0.into_owned(),
    }
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn split_unescaped(s: &str, delim: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut escaped = false;
    for c in s.chars() {
        if escaped {
            cur.push('\\');
            cur.push(c);
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == delim {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    if escaped {
        cur.push('\\');
    }
    parts.push(cur);
    parts
}

fn split_prop(line: &str) -> Option<(String, Vec<(String, String)>, String)> {
    let mut in_quote = false;
    let mut colon = None;
    for (i, c) in line.char_indices() {
        if c == '"' {
            in_quote = !in_quote;
        } else if c == ':' && !in_quote {
            colon = Some(i);
            break;
        }
    }
    let idx = colon?;
    let head = &line[..idx];
    let value = &line[idx + 1..];
    let mut segs = head.split(';');
    let raw_name = segs.next()?.trim();
    // Drop optional vCard group prefix like `item1.EMAIL`.
    let name = raw_name.rsplit('.').next().unwrap_or(raw_name).to_ascii_uppercase();
    let mut params = Vec::new();
    for seg in segs {
        let seg = seg.trim();
        if seg.is_empty() {
            continue;
        }
        if let Some((k, v)) = seg.split_once('=') {
            params.push((k.trim().to_ascii_uppercase(), v.trim().trim_matches('"').to_owned()));
        } else {
            params.push(("TYPE".into(), seg.to_owned()));
        }
    }
    Some((name, params, value.to_owned()))
}

fn param_value<'a>(params: &'a [(String, String)], key: &str) -> Option<&'a str> {
    params.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

fn primary_type(params: &[(String, String)]) -> String {
    for (k, v) in params {
        if k == "TYPE" {
            for part in v.split(',') {
                let p = part.trim().to_ascii_lowercase();
                if !p.is_empty() && !matches!(p.as_str(), "voice" | "internet" | "pref") {
                    return p;
                }
            }
        }
    }
    String::new()
}

pub fn parse_vcards(raw: &str) -> Vec<Contact> {
    // Handle quoted-printable soft breaks before normal unfolding.
    let prejoined = raw
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace("=\n=", "=")
        .replace("=\n", "");
    let lines = unfold_lines(&prejoined);
    let mut contacts = Vec::new();
    let mut cur: Option<Contact> = None;
    for line in lines {
        let upper = line.trim().to_ascii_uppercase();
        if upper == "BEGIN:VCARD" {
            cur = Some(Contact::default());
            continue;
        }
        if upper == "END:VCARD" {
            if let Some(mut c) = cur.take() {
                if c.full_name.is_empty() {
                    let composed = [c.given.as_str(), c.family.as_str()]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" ");
                    c.full_name = composed;
                }
                contacts.push(c);
            }
            continue;
        }
        let Some(contact) = cur.as_mut() else {
            continue;
        };
        let Some((name, params, raw_val)) = split_prop(&line) else {
            continue;
        };
        let is_qp = params.iter().any(|(k, v)| {
            (k == "ENCODING" && v.eq_ignore_ascii_case("QUOTED-PRINTABLE"))
                || (k == "TYPE" && v.eq_ignore_ascii_case("QUOTED-PRINTABLE"))
        });
        let charset = param_value(&params, "CHARSET");
        let val_raw = if is_qp {
            decode_quoted_printable(&raw_val, charset)
        } else {
            raw_val
        };
        match name.as_str() {
            "FN" => contact.full_name = unescape_text(&val_raw),
            "N" => {
                let parts = split_unescaped(&val_raw, ';');
                contact.family = parts.first().map(|s| unescape_text(s)).unwrap_or_default();
                contact.given = parts.get(1).map(|s| unescape_text(s)).unwrap_or_default();
                contact.additional = parts.get(2).map(|s| unescape_text(s)).unwrap_or_default();
                contact.prefix = parts.get(3).map(|s| unescape_text(s)).unwrap_or_default();
                contact.suffix = parts.get(4).map(|s| unescape_text(s)).unwrap_or_default();
            }
            "ORG" => {
                let joined = split_unescaped(&val_raw, ';')
                    .into_iter()
                    .map(|s| unescape_text(&s))
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(", ");
                contact.org = joined;
            }
            "TITLE" => contact.title = unescape_text(&val_raw),
            "EMAIL" => contact.emails.push((primary_type(&params), unescape_text(&val_raw))),
            "TEL" => contact.phones.push((primary_type(&params), unescape_text(&val_raw))),
            "ADR" => {
                let parts: Vec<String> = split_unescaped(&val_raw, ';')
                    .into_iter()
                    .map(|s| unescape_text(&s))
                    .filter(|s| !s.is_empty())
                    .collect();
                if contact.address.is_empty() {
                    contact.address = parts.join(", ");
                }
            }
            "BDAY" => contact.birthday = unescape_text(&val_raw),
            "URL" => contact.url = unescape_text(&val_raw),
            "NOTE" => contact.note = unescape_text(&val_raw),
            _ => {}
        }
    }
    contacts
}

pub fn contacts_to_csv(contacts: &[Contact]) -> String {
    let headers = [
        "full_name",
        "family",
        "given",
        "org",
        "title",
        "email",
        "email_type",
        "phone",
        "phone_type",
        "address",
        "birthday",
        "url",
        "note",
    ];
    let esc = |s: &str| {
        if s.contains([',', '"', '\n', '\r']) {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.to_owned()
        }
    };
    let mut rows = vec![headers.join(",")];
    for c in contacts {
        let (em_t, em_v) = c.emails.first().map(|(t, v)| (t.as_str(), v.as_str())).unwrap_or(("", ""));
        let (ph_t, ph_v) = c.phones.first().map(|(t, v)| (t.as_str(), v.as_str())).unwrap_or(("", ""));
        let vals = [
            c.full_name.as_str(),
            c.family.as_str(),
            c.given.as_str(),
            c.org.as_str(),
            c.title.as_str(),
            em_v,
            em_t,
            ph_v,
            ph_t,
            c.address.as_str(),
            c.birthday.as_str(),
            c.url.as_str(),
            c.note.as_str(),
        ];
        rows.push(vals.into_iter().map(esc).collect::<Vec<_>>().join(","));
    }
    rows.join("\n")
}

pub fn write_vcard(c: &Contact, version: u8) -> String {
    let ver = if version == 4 { "4.0" } else { "3.0" };
    let mut lines = vec!["BEGIN:VCARD".to_owned(), format!("VERSION:{ver}")];
    let fn_val = if !c.full_name.is_empty() {
        c.full_name.clone()
    } else {
        [c.given.as_str(), c.family.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    };
    if !fn_val.is_empty() {
        lines.push(format!("FN:{}", escape_text(&fn_val)));
    }
    if !c.family.is_empty() || !c.given.is_empty() {
        lines.push(format!(
            "N:{};{};{};{};{}",
            escape_text(&c.family),
            escape_text(&c.given),
            escape_text(&c.additional),
            escape_text(&c.prefix),
            escape_text(&c.suffix),
        ));
    }
    if !c.org.is_empty() {
        lines.push(format!("ORG:{}", escape_text(&c.org)));
    }
    if !c.title.is_empty() {
        lines.push(format!("TITLE:{}", escape_text(&c.title)));
    }
    for (t, v) in &c.emails {
        if v.is_empty() {
            continue;
        }
        let type_attr = if t.is_empty() { String::new() } else { format!(";TYPE={}", t.to_ascii_uppercase()) };
        lines.push(format!("EMAIL{type_attr}:{v}"));
    }
    for (t, v) in &c.phones {
        if v.is_empty() {
            continue;
        }
        let type_attr = if t.is_empty() { String::new() } else { format!(";TYPE={}", t.to_ascii_uppercase()) };
        lines.push(format!("TEL{type_attr}:{v}"));
    }
    if !c.address.is_empty() {
        lines.push(format!("ADR:;;{};;;;", escape_text(&c.address)));
    }
    if !c.birthday.is_empty() {
        lines.push(format!("BDAY:{}", c.birthday));
    }
    if !c.url.is_empty() {
        lines.push(format!("URL:{}", c.url));
    }
    if !c.note.is_empty() {
        lines.push(format!("NOTE:{}", escape_text(&c.note)));
    }
    lines.push("END:VCARD".to_owned());
    lines.into_iter().map(|l| fold_line(&l)).collect::<Vec<_>>().join("\r\n")
}

pub fn csv_to_contacts(csv_text: &str) -> Result<Vec<Contact>, String> {
    let sep = crate::data_edit::table::separator(csv_text).unwrap_or(',');
    let (rows, open) = crate::data_edit::table::read(csv_text, sep);
    if let Some(line) = open {
        return Err(format!("CSV quote on line {line} never closes."));
    }
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let headers: Vec<String> = rows[0]
        .iter()
        .map(|h| crate::text_edit::accents(h).trim().to_ascii_lowercase())
        .collect();
    let find = |keys: &[&str]| -> Option<usize> {
        headers.iter().position(|h| keys.iter().any(|k| h == k || h.contains(k)))
    };
    let i_fn = find(&["full_name", "fullname", "fn", "jmeno", "name"]);
    let i_fam = find(&["family", "last", "surname", "prijmeni"]);
    let i_giv = find(&["given", "first", "krestni"]);
    let i_org = find(&["org", "company", "firma", "organizace"]);
    let i_title = find(&["title", "role", "pozice"]);
    let i_email = find(&["email", "e-mail", "mail"]);
    let i_email_t = find(&["email_type"]);
    let i_phone = find(&["phone", "tel", "telefon", "mobile", "mobil"]);
    let i_phone_t = find(&["phone_type"]);
    let i_addr = find(&["address", "adr", "adresa"]);
    let i_bday = find(&["birthday", "bday", "narozeniny"]);
    let i_url = find(&["url", "web", "website"]);
    let i_note = find(&["note", "poznamka"]);
    let get = |row: &[String], idx: Option<usize>| -> String {
        idx.and_then(|i| row.get(i)).map(|s| s.trim().to_owned()).unwrap_or_default()
    };
    let mut out = Vec::new();
    for row in rows.iter().skip(1) {
        if row.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        let mut c = Contact {
            full_name: get(row, i_fn),
            family: get(row, i_fam),
            given: get(row, i_giv),
            org: get(row, i_org),
            title: get(row, i_title),
            address: get(row, i_addr),
            birthday: get(row, i_bday),
            url: get(row, i_url),
            note: get(row, i_note),
            ..Default::default()
        };
        let em = get(row, i_email);
        if !em.is_empty() {
            c.emails.push((get(row, i_email_t), em));
        }
        let ph = get(row, i_phone);
        if !ph.is_empty() {
            c.phones.push((get(row, i_phone_t), ph));
        }
        if c.full_name.is_empty() {
            c.full_name = [c.given.as_str(), c.family.as_str()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
        }
        out.push(c);
    }
    Ok(out)
}

fn dedupe_contacts(contacts: Vec<Contact>) -> Vec<Contact> {
    let mut seen = HashSet::new();
    contacts
        .into_iter()
        .filter(|c| {
            let key = format!(
                "{}|{}|{}",
                c.full_name.to_lowercase(),
                c.emails.first().map(|e| e.1.to_lowercase()).unwrap_or_default(),
                c.phones.first().map(|p| p.1.replace(' ', "")).unwrap_or_default(),
            );
            seen.insert(key)
        })
        .collect()
}

fn read_input_text(plan: &Plan, en: bool) -> Result<String, String> {
    if let Some(path) = plan.files.first() {
        let data = fs::read(path).map_err(engine::err)?;
        if data.len() > 20_000_000 {
            return Err(tr(en, "Soubor je větší než 20 MB.", "File is larger than 20 MB."));
        }
        Ok(crate::data_edit::decode(&data).ok_or_else(|| tr(en, "Soubor není text.", "File is not text."))?)
    } else if !plan.text.trim().is_empty() {
        Ok(plan.text.clone())
    } else {
        Err(tr(en, "Vyber soubor nebo vlož text.", "Select a file or paste text."))
    }
}

pub fn vcf_to_csv_action(plan: &Plan, output: &Path, en: bool) -> Result<Out, String> {
    let raw = read_input_text(plan, en)?;
    let mut contacts = parse_vcards(&raw);
    if contacts.is_empty() {
        return Err(tr(en, "Nenalezen žádný kontakt vCard (BEGIN:VCARD).", "No vCard contacts found (BEGIN:VCARD)."));
    }
    if plan.vcf_dedupe {
        contacts = dedupe_contacts(contacts);
    }
    let csv = contacts_to_csv(&contacts);
    let mut files = Vec::new();
    if plan.files.first().is_some() {
        fs::create_dir_all(output).map_err(engine::err)?;
        let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
        let p = temp.path().join("kontakty.csv");
        fs::write(&p, format!("\u{feff}{csv}")).map_err(engine::err)?;
        files.push(engine::publish(&p, output)?);
    }
    Ok(Out {
        note: format!("{} {}", contacts.len(), tr(en, "kontaktů", "contacts")),
        text: csv,
        extension: "csv",
        files,
        ..Default::default()
    })
}

pub fn csv_to_vcf_action(plan: &Plan, output: &Path, en: bool) -> Result<Out, String> {
    let raw = read_input_text(plan, en)?;
    let mut contacts = csv_to_contacts(&raw)?;
    if contacts.is_empty() {
        return Err(tr(en, "CSV neobsahuje žádné kontakty.", "CSV contains no contacts."));
    }
    if plan.vcf_dedupe {
        contacts = dedupe_contacts(contacts);
    }
    let vcf = contacts
        .iter()
        .map(|c| write_vcard(c, plan.vcard_version))
        .collect::<Vec<_>>()
        .join("\r\n");
    let mut files = Vec::new();
    if plan.files.first().is_some() {
        fs::create_dir_all(output).map_err(engine::err)?;
        let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
        let p = temp.path().join("kontakty.vcf");
        fs::write(&p, &vcf).map_err(engine::err)?;
        files.push(engine::publish(&p, output)?);
    }
    Ok(Out {
        note: format!("{} {}", contacts.len(), tr(en, "kontaktů", "contacts")),
        text: vcf,
        extension: "vcf",
        files,
        ..Default::default()
    })
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct IcsEvent {
    pub summary: String,
    pub start: String,
    pub end: String,
    pub all_day: bool,
    pub tzid: Option<String>,
    pub location: Option<String>,
    pub description: Option<String>,
    pub status: Option<String>,
    pub rrule: Option<String>,
    pub rrule_summary: Option<String>,
    pub organizer: Option<String>,
    pub attendees: Vec<String>,
    pub alarms: Vec<String>,
    pub categories: Vec<String>,
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct ParsedCalendar {
    pub name: Option<String>,
    pub prod_id: Option<String>,
    pub events: Vec<IcsEvent>,
}

fn format_ics_date(raw: &str, params: &[(String, String)]) -> (String, bool, Option<String>) {
    let val = raw.trim();
    let tzid = param_value(params, "TZID").map(str::to_owned);
    let is_date = param_value(params, "VALUE").is_some_and(|v| v.eq_ignore_ascii_case("DATE")) || val.len() == 8;
    if val.is_ascii() && is_date && val.len() >= 8 {
        let formatted = format!("{}-{}-{}", &val[0..4], &val[4..6], &val[6..8]);
        return (formatted, true, tzid);
    }
    if val.is_ascii() && val.len() >= 15 && val.as_bytes()[8] == b'T' {
        let utc = val.ends_with('Z');
        let suffix = if utc {
            " UTC".to_owned()
        } else if let Some(ref tz) = tzid {
            format!(" ({tz})")
        } else {
            String::new()
        };
        let formatted = format!(
            "{}-{}-{} {}:{}{suffix}",
            &val[0..4],
            &val[4..6],
            &val[6..8],
            &val[9..11],
            &val[11..13],
        );
        return (formatted, false, tzid);
    }
    (val.to_owned(), is_date, tzid)
}

pub fn summarize_rrule(rrule: &str, en: bool) -> String {
    let mut freq = "";
    let mut interval = 1u32;
    let mut count = None;
    let mut byday = Vec::new();
    let mut until = None;
    for pair in rrule.split(';') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        match k.trim().to_ascii_uppercase().as_str() {
            "FREQ" => freq = v.trim(),
            "INTERVAL" => interval = v.trim().parse().unwrap_or(1).max(1),
            "COUNT" => count = v.trim().parse::<u32>().ok(),
            "BYDAY" => {
                for d in v.split(',') {
                    let up = d.trim().to_ascii_uppercase();
                    let label = match up.as_str() {
                        "MO" => if en { "Mon" } else { "Po" },
                        "TU" => if en { "Tue" } else { "Út" },
                        "WE" => if en { "Wed" } else { "St" },
                        "TH" => if en { "Thu" } else { "Čt" },
                        "FR" => if en { "Fri" } else { "Pá" },
                        "SA" => if en { "Sat" } else { "So" },
                        "SU" => if en { "Sun" } else { "Ne" },
                        other => other,
                    };
                    byday.push(label.to_owned());
                }
            }
            "UNTIL" => until = Some(v.trim().to_owned()),
            _ => {}
        }
    }
    let base = match (freq.to_ascii_uppercase().as_str(), interval, en) {
        ("DAILY", 1, true) => "Daily".to_owned(),
        ("DAILY", 1, false) => "Denně".to_owned(),
        ("DAILY", n, true) => format!("Every {n} days"),
        ("DAILY", n, false) => format!("Každých {n} dní"),
        ("WEEKLY", 1, true) => "Weekly".to_owned(),
        ("WEEKLY", 1, false) => "Týdně".to_owned(),
        ("WEEKLY", n, true) => format!("Every {n} weeks"),
        ("WEEKLY", n, false) => format!("Každé {n} týdny"),
        ("MONTHLY", 1, true) => "Monthly".to_owned(),
        ("MONTHLY", 1, false) => "Měsíčně".to_owned(),
        ("MONTHLY", n, true) => format!("Every {n} months"),
        ("MONTHLY", n, false) => format!("Každé {n} měsíce"),
        ("YEARLY", 1, true) => "Yearly".to_owned(),
        ("YEARLY", 1, false) => "Ročně".to_owned(),
        ("YEARLY", n, true) => format!("Every {n} years"),
        ("YEARLY", n, false) => format!("Každých {n} let"),
        _ => rrule.to_owned(),
    };
    let mut parts = vec![base];
    if !byday.is_empty() {
        parts.push(format!("{} {}", if en { "on" } else { "ve dnech" }, byday.join(", ")));
    }
    if let Some(n) = count {
        parts.push(if en { format!("{n} times") } else { format!("{n}×") });
    }
    if let Some(u) = until {
        parts.push(format!("{} {u}", if en { "until" } else { "do" }));
    }
    parts.join(" · ")
}

pub fn format_alarm_trigger(raw: &str, en: bool) -> String {
    let t = raw.trim().to_ascii_uppercase();
    let (before, rest) = if let Some(r) = t.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = t.strip_prefix('+') {
        (false, r)
    } else {
        (false, t.as_str())
    };
    let body = rest.strip_prefix('P').unwrap_or(rest).replace('T', "");
    let mut out = Vec::new();
    let mut num = String::new();
    for c in body.chars() {
        if c.is_ascii_digit() {
            num.push(c);
        } else if !num.is_empty() {
            let unit = match c {
                'W' => if en { "w" } else { "t" },
                'D' => "d",
                'H' => "h",
                'M' => "m",
                'S' => "s",
                _ => "",
            };
            out.push(format!("{num}{unit}"));
            num.clear();
        }
    }
    if out.is_empty() {
        raw.to_owned()
    } else if before {
        format!("{} {}", out.join(" "), if en { "before" } else { "před" })
    } else {
        out.join(" ")
    }
}

pub fn parse_ics(raw: &str, en: bool) -> Result<ParsedCalendar, String> {
    let lines = unfold_lines(raw);
    if !lines.iter().any(|l| l.trim().eq_ignore_ascii_case("BEGIN:VCALENDAR")) {
        return Err(tr(en, "Neplatný soubor ICS (chybí BEGIN:VCALENDAR).", "Invalid ICS file (missing BEGIN:VCALENDAR)."));
    }
    let mut cal = ParsedCalendar::default();
    let mut cur_event: Option<IcsEvent> = None;
    let mut in_alarm = false;
    for line in lines {
        let upper = line.trim().to_ascii_uppercase();
        if upper == "BEGIN:VEVENT" {
            cur_event = Some(IcsEvent::default());
            continue;
        }
        if upper == "END:VEVENT" {
            if let Some(ev) = cur_event.take() {
                cal.events.push(ev);
            }
            in_alarm = false;
            continue;
        }
        if upper == "BEGIN:VALARM" {
            in_alarm = true;
            continue;
        }
        if upper == "END:VALARM" {
            in_alarm = false;
            continue;
        }
        let Some((name, params, val)) = split_prop(&line) else {
            continue;
        };
        if let Some(ev) = cur_event.as_mut() {
            if in_alarm {
                if name == "TRIGGER" {
                    ev.alarms.push(format_alarm_trigger(&val, en));
                }
                continue;
            }
            match name.as_str() {
                "SUMMARY" => ev.summary = unescape_text(&val),
                "DESCRIPTION" => ev.description = Some(unescape_text(&val)),
                "LOCATION" => ev.location = Some(unescape_text(&val)),
                "STATUS" => ev.status = Some(val),
                "DTSTART" => {
                    let (s, all_day, tz) = format_ics_date(&val, &params);
                    ev.start = s;
                    ev.all_day = all_day;
                    ev.tzid = tz;
                }
                "DTEND" => {
                    let (s, _, _) = format_ics_date(&val, &params);
                    ev.end = s;
                }
                "RRULE" => {
                    ev.rrule_summary = Some(summarize_rrule(&val, en));
                    ev.rrule = Some(val);
                }
                "ORGANIZER" => {
                    let addr = val.strip_prefix("mailto:").or_else(|| val.strip_prefix("MAILTO:")).unwrap_or(&val);
                    ev.organizer = Some(match param_value(&params, "CN") {
                        Some(cn) => format!("{cn} <{addr}>"),
                        None => addr.to_owned(),
                    });
                }
                "ATTENDEE" => {
                    let addr = val.strip_prefix("mailto:").or_else(|| val.strip_prefix("MAILTO:")).unwrap_or(&val);
                    let stat = param_value(&params, "PARTSTAT").map(|s| format!(" [{s}]")).unwrap_or_default();
                    let label = match param_value(&params, "CN") {
                        Some(cn) => format!("{cn} <{addr}>{stat}"),
                        None => format!("{addr}{stat}"),
                    };
                    ev.attendees.push(label);
                }
                "CATEGORIES" => {
                    ev.categories.extend(val.split(',').map(|s| unescape_text(s.trim())).filter(|s| !s.is_empty()));
                }
                _ => {}
            }
        } else {
            match name.as_str() {
                "X-WR-CALNAME" => cal.name = Some(unescape_text(&val)),
                "PRODID" => cal.prod_id = Some(val),
                _ => {}
            }
        }
    }
    Ok(cal)
}

pub fn ics_read_action(plan: &Plan, en: bool) -> Result<Out, String> {
    let raw = read_input_text(plan, en)?;
    let cal = parse_ics(&raw, en)?;
    let (text, extension) = match plan.ics_format {
        IcsFormat::Json => (serde_json::to_string_pretty(&cal).map_err(engine::err)?, "json"),
        IcsFormat::Csv => {
            let esc = |s: &str| {
                if s.contains([',', '"', '\n']) {
                    format!("\"{}\"", s.replace('"', "\"\""))
                } else {
                    s.to_owned()
                }
            };
            let mut rows = vec!["summary,start,end,all_day,location,status,repeat".to_owned()];
            for e in &cal.events {
                rows.push([
                    esc(&e.summary),
                    esc(&e.start),
                    esc(&e.end),
                    e.all_day.to_string(),
                    esc(e.location.as_deref().unwrap_or("")),
                    esc(e.status.as_deref().unwrap_or("")),
                    esc(e.rrule_summary.as_deref().unwrap_or("")),
                ].join(","));
            }
            (rows.join("\n"), "csv")
        }
        IcsFormat::Summary => {
            let mut lines = Vec::new();
            if let Some(name) = &cal.name {
                lines.push(format!("{}: {name}", tr(en, "Kalendář", "Calendar")));
            }
            lines.push(format!("{}: {}", tr(en, "Událostí", "Events"), cal.events.len()));
            for e in &cal.events {
                lines.push(String::new());
                lines.push(format!("• {}", if e.summary.is_empty() { tr(en, "(bez názvu)", "(untitled)") } else { e.summary.clone() }));
                let range = if e.end.is_empty() { e.start.clone() } else { format!("{} → {}", e.start, e.end) };
                lines.push(format!("  {}: {range}", tr(en, "Kdy", "When")));
                if let Some(loc) = &e.location {
                    lines.push(format!("  {}: {loc}", tr(en, "Místo", "Location")));
                }
                if let Some(rep) = &e.rrule_summary {
                    lines.push(format!("  {}: {rep}", tr(en, "Opakování", "Repeat")));
                }
                if let Some(org) = &e.organizer {
                    lines.push(format!("  {}: {org}", tr(en, "Organizátor", "Organizer")));
                }
                if !e.attendees.is_empty() {
                    lines.push(format!("  {}: {}", tr(en, "Účastníci", "Attendees"), e.attendees.join(", ")));
                }
                if !e.alarms.is_empty() {
                    lines.push(format!("  {}: {}", tr(en, "Upozornění", "Alarms"), e.alarms.join(", ")));
                }
                if let Some(desc) = &e.description {
                    lines.push(format!("  {}: {desc}", tr(en, "Popis", "Description")));
                }
            }
            (lines.join("\n"), "txt")
        }
    };
    Ok(Out {
        text,
        note: format!("{} {}", cal.events.len(), tr(en, "událostí", "events")),
        extension,
        ..Default::default()
    })
}
