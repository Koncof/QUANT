//! Password-based authenticated encryption for files and text.
//!
//! Binary format `QENC` version 1 (used both directly for files and Base64-armored
//! with prefix `QUANT-ENC-1:` for text):
//! - Bytes 0..4: magic `b"QENC"`
//! - Byte 4: format version (`1`)
//! - Byte 5: cipher id (`1` = AES-256-GCM, `2` = ChaCha20-Poly1305)
//! - Bytes 6..10: Argon2id `m_cost` in KiB (big-endian u32)
//! - Bytes 10..14: Argon2id `t_cost` iterations (big-endian u32)
//! - Bytes 14..18: Argon2id `p_cost` lanes (big-endian u32)
//! - Bytes 18..34: 16-byte random salt
//! - Bytes 34..42: 8-byte random nonce prefix (chunk nonce = prefix || chunk_index_be_u32)
//! - Bytes 42..46: plaintext chunk size in bytes (big-endian u32, default 65536)
//! - Total fixed header = 46 bytes, authenticated as AAD together with chunk index
//!   and `is_final` flag so chunks cannot be reordered, dropped, or truncated.
//!
//! After the 46-byte header follows a sequence of chunks:
//! - Chunk 0 (metadata, `is_final = 0`): u32_be(ct_len) || ciphertext_with_16B_tag
//!   Plaintext of chunk 0 is UTF-8 original filename (empty for text mode).
//! - Chunks 1..N (payload): u32_be(ct_len) || ciphertext_with_16B_tag
//!   Every chunk except the last uses `is_final = 0`; the final chunk uses `is_final = 1`.
//!   AAD for every chunk = header[0..46] || chunk_index_be_u32 || [is_final].
//!
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Cipher, Out, Plan, check_cancel, format_bytes, tr};
use crate::engine;
use aes_gcm::{Aes256Gcm, KeyInit, Nonce as AesNonce, aead::Aead, aead::Payload};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chacha20poly1305::{ChaCha20Poly1305, Nonce as ChaChaNonce};
use rand::RngCore;
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
    sync::atomic::AtomicBool,
};
use zeroize::Zeroizing;

pub const MAGIC: &[u8; 4] = b"QENC";
pub const FORMAT_VERSION: u8 = 1;
pub const HEADER_LEN: usize = 46;
pub const TAG_LEN: usize = 16;
pub const DEFAULT_CHUNK_SIZE: u32 = 64 * 1024;
pub const TEXT_PREFIX: &str = "QUANT-ENC-1:";
pub const MAX_CHUNK_SIZE: u32 = 16 * 1024 * 1024;
pub const MAX_M_COST_KIB: u32 = 512 * 1024; // 512 MiB cap against crafted headers
pub const MAX_T_COST: u32 = 20;
pub const MAX_P_COST: u32 = 16;

#[derive(Clone, Copy, Debug)]
pub struct KdfParams {
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl Default for KdfParams {
    fn default() -> Self {
        Self {
            m_cost_kib: 64 * 1024, // 64 MiB
            t_cost: 3,
            p_cost: 1,
        }
    }
}

#[derive(Clone, Debug)]
struct Header {
    cipher: Cipher,
    kdf: KdfParams,
    salt: [u8; 16],
    nonce_prefix: [u8; 8],
    chunk_size: u32,
}

impl Header {
    fn encode(&self) -> [u8; HEADER_LEN] {
        let mut h = [0u8; HEADER_LEN];
        h[0..4].copy_from_slice(MAGIC);
        h[4] = FORMAT_VERSION;
        h[5] = match self.cipher {
            Cipher::Aes256Gcm => 1,
            Cipher::ChaCha20Poly1305 => 2,
        };
        h[6..10].copy_from_slice(&self.kdf.m_cost_kib.to_be_bytes());
        h[10..14].copy_from_slice(&self.kdf.t_cost.to_be_bytes());
        h[14..18].copy_from_slice(&self.kdf.p_cost.to_be_bytes());
        h[18..34].copy_from_slice(&self.salt);
        h[34..42].copy_from_slice(&self.nonce_prefix);
        h[42..46].copy_from_slice(&self.chunk_size.to_be_bytes());
        h
    }

