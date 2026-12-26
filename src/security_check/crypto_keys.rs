//! Password hashing & verification (bcrypt, Argon2id), PEM↔DER conversion,
//! JWK↔PEM conversion (RSA, Ed25519 OKP, EC P-256 via minimal strict DER),
//! and X.509 CSR decoding (with signature verification) and generation.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Action, DerPemLabel, Out, Plan, check_cancel, save_bytes, tr};
use argon2::{
    Argon2, Params, Version,
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString, rand_core::OsRng},
};
use base64::{Engine as _, engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD}};
use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair, SanType};
use serde_json::{Value, json};
use std::{net::IpAddr, path::Path, sync::atomic::AtomicBool};
use x509_parser::{certification_request::X509CertificationRequest, prelude::FromDer};

const OID_RSA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x01];
const OID_ED25519: &[u8] = &[0x2B, 0x65, 0x70];
const OID_EC_PUB: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01];
const OID_P256: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x03, 0x01, 0x07];

// ---- Minimal strict ASN.1 DER helpers ----

fn der_len(len: usize) -> Vec<u8> {
    if len < 0x80 {
        vec![len as u8]
    } else if len <= 0xFF {
        vec![0x81, len as u8]
    } else if len <= 0xFFFF {
        let b = (len as u16).to_be_bytes();
        vec![0x82, b[0], b[1]]
    } else {
        let b = (len as u32).to_be_bytes();
        vec![0x84, b[0], b[1], b[2], b[3]]
    }
}

fn der_tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 + 5 + body.len());
    out.push(tag);
    out.extend(der_len(body.len()));
    out.extend_from_slice(body);
    out
}

fn der_int(unsigned_be: &[u8]) -> Vec<u8> {
    let trimmed = {
        let mut i = 0;
        while i + 1 < unsigned_be.len() && unsigned_be[i] == 0 {
            i += 1;
        }
        &unsigned_be[i..]
    };
    let mut body = Vec::with_capacity(trimmed.len() + 1);
    if trimmed.first().is_some_and(|b| b & 0x80 != 0) {
        body.push(0);
    }
    body.extend_from_slice(trimmed);
    der_tlv(0x02, &body)
}

fn der_seq(parts: &[Vec<u8>]) -> Vec<u8> {
    let body: Vec<u8> = parts.iter().flat_map(|p| p.iter().copied()).collect();
    der_tlv(0x30, &body)
}

fn der_bit_string(bytes: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(bytes.len() + 1);
    body.push(0); // unused bits
    body.extend_from_slice(bytes);
    der_tlv(0x03, &body)
}

fn read_tlv(data: &[u8], offset: usize) -> Result<(u8, &[u8], usize), String> {
    let &tag = data.get(offset).ok_or_else(|| crate::form::tell("Neúplná struktura DER.", "The DER data are damaged.").to_owned())?;
    let &first_len = data.get(offset + 1).ok_or_else(|| crate::form::tell("Neúplná délka DER.", "The DER data are damaged.").to_owned())?;
    let (len, hdr_end) = if first_len < 0x80 {
        (first_len as usize, offset + 2)
    } else {
        let num_bytes = (first_len & 0x7F) as usize;
        if num_bytes == 0 || num_bytes > 4 {
            return Err("Nepodporovaná nebo neplatná délka DER.".into());
        }
        let mut l = 0usize;
        for i in 0..num_bytes {
            let b = *data.get(offset + 2 + i).ok_or_else(|| crate::form::tell("Neúplná délka DER.", "The DER data are damaged.").to_owned())?;
            l = (l << 8) | usize::from(b);
        }
        (l, offset + 2 + num_bytes)
    };
    let end = hdr_end.checked_add(len).ok_or_else(|| crate::form::tell("Přetečení délky DER.", "The DER data are damaged.").to_owned())?;
    let body = data.get(hdr_end..end).ok_or_else(|| crate::form::tell("Délka DER překračuje konec souboru.", "The DER data are damaged.").to_owned())?;
    Ok((tag, body, end))
}

fn read_body_items(body: &[u8]) -> Result<Vec<(u8, &[u8])>, String> {
    let mut items = Vec::new();
    let mut off = 0usize;
    while off < body.len() {
        let (t, b, next) = read_tlv(body, off)?;
        items.push((t, b));
        off = next;
    }
    Ok(items)
}

