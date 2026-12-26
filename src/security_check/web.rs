//! Offline web/email security analyzers: suspicious URL analyzer, homoglyph
//! detector (Cyrillic/Greek/invisible/bidi confusables), email header parser
//! (SPF/DKIM/DMARC as written in headers), HTTP security headers grader, and
//! CSP builder. Zero network access; never claims guaranteed safety.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Action, Out, Plan, safety_disclaimer, tr};
use std::collections::{BTreeMap, BTreeSet};
use url::Url;

fn is_invisible_or_bidi(c: char) -> Option<&'static str> {
    match c {
        '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}' => Some("bidi override/control"),
        '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}' | '\u{00AD}' | '\u{2060}' => Some("invisible/zero-width"),
        _ if c.is_control() => Some("control char"),
        _ => None,
    }
}

fn confusable_latin(c: char) -> Option<(char, &'static str)> {
    Some(match c {
        // Cyrillic lookalikes
        'а' => ('a', "Cyrillic"), 'А' => ('A', "Cyrillic"),
        'е' => ('e', "Cyrillic"), 'Е' => ('E', "Cyrillic"),
        'о' => ('o', "Cyrillic"), 'О' => ('O', "Cyrillic"),
        'р' => ('p', "Cyrillic"), 'Р' => ('P', "Cyrillic"),
        'с' => ('c', "Cyrillic"), 'С' => ('C', "Cyrillic"),
        'у' => ('y', "Cyrillic"), 'У' => ('Y', "Cyrillic"),
        'х' => ('x', "Cyrillic"), 'Х' => ('X', "Cyrillic"),
        'і' => ('i', "Cyrillic"), 'І' => ('I', "Cyrillic"),
        'ј' => ('j', "Cyrillic"), 'Ј' => ('J', "Cyrillic"),
        'ѕ' => ('s', "Cyrillic"), 'Ѕ' => ('S', "Cyrillic"),
        'ԁ' => ('d', "Cyrillic"), 'ɡ' => ('g', "IPA"),
        'В' => ('B', "Cyrillic"), 'Н' => ('H', "Cyrillic"),
        'К' => ('K', "Cyrillic"), 'М' => ('M', "Cyrillic"),
        'Т' => ('T', "Cyrillic"), 'п' => ('n', "Cyrillic"),
        // Greek lookalikes
        'α' => ('a', "Greek"), 'Α' => ('A', "Greek"),
        'Β' => ('B', "Greek"), 'Ε' => ('E', "Greek"),
        'Ζ' => ('Z', "Greek"), 'Η' => ('H', "Greek"),
        'Ι' => ('I', "Greek"), 'Κ' => ('K', "Greek"),
        'Μ' => ('M', "Greek"), 'Ν' => ('N', "Greek"),
        'ο' => ('o', "Greek"), 'Ο' => ('O', "Greek"),
        'Ρ' => ('P', "Greek"), 'Τ' => ('T', "Greek"),
        'Υ' => ('Y', "Greek"), 'Χ' => ('X', "Greek"),
        'ν' => ('v', "Greek"), 'ρ' => ('p', "Greek"),
        // Fullwidth ASCII homoglyphs
        '\u{FF01}'..='\u{FF5E}' => return char::from_u32(c as u32 - 0xFEE0).map(|l| (l, "Fullwidth")),
        _ => return None,
    })
}

fn char_script(c: char) -> Option<&'static str> {
    let cp = c as u32;
    if c.is_ascii_alphabetic() || (0x00C0..=0x024F).contains(&cp) {
        Some("Latin")
    } else if (0x0400..=0x04FF).contains(&cp) {
        Some("Cyrillic")
    } else if (0x0370..=0x03FF).contains(&cp) {
        Some("Greek")
    } else if (0x0590..=0x05FF).contains(&cp) {
        Some("Hebrew")
    } else if (0x0600..=0x06FF).contains(&cp) {
        Some("Arabic")
    } else if (0xFF01..=0xFF5E).contains(&cp) {
        Some("Fullwidth")
    } else {
        None
    }
}

