//! Dummy file generator (zeros, pattern or random bytes), binary ASCII/UTF-16LE
//! strings extractor, and chunk-by-chunk Shannon entropy graph PNG renderer.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::DummyFill;
use crate::engine;
use image::{Rgba, RgbaImage};
use rand::{RngCore, SeedableRng, rngs::StdRng};
use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering::SeqCst},
};

pub fn create_dummy_file(size_bytes: u64, fill: DummyFill, output: &Path, cancel: &AtomicBool) -> Result<PathBuf, String> {
    let max_size = 512 * 1024 * 1024u64;
    if size_bytes == 0 || size_bytes > max_size {
        return Err(crate::form::tell("Velikost musí být od 1 bajtu do 512 MB.", "The size must be from 1 byte to 512 MB.").into());
    }
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let path = temp.path().join(format!("test-soubor-{size_bytes}B.bin"));
    let mut w = BufWriter::new(File::create(&path).map_err(engine::err)?);
    let mut buf = vec![0u8; 65_536];
    let mut rng = StdRng::seed_from_u64(0x51A4_D001);
    if fill == DummyFill::Pattern {
        for (i, b) in buf.iter_mut().enumerate() {
            *b = (i % 251) as u8;
        }
    }
    let mut rem = size_bytes;
    while rem > 0 {
        if cancel.load(SeqCst) {
            return Err(crate::form::tell("Zrušeno.", "Cancelled.").into());
        }
        let n = (rem.min(buf.len() as u64)) as usize;
        if fill == DummyFill::Random {
            rng.fill_bytes(&mut buf[..n]);
        }
        w.write_all(&buf[..n]).map_err(engine::err)?;
        rem -= n as u64;
    }
    w.flush().map_err(engine::err)?;
    drop(w);
    engine::publish(&path, output)
}

pub fn extract_strings(data: &[u8], min_len: usize, max_hits: usize) -> String {
    let min_l = min_len.clamp(3, 64);
    let limit = max_hits.clamp(10, 5_000);
    let mut hits = Vec::new();

    // ASCII printable runs
    let mut start = None;
    for (i, &b) in data.iter().enumerate() {
        if (0x20..=0x7E).contains(&b) {
            if start.is_none() { start = Some(i); }
        } else if let Some(s) = start.take() {
            if i - s >= min_l {
                hits.push(format!("0x{s:08x}  [A] {}", String::from_utf8_lossy(&data[s..i])));
                if hits.len() >= limit { break; }
            }
        }
    }
    if let Some(s) = start && data.len() - s >= min_l && hits.len() < limit {
        hits.push(format!("0x{s:08x}  [A] {}", String::from_utf8_lossy(&data[s..])));
    }

    // UTF-16LE ASCII runs (common in Windows PE binaries)
    if hits.len() < limit {
        let mut i = 0usize;
        let mut s_off: Option<usize> = None;
        let mut cur = String::new();
        while i + 1 < data.len() && hits.len() < limit {
            let (lo, hi) = (data[i], data[i + 1]);
            if hi == 0 && (0x20..=0x7E).contains(&lo) {
                if s_off.is_none() { s_off = Some(i); }
                cur.push(lo as char);
            } else {
                if let Some(so) = s_off.take() && cur.len() >= min_l {
                    hits.push(format!("0x{so:08x} [16] {cur}"));
                }
                cur.clear();
            }
            i += 2;
        }
        if let Some(so) = s_off && cur.len() >= min_l && hits.len() < limit {
            hits.push(format!("0x{so:08x} [16] {cur}"));
        }
    }

    if hits.is_empty() {
        crate::form::tell("Žádné čitelné řetězce nenalezeny.", "No readable text was found.").into()
    } else {
        crate::form::told!("Nalezeno {} řetězců (min délka {min_l}):\n\n{}", "Found {} strings (at least {min_l} long):\n\n{}", hits.len(), hits.join("\n"))
    }
}

pub fn shannon_entropy(chunk: &[u8]) -> f32 {
    if chunk.is_empty() {
        return 0.0;
    }
    let mut counts = [0u64; 256];
    for &b in chunk {
        counts[b as usize] += 1;
    }
    let total = chunk.len() as f64;
    let mut h = 0.0f64;
    for &c in &counts {
        if c > 0 {
            let p = c as f64 / total;
            h -= p * p.log2();
        }
    }
    h.clamp(0.0, 8.0) as f32
}

pub fn entropy_graph(data: &[u8], chunks_target: usize) -> (RgbaImage, String) {
    let total_ent = shannon_entropy(data);
    let n_chunks = chunks_target.clamp(8, 256).min(data.len().max(1));
    let chunk_sz = data.len().div_ceil(n_chunks).max(1);
    let values: Vec<f32> = if data.is_empty() {
        vec![0.0]
    } else {
        data.chunks(chunk_sz).map(shannon_entropy).collect()
    };

    let (w, h) = (640u32, 240u32);
    let mut img = RgbaImage::from_pixel(w, h, Rgba([22, 24, 32, 255]));
    let pad_b = 20u32;
    let plot_h = h - pad_b - 12;

    // Horizontal grid lines (2, 4, 6, 7.5 bits/byte)
    for level in [2.0f32, 4.0, 6.0, 7.5] {
        let gy = 12 + ((1.0 - level / 8.0) * plot_h as f32).round() as u32;
        let col = if (level - 7.5).abs() < 0.01 { Rgba([235, 90, 90, 255]) } else { Rgba([52, 56, 70, 255]) };
        for x in 10..w - 10 {
            if gy < h { img.put_pixel(x, gy, col); }
        }
    }

    let plot_w = (w - 20) as f32;
    let bar_w = (plot_w / values.len().max(1) as f32).max(1.0);
    let mut high_chunks = 0usize;
    for (i, &v) in values.iter().enumerate() {
        if v >= 7.5 { high_chunks += 1; }
        let x0 = (10.0 + i as f32 * bar_w).round() as u32;
        let x1 = (10.0 + (i + 1) as f32 * bar_w).round().max(x0 as f32 + 1.0) as u32;
        let bh = ((v / 8.0) * plot_h as f32).round() as u32;
        let col = if v >= 7.5 {
            Rgba([235, 88, 96, 255])
        } else if v >= 5.5 {
            Rgba([242, 188, 82, 255])
        } else {
            Rgba([72, 178, 245, 255])
        };
        for x in x0.min(w - 1)..x1.min(w - 1) {
            for y in (12 + plot_h).saturating_sub(bh)..(12 + plot_h).min(h) {
                img.put_pixel(x, y, col);
            }
        }
    }

    let summary = crate::form::told!(
        "Celková entropie: {total_ent:.3} bitů/bajt (max 8,000)\nPočet bloků: {} (velikost bloku ~{} B)\nBloky s vysokou entropií (≥ 7,5 — komprimované/šifrované): {high_chunks}/{}", "Entropy: {total_ent:.3} bits per byte (at most 8.000)\nBlocks: {} (about {} B each)\nBlocks with high entropy (≥ 7.5, compressed or encrypted): {high_chunks}/{}",
        values.len(),
        chunk_sz,
        values.len()
    );
    (img, summary)
}
