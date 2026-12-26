//! TTF/OTF font inspector with real glyph rendering for a Czech preview image,
//! plus RFC 1952 GZIP inspector (CRC32 + bounded sample preview) and POSIX TAR
//! archive viewer. Strictly bounds-checked against corrupted files.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use flate2::read::GzDecoder;
use image::{Rgba, RgbaImage};
use std::io::Read;

const CZECH_CHARS: &str = "áčďéěíňóřšťúůýžÁČĎÉĚÍŇÓŘŠŤÚŮÝŽ";
const SAMPLE_LINE: &str = "Příliš žluťoučký kůň úpěl ďábelské ódy";

fn read_u16_be(d: &[u8], off: usize) -> Option<u16> {
    let b = d.get(off..off.checked_add(2)?)?;
    Some(u16::from_be_bytes([b[0], b[1]]))
}
fn read_u32_be(d: &[u8], off: usize) -> Option<u32> {
    let b = d.get(off..off.checked_add(4)?)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn parse_sfnt_names(d: &[u8]) -> Vec<(u16, String)> {
    let Some(num_tables) = read_u16_be(d, 4) else { return Vec::new() };
    let mut name_off = None;
    let mut name_len = 0usize;
    for i in 0..usize::from(num_tables).min(128) {
        let off = 12 + i * 16;
        let Some(tag) = d.get(off..off + 4) else { break };
        if tag == b"name" {
            name_off = read_u32_be(d, off + 8).map(|v| v as usize);
            name_len = read_u32_be(d, off + 12).unwrap_or(0) as usize;
            break;
        }
    }
    let Some(base) = name_off else { return Vec::new() };
    let Some(tbl) = d.get(base..base.saturating_add(name_len).min(d.len())) else { return Vec::new() };
    let count = read_u16_be(tbl, 2).unwrap_or(0) as usize;
    let str_off = read_u16_be(tbl, 4).unwrap_or(0) as usize;
    let mut out = Vec::new();
    for i in 0..count.min(256) {
        let ro = 6 + i * 12;
        if ro + 12 > tbl.len() { break; }
        let plat = read_u16_be(tbl, ro).unwrap_or(0);
        let name_id = read_u16_be(tbl, ro + 6).unwrap_or(0);
        let len = read_u16_be(tbl, ro + 8).unwrap_or(0) as usize;
        let off = read_u16_be(tbl, ro + 10).unwrap_or(0) as usize;
        if !matches!(name_id, 0 | 1 | 2 | 4 | 5 | 9 | 13) { continue; }
        let Some(raw) = tbl.get(str_off.saturating_add(off)..str_off.saturating_add(off).saturating_add(len)) else { continue };
        let val = if plat == 3 || plat == 0 {
            let u: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            String::from_utf16_lossy(&u)
        } else {
            String::from_utf8_lossy(raw).into_owned()
        };
        if !val.trim().is_empty() && !out.iter().any(|(id, _)| *id == name_id && plat != 3) {
            if let Some(pos) = out.iter().position(|(id, _)| *id == name_id) {
                if plat == 3 { out[pos].1 = val.trim().to_owned(); }
            } else {
                out.push((name_id, val.trim().to_owned()));
            }
        }
    }
    out
}

pub fn inspect_font(data: &[u8]) -> Result<(String, RgbaImage), String> {
    if data.len() < 12 {
        return Err(crate::form::tell("Soubor je příliš krátký pro písmo TTF/OTF.", "The file is too short for a font.").into());
    }
    let sig = &data[..4];
    let kind = match sig {
        [0, 1, 0, 0] | b"true" => "TrueType (TTF)",
        b"OTTO" => "OpenType CFF (OTF)",
        b"ttcf" => return Err("Soubor je kolekce písem TTC (použij jednotlivé TTF/OTF).".into()),
        _ => return Err(crate::form::tell("Soubor nevypadá jako písmo TTF ani OTF.", "This does not look like a TTF or OTF font.").into()),
    };

    let font = FontArc::try_from_vec(data.to_vec())
        .map_err(|_| crate::form::tell("Písmo nelze načíst nebo je poškozené.", "The font can't be read or is damaged.").to_owned())?;
    let names = parse_sfnt_names(data);
    let label_of = |id: u16| match id {
        1 => "Rodina",
        2 => "Styl",
        4 => crate::form::tell("Celý název", "Full name"),
        5 => "Verze",
        9 => "Autor",
        0 => "Copyright",
        13 => "Licence",
        _ => "Info",
    };

    let missing_cz: Vec<char> = CZECH_CHARS
        .chars()
        .filter(|&c| font.glyph_id(c).0 == 0)
        .collect();

    let mut out = vec![
        crate::form::told!("Formát: {kind}", "Format: {kind}"),
        crate::form::told!("Počet glyfů: {}", "Glyphs: {}", font.glyph_count()),
        format!("Jednotek na em: {:.0}", font.units_per_em().unwrap_or(0.0)),
    ];
    for (id, val) in names {
        out.push(format!("{}: {val}", label_of(id)));
    }
    out.push(if missing_cz.is_empty() {
        crate::form::tell("Česká diakritika: kompletní (všech 30 znaků přítomno).", "Czech accents: complete (all 30 letters are there).").into()
    } else {
        crate::form::told!("Chybějící české znaky ({}): {}", "Missing Czech letters ({}): {}", missing_cz.len(), missing_cz.into_iter().collect::<String>())
    });

    // Render live preview using the inspected font itself.
    let (cw, ch) = (720u32, 160u32);
    let mut canvas = RgbaImage::from_pixel(cw, ch, Rgba([250, 250, 252, 255]));
    let lines = [
        (SAMPLE_LINE, 30.0f32, 24.0f32),
        (&CZECH_CHARS[..], 24.0, 74.0),
        ("0123456789  .,;:!?  @#%&*()", 20.0, 118.0),
    ];
    for (txt, size, y_top) in lines {
        let sc = font.as_scaled(PxScale::from(size));
        let base_y = y_top + sc.ascent();
        let mut pen_x = 18.0f32;
        let mut prev = None;
        for c in txt.chars() {
            let gid = sc.glyph_id(c);
            if let Some(p) = prev { pen_x += sc.kern(p, gid); }
            let g = gid.with_scale_and_position(sc.scale(), ab_glyph::point(pen_x, base_y));
            if let Some(og) = sc.font().outline_glyph(g) {
                let b = og.px_bounds();
                og.draw(|gx, gy, cov| {
                    let px = b.min.x as i32 + gx as i32;
                    let py = b.min.y as i32 + gy as i32;
                    if px >= 0 && py >= 0 && (px as u32) < cw && (py as u32) < ch {
                        let dst = canvas.get_pixel_mut(px as u32, py as u32);
                        let a = cov.clamp(0.0, 1.0);
                        for k in 0..3 {
                            dst[k] = (dst[k] as f32 * (1.0 - a) + 20.0 * a).round() as u8;
                        }
                    }
                });
            }
            pen_x += sc.h_advance(gid);
            prev = Some(gid);
            if pen_x > cw as f32 - 12.0 { break; }
        }
    }
    Ok((out.join("\n"), canvas))
}

pub fn inspect_gzip(data: &[u8]) -> Result<String, String> {
    if data.len() < 18 || data[0] != 0x1F || data[1] != 0x8B {
        return Err(crate::form::tell("Soubor není platný GZIP archiv.", "This is not a valid GZIP archive.").into());
    }
    let method = data[2];
    let flags = data[3];
    let mtime = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    let os = match data[9] {
        0 => "FAT", 3 => "Unix/Linux", 7 => "Mac", 11 => "NTFS", 255 => crate::form::tell("neznámý", "unknown"), _ => crate::form::tell("jiný", "other"),
    };
    let mut off = 10usize;
    if (flags & 0x04) != 0 {
        let xlen = data.get(off..off + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).unwrap_or(0);
        off = off.saturating_add(2 + xlen);
    }
    let read_zstr = |pos: &mut usize| -> Option<String> {
        let rest = data.get(*pos..)?;
        let end = rest.iter().position(|&b| b == 0)?;
        let s = String::from_utf8_lossy(&rest[..end]).into_owned();
        *pos += end + 1;
        Some(s)
    };
    let orig_name = if (flags & 0x08) != 0 { read_zstr(&mut off) } else { None };
    let comment = if (flags & 0x10) != 0 { read_zstr(&mut off) } else { None };
    let trailer_crc = u32::from_le_bytes([
        data[data.len() - 8], data[data.len() - 7], data[data.len() - 6], data[data.len() - 5],
    ]);
    let isize = u32::from_le_bytes([
        data[data.len() - 4], data[data.len() - 3], data[data.len() - 2], data[data.len() - 1],
    ]);

    // Bounded decompression test (reads up to 64 MiB safely to verify integrity & preview start).
    let mut dec = GzDecoder::new(data);
    let mut total = 0u64;
    let mut sample = Vec::new();
    let mut buf = [0u8; 8192];
    let mut hasher = crc32fast::Hasher::new();
    let mut truncated = false;
    let mut err_note = None;
    loop {
        match dec.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                hasher.update(&buf[..n]);
                if sample.len() < 512 {
                    let take = n.min(512 - sample.len());
                    sample.extend_from_slice(&buf[..take]);
                }
                total = total.saturating_add(n as u64);
                if total > 64 * 1024 * 1024 {
                    truncated = true;
                    break;
                }
            }
            Err(e) => {
                err_note = Some(crate::form::told!("Chyba rozbalení: {e}", "Unpacking failed: {e}"));
                break;
            }
        }
    }
    let crc_calc = hasher.finalize();
    let crc_status = if truncated {
        crate::form::tell("přeskočeno (soubor > 64 MB)", "skipped (file over 64 MB)").into()
    } else if let Some(e) = err_note {
        e
    } else if crc_calc == trailer_crc {
        format!("OK (0x{crc_calc:08x})")
    } else {
        crate::form::told!("CHYBA! vypočteno 0x{crc_calc:08x}, v hlavičce 0x{trailer_crc:08x}", "ERROR! computed 0x{crc_calc:08x}, the header has 0x{trailer_crc:08x}")
    };

    let mut out = vec![
        crate::form::tell("Formát: GZIP (RFC 1952)", "Format: GZIP (RFC 1952)").into(),
        crate::form::told!("Metoda komprese: {}", "Compression: {}", if method == 8 { "Deflate" } else { crate::form::tell("jiná", "other") }),
        format!("OS: {os}, mtime (Unix): {mtime}"),
        crate::form::told!("Velikost archivu: {} B", "Archive size: {} B", data.len()),
        crate::form::told!("Rozbalená velikost (ISIZE mod 2³²): {isize} B (skutečně přečteno: {total} B)", "Unpacked size (ISIZE mod 2³²): {isize} B (really read: {total} B)"),
        crate::form::told!("Kontrola CRC-32: {crc_status}", "CRC-32 check: {crc_status}"),
    ];
    if let Some(n) = orig_name { out.push(crate::form::told!("Původní název: {n}", "Original name: {n}")); }
    if let Some(c) = comment { out.push(crate::form::told!("Komentář: {c}", "Comment: {c}")); }
    if !sample.is_empty() {
        let preview = String::from_utf8_lossy(&sample)
            .chars()
            .map(|c| if c.is_control() && c != '\n' && c != '\t' { '.' } else { c })
            .collect::<String>();
        out.push(crate::form::told!("\n=== Náhled začátku ({} B) ===\n{preview}", "\n=== Beginning ({} B) ===\n{preview}", sample.len()));
    }
    Ok(out.join("\n"))
}