pub fn analyze_homoglyphs(input: &str, en: bool) -> (String, usize) {
    let mut findings = Vec::new();
    let mut skeleton = String::new();
    let mut scripts_used = BTreeSet::new();
    let mut suspicious_count = 0usize;

    for (idx, c) in input.chars().enumerate() {
        if let Some(kind) = is_invisible_or_bidi(c) {
            suspicious_count += 1;
            findings.push(format!("#{} U+{:04X} ({kind})", idx + 1, c as u32));
            continue;
        }
        if let Some(sc) = char_script(c) {
            scripts_used.insert(sc);
        }
        if let Some((latin, from)) = confusable_latin(c) {
            suspicious_count += 1;
            findings.push(format!("#{} '{c}' (U+{:04X}, {from}) → '{latin}'", idx + 1, c as u32));
            skeleton.push(latin);
        } else {
            skeleton.push(c);
        }
    }

    let mixed = scripts_used.len() > 1;
    let mut lines = Vec::new();
    lines.push(format!("{}: {}", tr(en, "Zjištěná písma", "Scripts detected"), if scripts_used.is_empty() { "-".into() } else { scripts_used.iter().copied().collect::<Vec<_>>().join(", ") }));
    if mixed {
        lines.push(tr(en, "VAROVÁNÍ: Text míchá více písem (častý trik u podvodných domén).", "WARNING: Input mixes multiple scripts (common phishing trick)."));
    }
    if suspicious_count > 0 {
        lines.push(format!("{}: {skeleton}", tr(en, "Jak text vypadá v latince", "Latin lookalike skeleton")));
        lines.push(String::new());
        lines.push(format!("=== {} ({}) ===", tr(en, "Nalezené znaky", "Findings"), findings.len()));
        lines.extend(findings.into_iter().take(200));
    } else {
        lines.push(tr(en, "V zadaném textu nebyly nalezeny běžné zaměnitelné nebo neviditelné znaky.", "No common lookalike or invisible characters were found in this text."));
    }
    (lines.join("\n"), suspicious_count + usize::from(mixed))
}

