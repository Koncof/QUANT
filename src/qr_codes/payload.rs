//! Builders and human-readable classifier for structured QR code payloads
//! (text, URL, Wi-Fi, vCard, e-mail, phone, SMS, geo location, calendar event).
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Plan, QrKind, WifiAuth, tr};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};

fn escape_wifi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | ';' | ',' | ':' | '"') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn split_escaped(input: &str, sep: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut chars = input.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(next) = chars.next() {
                cur.push(next);
            }
        } else if c == sep {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    parts.push(cur);
    parts
}

fn encode_query(s: &str) -> String {
    utf8_percent_encode(s, NON_ALPHANUMERIC).to_string()
}

/// Builds the raw string encoded into the QR code from the current `Plan`.
pub fn build_payload(plan: &Plan, en: bool) -> Result<String, String> {
    match plan.qr_kind {
        QrKind::Text => {
            if plan.text.is_empty() {
                return Err(tr(en, "Zadej text pro QR kód.", "Enter text for the QR code."));
            }
            Ok(plan.text.clone())
        }
        QrKind::Url => {
            let raw = plan.text.trim();
            if raw.is_empty() {
                return Err(tr(en, "Zadej odkaz (URL).", "Enter a URL."));
            }
            let normalized = if raw.contains("://") { raw.to_owned() } else { format!("https://{raw}") };
            Ok(normalized)
        }
        QrKind::Wifi => {
            let ssid = plan.wifi_ssid.trim();
            if ssid.is_empty() {
                return Err(tr(en, "Zadej název Wi-Fi sítě (SSID).", "Enter the Wi-Fi network name (SSID)."));
            }
            let auth = match plan.wifi_auth {
                WifiAuth::Wpa => "WPA",
                WifiAuth::Wep => "WEP",
                WifiAuth::NoPass => "nopass",
            };
            let pass = if plan.wifi_auth == WifiAuth::NoPass {
                String::new()
            } else {
                format!("P:{};", escape_wifi(&plan.wifi_password))
            };
            let hidden = if plan.wifi_hidden { "H:true;" } else { "" };
            Ok(format!("WIFI:T:{auth};S:{};{pass}{hidden};", escape_wifi(ssid)))
        }
        QrKind::VCard => {
            if plan.vc_name.trim().is_empty() && plan.vc_email.trim().is_empty() && plan.vc_phone.trim().is_empty() {
                return Err(tr(en, "Vyplň aspoň jméno, telefon nebo e-mail kontaktu.", "Enter at least a name, phone or e-mail."));
            }
            let mut lines = vec!["BEGIN:VCARD".to_owned(), "VERSION:3.0".to_owned()];
            let name = plan.vc_name.trim();
            if !name.is_empty() {
                lines.push(format!("FN:{}", crate::file_tools::contacts::escape_text(name)));
                let (first, last) = name.split_once(' ').unwrap_or((name, ""));
                lines.push(format!(
                    "N:{};{};;;",
                    crate::file_tools::contacts::escape_text(last),
                    crate::file_tools::contacts::escape_text(first)
                ));
            }
            if !plan.vc_org.trim().is_empty() {
                lines.push(format!("ORG:{}", crate::file_tools::contacts::escape_text(plan.vc_org.trim())));
            }
            if !plan.vc_phone.trim().is_empty() {
                lines.push(format!("TEL;TYPE=CELL:{}", plan.vc_phone.trim()));
            }
            if !plan.vc_email.trim().is_empty() {
                lines.push(format!("EMAIL:{}", plan.vc_email.trim()));
            }
            if !plan.vc_url.trim().is_empty() {
                lines.push(format!("URL:{}", plan.vc_url.trim()));
            }
            lines.push("END:VCARD".to_owned());
            Ok(lines.join("\r\n"))
        }
        QrKind::Email => {
            let addr = plan.text.trim();
            if addr.is_empty() {
                return Err(tr(en, "Zadej e-mailovou adresu.", "Enter an e-mail address."));
            }
            let mut params = Vec::new();
            if !plan.subject.trim().is_empty() {
                params.push(format!("subject={}", encode_query(plan.subject.trim())));
            }
            if !plan.body.trim().is_empty() {
                params.push(format!("body={}", encode_query(plan.body.trim())));
            }
            if params.is_empty() {
                Ok(format!("mailto:{addr}"))
            } else {
                Ok(format!("mailto:{addr}?{}", params.join("&")))
            }
        }
        QrKind::Phone => {
            let tel = plan.text.trim();
            if tel.is_empty() {
                return Err(tr(en, "Zadej telefonní číslo.", "Enter a phone number."));
            }
            Ok(format!("tel:{}", tel.replace(' ', "")))
        }
        QrKind::Sms => {
            let tel = plan.text.trim();
            if tel.is_empty() {
                return Err(tr(en, "Zadej telefonní číslo pro SMS.", "Enter a phone number for SMS."));
            }
            Ok(format!("SMSTO:{}:{}", tel.replace(' ', ""), plan.body.trim()))
        }
        QrKind::Geo => {
            let lat = crate::file_tools::parse_number(&plan.latitude)
                .filter(|v| (-90.0..=90.0).contains(v))
                .ok_or_else(|| tr(en, "Zeměpisná šířka musí být mezi -90 a 90.", "Latitude must be between -90 and 90."))?;
            let lon = crate::file_tools::parse_number(&plan.longitude)
                .filter(|v| (-180.0..=180.0).contains(v))
                .ok_or_else(|| tr(en, "Zeměpisná délka musí být mezi -180 a 180.", "Longitude must be between -180 and 180."))?;
            Ok(format!("geo:{lat:.6},{lon:.6}"))
        }
        QrKind::Event => {
            if plan.ev_title.trim().is_empty() {
                return Err(tr(en, "Zadej název události.", "Enter an event title."));
            }
            let mut lines = vec![
                "BEGIN:VEVENT".to_owned(),
                format!("SUMMARY:{}", crate::file_tools::contacts::escape_text(plan.ev_title.trim())),
            ];
            if !plan.ev_start.trim().is_empty() {
                lines.push(format!("DTSTART:{}", plan.ev_start.trim()));
            }
            if !plan.ev_end.trim().is_empty() {
                lines.push(format!("DTEND:{}", plan.ev_end.trim()));
            }
            if !plan.ev_location.trim().is_empty() {
                lines.push(format!("LOCATION:{}", crate::file_tools::contacts::escape_text(plan.ev_location.trim())));
            }
            if !plan.body.trim().is_empty() {
                lines.push(format!("DESCRIPTION:{}", crate::file_tools::contacts::escape_text(plan.body.trim())));
            }
            lines.push("END:VEVENT".to_owned());
            Ok(lines.join("\r\n"))
        }
    }
}