fn read_seq_items(data: &[u8]) -> Result<Vec<(u8, &[u8])>, String> {
    let (tag, body, _) = read_tlv(data, 0)?;
    if tag != 0x30 {
        return Err("Očekávána ASN.1 SEQUENCE (0x30).".into());
    }
    read_body_items(body)
}

fn strip_int_sign(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(&[0]).unwrap_or(bytes)
}

// ---- PEM / DER helpers ----

pub fn parse_pem_blocks(input: &str) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut label: Option<String> = None;
    let mut b64 = String::new();
    for line in input.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("-----BEGIN ").and_then(|s| s.strip_suffix("-----")) {
            label = Some(rest.trim().to_owned());
            b64.clear();
        } else if t.starts_with("-----END ") && let Some(lbl) = label.take() {
            if let Ok(der) = STANDARD.decode(&b64) {
                out.push((lbl, der));
            }
            b64.clear();
            if out.len() >= 50 {
                break;
            }
        } else if label.is_some() && !t.is_empty() && !t.contains(':') {
            b64.push_str(t);
        }
    }
    out
}

pub fn encode_pem(label: &str, der: &[u8]) -> String {
    let b64 = STANDARD.encode(der);
    let mut out = format!("-----BEGIN {label}-----\n");
    for chunk in b64.as_bytes().chunks(64) {
        if let Ok(s) = std::str::from_utf8(chunk) {
            out.push_str(s);
            out.push('\n');
        }
    }
    out.push_str(&format!("-----END {label}-----\n"));
    out
}

fn guess_der_label(der: &[u8]) -> &'static str {
    if let Ok(items) = read_seq_items(der) {
        if items.len() == 3 && items[0].0 == 0x30 && items[1].0 == 0x30 && items[2].0 == 0x03 {
            if let Ok(inner) = read_body_items(items[0].1)
                && inner.first().is_some_and(|(t, v)| *t == 0x02 && *v == [0])
                && inner.len() == 4
            {
                return "CERTIFICATE REQUEST";
            }
            return "CERTIFICATE";
        }
        if items.len() == 2 && items[0].0 == 0x30 && items[1].0 == 0x03 {
            return "PUBLIC KEY";
        }
        if items.len() >= 3 && items[0].0 == 0x02 && items[1].0 == 0x30 && items[2].0 == 0x04 {
            return "PRIVATE KEY";
        }
        if items.len() >= 9 && items.iter().all(|(t, _)| *t == 0x02) {
            return "RSA PRIVATE KEY";
        }
    }
    "CERTIFICATE"
}

fn b64u_decode(v: &Value, key: &str) -> Result<Vec<u8>, String> {
    let s = v.get(key).and_then(Value::as_str).ok_or_else(|| format!("V JWK chybí pole '{key}'."))?;
    URL_SAFE_NO_PAD.decode(s.trim()).map_err(|_| format!("Pole '{key}' v JWK není platné Base64URL."))
}