pub fn analyze_url(raw: &str, en: bool) -> (String, usize) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (tr(en, "Zadej odkaz (URL).", "Enter a URL."), 0);
    }
    let mut findings: Vec<(&str, String)> = Vec::new();

    for c in trimmed.chars() {
        if let Some(kind) = is_invisible_or_bidi(c) {
            findings.push(("VYSOKÁ", format!("Neviditelný / řídicí znak U+{:04X} ({kind}).", c as u32)));
        }
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("javascript:") || lower.starts_with("vbscript:") {
        findings.push(("VYSOKÁ", tr(en, "Spustitelné schéma javascript:/vbscript:.", "Executable javascript:/vbscript: scheme.")));
    } else if lower.starts_with("data:") {
        findings.push(("STŘEDNÍ", tr(en, "Odkaz data: může nést vložený obsah.", "data: URL can embed arbitrary payload.")));
    } else if lower.starts_with("file:") {
        findings.push(("STŘEDNÍ", tr(en, "Odkaz file: směřuje na místní soubory.", "file: URL references local files.")));
    }

    let parse_target = if trimmed.contains("://") || lower.starts_with("javascript:") || lower.starts_with("data:") || lower.starts_with("file:") {
        trimmed.to_owned()
    } else {
        findings.push(("INFO", tr(en, "Chybí schéma (http/https) — pro rozbor přidáno https://.", "Missing scheme — parsed with https://.")));
        format!("https://{trimmed}")
    };

    let mut summary = String::new();
    match Url::parse(&parse_target) {
        Ok(u) => {
            if u.scheme() == "http" {
                findings.push(("NÍZKÁ", tr(en, "Nešifrované HTTP místo HTTPS.", "Unencrypted HTTP instead of HTTPS.")));
            }
            if !u.username().is_empty() || u.password().is_some() {
                findings.push(("VYSOKÁ", tr(en, "Odkaz obsahuje '@' (přihlašovací údaje v URL často skrývají skutečnou doménu).", "URL contains '@' (userinfo often disguises the real host).")));
            }
            if let Some(host) = u.host_str() {
                summary = format!("Schéma: {}\nHost: {host}\nCesta: {}", u.scheme(), u.path());
                if host.contains("xn--") {
                    findings.push(("STŘEDNÍ", tr(en, "Doména používá Punycode (xn--) — může jít o znaky z jiné abecedy.", "Domain uses Punycode (xn--) — check for lookalike characters.")));
                }
                if host.parse::<std::net::Ipv4Addr>().is_ok() || host.starts_with('[') {
                    findings.push(("STŘEDNÍ", tr(en, "Místo domény je použita přímá IP adresa.", "Direct IP address used instead of a domain name.")));
                }
                let labels: Vec<&str> = host.split('.').filter(|s| !s.is_empty()).collect();
                if labels.len() >= 5 {
                    findings.push(("NÍZKÁ", format!("{} ({})", tr(en, "Velmi mnoho subdomén", "Many subdomain levels"), labels.len())));
                }
                let sub_text = if labels.len() > 2 { labels[..labels.len() - 2].join(".") } else { String::new() };
                if ["login", "signin", "secure", "verify", "banka", "paypal", "google", "apple", "microsoft", "account"]
                    .iter()
                    .any(|kw| sub_text.to_ascii_lowercase().contains(kw))
                {
                    findings.push(("STŘEDNÍ", tr(en, "Subdoména obsahuje slovo typu login/banka/secure — zkontroluj skutečnou hlavní doménu.", "Subdomain contains sensitive keyword (login/secure/brand) — verify the real registrable domain.")));
                }
                if [".zip", ".mov", ".tk", ".ml", ".ga", ".cf", ".gq", ".top", ".xyz", ".click", ".ru", ".su"]
                    .iter()
                    .any(|tld| host.to_ascii_lowercase().ends_with(tld))
                {
                    findings.push(("INFO", tr(en, "Koncovka domény se častěji objevuje u podezřelých odkazů (není to ale důkaz).", "TLD is commonly abused in phishing (not proof by itself).")));
                }
                let (_, hg) = analyze_homoglyphs(host, en);
                if hg > 0 {
                    findings.push(("VYSOKÁ", tr(en, "Hostitel obsahuje zaměnitelné znaky nebo smíšená písma.", "Host contains lookalike characters or mixed scripts.")));
                }
            }
            if let Some(port) = u.port()
                && !matches!(port, 80 | 443)
            {
                findings.push(("NÍZKÁ", format!("{} {port}", tr(en, "Neobvyklý port:", "Uncommon port:"))));
            }
            if trimmed.contains('%') && host_has_percent(trimmed) {
                findings.push(("VYSOKÁ", tr(en, "Část s doménou obsahuje % kódování.", "Host portion contains percent-encoding.")));
            }
            if u.query().is_some_and(|q| q.len() > 200) {
                findings.push(("INFO", tr(en, "Velmi dlouhý query řetězec (může jít o tracking nebo přesměrování).", "Very long query string (may contain tracking or redirect target).")));
            }
            if let Some(q) = u.query()
                && ["redirect=", "url=", "next=", "goto=", "return="].iter().any(|k| q.to_ascii_lowercase().contains(k))
            {
                findings.push(("INFO", tr(en, "Query obsahuje parametr pro přesměrování.", "Query string contains a redirect parameter.")));
            }
        }
        Err(e) => {
            findings.push(("VYSOKÁ", format!("{}: {e}", tr(en, "Odkaz nelze správně rozebrat", "URL failed to parse"))));
        }
    }

    let mut out = Vec::new();
    if !summary.is_empty() {
        out.push(summary);
        out.push(String::new());
    }
    if findings.is_empty() {
        out.push(tr(en, "V zápisu odkazu nebyly nalezeny žádné zjevné varovné znaky.", "No obvious structural warning signs were found in the URL text."));
    } else {
        out.push(format!("=== {} ({}) ===", tr(en, "Varovné znaky", "Warning signs"), findings.len()));
        for (sev, msg) in &findings {
            out.push(format!("[{sev}] {msg}"));
        }
    }
    out.push(String::new());
    out.push(safety_disclaimer(en));
    (out.join("\n"), findings.len())
}

fn host_has_percent(raw: &str) -> bool {
    let after_scheme = raw.split_once("://").map_or(raw, |(_, rest)| rest);
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    authority.contains('%')
}

pub fn parse_email_headers(raw: &str) -> Vec<(String, String)> {
    let cleaned = raw.strip_prefix('\u{FEFF}').unwrap_or(raw);
    let mut headers: Vec<(String, String)> = Vec::new();
    for (idx, line) in cleaned.lines().enumerate() {
        if line.trim().is_empty() {
            if !headers.is_empty() { break; }
            continue;
        }
        if idx == 0 && line.starts_with("From ") {
            continue;
        }
        if line.starts_with([' ', '\t']) {
            if let Some(last) = headers.last_mut() {
                last.1.push(' ');
                last.1.push_str(line.trim());
            }
            continue;
        }
        if let Some((name, val)) = line.split_once(':') {
            let n = name.trim();
            if !n.is_empty() && n.bytes().all(|b| (33..=126).contains(&b) && b != b':') {
                headers.push((n.to_owned(), val.trim().to_owned()));
            }
        }
    }
    headers
}