    fn decode(h: &[u8; HEADER_LEN], en: bool) -> Result<Self, String> {
        if &h[0..4] != MAGIC {
            return Err(tr(
                en,
                "Soubor nebo text nemá hlavičku šifrovaného formátu QUANT.",
                "This file or text does not have a valid QUANT encrypted header.",
            ));
        }
        if h[4] != FORMAT_VERSION {
            return Err(tr(
                en,
                "Nepodporovaná verze šifrovaného formátu.",
                "Unsupported encrypted format version.",
            ));
        }
        let cipher = match h[5] {
            1 => Cipher::Aes256Gcm,
            2 => Cipher::ChaCha20Poly1305,
            _ => {
                return Err(tr(
                    en,
                    "Neznámý šifrovací algoritmus v hlavičce.",
                    "Unknown cipher algorithm in header.",
                ));
            }
        };
        let m_cost_kib = u32::from_be_bytes([h[6], h[7], h[8], h[9]]);
        let t_cost = u32::from_be_bytes([h[10], h[11], h[12], h[13]]);
        let p_cost = u32::from_be_bytes([h[14], h[15], h[16], h[17]]);
        if m_cost_kib < 8 || m_cost_kib > MAX_M_COST_KIB || t_cost == 0 || t_cost > MAX_T_COST || p_cost == 0 || p_cost > MAX_P_COST {
            return Err(tr(
                en,
                "Poškozené parametry odvození klíče v hlavičce.",
                "Damaged key derivation parameters in header.",
            ));
        }
        let mut salt = [0u8; 16];
        salt.copy_from_slice(&h[18..34]);
        let mut nonce_prefix = [0u8; 8];
        nonce_prefix.copy_from_slice(&h[34..42]);
        let chunk_size = u32::from_be_bytes([h[42], h[43], h[44], h[45]]);
        if chunk_size == 0 || chunk_size > MAX_CHUNK_SIZE {
            return Err(tr(
                en,
                "Poškozená velikost bloku v hlavičce.",
                "Damaged chunk size in header.",
            ));
        }
        Ok(Self {
            cipher,
            kdf: KdfParams { m_cost_kib, t_cost, p_cost },
            salt,
            nonce_prefix,
            chunk_size,
        })
    }
}

fn derive_key(password: &str, salt: &[u8; 16], kdf: KdfParams, en: bool) -> Result<Zeroizing<[u8; 32]>, String> {
    let params = Params::new(kdf.m_cost_kib, kdf.t_cost, kdf.p_cost, Some(32))
        .map_err(|_| tr(en, "Neplatné parametry Argon2id.", "Invalid Argon2id parameters."))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0u8; 32]);
    argon2
        .hash_password_into(password.as_bytes(), salt, &mut *key)
        .map_err(|_| tr(en, "Odvození klíče z hesla selhalo.", "Failed deriving key from password."))?;
    Ok(key)
}

fn chunk_nonce(prefix: &[u8; 8], index: u32) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[0..8].copy_from_slice(prefix);
    n[8..12].copy_from_slice(&index.to_be_bytes());
    n
}

fn chunk_aad(header_bytes: &[u8; HEADER_LEN], index: u32, is_final: bool) -> [u8; HEADER_LEN + 5] {
    let mut aad = [0u8; HEADER_LEN + 5];
    aad[0..HEADER_LEN].copy_from_slice(header_bytes);
    aad[HEADER_LEN..HEADER_LEN + 4].copy_from_slice(&index.to_be_bytes());
    aad[HEADER_LEN + 4] = u8::from(is_final);
    aad
}

fn seal(cipher: Cipher, key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], msg: &[u8], en: bool) -> Result<Vec<u8>, String> {
    let payload = Payload { msg, aad };
    let res = match cipher {
        Cipher::Aes256Gcm => {
            let c = Aes256Gcm::new_from_slice(key).map_err(|_| tr(en, "Neplatný klíč.", "Invalid key."))?;
            c.encrypt(AesNonce::from_slice(nonce), payload)
        }
        Cipher::ChaCha20Poly1305 => {
            let c = ChaCha20Poly1305::new_from_slice(key).map_err(|_| tr(en, "Neplatný klíč.", "Invalid key."))?;
            c.encrypt(ChaChaNonce::from_slice(nonce), payload)
        }
    };
    res.map_err(|_| tr(en, "Šifrování bloku selhalo.", "Block encryption failed."))
}

fn open(cipher: Cipher, key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], ct: &[u8], en: bool) -> Result<Vec<u8>, String> {
    let payload = Payload { msg: ct, aad };
    let res = match cipher {
        Cipher::Aes256Gcm => {
            let c = Aes256Gcm::new_from_slice(key).map_err(|_| tr(en, "Neplatný klíč.", "Invalid key."))?;
            c.decrypt(AesNonce::from_slice(nonce), payload)
        }
        Cipher::ChaCha20Poly1305 => {
            let c = ChaCha20Poly1305::new_from_slice(key).map_err(|_| tr(en, "Neplatný klíč.", "Invalid key."))?;
            c.decrypt(ChaChaNonce::from_slice(nonce), payload)
        }
    };
    res.map_err(|_| {
        tr(
            en,
            "Nesprávné heslo nebo je šifrovaný obsah poškozený.",
            "Wrong password or the encrypted data is corrupted.",
        )
    })
}

