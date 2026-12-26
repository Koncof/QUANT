//! File and text checksums: MD5, SHA-1, SHA-256, SHA-384, SHA-512, BLAKE2b-512
//! and CRC32, plus comparison against expected hex digests or checksum lines.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{HashAlgo, Out, Plan, check_cancel, tr};
use blake2::Blake2b512;
use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha384, Sha512};
use std::{
    fs::File,
    io::Read,
    path::Path,
    sync::atomic::AtomicBool,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HashSet {
    pub md5: String,
    pub sha1: String,
    pub sha256: String,
    pub sha384: String,
    pub sha512: String,
    pub blake2b: String,
    pub crc32: String,
}

impl HashSet {
    pub fn get(&self, algo: HashAlgo) -> &str {
        match algo {
            HashAlgo::Md5 => &self.md5,
            HashAlgo::Sha1 => &self.sha1,
            HashAlgo::Sha256 => &self.sha256,
            HashAlgo::Sha384 => &self.sha384,
            HashAlgo::Sha512 => &self.sha512,
            HashAlgo::Blake2b => &self.blake2b,
            HashAlgo::Crc32 => &self.crc32,
            HashAlgo::All => &self.sha256,
        }
    }

    pub fn format(&self, algo: HashAlgo) -> String {
        match algo {
            HashAlgo::All => format!(
                "CRC32:       {}\nMD5:         {}\nSHA-1:       {}\nSHA-256:     {}\nSHA-384:     {}\nSHA-512:     {}\nBLAKE2b-512: {}",
                self.crc32, self.md5, self.sha1, self.sha256, self.sha384, self.sha512, self.blake2b
            ),
            HashAlgo::Md5 => format!("MD5: {}", self.md5),
            HashAlgo::Sha1 => format!("SHA-1: {}", self.sha1),
            HashAlgo::Sha256 => format!("SHA-256: {}", self.sha256),
            HashAlgo::Sha384 => format!("SHA-384: {}", self.sha384),
            HashAlgo::Sha512 => format!("SHA-512: {}", self.sha512),
            HashAlgo::Blake2b => format!("BLAKE2b-512: {}", self.blake2b),
            HashAlgo::Crc32 => format!("CRC32: {}", self.crc32),
        }
    }
}

pub fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub struct MultiHasher {
    md5: Md5,
    sha1: Sha1,
    sha256: Sha256,
    sha384: Sha384,
    sha512: Sha512,
    blake2b: Blake2b512,
    crc32: crc32fast::Hasher,
}

impl Default for MultiHasher {
    fn default() -> Self {
        Self::new()
    }
}

impl MultiHasher {
    pub fn new() -> Self {
        Self {
            md5: Md5::new(),
            sha1: Sha1::new(),
            sha256: Sha256::new(),
            sha384: Sha384::new(),
            sha512: Sha512::new(),
            blake2b: Blake2b512::new(),
            crc32: crc32fast::Hasher::new(),
        }
    }

    pub fn update(&mut self, data: &[u8]) {
        self.md5.update(data);
        self.sha1.update(data);
        self.sha256.update(data);
        self.sha384.update(data);
        self.sha512.update(data);
        self.blake2b.update(data);
        self.crc32.update(data);
    }

    pub fn finish(self) -> HashSet {
        HashSet {
            md5: hex_lower(&self.md5.finalize()),
            sha1: hex_lower(&self.sha1.finalize()),
            sha256: hex_lower(&self.sha256.finalize()),
            sha384: hex_lower(&self.sha384.finalize()),
            sha512: hex_lower(&self.sha512.finalize()),
            blake2b: hex_lower(&self.blake2b.finalize()),
            crc32: format!("{:08x}", self.crc32.finalize()),
        }
    }
}

pub fn hash_bytes(data: &[u8]) -> HashSet {
    let mut h = MultiHasher::new();
    h.update(data);
    h.finish()
}

pub fn hash_file(path: &Path, cancel: &AtomicBool, en: bool) -> Result<HashSet, String> {
    let mut f = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut h = MultiHasher::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        check_cancel(cancel, en)?;
        let n = f.read(&mut buf).map_err(|e| format!("{}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finish())
}

/// Extracts `(optional_tag, normalized_hex)` from a raw hash, BSD line or GNU checksum line.
pub fn parse_expected(raw: &str) -> Option<(Option<HashAlgo>, String)> {
    let line = raw.lines().map(str::trim).find(|l| !l.is_empty())?;
    // BSD format: SHA256 (file.txt) = abcd...
    if let Some((left, right)) = line.split_once('=') {
        let tag_word = left.split_whitespace().next().unwrap_or_default();
        let hex: String = right.chars().filter(|c| c.is_ascii_hexdigit()).collect();
        if !hex.is_empty() {
            return Some((tag_to_algo(tag_word), hex.to_ascii_lowercase()));
        }
    }
    // GNU format: abcd...  filename
    let first = line.split_whitespace().next().unwrap_or(line);
    let cleaned: String = first
        .trim_start_matches("0x")
        .trim_start_matches("0X")
        .chars()
        .filter(|c| *c != ':' && *c != '-')
        .collect();
    if cleaned.chars().all(|c| c.is_ascii_hexdigit()) && matches!(cleaned.len(), 8 | 32 | 40 | 64 | 96 | 128) {
        return Some((None, cleaned.to_ascii_lowercase()));
    }
    let hex_only: String = line.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    (!hex_only.is_empty()).then_some((None, hex_only.to_ascii_lowercase()))
}

fn tag_to_algo(tag: &str) -> Option<HashAlgo> {
    let norm = tag.to_ascii_uppercase().replace('-', "");
    match norm.as_str() {
        "CRC32" => Some(HashAlgo::Crc32),
        "MD5" => Some(HashAlgo::Md5),
        "SHA1" => Some(HashAlgo::Sha1),
        "SHA256" | "SHA2256" => Some(HashAlgo::Sha256),
        "SHA384" | "SHA2384" => Some(HashAlgo::Sha384),
        "SHA512" | "SHA2512" => Some(HashAlgo::Sha512),
        "BLAKE2" | "BLAKE2B" | "BLAKE2B512" => Some(HashAlgo::Blake2b),
        _ => None,
    }
}

pub fn compare_expected(hashes: &HashSet, expected_raw: &str, selected: HashAlgo, en: bool) -> Option<(bool, String)> {
    if expected_raw.trim().is_empty() {
        return None;
    }
    let Some((tag, hex)) = parse_expected(expected_raw) else {
        return Some((false, tr(en, "Očekávaná hodnota nevypadá jako platný hexadecimální otisk.", "Expected value does not look like a valid hex checksum.")));
    };
    let candidates: &[(&str, &str)] = match tag.or((selected != HashAlgo::All).then_some(selected)) {
        Some(HashAlgo::Crc32) => &[("CRC32", &hashes.crc32)],
        Some(HashAlgo::Md5) => &[("MD5", &hashes.md5)],
        Some(HashAlgo::Sha1) => &[("SHA-1", &hashes.sha1)],
        Some(HashAlgo::Sha256) => &[("SHA-256", &hashes.sha256)],
        Some(HashAlgo::Sha384) => &[("SHA-384", &hashes.sha384)],
        Some(HashAlgo::Sha512) => &[("SHA-512", &hashes.sha512)],
        Some(HashAlgo::Blake2b) => &[("BLAKE2b-512", &hashes.blake2b)],
        _ => &[
            ("CRC32", &hashes.crc32),
            ("MD5", &hashes.md5),
            ("SHA-1", &hashes.sha1),
            ("SHA-256", &hashes.sha256),
            ("SHA-384", &hashes.sha384),
            ("SHA-512", &hashes.sha512),
            ("BLAKE2b-512", &hashes.blake2b),
        ],
    };
    for (label, actual) in candidates {
        if constant_time_eq(actual.as_bytes(), hex.as_bytes()) {
            return Some((
                true,
                format!("✓ {} ({label})", tr(en, "SHODA", "MATCH")),
            ));
        }
    }
    Some((
        false,
        format!("✗ {} ({} {})", tr(en, "NESHODA", "MISMATCH"), tr(en, "délka hex:", "hex length:"), hex.len()),
    ))
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn run(plan: &Plan, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    if !plan.files.is_empty() {
        let mut sections = Vec::new();
        let mut ok_count = 0usize;
        let mut fail_count = 0usize;
        for path in &plan.files {
            check_cancel(cancel, en)?;
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let set = hash_file(path, cancel, en)?;
            let mut block = format!("=== {name} ===\n{}", set.format(plan.hash_algo));
            if let Some((matched, msg)) = compare_expected(&set, &plan.expected_hash, plan.hash_algo, en) {
                block.push_str(&format!("\n{msg}"));
                if matched {
                    ok_count += 1;
                } else {
                    fail_count += 1;
                }
            }
            sections.push(block);
        }
        let note = if ok_count + fail_count > 0 {
            format!("✓ {ok_count} · ✗ {fail_count}")
        } else {
            format!("{} {}", plan.files.len(), tr(en, "souborů", "files"))
        };
        return Ok(Out {
            text: sections.join("\n\n"),
            note,
            extension: "txt",
            ..Default::default()
        });
    }
    let set = hash_bytes(plan.text.as_bytes());
    let mut text = set.format(plan.hash_algo);
    let mut note = String::new();
    if let Some((_, msg)) = compare_expected(&set, &plan.expected_hash, plan.hash_algo, en) {
        text.push_str(&format!("\n\n{msg}"));
        note = msg;
    }
    Ok(Out {
        text,
        note,
        extension: "txt",
        ..Default::default()
    })
}
