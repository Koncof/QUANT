//! Part C extensions for `security_check`:
//! - SSH public key / authorized_keys fingerprint inspector (SHA-256 & MD5 + weak key warnings)
//! - JWT HS256 generator (via `hmac` + `sha2`, with short-secret warning)
//! - Crypto recipe workbench (chained byte/text transforms & hashes step-by-step)
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Out, Plan, safety_disclaimer, tr};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD as B64U},
};
use hmac::{Hmac, Mac};
use md5::{Digest as _, Md5};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use sha1::Sha1;
use sha2::{Sha256, Sha512};

// ---------------------------------------------------------------------------
// SSH Key Fingerprint Inspector
// ---------------------------------------------------------------------------

fn read_ssh_bytes<'a>(buf: &'a [u8], pos: &mut usize) -> Option<&'a [u8]> {
    if *pos + 4 > buf.len() { return None; }
    let len = u32::from_be_bytes([buf[*pos], buf[*pos + 1], buf[*pos + 2], buf[*pos + 3]]) as usize;
    *pos += 4;
    let end = pos.checked_add(len)?;
    let out = buf.get(*pos..end)?;
    *pos = end;
    Some(out)
}

fn bit_len(mpint: &[u8]) -> usize {
    let trimmed = match mpint.iter().position(|&b| b != 0) {
        Some(i) => &mpint[i..],
        None => return 0,
    };
    let lead = 8 - trimmed[0].leading_zeros() as usize;
    (trimmed.len() - 1) * 8 + lead
}

pub fn ssh_fingerprints(input: &str, en: bool) -> Result<Out, String> {
    let mut lines = Vec::new();
    let mut count = 0usize;
    let mut warnings = Vec::new();

    for (idx, raw) in input.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        // Support authorized_keys lines that start with options before the key type.
        let key_pos = parts.iter().position(|p| {
            matches!(
                *p,
                "ssh-ed25519" | "ssh-rsa" | "ssh-dss" | "ecdsa-sha2-nistp256" | "ecdsa-sha2-nistp384" | "ecdsa-sha2-nistp521"
            ) || p.starts_with("sk-") || p.ends_with("-cert-v01@openssh.com")
        });
        let Some(pos) = key_pos else {
            lines.push(format!("#{}: {}", idx + 1, tr(en, "nerozpoznaný řádek", "unrecognized line")));
            continue;
        };
        let key_type = parts[pos];
        let Some(b64_blob) = parts.get(pos + 1) else {
            lines.push(format!("#{}: {}", idx + 1, tr(en, "chybí tělo klíče", "missing key body")));
            continue;
        };
        let comment = parts[pos + 2..].join(" ");
        let blob = match B64.decode(b64_blob) {
            Ok(b) => b,
            Err(_) => {
                lines.push(format!("#{}: {}", idx + 1, tr(en, "neplatné Base64", "invalid Base64")));
                continue;
            }
        };
        let mut cursor = 0usize;
        let wire_type = read_ssh_bytes(&blob, &mut cursor).and_then(|b| std::str::from_utf8(b).ok()).unwrap_or("?");
        let bits = match wire_type {
            "ssh-ed25519" => {
                if read_ssh_bytes(&blob, &mut cursor).is_some_and(|b| b.len() == 32) { 256 } else { 0 }
            }
            "ssh-rsa" => {
                let _e = read_ssh_bytes(&blob, &mut cursor);
                read_ssh_bytes(&blob, &mut cursor).map(bit_len).unwrap_or(0)
            }
            "ssh-dss" => read_ssh_bytes(&blob, &mut cursor).map(bit_len).unwrap_or(0),
            "ecdsa-sha2-nistp256" => 256,
            "ecdsa-sha2-nistp384" => 384,
            "ecdsa-sha2-nistp521" => 521,
            _ => 0,
        };
        let sha = Sha256::digest(&blob);
        let sha_fp = format!("SHA256:{}", B64.encode(sha).trim_end_matches('='));
        let md5 = Md5::digest(&blob);
        let md5_fp = md5.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":");

        let mut note = String::new();
        if wire_type == "ssh-dss" {
            note = tr(en, " [SLABÝ: DSA]", " [WEAK: DSA]");
            warnings.push(tr(en, "Nalezen zastaralý klíč DSA.", "Deprecated DSA key found."));
        } else if wire_type == "ssh-rsa" && bits > 0 && bits < 2048 {
            note = format!(" [SLABÝ: RSA {bits}]");
            warnings.push(tr(en, "RSA klíč má méně než 2048 bitů.", "RSA key shorter than 2048 bits."));
        }

        lines.push(format!("{bits} {sha_fp} {} ({key_type}){note}", if comment.is_empty() { tr(en, "bez komentáře", "no comment") } else { comment }));
        lines.push(format!("    MD5:{md5_fp}"));
        count += 1;
    }
    if count == 0 {
        return Err(tr(en, "Vlož jeden nebo více veřejných klíčů OpenSSH (např. ssh-ed25519 AAAA…).", "Paste one or more OpenSSH public keys (e.g. ssh-ed25519 AAAA…)."));
    }
    Ok(Out {
        text: lines.join("\n"),
        note: format!("{count} {}", tr(en, "klíčů analyzováno", "keys inspected")),
        warning: if warnings.is_empty() { Some(safety_disclaimer(en)) } else { Some(warnings.join(" ")) },
        ..Default::default()
    })
}