/// Strips directory segments, control chars and bidi controls from stored metadata names.
pub fn safe_stored_name(stored: &str, fallback: &str) -> String {
    let last = stored.rsplit(['/', '\\']).next().unwrap_or(stored);
    let cleaned: String = last
        .chars()
        .filter(|&c| {
            !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                && (c as u32) >= 0x20
                && (c as u32) != 0x7f
        })
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']);
    let limited: String = trimmed.chars().take(180).collect();
    if limited.is_empty() || limited.chars().all(|c| c == '.') {
        fallback.to_owned()
    } else {
        limited
    }
}

pub fn encrypt_stream(
    reader: &mut impl Read,
    writer: &mut impl Write,
    password: &str,
    cipher: Cipher,
    filename: &str,
    kdf: KdfParams,
    en: bool,
    cancel: &AtomicBool,
) -> Result<u64, String> {
    if password.is_empty() {
        return Err(tr(en, "Zadej heslo pro šifrování.", "Enter a password to encrypt."));
    }
    let mut salt = [0u8; 16];
    let mut nonce_prefix = [0u8; 8];
    rand::rngs::OsRng.fill_bytes(&mut salt);
    rand::rngs::OsRng.fill_bytes(&mut nonce_prefix);
    let header = Header {
        cipher,
        kdf,
        salt,
        nonce_prefix,
        chunk_size: DEFAULT_CHUNK_SIZE,
    };
    let header_bytes = header.encode();
    let key = derive_key(password, &salt, kdf, en)?;
    writer.write_all(&header_bytes).map_err(engine::err)?;

    // Chunk 0 carries the original file name (or empty for text mode).
    let meta_ct = seal(
        cipher,
        &key,
        &chunk_nonce(&nonce_prefix, 0),
        &chunk_aad(&header_bytes, 0, false),
        filename.as_bytes(),
        en,
    )?;
    writer.write_all(&(meta_ct.len() as u32).to_be_bytes()).map_err(engine::err)?;
    writer.write_all(&meta_ct).map_err(engine::err)?;

    let mut idx: u32 = 1;
    let mut total_plain = 0u64;
    let mut buf = vec![0u8; DEFAULT_CHUNK_SIZE as usize];
    let mut next_buf = vec![0u8; DEFAULT_CHUNK_SIZE as usize];
    let mut cur_len = read_full(reader, &mut buf).map_err(engine::err)?;
    loop {
        check_cancel(cancel, en)?;
        let next_len = if cur_len == buf.len() {
            read_full(reader, &mut next_buf).map_err(engine::err)?
        } else {
            0
        };
        let is_final = next_len == 0;
        let ct = seal(
            cipher,
            &key,
            &chunk_nonce(&nonce_prefix, idx),
            &chunk_aad(&header_bytes, idx, is_final),
            &buf[..cur_len],
            en,
        )?;
        writer.write_all(&(ct.len() as u32).to_be_bytes()).map_err(engine::err)?;
        writer.write_all(&ct).map_err(engine::err)?;
        total_plain = total_plain.saturating_add(cur_len as u64);
        if is_final {
            break;
        }
        idx = idx
            .checked_add(1)
            .ok_or_else(|| tr(en, "Soubor je příliš velký.", "The file is too large."))?;
        std::mem::swap(&mut buf, &mut next_buf);
        cur_len = next_len;
    }
    Ok(total_plain)
}

fn read_full(reader: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

fn read_chunk(reader: &mut impl Read, max_len: usize, en: bool) -> Result<Vec<u8>, String> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf).map_err(|_| {
        tr(
            en,
            "Šifrovaný soubor je neúplný nebo poškozený.",
            "The encrypted file is truncated or corrupted.",
        )
    })?;
    let ct_len = u32::from_be_bytes(len_buf) as usize;
    if ct_len < TAG_LEN || ct_len > max_len.saturating_add(TAG_LEN) {
        return Err(tr(
            en,
            "Poškozená délka šifrovaného bloku.",
            "Corrupted encrypted block length.",
        ));
    }
    let mut ct = vec![0u8; ct_len];
    reader.read_exact(&mut ct).map_err(|_| {
        tr(
            en,
            "Šifrovaný soubor je neúplný nebo poškozený.",
            "The encrypted file is truncated or corrupted.",
        )
    })?;
    Ok(ct)
}

