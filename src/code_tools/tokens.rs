use super::{Action::*, *};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

// RFC 2104, both supported digests use 64-byte blocks.
fn mac(key: &[u8], data: &[u8], hash: fn(&[u8]) -> Vec<u8>) -> Vec<u8> {
    let mut inner = vec![0x36; 64];
    let mut outer = vec![0x5c; 64];
    let short = if key.len() > 64 { hash(key) } else { key.to_vec() };
    for (i, b) in short.into_iter().enumerate() {
        inner[i] ^= b;
        outer[i] ^= b;
    }
    inner.extend_from_slice(data);
    outer.extend(hash(&inner));
    hash(&outer)
}
pub fn solve(a: Action, s: &str, en: bool, _: &AtomicBool) -> Option<String> {
    if a == Totp {
        let mut p = s.split(';').map(str::trim);
        let key = codec::decode32(p.next()?)?;
        let epoch = match p.next()? {
            "now" => u64::try_from(chrono::Utc::now().timestamp()).ok()?,
            x => x.parse().ok()?,
        };
        let width = match p.next()? {
            "6" => 6,
            "8" => 8,
            _ => return None,
        };
        if key.is_empty() || p.next().is_some() {
            return None;
        }
        let bytes = mac(&key, &(epoch / 30).to_be_bytes(), |b| {
            sha1_smol::Sha1::from(b).digest().bytes().to_vec()
        });
        let i = (bytes.last()? & 15) as usize;
        let n = u32::from_be_bytes(bytes.get(i..i + 4)?.try_into().ok()?) & 0x7fff_ffff;
        return Some(format!("{:0width$}", n % 10u32.pow(width as u32)));
    }
    let (token, key) = if a == Verify { s.split_once('\n')? } else { (s, "") };
    // A pasted key brings its line ending along. Spaces are a valid part of a key.
    let key = key.trim_end_matches(['\r', '\n']);
    let (input, sig) = token.trim_end_matches('\r').rsplit_once('.')?;
    let (head, body) = input.split_once('.')?;
    let parse = |x: &str| serde_json::from_slice::<serde_json::Value>(&B64.decode(x).ok()?).ok();
    let (header, payload) = (parse(head)?, parse(body)?);
    if !header.is_object() || !payload.is_object() {
        return None;
    }
    let status = if a == Verify {
        if header.get("alg")? != "HS256"
            || header.get("crit").is_some()
            || header.get("b64").is_some()
            || key.is_empty()
        {
            return None;
        }
        let signature = B64.decode(sig).ok()?;
        let expected = mac(key.as_bytes(), input.as_bytes(), |b| Sha256::digest(b).to_vec());
        if !bool::from(expected.ct_eq(&signature)) {
            return None;
        }
        tr(
            en,
            "Podpis ověřen. Čas a příjemce se nekontrolují.",
            "Signature verified. Time and audience unchecked.",
        )
    } else {
        tr(en, "Neověřený obsah", "Unverified content")
    };
    Some(format!("{status}\n{header:#}\n{payload:#}"))
}