pub fn jwk_to_pem(raw: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(raw.trim()).map_err(|_| "Neplatný JSON (JWK).".to_owned())?;
    let kty = v.get("kty").and_then(Value::as_str).ok_or_else(|| "Chybí pole 'kty' v JWK.".to_owned())?;
    match kty {
        "OKP" => {
            let crv = v.get("crv").and_then(Value::as_str).unwrap_or("");
            if crv != "Ed25519" {
                return Err(format!("Nepodporovaná křivka OKP '{crv}' (podporována je Ed25519)."));
            }
            let alg = der_seq(&[der_tlv(0x06, OID_ED25519)]);
            if v.get("d").is_some() {
                let d = b64u_decode(&v, "d")?;
                let inner = der_tlv(0x04, &d);
                let pkcs8 = der_seq(&[der_int(&[0]), alg, der_tlv(0x04, &inner)]);
                Ok(encode_pem("PRIVATE KEY", &pkcs8))
            } else {
                let x = b64u_decode(&v, "x")?;
                let spki = der_seq(&[alg, der_bit_string(&x)]);
                Ok(encode_pem("PUBLIC KEY", &spki))
            }
        }
        "EC" => {
            let crv = v.get("crv").and_then(Value::as_str).unwrap_or("");
            if crv != "P-256" {
                return Err(format!("Nepodporovaná křivka EC '{crv}' (podporována je P-256)."));
            }
            let alg = der_seq(&[der_tlv(0x06, OID_EC_PUB), der_tlv(0x06, OID_P256)]);
            if v.get("d").is_some() {
                let d = b64u_decode(&v, "d")?;
                let mut ec_parts = vec![der_int(&[1]), der_tlv(0x04, &d)];
                if v.get("x").is_some() && v.get("y").is_some() {
                    let x = b64u_decode(&v, "x")?;
                    let y = b64u_decode(&v, "y")?;
                    let mut pt = vec![0x04];
                    pt.extend(x);
                    pt.extend(y);
                    ec_parts.push(der_tlv(0xA1, &der_bit_string(&pt)));
                }
                let ec_priv = der_seq(&ec_parts);
                let pkcs8 = der_seq(&[der_int(&[0]), alg, der_tlv(0x04, &ec_priv)]);
                Ok(encode_pem("PRIVATE KEY", &pkcs8))
            } else {
                let x = b64u_decode(&v, "x")?;
                let y = b64u_decode(&v, "y")?;
                let mut pt = vec![0x04];
                pt.extend(x);
                pt.extend(y);
                let spki = der_seq(&[alg, der_bit_string(&pt)]);
                Ok(encode_pem("PUBLIC KEY", &spki))
            }
        }
        "RSA" => {
            let n = b64u_decode(&v, "n")?;
            let e = b64u_decode(&v, "e")?;
            let alg = der_seq(&[der_tlv(0x06, OID_RSA), der_tlv(0x05, &[])]);
            if v.get("d").is_some() {
                let d = b64u_decode(&v, "d")?;
                let p = b64u_decode(&v, "p")?;
                let q = b64u_decode(&v, "q")?;
                let dp = b64u_decode(&v, "dp")?;
                let dq = b64u_decode(&v, "dq")?;
                let qi = b64u_decode(&v, "qi")?;
                let rsa_priv = der_seq(&[
                    der_int(&[0]),
                    der_int(&n),
                    der_int(&e),
                    der_int(&d),
                    der_int(&p),
                    der_int(&q),
                    der_int(&dp),
                    der_int(&dq),
                    der_int(&qi),
                ]);
                let pkcs8 = der_seq(&[der_int(&[0]), alg, der_tlv(0x04, &rsa_priv)]);
                Ok(encode_pem("PRIVATE KEY", &pkcs8))
            } else {
                let rsa_pub = der_seq(&[der_int(&n), der_int(&e)]);
                let spki = der_seq(&[alg, der_bit_string(&rsa_pub)]);
                Ok(encode_pem("PUBLIC KEY", &spki))
            }
        }
        other => Err(format!("Nepodporovaný typ klíče JWK '{other}'.")),
    }
}