/// Decrypts a `QENC` stream and returns `(stored_filename, plaintext_bytes)`.
pub fn decrypt_stream(
    reader: &mut impl Read,
    writer: &mut impl Write,
    password: &str,
    en: bool,
    cancel: &AtomicBool,
) -> Result<(String, u64), String> {
    if password.is_empty() {
        return Err(tr(en, "Zadej heslo pro dešifrování.", "Enter the password to decrypt."));
    }
    let mut header_bytes = [0u8; HEADER_LEN];
    reader.read_exact(&mut header_bytes).map_err(|_| {
        tr(
            en,
            "Soubor je příliš krátký nebo nejde o šifrovaný soubor QUANT.",
            "This file is too short or not a QUANT encrypted file.",
        )
    })?;
    let header = Header::decode(&header_bytes, en)?;
    let key = derive_key(password, &header.salt, header.kdf, en)?;

    let meta_ct = read_chunk(reader, 4096, en)?;
    let meta_plain = open(
        header.cipher,
        &key,
        &chunk_nonce(&header.nonce_prefix, 0),
        &chunk_aad(&header_bytes, 0, false),
        &meta_ct,
        en,
    )?;
    let stored_name = String::from_utf8(meta_plain).unwrap_or_default();

    let mut idx: u32 = 1;
    let mut total_written = 0u64;
    let mut next_len_buf = [0u8; 4];
    // Read chunk length ahead so we know whether the current chunk is final.
    let mut cur_len_res = read_full(reader, &mut next_len_buf).map_err(engine::err)?;
    if cur_len_res != 4 {
        return Err(tr(
            en,
            "Šifrovaný soubor je neúplný nebo poškozený.",
            "The encrypted file is truncated or corrupted.",
        ));
    }
    loop {
        check_cancel(cancel, en)?;
        let ct_len = u32::from_be_bytes(next_len_buf) as usize;
        if ct_len < TAG_LEN || ct_len > (header.chunk_size as usize).saturating_add(TAG_LEN) {
            return Err(tr(
                en,
                "Poškozená délka šifrovaného bloku.",
                "Corrupted encrypted block length.",
            ));
        }
        let mut ct = vec![0u8; ct_len];
        reader.read_exact(&mut ct).map_err(|_| {
            tr(
                en,
                "Šifrovaný soubor je neúplný nebo poškozený.",
                "The encrypted file is truncated or corrupted.",
            )
        })?;
        cur_len_res = read_full(reader, &mut next_len_buf).map_err(engine::err)?;
        let is_final = match cur_len_res {
            0 => true,
            4 => false,
            _ => {
                return Err(tr(
                    en,
                    "Šifrovaný soubor je neúplný nebo poškozený.",
                    "The encrypted file is truncated or corrupted.",
                ));
            }
        };
        let pt = open(
            header.cipher,
            &key,
            &chunk_nonce(&header.nonce_prefix, idx),
            &chunk_aad(&header_bytes, idx, is_final),
            &ct,
            en,
        )?;
        writer.write_all(&pt).map_err(engine::err)?;
        total_written = total_written.saturating_add(pt.len() as u64);
        if is_final {
            break;
        }
        idx = idx
            .checked_add(1)
            .ok_or_else(|| tr(en, "Poškozený index bloku.", "Corrupted chunk index."))?;
    }
    Ok((stored_name, total_written))
}

pub fn encrypt_text(text: &str, password: &str, cipher: Cipher, kdf: KdfParams, en: bool) -> Result<String, String> {
    let mut out = Vec::new();
    let cancel = AtomicBool::new(false);
    encrypt_stream(&mut text.as_bytes(), &mut out, password, cipher, "", kdf, en, &cancel)?;
    Ok(format!("{TEXT_PREFIX}{}", STANDARD.encode(out)))
}

pub fn decrypt_text(armored: &str, password: &str, en: bool) -> Result<String, String> {
    let compact: String = armored.chars().filter(|c| !c.is_whitespace()).collect();
    let body = compact.strip_prefix(TEXT_PREFIX).ok_or_else(|| {
        tr(
            en,
            "Text nezačíná označením QUANT-ENC-1:.",
            "Text does not start with the QUANT-ENC-1: prefix.",
        )
    })?;
    let bytes = STANDARD.decode(body).map_err(|_| {
        tr(
            en,
            "Šifrovaný text není platný Base64.",
            "The encrypted text is not valid Base64.",
        )
    })?;
    let mut plain = Vec::new();
    let cancel = AtomicBool::new(false);
    decrypt_stream(&mut bytes.as_slice(), &mut plain, password, en, &cancel)?;
    String::from_utf8(plain).map_err(|_| {
        tr(
            en,
            "Dešifrovaný obsah není platný text UTF-8.",
            "Decrypted data is not valid UTF-8 text.",
        )
    })
}