// ---------------------------------------------------------------------------
// JWT Generator (HS256)
// ---------------------------------------------------------------------------

pub fn generate_jwt_hs256(plan: &Plan, en: bool) -> Result<Out, String> {
    let secret = plan.jwt_secret.trim_end_matches(['\r', '\n']);
    if secret.is_empty() {
        return Err(tr(en, "Zadej tajný klíč pro podpis HS256.", "Enter a secret key for HS256 signing."));
    }
    let now = chrono::Utc::now().timestamp();
    let mut payload_val: serde_json::Value = if plan.input.trim().is_empty() {
        let mut obj = serde_json::Map::new();
        if !plan.jwt_sub.trim().is_empty() {
            obj.insert("sub".into(), serde_json::Value::String(plan.jwt_sub.trim().to_owned()));
        }
        if !plan.jwt_iss.trim().is_empty() {
            obj.insert("iss".into(), serde_json::Value::String(plan.jwt_iss.trim().to_owned()));
        }
        if !plan.jwt_aud.trim().is_empty() {
            obj.insert("aud".into(), serde_json::Value::String(plan.jwt_aud.trim().to_owned()));
        }
        obj.insert("iat".into(), serde_json::Value::Number(now.into()));
        if plan.jwt_exp_minutes > 0 {
            obj.insert("exp".into(), serde_json::Value::Number((now + i64::from(plan.jwt_exp_minutes) * 60).into()));
        }
        serde_json::Value::Object(obj)
    } else {
        serde_json::from_str(&plan.input).map_err(|e| format!("{}: {e}", tr(en, "Neplatný JSON payload", "Invalid JSON payload")))?
    };
    if !payload_val.is_object() {
        return Err(tr(en, "Payload JWT musí být JSON objekt ({…}).", "JWT payload must be a JSON object ({…})."));
    }
    if plan.input.trim().is_empty() {
        // Also merge optional extra claims if valid? No, empty input uses structured fields directly.
        let _ = &mut payload_val;
    }

    let header_json = r#"{"alg":"HS256","typ":"JWT"}"#;
    let payload_json = serde_json::to_string(&payload_val).map_err(|e| e.to_string())?;
    let h_b64 = B64U.encode(header_json.as_bytes());
    let p_b64 = B64U.encode(payload_json.as_bytes());
    let signing_input = format!("{h_b64}.{p_b64}");

    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).map_err(|e| e.to_string())?;
    mac.update(signing_input.as_bytes());
    let sig_b64 = B64U.encode(mac.finalize().into_bytes());
    let token = format!("{signing_input}.{sig_b64}");

    let warning = if secret.len() < 32 {
        Some(tr(
            en,
            "Krátký tajný klíč (< 32 bajtů). Pro HS256 (RFC 7518 §3.2) používej aspoň 32 náhodných bajtů.",
            "Short secret (< 32 bytes). RFC 7518 §3.2 recommends at least 32 random bytes for HS256.",
        ))
    } else {
        Some(tr(
            en,
            "JWT je pouze podepsaný (NE šifrovaný) — payload může přečíst kdokoli.",
            "JWT is signed only (NOT encrypted) — anyone can read the payload.",
        ))
    };
    Ok(Out {
        text: format!("{token}\n\nHeader:  {header_json}\nPayload: {payload_json}"),
        note: "HS256 JWT".into(),
        warning,
        ..Default::default()
    })
}