/// Returns a short structured description of a decoded QR payload.
pub fn describe_payload(raw: &str, en: bool) -> String {
    let trimmed = raw.trim();
    let upper = trimmed.to_ascii_uppercase();
    if upper.starts_with("WIFI:") {
        let body = &trimmed[5..];
        let mut ssid = String::new();
        let mut auth = String::new();
        let mut pass = String::new();
        let mut hidden = false;
        for part in split_escaped(body, ';') {
            if let Some((k, v)) = part.split_once(':') {
                match k.to_ascii_uppercase().as_str() {
                    "S" => ssid = v.to_owned(),
                    "T" => auth = v.to_owned(),
                    "P" => pass = v.to_owned(),
                    "H" => hidden = v.eq_ignore_ascii_case("true"),
                    _ => {}
                }
            }
        }
        let mut info = vec![format!("{} [Wi-Fi]", tr(en, "Typ", "Type")), format!("SSID: {ssid}")];
        if !auth.is_empty() {
            info.push(format!("{}: {auth}", tr(en, "Zabezpečení", "Security")));
        }
        if !auth.eq_ignore_ascii_case("nopass") && !pass.is_empty() {
            info.push(format!("{}: {pass}", tr(en, "Heslo", "Password")));
        }
        if hidden {
            info.push(tr(en, "Skrytá síť: ano", "Hidden network: yes"));
        }
        return info.join("\n");
    }
    if upper.starts_with("BEGIN:VCARD") {
        let contacts = crate::file_tools::contacts::parse_vcards(trimmed);
        if let Some(c) = contacts.first() {
            return format!(
                "{} [vCard]\n{}: {}\nEmail: {}\nTel: {}",
                tr(en, "Typ", "Type"),
                tr(en, "Jméno", "Name"),
                c.full_name,
                c.emails.first().map(|e| e.1.as_str()).unwrap_or(""),
                c.phones.first().map(|p| p.1.as_str()).unwrap_or(""),
            );
        }
    }
    if upper.starts_with("BEGIN:VEVENT") {
        return format!("{} [iCalendar VEVENT]\n{trimmed}", tr(en, "Typ", "Type"));
    }
    if upper.starts_with("GEO:") {
        return format!("{} [Geo]\n{}", tr(en, "Typ", "Type"), &trimmed[4..]);
    }
    if upper.starts_with("MAILTO:") {
        return format!("{} [E-mail]\n{trimmed}", tr(en, "Typ", "Type"));
    }
    if upper.starts_with("TEL:") {
        return format!("{} [{}]\n{}", tr(en, "Typ", "Type"), tr(en, "Telefon", "Phone"), &trimmed[4..]);
    }
    if upper.starts_with("SMSTO:") || upper.starts_with("SMS:") {
        return format!("{} [SMS]\n{trimmed}", tr(en, "Typ", "Type"));
    }
    if upper.starts_with("HTTP://") || upper.starts_with("HTTPS://") {
        return format!("{} [URL]\n{trimmed}", tr(en, "Typ", "Type"));
    }
    trimmed.to_owned()
}