fn parse_octal(bytes: &[u8]) -> Option<u64> {
    let s = std::str::from_utf8(bytes).ok()?.trim_matches(|c: char| c == '\0' || c == ' ');
    if s.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(s, 8).ok()
}

pub fn inspect_tar(data: &[u8]) -> Result<String, String> {
    if data.len() < 512 {
        return Err(crate::form::tell("Soubor je příliš krátký pro TAR archiv.", "The file is too short for a TAR archive.").into());
    }
    let mut off = 0usize;
    let mut entries = Vec::new();
    let mut total_size = 0u64;
    let mut saw_any = false;

    while off + 512 <= data.len() && entries.len() < 5_000 {
        let hdr = &data[off..off + 512];
        if hdr.iter().all(|&b| b == 0) {
            break;
        }
        // Verify ustar checksum if present
        let stored_chk = parse_octal(&hdr[148..156]).unwrap_or(u64::MAX);
        let calc_chk: u64 = hdr
            .iter()
            .enumerate()
            .map(|(i, &b)| if (148..156).contains(&i) { 32u64 } else { u64::from(b) })
            .sum();
        if stored_chk != calc_chk {
            if !saw_any {
                return Err(crate::form::tell("Soubor není platný TAR archiv (neplatný kontrolní součet hlavičky).", "This is not a valid TAR archive (wrong checksum of the header).").into());
            }
            entries.push(crate::form::tell("[VAROVÁNÍ] Další hlavička má neplatný kontrolní součet — čtení ukončeno.", "[WARNING] The next header has a wrong checksum, reading ended.").into());
            break;
        }
        saw_any = true;
        let name_end = hdr[..100].iter().position(|&b| b == 0).unwrap_or(100);
        let name = String::from_utf8_lossy(&hdr[..name_end]);
        let pref_end = hdr[345..500].iter().position(|&b| b == 0).unwrap_or(155);
        let prefix = String::from_utf8_lossy(&hdr[345..345 + pref_end]);
        let full_name = if prefix.is_empty() { name.into_owned() } else { format!("{prefix}/{name}") };
        let size = parse_octal(&hdr[124..136]).unwrap_or(0);
        let mode = parse_octal(&hdr[100..108]).unwrap_or(0);
        let kind = match hdr[156] {
            b'5' => "DIR",
            b'1' => "HLINK",
            b'2' => "SYMLINK",
            _ => "FILE",
        };
        total_size = total_size.saturating_add(size);
        let danger = if full_name.contains("..") || full_name.starts_with('/') { crate::form::tell(" [NEBEZPEČNÁ CESTA!]", " [DANGEROUS PATH!]") } else { "" };
        entries.push(format!("[{kind:<7}] {:04o}  {size:>10} B  {full_name}{danger}", mode & 0o7777));

        let blocks = size.div_ceil(512);
        let Some(skip) = 512usize.checked_add(usize::try_from(blocks.saturating_mul(512)).unwrap_or(usize::MAX)) else {
            break;
        };
        off = off.saturating_add(skip);
    }

    if !saw_any {
        return Err(crate::form::tell("TAR archiv neobsahuje žádné položky.", "The TAR archive has no items.").into());
    }
    Ok(crate::form::told!(
        "Formát: TAR ({} položek, součet velikostí: {total_size} B)\n\n{}", "Format: TAR ({} items, {total_size} B in total)\n\n{}",
        entries.len(),
        entries.join("\n")
    ))
}