pub fn pem_to_jwk(raw: &str) -> Result<String, String> {
    let blocks = parse_pem_blocks(raw);
    let (label, der) = blocks.into_iter().next().ok_or_else(|| crate::form::tell("Nebyl nalezen žádný PEM blok.", "No PEM block was found.").to_owned())?;
    let items = read_seq_items(&der)?;

    let out = match label.as_str() {
        "PUBLIC KEY" if items.len() == 2 && items[0].0 == 0x30 && items[1].0 == 0x03 => {
            let alg_items = read_body_items(items[0].1)?;
            let oid = alg_items.first().map(|(_, b)| *b).unwrap_or(&[]);
            let bit_body = items[1].1.get(1..).unwrap_or(&[]);
            if oid == OID_ED25519 {
                json!({ "kty": "OKP", "crv": "Ed25519", "x": URL_SAFE_NO_PAD.encode(bit_body) })
            } else if oid == OID_EC_PUB && bit_body.len() == 65 && bit_body[0] == 0x04 {
                json!({
                    "kty": "EC",
                    "crv": "P-256",
                    "x": URL_SAFE_NO_PAD.encode(&bit_body[1..33]),
                    "y": URL_SAFE_NO_PAD.encode(&bit_body[33..65]),
                })
            } else if oid == OID_RSA {
                let rsa_items = read_seq_items(bit_body)?;
                if rsa_items.len() < 2 {
                    return Err("Neplatná struktura RSA PUBLIC KEY.".into());
                }
                json!({
                    "kty": "RSA",
                    "n": URL_SAFE_NO_PAD.encode(strip_int_sign(rsa_items[0].1)),
                    "e": URL_SAFE_NO_PAD.encode(strip_int_sign(rsa_items[1].1)),
                })
            } else {
                return Err("Nepodporovaný algoritmus veřejného klíče.".into());
            }
        }
        "PRIVATE KEY" if items.len() >= 3 && items[1].0 == 0x30 && items[2].0 == 0x04 => {
            let alg_items = read_body_items(items[1].1)?;
            let oid = alg_items.first().map(|(_, b)| *b).unwrap_or(&[]);
            let inner = items[2].1;
            if oid == OID_ED25519 {
                let (t, d, _) = read_tlv(inner, 0)?;
                if t != 0x04 { return Err("Neplatný Ed25519 soukromý klíč.".into()); }
                json!({ "kty": "OKP", "crv": "Ed25519", "d": URL_SAFE_NO_PAD.encode(d) })
            } else if oid == OID_EC_PUB {
                let ec = read_seq_items(inner)?;
                if ec.len() < 2 { return Err("Neplatný EC soukromý klíč.".into()); }
                let mut obj = json!({
                    "kty": "EC",
                    "crv": "P-256",
                    "d": URL_SAFE_NO_PAD.encode(ec[1].1),
                });
                if let Some((_, pub_wrap)) = ec.iter().find(|(t, _)| *t == 0xA1)
                    && let Ok((0x03, bs, _)) = read_tlv(pub_wrap, 0)
                    && bs.len() == 66
                    && bs[1] == 0x04
                {
                    obj["x"] = json!(URL_SAFE_NO_PAD.encode(&bs[2..34]));
                    obj["y"] = json!(URL_SAFE_NO_PAD.encode(&bs[34..66]));
                }
                obj
            } else if oid == OID_RSA {
                let r = read_seq_items(inner)?;
                if r.len() < 9 { return Err("Neplatný RSA PKCS#8 klíč.".into()); }
                json!({
                    "kty": "RSA",
                    "n": URL_SAFE_NO_PAD.encode(strip_int_sign(r[1].1)),
                    "e": URL_SAFE_NO_PAD.encode(strip_int_sign(r[2].1)),
                    "d": URL_SAFE_NO_PAD.encode(strip_int_sign(r[3].1)),
                    "p": URL_SAFE_NO_PAD.encode(strip_int_sign(r[4].1)),
                    "q": URL_SAFE_NO_PAD.encode(strip_int_sign(r[5].1)),
                    "dp": URL_SAFE_NO_PAD.encode(strip_int_sign(r[6].1)),
                    "dq": URL_SAFE_NO_PAD.encode(strip_int_sign(r[7].1)),
                    "qi": URL_SAFE_NO_PAD.encode(strip_int_sign(r[8].1)),
                })
            } else {
                return Err("Nepodporovaný algoritmus soukromého klíče.".into());
            }
        }
        "RSA PRIVATE KEY" if items.len() >= 9 => json!({
            "kty": "RSA",
            "n": URL_SAFE_NO_PAD.encode(strip_int_sign(items[1].1)),
            "e": URL_SAFE_NO_PAD.encode(strip_int_sign(items[2].1)),
            "d": URL_SAFE_NO_PAD.encode(strip_int_sign(items[3].1)),
            "p": URL_SAFE_NO_PAD.encode(strip_int_sign(items[4].1)),
            "q": URL_SAFE_NO_PAD.encode(strip_int_sign(items[5].1)),
            "dp": URL_SAFE_NO_PAD.encode(strip_int_sign(items[6].1)),
            "dq": URL_SAFE_NO_PAD.encode(strip_int_sign(items[7].1)),
            "qi": URL_SAFE_NO_PAD.encode(strip_int_sign(items[8].1)),
        }),
        _ => return Err(format!("Nepodporovaný PEM typ '{label}' (podporovány: PUBLIC KEY, PRIVATE KEY, RSA PRIVATE KEY).")),
    };
    serde_json::to_string_pretty(&out).map_err(|e| e.to_string())
}