pub fn encrypt_file_action(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let src = plan.files.first().ok_or_else(|| tr(en, "Vyber soubor k zašifrování.", "Select a file to encrypt."))?;
    let file_name = src.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut reader = File::open(src).map_err(|e| format!("{}: {e}", src.display()))?;
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let temp_name = format!("{}.qenc", safe_stored_name(&file_name, "soubor"));
    let temp_path = temp.path().join(&temp_name);
    let mut writer = File::create(&temp_path).map_err(engine::err)?;
    let bytes = encrypt_stream(&mut reader, &mut writer, &plan.password, plan.cipher, &file_name, KdfParams::default(), en, cancel)?;
    drop(writer);
    let final_path = engine::publish(&temp_path, output)?;
    let cipher_name = match plan.cipher {
        Cipher::Aes256Gcm => "AES-256-GCM",
        Cipher::ChaCha20Poly1305 => "ChaCha20-Poly1305",
    };
    Ok(Out {
        text: format!(
            "{}: {}\n{}: {cipher_name} + Argon2id\n{}: {}",
            tr(en, "Zašifrovaný soubor", "Encrypted file"),
            final_path.file_name().unwrap_or_default().to_string_lossy(),
            tr(en, "Metoda", "Method"),
            tr(en, "Původní velikost", "Original size"),
            format_bytes(bytes, en),
        ),
        note: format!("{cipher_name} · {}", format_bytes(bytes, en)),
        extension: "qenc",
        files: vec![final_path],
        ..Default::default()
    })
}

pub fn decrypt_file_action(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let src = plan.files.first().ok_or_else(|| tr(en, "Vyber šifrovaný soubor (.qenc).", "Select an encrypted file (.qenc)."))?;
    let mut reader = File::open(src).map_err(|e| format!("{}: {e}", src.display()))?;
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let fallback = src
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| tr(en, "desifrovany", "decrypted"));
    let temp_raw = temp.path().join("payload.bin");
    let mut writer = File::create(&temp_raw).map_err(engine::err)?;
    let (stored_name, bytes) = decrypt_stream(&mut reader, &mut writer, &plan.password, en, cancel)?;
    drop(writer);
    let safe_name = safe_stored_name(&stored_name, &fallback);
    let named_temp = temp.path().join(&safe_name);
    fs::rename(&temp_raw, &named_temp).map_err(engine::err)?;
    let final_path = engine::publish(&named_temp, output)?;
    Ok(Out {
        text: format!(
            "{}: {}\n{}: {}",
            tr(en, "Dešifrovaný soubor", "Decrypted file"),
            final_path.file_name().unwrap_or_default().to_string_lossy(),
            tr(en, "Velikost", "Size"),
            format_bytes(bytes, en),
        ),
        note: format_bytes(bytes, en),
        extension: "txt",
        files: vec![final_path],
        ..Default::default()
    })
}

pub fn encrypt_text_action(plan: &Plan, en: bool) -> Result<Out, String> {
    if plan.text.is_empty() {
        return Err(tr(en, "Zadej text k zašifrování.", "Enter text to encrypt."));
    }
    let out = encrypt_text(&plan.text, &plan.password, plan.cipher, KdfParams::default(), en)?;
    let cipher_name = match plan.cipher {
        Cipher::Aes256Gcm => "AES-256-GCM",
        Cipher::ChaCha20Poly1305 => "ChaCha20-Poly1305",
    };
    Ok(Out {
        text: out,
        note: format!("{cipher_name} · Argon2id"),
        extension: "txt",
        ..Default::default()
    })
}

pub fn decrypt_text_action(plan: &Plan, en: bool) -> Result<Out, String> {
    if plan.text.trim().is_empty() {
        return Err(tr(en, "Vlož zašifrovaný text (QUANT-ENC-1:...).", "Paste encrypted text (QUANT-ENC-1:...)."));
    }
    let out = decrypt_text(&plan.text, &plan.password, en)?;
    Ok(Out {
        note: format!("{} {}", out.chars().count(), tr(en, "znaků", "chars")),
        text: out,
        extension: "txt",
        ..Default::default()
    })
}