pub fn analyze_email_headers(raw: &str, en: bool) -> String {
    let headers = parse_email_headers(raw);
    if headers.is_empty() {
        return tr(en, "Nebyly rozpoznány žádné e-mailové hlavičky (vlož text typu From:, Authentication-Results:…).", "No email headers found (paste raw headers).");
    }
    let get_all = |key: &str| -> Vec<&str> {
        headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str()).collect()
    };
    let mut out = Vec::new();
    out.push(format!("{}: {}", tr(en, "Počet hlaviček", "Header count"), headers.len()));
    for field in ["From", "Reply-To", "Return-Path", "To", "Subject", "Date", "Message-ID"] {
        for v in get_all(field) {
            out.push(format!("{field}: {v}"));
        }
    }

    // Warn on From vs Reply-To / Return-Path domain mismatch
    let domain_of = |s: &str| -> Option<String> {
        let after_at = s.rsplit_once('@')?.1;
        let dom: String = after_at.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-').collect();
        if dom.is_empty() { None } else { Some(dom.to_ascii_lowercase()) }
    };
    let from_dom = get_all("From").first().and_then(|v| domain_of(v));
    let reply_dom = get_all("Reply-To").first().and_then(|v| domain_of(v));
    if let (Some(fd), Some(rd)) = (&from_dom, &reply_dom) && fd != rd {
        out.push(format!("[VAROVÁNÍ] From ({fd}) ≠ Reply-To ({rd})"));
    }

    out.push(String::new());
    out.push("=== SPF / DKIM / DMARC (jak jsou zapsány v hlavičkách) ===".to_owned());
    let auth_results = get_all("Authentication-Results");
    let received_spf = get_all("Received-SPF");
    if auth_results.is_empty() && received_spf.is_empty() {
        out.push(tr(en, "Chybí hlavičky Authentication-Results i Received-SPF.", "No Authentication-Results or Received-SPF headers found."));
    } else {
        for s in received_spf {
            out.push(format!("Received-SPF: {s}"));
        }
        for ar in auth_results {
            out.push(format!("Authentication-Results: {ar}"));
            let low = ar.to_ascii_lowercase();
            for mech in ["spf=", "dkim=", "dmarc="] {
                if let Some(pos) = low.find(mech) {
                    let val: String = low[pos + mech.len()..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
                    let label = mech.trim_end_matches('=').to_ascii_uppercase();
                    out.push(format!("  → {label}: {val}"));
                }
            }
        }
    }
    let hops = get_all("Received").len();
    out.push(format!("\n{}: {hops}", tr(en, "Počet průchodů (Received)", "Received hops")));
    out.push(safety_disclaimer(en));
    out.join("\n")
}

pub fn analyze_security_headers(raw: &str, en: bool) -> String {
    let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with("HTTP/") { continue; }
        if let Some((k, v)) = t.split_once(':') {
            map.entry(k.trim().to_ascii_lowercase()).or_default().push(v.trim().to_owned());
        }
    }
    let checks: [(&str, &str, &str); 7] = [
        ("strict-transport-security", "HSTS", "Strict-Transport-Security: max-age=31536000; includeSubDomains"),
        ("content-security-policy", "CSP", "Content-Security-Policy: default-src 'self'"),
        ("x-content-type-options", "X-Content-Type-Options", "X-Content-Type-Options: nosniff"),
        ("x-frame-options", "X-Frame-Options", "X-Frame-Options: DENY"),
        ("referrer-policy", "Referrer-Policy", "Referrer-Policy: strict-origin-when-cross-origin"),
        ("permissions-policy", "Permissions-Policy", "Permissions-Policy: camera=(), microphone=(), geolocation=()"),
        ("cross-origin-opener-policy", "COOP", "Cross-Origin-Opener-Policy: same-origin"),
    ];
    let mut out = Vec::new();
    let mut present = 0usize;
    for (key, label, fix) in checks {
        if let Some(vals) = map.get(key) {
            present += 1;
            let joined = vals.join("; ");
            let mut note = "OK";
            if key == "content-security-policy" && (joined.contains("'unsafe-inline'") || joined.contains("'unsafe-eval'")) {
                note = "VAROVÁNÍ (obsahuje unsafe-inline/unsafe-eval)";
            } else if key == "x-content-type-options" && !joined.eq_ignore_ascii_case("nosniff") {
                note = "VAROVÁNÍ (očekáváno nosniff)";
            }
            out.push(format!("[{note}] {label}: {joined}"));
        } else {
            out.push(format!("[CHYBÍ] {label} → návrh: {fix}"));
        }
    }
    for leaky in ["server", "x-powered-by", "x-aspnet-version"] {
        if let Some(vals) = map.get(leaky) {
            out.push(format!("[INFO] Hlavička {leaky} prozrazuje technologii: {}", vals.join(", ")));
        }
    }
    out.push(format!("\n{}: {present}/{}", tr(en, "Nastaveno doporučených hlaviček", "Recommended headers present"), checks.len()));
    out.push(safety_disclaimer(en));
    out.join("\n")
}