pub fn decode_csr(raw: &str, en: bool) -> Result<String, String> {
    let der = if raw.contains("-----BEGIN ") {
        let blocks = parse_pem_blocks(raw);
        blocks.into_iter().next().ok_or_else(|| tr(en, "Neplatný PEM blok CSR.", "Invalid PEM CSR block."))?.1
    } else {
        STANDARD.decode(raw.lines().map(str::trim).collect::<String>())
            .map_err(|_| tr(en, "Vstup není PEM ani Base64 DER CSR.", "Input is neither PEM nor Base64 DER CSR."))?
    };
    let (_, csr) = X509CertificationRequest::from_der(&der)
        .map_err(|_| tr(en, "Soubor není platná žádost CSR (PKCS#10).", "Not a valid PKCS#10 CSR."))?;
    let sig_ok = csr.verify_signature().is_ok();
    let mut lines = Vec::new();
    lines.push(format!("{}: {}", tr(en, "Předmět (Subject)", "Subject"), csr.certification_request_info.subject));
    lines.push(format!(
        "{}: {}",
        tr(en, "Veřejný klíč", "Public key"),
        csr.certification_request_info.subject_pki.algorithm.algorithm
    ));
    lines.push(format!(
        "{}: {}",
        tr(en, "Podpisový algoritmus", "Signature algorithm"),
        csr.signature_algorithm.algorithm
    ));
    lines.push(format!(
        "{}: {}",
        tr(en, "Ověření podpisu žádosti", "Self-signature check"),
        if sig_ok { tr(en, "PLATNÝ", "VALID") } else { tr(en, "NEPLATNÝ!", "INVALID!") }
    ));
    if let Some(exts) = csr.requested_extensions() {
        for ext in exts {
            if let x509_parser::extensions::ParsedExtension::SubjectAlternativeName(san) = ext {
                let names: Vec<String> = san.general_names.iter().map(|g| format!("{g:?}")).collect();
                lines.push(format!("SAN: {}", names.join(", ")));
            }
        }
    }
    Ok(lines.join("\n"))
}

pub fn generate_csr(plan: &Plan, en: bool) -> Result<(String, String), String> {
    let cn = plan.csr_cn.trim();
    if cn.is_empty() {
        return Err(tr(en, "Zadej Common Name (např. example.cz).", "Enter a Common Name (e.g. example.com)."));
    }
    let mut params = CertificateParams::new(Vec::<String>::new()).map_err(|e| e.to_string())?;
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, cn);
    if !plan.csr_org.trim().is_empty() {
        dn.push(DnType::OrganizationName, plan.csr_org.trim());
    }
    if !plan.csr_country.trim().is_empty() {
        dn.push(DnType::CountryName, plan.csr_country.trim().chars().take(2).collect::<String>().to_ascii_uppercase());
    }
    if !plan.csr_city.trim().is_empty() {
        dn.push(DnType::LocalityName, plan.csr_city.trim());
    }
    params.distinguished_name = dn;
    let mut sans = Vec::new();
    for entry in plan.csr_sans.split([',', '\n', ';']).map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(ip) = entry.parse::<IpAddr>() {
            sans.push(SanType::IpAddress(ip));
        } else {
            let dns = entry.to_owned().try_into().map_err(|_| format!("Neplatný SAN název: {entry}"))?;
            sans.push(SanType::DnsName(dns));
        }
    }
    if sans.is_empty() {
        if let Ok(ip) = cn.parse::<IpAddr>() {
            sans.push(SanType::IpAddress(ip));
        } else if let Ok(dns) = cn.to_owned().try_into() {
            sans.push(SanType::DnsName(dns));
        }
    }
    params.subject_alt_names = sans;

    let key_pair = KeyPair::generate().map_err(|e| e.to_string())?;
    let csr = params.serialize_request(&key_pair).map_err(|e| e.to_string())?;
    let csr_pem = csr.pem().map_err(|e| e.to_string())?;
    let key_pem = key_pair.serialize_pem();
    Ok((csr_pem, key_pem))
}