// ---------------------------------------------------------------------------
// Crypto Recipe Workbench (chained step-by-step transforms)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RecipeOp {
    Utf8ToHex,
    HexToUtf8,
    Base64Encode,
    Base64Decode,
    Base64UrlEncode,
    Base64UrlDecode,
    UrlEncode,
    UrlDecode,
    Rot13,
    Reverse,
    Upper,
    Lower,
    Md5,
    Sha1,
    Sha256,
    Sha512,
    Crc32,
}

impl RecipeOp {
    pub const ALL: &[(RecipeOp, &str, &str)] = &[
        (RecipeOp::Base64Encode, "Base64 zakódovat", "Base64 encode"),
        (RecipeOp::Base64Decode, "Base64 dekódovat", "Base64 decode"),
        (RecipeOp::Base64UrlEncode, "Base64URL zakódovat", "Base64URL encode"),
        (RecipeOp::Base64UrlDecode, "Base64URL dekódovat", "Base64URL decode"),
        (RecipeOp::Utf8ToHex, "Na hex", "To hex"),
        (RecipeOp::HexToUtf8, "Z hexu", "From hex"),
        (RecipeOp::UrlEncode, "URL zakódovat", "URL encode"),
        (RecipeOp::UrlDecode, "URL dekódovat", "URL decode"),
        (RecipeOp::Rot13, "ROT13", "ROT13"),
        (RecipeOp::Reverse, "Pozpátku", "Reverse"),
        (RecipeOp::Upper, "VELKÁ PÍSMENA", "UPPERCASE"),
        (RecipeOp::Lower, "malá písmena", "lowercase"),
        (RecipeOp::Md5, "Otisk MD5", "MD5 hash"),
        (RecipeOp::Sha1, "Otisk SHA-1", "SHA-1 hash"),
        (RecipeOp::Sha256, "Otisk SHA-256", "SHA-256 hash"),
        (RecipeOp::Sha512, "Otisk SHA-512", "SHA-512 hash"),
        (RecipeOp::Crc32, "CRC32", "CRC32"),
    ];
    pub fn name(self) -> &'static str {
        match self {
            RecipeOp::Utf8ToHex => "hex",
            RecipeOp::HexToUtf8 => "from_hex",
            RecipeOp::Base64Encode => "b64",
            RecipeOp::Base64Decode => "from_b64",
            RecipeOp::Base64UrlEncode => "b64url",
            RecipeOp::Base64UrlDecode => "from_b64url",
            RecipeOp::UrlEncode => "url",
            RecipeOp::UrlDecode => "from_url",
            RecipeOp::Rot13 => "rot13",
            RecipeOp::Reverse => "reverse",
            RecipeOp::Upper => "upper",
            RecipeOp::Lower => "lower",
            RecipeOp::Md5 => "md5",
            RecipeOp::Sha1 => "sha1",
            RecipeOp::Sha256 => "sha256",
            RecipeOp::Sha512 => "sha512",
            RecipeOp::Crc32 => "crc32",
        }
    }
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn from_hex(text: &str) -> Result<Vec<u8>, String> {
    let clean: String = text.chars().filter(|c| !c.is_whitespace() && *c != ':').collect();
    if clean.len() % 2 != 0 {
        return Err("Odd number of hex characters.".into());
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for i in (0..clean.len()).step_by(2) {
        let b = u8::from_str_radix(&clean[i..i + 2], 16).map_err(|_| "Invalid hex digit.")?;
        out.push(b);
    }
    Ok(out)
}

pub fn run_recipe(input: &str, steps: &[RecipeOp], en: bool) -> Result<Out, String> {
    if steps.is_empty() {
        return Err(tr(en, "Přidej aspoň jeden krok receptu.", "Add at least one recipe step."));
    }
    let mut cur = input.as_bytes().to_vec();
    let mut trace = Vec::new();
    for (i, op) in steps.iter().enumerate() {
        cur = match op {
            RecipeOp::Utf8ToHex => to_hex(&cur).into_bytes(),
            RecipeOp::HexToUtf8 => from_hex(&String::from_utf8_lossy(&cur))?,
            RecipeOp::Base64Encode => B64.encode(&cur).into_bytes(),
            RecipeOp::Base64Decode => {
                let s: String = String::from_utf8_lossy(&cur).chars().filter(|c| !c.is_whitespace()).collect();
                B64.decode(s).map_err(|e| format!("Base64 step {}: {e}", i + 1))?
            }
            RecipeOp::Base64UrlEncode => B64U.encode(&cur).into_bytes(),
            RecipeOp::Base64UrlDecode => {
                let s: String = String::from_utf8_lossy(&cur).chars().filter(|c| !c.is_whitespace()).collect();
                B64U.decode(s).map_err(|e| format!("Base64URL step {}: {e}", i + 1))?
            }
            RecipeOp::UrlEncode => utf8_percent_encode(&String::from_utf8_lossy(&cur), NON_ALPHANUMERIC).to_string().into_bytes(),
            RecipeOp::UrlDecode => percent_decode_str(&String::from_utf8_lossy(&cur)).collect(),
            RecipeOp::Rot13 => {
                let s = String::from_utf8_lossy(&cur);
                s.chars()
                    .map(|c| match c {
                        'a'..='z' => ((c as u8 - b'a' + 13) % 26 + b'a') as char,
                        'A'..='Z' => ((c as u8 - b'A' + 13) % 26 + b'A') as char,
                        other => other,
                    })
                    .collect::<String>()
                    .into_bytes()
            }
            RecipeOp::Reverse => {
                let s = String::from_utf8_lossy(&cur);
                s.chars().rev().collect::<String>().into_bytes()
            }
            RecipeOp::Upper => String::from_utf8_lossy(&cur).to_uppercase().into_bytes(),
            RecipeOp::Lower => String::from_utf8_lossy(&cur).to_lowercase().into_bytes(),
            RecipeOp::Md5 => to_hex(&Md5::digest(&cur)).into_bytes(),
            RecipeOp::Sha1 => to_hex(&Sha1::digest(&cur)).into_bytes(),
            RecipeOp::Sha256 => to_hex(&Sha256::digest(&cur)).into_bytes(),
            RecipeOp::Sha512 => to_hex(&Sha512::digest(&cur)).into_bytes(),
            RecipeOp::Crc32 => format!("{:08x}", crc32fast::hash(&cur)).into_bytes(),
        };
        let s = String::from_utf8_lossy(&cur);
        let preview: String = s.chars().take(120).collect();
        let ell = if s.chars().count() > 120 { "…" } else { "" };
        trace.push(format!("{}. [{}] -> {preview}{ell}", i + 1, op.name()));
    }
    let final_str = String::from_utf8_lossy(&cur).into_owned();
    Ok(Out {
        text: format!("{final_str}\n\n--- {} ---\n{}", tr(en, "Průběh po krocích", "Step-by-step trace"), trace.join("\n")),
        note: format!("{} {}", steps.len(), tr(en, "kroků provedeno", "steps executed")),
        ..Default::default()
    })
}