pub fn build_csp(plan: &Plan) -> String {
    let mut parts = Vec::new();
    let push_dir = |parts: &mut Vec<String>, name: &str, val: &str| {
        let cleaned: Vec<&str> = val
            .split_whitespace()
            .filter(|t| !t.contains([';', '\r', '\n']))
            .collect();
        if !cleaned.is_empty() {
            parts.push(format!("{name} {}", cleaned.join(" ")));
        }
    };
    push_dir(&mut parts, "default-src", &plan.csp_default_src);
    push_dir(&mut parts, "script-src", &plan.csp_script_src);
    push_dir(&mut parts, "style-src", &plan.csp_style_src);
    push_dir(&mut parts, "img-src", &plan.csp_img_src);
    push_dir(&mut parts, "connect-src", &plan.csp_connect_src);
    push_dir(&mut parts, "font-src", &plan.csp_font_src);
    push_dir(&mut parts, "frame-ancestors", &plan.csp_frame_ancestors);
    if plan.csp_upgrade_insecure {
        parts.push("upgrade-insecure-requests".into());
    }
    let header_name = if plan.csp_report_only {
        "Content-Security-Policy-Report-Only"
    } else {
        "Content-Security-Policy"
    };
    format!("{header_name}: {}", parts.join("; "))
}

pub fn run(plan: &Plan, en: bool) -> Result<Out, String> {
    match plan.action {
        Action::UrlAnalyze => {
            let (text, count) = analyze_url(&plan.input, en);
            Ok(Out {
                text,
                note: format!("{count} {}", tr(en, "nálezů", "findings")),
                warning: Some(safety_disclaimer(en)),
                ..Default::default()
            })
        }
        Action::HomoglyphCheck => {
            let (text, count) = analyze_homoglyphs(&plan.input, en);
            Ok(Out {
                text,
                note: format!("{count} {}", tr(en, "podezřelých znaků", "suspicious chars")),
                warning: Some(safety_disclaimer(en)),
                ..Default::default()
            })
        }
        Action::EmailHeaders => Ok(Out {
            text: analyze_email_headers(&plan.input, en),
            note: tr(en, "Hlavičky rozebrány", "Headers analyzed"),
            warning: Some(safety_disclaimer(en)),
            ..Default::default()
        }),
        Action::SecurityHeaders => Ok(Out {
            text: analyze_security_headers(&plan.input, en),
            note: tr(en, "Hlavičky vyhodnoceny", "Headers evaluated"),
            warning: Some(safety_disclaimer(en)),
            ..Default::default()
        }),
        Action::CspBuild => {
            let header = build_csp(plan);
            let mut warn = safety_disclaimer(en);
            if header.contains("'unsafe-inline'") || header.contains("'unsafe-eval'") {
                warn = format!("{}\n{warn}", tr(en, "Pozor: 'unsafe-inline'/'unsafe-eval' výrazně oslabuje CSP.", "Note: 'unsafe-inline'/'unsafe-eval' weakens CSP significantly."));
            }
            Ok(Out {
                text: header,
                note: tr(en, "CSP sestaveno", "CSP built"),
                warning: Some(warn),
                ..Default::default()
            })
        }
        _ => Err(tr(en, "Neznámá webová akce.", "Unknown web security action.")),
    }
}