pub fn run(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    check_cancel(cancel, en)?;
    match plan.action {
        Action::BcryptHash => {
            if plan.input.is_empty() {
                return Err(tr(en, "Zadej heslo.", "Enter a password."));
            }
            if plan.input.len() > 72 {
                // bcrypt truncates beyond 72 bytes — warn explicitly!
                let cost = plan.bcrypt_cost.clamp(4, 14);
                let hash = bcrypt::hash(&plan.input, cost).map_err(|e| e.to_string())?;
                return Ok(Out {
                    text: hash,
                    note: format!("bcrypt cost={cost}"),
                    warning: Some(tr(
                        en,
                        "Pozor: bcrypt používá jen prvních 72 bajtů hesla. Pro delší hesla zvol Argon2id.",
                        "Warning: bcrypt only uses the first 72 bytes of a password. Use Argon2id for longer passphrases.",
                    )),
                    ..Default::default()
                });
            }
            let cost = plan.bcrypt_cost.clamp(4, 14);
            let hash = bcrypt::hash(&plan.input, cost).map_err(|e| e.to_string())?;
            Ok(Out { text: hash, note: format!("bcrypt cost={cost}"), ..Default::default() })
        }
        Action::BcryptVerify => {
            let hash = plan.secondary.trim();
            if hash.is_empty() {
                return Err(tr(en, "Zadej bcrypt otisk k ověření.", "Enter a bcrypt hash to verify."));
            }
            let ok = bcrypt::verify(&plan.input, hash).map_err(|_| tr(en, "Neplatný formát bcrypt otisku.", "Invalid bcrypt hash format."))?;
            Ok(Out {
                text: if ok { tr(en, "SHODA — heslo odpovídá otisku bcrypt.", "MATCH — password matches bcrypt hash.") } else { tr(en, "NESHODA — heslo neodpovídá.", "NO MATCH — password does not match.") },
                note: if ok { "OK".into() } else { tr(en, "Neshoda", "Mismatch") },
                ..Default::default()
            })
        }
        Action::Argon2Hash => {
            if plan.input.is_empty() {
                return Err(tr(en, "Zadej heslo.", "Enter a password."));
            }
            let mem = plan.argon2_mem_kib.clamp(1024, 262_144);
            let iters = plan.argon2_iterations.clamp(1, 10);
            let par = plan.argon2_parallelism.clamp(1, 8);
            let params = Params::new(mem, iters, par, None).map_err(|e| e.to_string())?;
            let argon = Argon2::new(argon2::Algorithm::Argon2id, Version::V0x13, params);
            let salt = SaltString::generate(&mut OsRng);
            let hash = argon.hash_password(plan.input.as_bytes(), &salt).map_err(|e| e.to_string())?.to_string();
            Ok(Out { text: hash, note: format!("Argon2id ({mem} KiB, t={iters}, p={par})"), ..Default::default() })
        }
        Action::Argon2Verify => {
            let parsed = PasswordHash::new(plan.secondary.trim())
                .map_err(|_| tr(en, "Neplatný formát otisku Argon2.", "Invalid Argon2 PHC hash format."))?;
            let ok = Argon2::default().verify_password(plan.input.as_bytes(), &parsed).is_ok();
            Ok(Out {
                text: if ok { tr(en, "SHODA — heslo odpovídá otisku Argon2id.", "MATCH — password matches Argon2id hash.") } else { tr(en, "NESHODA — heslo neodpovídá.", "NO MATCH — password does not match.") },
                note: if ok { "OK".into() } else { tr(en, "Neshoda", "Mismatch") },
                ..Default::default()
            })
        }
        Action::PemDerConvert => {
            if let Some(file) = plan.files.first() {
                let raw = std::fs::read(file).map_err(|e| e.to_string())?;
                if let Ok(text) = std::str::from_utf8(&raw) && text.contains("-----BEGIN ") {
                    let blocks = parse_pem_blocks(text);
                    let (lbl, der) = blocks.into_iter().next().ok_or_else(|| tr(en, "Neplatný PEM soubor.", "Invalid PEM file."))?;
                    let saved = save_bytes(&der, "converted", "der", output)?;
                    return Ok(Out {
                        text: format!("PEM ({lbl}) → DER ({} B)\nBase64: {}", der.len(), STANDARD.encode(&der)),
                        note: format!("DER {} B", der.len()),
                        files: vec![saved],
                        ..Default::default()
                    });
                }
                let lbl = match plan.pem_label {
                    DerPemLabel::Auto => guess_der_label(&raw),
                    DerPemLabel::Certificate => "CERTIFICATE",
                    DerPemLabel::CertificateRequest => "CERTIFICATE REQUEST",
                    DerPemLabel::PublicKey => "PUBLIC KEY",
                    DerPemLabel::PrivateKey => "PRIVATE KEY",
                };
                let pem = encode_pem(lbl, &raw);
                let saved = save_bytes(pem.as_bytes(), "converted", "pem", output)?;
                return Ok(Out { text: pem, note: format!("PEM ({lbl})"), files: vec![saved], ..Default::default() });
            }
            if plan.input.contains("-----BEGIN ") {
                let blocks = parse_pem_blocks(&plan.input);
                let (lbl, der) = blocks.into_iter().next().ok_or_else(|| tr(en, "Neplatný PEM blok.", "Invalid PEM block."))?;
                let saved = save_bytes(&der, "converted", "der", output)?;
                Ok(Out {
                    text: format!("PEM ({lbl}) → DER ({} B)\nBase64: {}", der.len(), STANDARD.encode(&der)),
                    note: format!("DER {} B", der.len()),
                    files: vec![saved],
                    ..Default::default()
                })
            } else {
                let der = STANDARD.decode(plan.input.lines().map(str::trim).collect::<String>())
                    .map_err(|_| tr(en, "Vlož PEM text, Base64 DER, nebo vyber soubor.", "Paste PEM text, Base64 DER, or choose a file."))?;
                let lbl = match plan.pem_label {
                    DerPemLabel::Auto => guess_der_label(&der),
                    DerPemLabel::Certificate => "CERTIFICATE",
                    DerPemLabel::CertificateRequest => "CERTIFICATE REQUEST",
                    DerPemLabel::PublicKey => "PUBLIC KEY",
                    DerPemLabel::PrivateKey => "PRIVATE KEY",
                };
                let pem = encode_pem(lbl, &der);
                Ok(Out { text: pem, note: format!("PEM ({lbl})"), ..Default::default() })
            }
        }
        Action::JwkPemConvert => {
            let trimmed = plan.input.trim();
            if trimmed.starts_with('{') {
                let pem = jwk_to_pem(trimmed)?;
                Ok(Out { text: pem, note: "JWK → PEM".into(), ..Default::default() })
            } else if trimmed.contains("-----BEGIN ") {
                let jwk = pem_to_jwk(trimmed)?;
                Ok(Out { text: jwk, note: "PEM → JWK".into(), ..Default::default() })
            } else {
                Err(tr(en, "Vlož klíč ve formátu JWK (JSON) nebo PEM.", "Paste a JWK (JSON) or PEM key."))
            }
        }
        Action::CsrDecode => {
            let text = if let Some(file) = plan.files.first() {
                let raw = std::fs::read(file).map_err(|e| e.to_string())?;
                match std::str::from_utf8(&raw) {
                    Ok(s) if s.contains("-----BEGIN ") => s.to_owned(),
                    _ => STANDARD.encode(&raw),
                }
            } else {
                plan.input.clone()
            };
            Ok(Out {
                text: decode_csr(&text, en)?,
                note: tr(en, "CSR rozebráno", "CSR decoded"),
                ..Default::default()
            })
        }
        Action::CsrGenerate => {
            let (csr_pem, key_pem) = generate_csr(plan, en)?;
            let csr_file = save_bytes(csr_pem.as_bytes(), "zadost", "csr", output)?;
            let key_file = save_bytes(key_pem.as_bytes(), "soukromy-klic", "pem", output)?;
            Ok(Out {
                text: format!("=== CSR ===\n{csr_pem}\n=== {} ===\n{key_pem}", tr(en, "Soukromý klíč (nikomu neposílej!)", "Private key (keep secret!)")),
                note: tr(en, "CSR vygenerováno", "CSR generated"),
                warning: Some(tr(
                    en,
                    "Soukromý klíč ulož bezpečně a nikomu ho neposílej. Certifikační autoritě pošli pouze soubor .csr.",
                    "Keep the private key secret and never share it. Send only the .csr file to the certificate authority.",
                )),
                files: vec![csr_file, key_file],
            })
        }
        _ => Err(tr(en, "Neznámá kryptografická akce.", "Unknown crypto action.")),
    }
}
