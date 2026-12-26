//! LSB image steganography (`STEG` v1 header + length + UTF-8 payload + 4-byte
//! SHA-256 check). Only uses strictly opaque pixels (`alpha == 255`) so lossless
//! PNG round-trips bit-exact. Always warns explicitly that this is NOT encryption.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Action, Out, Plan, check_cancel, load_rgba, save_png, stem_of, tr};
use image::RgbaImage;
use sha2::{Digest, Sha256};
use std::{path::Path, sync::atomic::AtomicBool};

const MAGIC: &[u8; 4] = b"STEG";
const HEADER_LEN: usize = 9; // 4 magic + 1 flag + 4 BE length
const CHECK_LEN: usize = 4;
const OVERHEAD: usize = HEADER_LEN + CHECK_LEN;

fn opaque_count(img: &RgbaImage) -> usize {
    img.pixels().filter(|p| p[3] == 255).count()
}

pub fn capacity_bytes(img: &RgbaImage) -> usize {
    (opaque_count(img) * 3 / 8).saturating_sub(OVERHEAD)
}

fn check_bytes(body: &[u8]) -> [u8; CHECK_LEN] {
    let digest = Sha256::digest(body);
    [digest[0], digest[1], digest[2], digest[3]]
}

pub fn hide_text(src: &RgbaImage, message: &str) -> Result<RgbaImage, String> {
    let payload = message.as_bytes();
    let cap = capacity_bytes(src);
    if payload.len() > cap {
        return Err(format!(
            "Text je příliš dlouhý ({} B > kapacita obrázku {cap} B).",
            payload.len()
        ));
    }
    let len = payload.len() as u32;
    let mut packet = Vec::with_capacity(OVERHEAD + payload.len());
    packet.extend_from_slice(MAGIC);
    packet.push(0u8); // flag 0 = plain UTF-8 (NOT encrypted)
    packet.extend_from_slice(&len.to_be_bytes());
    packet.extend_from_slice(payload);
    let chk = check_bytes(&packet[4..]);
    packet.extend_from_slice(&chk);

    let mut out = src.clone();
    let total_bits = packet.len() * 8;
    let mut bit_idx = 0usize;
    'outer: for p in out.pixels_mut() {
        if p[3] != 255 {
            continue;
        }
        for c in 0..3 {
            if bit_idx >= total_bits {
                break 'outer;
            }
            let byte = packet[bit_idx / 8];
            let bit = (byte >> (7 - (bit_idx % 8))) & 1;
            p[c] = (p[c] & !1) | bit;
            bit_idx += 1;
        }
    }
    Ok(out)
}

pub fn reveal_text(img: &RgbaImage) -> Result<String, String> {
    // Collect header bits first to bound reading and handle corrupted images safely.
    let mut iter = img.pixels().filter(|p| p[3] == 255).flat_map(|p| [p[0] & 1, p[1] & 1, p[2] & 1]);
    let read_bytes = |it: &mut dyn Iterator<Item = u8>, count: usize| -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let mut b = 0u8;
            for shift in (0..8).rev() {
                b |= it.next()? << shift;
            }
            out.push(b);
        }
        Some(out)
    };
    let header = read_bytes(&mut iter, HEADER_LEN)
        .ok_or_else(|| "Obrázek je příliš malý nebo neobsahuje skrytý text.".to_owned())?;
    if &header[0..4] != MAGIC {
        return Err("V obrázku nebyl nalezen žádný skrytý text (chybí hlavička STEG).".into());
    }
    let flags = header[4];
    if flags != 0 {
        return Err("Skrytý obsah používá nepodporovaný příznak (možná je zašifrovaný).".into());
    }
    let len = u32::from_be_bytes([header[5], header[6], header[7], header[8]]) as usize;
    let max_possible = capacity_bytes(img);
    if len > max_possible || len > 16_000_000 {
        return Err("Hlavička skrytého textu je poškozená nebo má neplatnou délku.".into());
    }
    let rest = read_bytes(&mut iter, len + CHECK_LEN)
        .ok_or_else(|| crate::form::tell("Skrytý text v obrázku je neúplný nebo poškozený.", "The hidden text is incomplete or damaged.").to_owned())?;
    let payload = &rest[..len];
    let got_chk = &rest[len..];

    let mut body = Vec::with_capacity(5 + len);
    body.push(flags);
    body.extend_from_slice(&header[5..9]);
    body.extend_from_slice(payload);
    if check_bytes(&body) != got_chk {
        return Err("Kontrolní součet skrytého textu nesouhlasí (obrázek byl změněn nebo uložen se ztrátou).".into());
    }
    String::from_utf8(payload.to_vec())
        .map_err(|_| crate::form::tell("Skrytá data nejsou platný UTF-8 text.", "The hidden data are not valid UTF-8 text.").to_owned())
}

pub fn run(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber obrázek.", "Select an image."))?;
    let src = load_rgba(path, en)?;
    check_cancel(cancel, en)?;

    let warning = Some(tr(
        en,
        "POZOR: Steganografie NENÍ šifrování! Kdokoli může text z obrázku vyčíst. Pro skutečnou ochranu text nejdřív zašifruj a obrázek ukládej jen jako PNG (JPEG/WebP skrytá data zničí).",
        "WARNING: Steganography is NOT encryption! Anyone can extract this text. For secrecy, encrypt the text first and keep the image as PNG (JPEG/WebP destroys hidden bits).",
    ));

    if plan.action == Action::StegoHide {
        if plan.stego_message.is_empty() {
            return Err(tr(en, "Zadej text, který chceš do obrázku skrýt.", "Enter a message to hide inside the image."));
        }
        let img = hide_text(&src, &plan.stego_message)?;
        let saved = save_png(&img, &format!("{} - stego", stem_of(path)), output)?;
        let cap = capacity_bytes(&src);
        Ok(Out {
            text: format!(
                "{}: {} B / {cap} B",
                tr(en, "Skryto bajtů (uloženo jako bezztrátové PNG)", "Hidden bytes (saved as lossless PNG)"),
                plan.stego_message.len()
            ),
            note: format!("{} B", plan.stego_message.len()),
            warning,
            extension: "png",
            files: vec![saved],
            preview: Some(crate::image_edit::preview_cap(&img, 900)),
        })
    } else {
        let msg = reveal_text(&src)?;
        Ok(Out {
            text: msg,
            note: tr(en, "Text nalezen", "Message revealed"),
            warning,
            ..Default::default()
        })
    }
}
