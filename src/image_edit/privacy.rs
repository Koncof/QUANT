//! Privacy tools: irreversible blackout/blur/pixelate redaction, EXIF reader
//! (JPEG/PNG/WebP TIFF IFD), lossless metadata stripping, and lossless GPS
//! removal (zeroing the GPS IFD inside JPEG APP1 segments).
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{
    Action, NormRect, Out, OutputFormat, Plan, RedactMode, check_cancel, load_image, preview_cap,
    save_bytes, save_rgba, stem_of, tr,
};
use image::{Rgba, RgbaImage, imageops};
use std::{fs, path::Path, sync::atomic::AtomicBool};

pub fn apply_redact(img: &RgbaImage, rects: &[NormRect], mode: RedactMode) -> RgbaImage {
    let mut out = img.clone();
    let (iw, ih) = out.dimensions();
    for r in rects {
        let (x, y, w, h) = r.to_pixels(iw, ih);
        match mode {
            RedactMode::Blackout => {
                for py in y..y + h {
                    for px in x..x + w {
                        out.put_pixel(px, py, Rgba([0, 0, 0, 255]));
                    }
                }
            }
            RedactMode::Pixelate => {
                let block = (w.min(h) / 6).clamp(8, 28);
                let crop = imageops::crop_imm(&out, x, y, w, h).to_image();
                let small = imageops::resize(&crop, (w / block).max(1), (h / block).max(1), imageops::FilterType::Triangle);
                let pix = imageops::resize(&small, w, h, imageops::FilterType::Nearest);
                imageops::overlay(&mut out, &pix, i64::from(x), i64::from(y));
            }
            RedactMode::Blur => {
                let crop = imageops::crop_imm(&out, x, y, w, h).to_image();
                let sigma = (w.min(h) as f32 * 0.14).clamp(6.0, 28.0);
                let blurred = imageops::blur(&crop, sigma);
                imageops::overlay(&mut out, &blurred, i64::from(x), i64::from(y));
            }
        }
    }
    out
}

/// Finds JPEG APP1 `Exif\0\0` payload slice offsets `(start, len)`.
fn find_jpeg_segments(data: &[u8]) -> Vec<(u8, usize, usize)> {
    let mut segs = Vec::new();
    if data.len() < 4 || data[0] != 0xff || data[1] != 0xd8 {
        return segs;
    }
    let mut pos = 2usize;
    while pos + 4 <= data.len() && data[pos] == 0xff {
        while pos < data.len() && data[pos] == 0xff {
            pos += 1;
        }
        if pos >= data.len() { break; }
        let marker = data[pos];
        pos += 1;
        if marker == 0xda || marker == 0xd9 {
            break; // Start of scan / end of image
        }
        if matches!(marker, 0x01 | 0xd0..=0xd7) {
            continue;
        }
        if pos + 2 > data.len() { break; }
        let len = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize;
        if len < 2 || pos + len > data.len() {
            break;
        }
        segs.push((marker, pos - 2, pos + len));
        pos += len;
    }
    segs
}

/// Losslessly strips EXIF/XMP/IPTC/comments from a JPEG while keeping image data intact.
pub fn strip_jpeg_metadata(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 4 || data[0] != 0xff || data[1] != 0xd8 {
        return None;
    }
    let mut out = Vec::with_capacity(data.len());
    out.extend_from_slice(&data[0..2]);
    let mut pos = 2usize;
    while pos + 2 <= data.len() {
        if data[pos] != 0xff {
            out.extend_from_slice(&data[pos..]);
            return Some(out);
        }
        let start = pos;
        while pos < data.len() && data[pos] == 0xff {
            pos += 1;
        }
        if pos >= data.len() { break; }
        let marker = data[pos];
        pos += 1;
        if marker == 0xda || marker == 0xd9 {
            out.extend_from_slice(&data[start..]);
            return Some(out);
        }
        if matches!(marker, 0x01 | 0xd0..=0xd7) {
            out.extend_from_slice(&data[start..pos]);
            continue;
        }
        if pos + 2 > data.len() { break; }
        let len = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize;
        if len < 2 || pos + len > data.len() { break; }
        let end = pos + len;
        // Drop APP1 (EXIF/XMP), APP13 (IPTC/Photoshop), and COM comments.
        let drop = matches!(marker, 0xe1 | 0xed | 0xfe);
        if !drop {
            out.extend_from_slice(&data[start..end]);
        }
        pos = end;
    }
    Some(out)
}

/// Losslessly strips PNG metadata chunks (`eXIf`, `tEXt`, `iTXt`, `zTXt`, `tIME`).
pub fn strip_png_metadata(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 8 || &data[0..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let mut out = Vec::with_capacity(data.len());
    out.extend_from_slice(&data[0..8]);
    let mut pos = 8usize;
    while pos + 12 <= data.len() {
        let len = u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        let kind = &data[pos + 4..pos + 8];
        let end = pos.checked_add(12)?.checked_add(len)?;
        if end > data.len() { break; }
        let drop = matches!(kind, b"eXIf" | b"tEXt" | b"iTXt" | b"zTXt" | b"tIME");
        if !drop {
            out.extend_from_slice(&data[pos..end]);
        }
        pos = end;
    }
    Some(out)
}

/// Losslessly zeros out and disconnects the GPS IFD inside JPEG EXIF APP1 segments.
/// Returns `(patched_bytes, removed_gps_found)`.
pub fn strip_jpeg_gps(data: &[u8]) -> Option<(Vec<u8>, bool)> {
    if data.len() < 4 || data[0] != 0xff || data[1] != 0xd8 {
        return None;
    }
    let mut out = data.to_vec();
    let segs = find_jpeg_segments(data);
    let mut removed = false;
    for (marker, start, end) in segs {
        if marker != 0xe1 || end - start < 14 {
            continue;
        }
        let payload_start = start + 4;
        if &out[payload_start..payload_start + 6] != b"Exif\0\0" {
            continue;
        }
        let tiff_start = payload_start + 6;
        let tiff = &data[tiff_start..end];
        if tiff.len() < 8 { continue; }
        let le = match &tiff[0..2] {
            b"II" => true,
            b"MM" => false,
            _ => continue,
        };
        let u16_at = |b: &[u8], off: usize| -> Option<u16> {
            let s = b.get(off..off + 2)?;
            Some(if le { u16::from_le_bytes([s[0], s[1]]) } else { u16::from_be_bytes([s[0], s[1]]) })
        };
        let u32_at = |b: &[u8], off: usize| -> Option<u32> {
            let s = b.get(off..off + 4)?;
            Some(if le { u32::from_le_bytes([s[0], s[1], s[2], s[3]]) } else { u32::from_be_bytes([s[0], s[1], s[2], s[3]]) })
        };
        let Some(ifd0) = u32_at(tiff, 4).map(|v| v as usize) else { continue };
        let Some(count) = u16_at(tiff, ifd0).map(|v| v as usize) else { continue };
        for i in 0..count {
            let entry_off = ifd0 + 2 + i * 12;
            let Some(tag) = u16_at(tiff, entry_off) else { break };
            if tag == 0x8825 {
                // GPS IFD pointer found: wipe the GPS IFD entries and clear the pointer.
                if let Some(gps_off) = u32_at(tiff, entry_off + 8).map(|v| v as usize)
                    && let Some(gcount) = u16_at(tiff, gps_off).map(|v| v as usize)
                {
                    let gps_end = gps_off
                        .saturating_add(2)
                        .saturating_add(gcount.saturating_mul(12))
                        .saturating_add(4)
                        .min(tiff.len());
                    for j in gps_off..gps_end {
                        out[tiff_start + j] = 0;
                    }
                }
                for j in entry_off..(entry_off + 12).min(tiff.len()) {
                    out[tiff_start + j] = 0;
                }
                removed = true;
            }
        }
    }
    Some((out, removed))
}

#[derive(Clone, Debug, Default)]
pub struct ExifSummary {
    pub tags: Vec<(String, String)>,
    pub has_gps: bool,
}

fn read_tiff_ifd(tiff: &[u8], le: bool, offset: usize, is_gps: bool, depth: usize, out: &mut ExifSummary) {
    if depth > 4 {
        return;
    }
    let u16_at = |off: usize| -> Option<u16> {
        let s = tiff.get(off..off + 2)?;
        Some(if le { u16::from_le_bytes([s[0], s[1]]) } else { u16::from_be_bytes([s[0], s[1]]) })
    };
    let u32_at = |off: usize| -> Option<u32> {
        let s = tiff.get(off..off + 4)?;
        Some(if le { u32::from_le_bytes([s[0], s[1], s[2], s[3]]) } else { u32::from_be_bytes([s[0], s[1], s[2], s[3]]) })
    };
    let read_ascii = |val_off: usize, count: usize| -> Option<String> {
        let end = val_off.checked_add(count)?;
        let slice = tiff.get(val_off..end)?;
        let s = String::from_utf8_lossy(slice).trim_end_matches('\0').trim().to_owned();
        (!s.is_empty()).then_some(s)
    };
    let read_rational = |val_off: usize| -> Option<String> {
        let n = u32_at(val_off)?;
        let d = u32_at(val_off + 4)?;
        if d == 0 { return None; }
        Some(format!("{:.2}", n as f64 / d as f64))
    };
    let Some(count) = u16_at(offset).map(|v| v as usize) else { return };
    for i in 0..count.min(200) {
        let e = offset + 2 + i * 12;
        let (Some(tag), Some(ty), Some(cnt)) = (u16_at(e), u16_at(e + 2), u32_at(e + 4)) else { break };
        if tag == 0 { continue; }
        if !is_gps && tag == 0x8769
            && let Some(sub) = u32_at(e + 8)
        {
            read_tiff_ifd(tiff, le, sub as usize, false, depth + 1, out);
            continue;
        }
        if !is_gps && tag == 0x8825
            && let Some(sub) = u32_at(e + 8)
        {
            out.has_gps = true;
            read_tiff_ifd(tiff, le, sub as usize, true, depth + 1, out);
            continue;
        }
        let name = if is_gps {
            match tag {
                0x0001 => "GPS Latitude Ref",
                0x0002 => "GPS Latitude",
                0x0003 => "GPS Longitude Ref",
                0x0004 => "GPS Longitude",
                0x0006 => "GPS Altitude",
                _ => continue,
            }
        } else {
            match tag {
                0x010f => "Make",
                0x0110 => "Model",
                0x0112 => "Orientation",
                0x0131 => "Software",
                0x0132 => "DateTime",
                0x013b => "Artist",
                0x8298 => "Copyright",
                0x829a => "ExposureTime",
                0x829d => "FNumber",
                0x8827 => "ISO",
                0x9003 => "DateTimeOriginal",
                0x920a => "FocalLength",
                _ => continue,
            }
        };
        let value = match ty {
            2 => {
                let off = if cnt <= 4 { e + 8 } else { u32_at(e + 8).unwrap_or(0) as usize };
                read_ascii(off, cnt as usize)
            }
            3 => u16_at(e + 8).map(|v| v.to_string()),
            4 => u32_at(e + 8).map(|v| v.to_string()),
            5 => {
                let off = u32_at(e + 8).unwrap_or(0) as usize;
                if is_gps && cnt == 3 {
                    let deg = u32_at(off).zip(u32_at(off + 4)).filter(|(_, d)| *d != 0).map(|(n, d)| n as f64 / d as f64);
                    let min = u32_at(off + 8).zip(u32_at(off + 12)).filter(|(_, d)| *d != 0).map(|(n, d)| n as f64 / d as f64);
                    let sec = u32_at(off + 16).zip(u32_at(off + 20)).filter(|(_, d)| *d != 0).map(|(n, d)| n as f64 / d as f64);
                    match (deg, min, sec) {
                        (Some(d), Some(m), Some(s)) => Some(format!("{d:.0}° {m:.0}' {s:.2}\"")),
                        _ => None,
                    }
                } else {
                    read_rational(off)
                }
            }
            _ => None,
        };
        if let Some(v) = value {
            out.tags.push((name.to_owned(), v));
        }
    }
}

pub fn parse_exif(data: &[u8]) -> ExifSummary {
    let mut summary = ExifSummary::default();
    if data.starts_with(&[0xff, 0xd8]) {
        for (marker, start, end) in find_jpeg_segments(data) {
            if marker == 0xe1 && end - start >= 14 && &data[start + 4..start + 10] == b"Exif\0\0" {
                let tiff = &data[start + 10..end];
                if tiff.len() >= 8 {
                    let le = &tiff[0..2] == b"II";
                    let mm = &tiff[0..2] == b"MM";
                    if le || mm {
                        let off = if le {
                            u32::from_le_bytes([tiff[4], tiff[5], tiff[6], tiff[7]])
                        } else {
                            u32::from_be_bytes([tiff[4], tiff[5], tiff[6], tiff[7]])
                        } as usize;
                        read_tiff_ifd(tiff, le, off, false, 0, &mut summary);
                    }
                }
            }
        }
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        let mut pos = 8usize;
        while pos + 12 <= data.len() {
            let len = u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
            let kind = &data[pos + 4..pos + 8];
            let Some(end) = pos.checked_add(12).and_then(|v| v.checked_add(len)) else { break };
            if end > data.len() { break; }
            let body = &data[pos + 8..pos + 8 + len];
            if kind == b"eXIf" && body.len() >= 8 {
                let le = &body[0..2] == b"II";
                let mm = &body[0..2] == b"MM";
                if le || mm {
                    let off = if le {
                        u32::from_le_bytes([body[4], body[5], body[6], body[7]])
                    } else {
                        u32::from_be_bytes([body[4], body[5], body[6], body[7]])
                    } as usize;
                    read_tiff_ifd(body, le, off, false, 0, &mut summary);
                }
            } else if kind == b"tEXt"
                && let Some(nul) = body.iter().position(|&b| b == 0)
            {
                let k = String::from_utf8_lossy(&body[..nul]).into_owned();
                let v = String::from_utf8_lossy(&body[nul + 1..]).into_owned();
                summary.tags.push((k, v));
            }
            pos = end;
        }
    }
    summary
}

pub fn run(plan: &Plan, output: &Path, save: bool, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let first = plan.files.first().ok_or_else(|| tr(en, "Vyber obrázek.", "Select an image."))?;
    check_cancel(cancel, en)?;
    match plan.action {
        Action::Redact => {
            let src = load_image(first, en)?;
            let out = apply_redact(&src, &plan.redact_rects, plan.redact_mode);
            let mut saved = Vec::new();
            if save {
                saved.push(save_rgba(&out, &format!("{} - redacted", stem_of(first)), plan.output_format, output)?);
            }
            Ok(Out {
                preview: Some(preview_cap(&out, 900)),
                note: format!("{} {}", plan.redact_rects.len(), tr(en, "oblastí", "regions")),
                extension: super::format_ext(plan.output_format),
                files: saved,
                ..Default::default()
            })
        }
        Action::ExifView => {
            let bytes = fs::read(first).map_err(|e| format!("{}: {e}", first.display()))?;
            let summary = parse_exif(&bytes);
            let preview = load_image(first, en).ok().map(|i| preview_cap(&i, 640));
            let text = if summary.tags.is_empty() {
                tr(en, "Žádná EXIF metadata nebyla nalezena.", "No EXIF metadata found.")
            } else {
                let mut lines: Vec<String> = summary.tags.iter().map(|(k, v)| format!("{k}: {v}")).collect();
                if summary.has_gps {
                    lines.insert(0, format!("⚠ {}", tr(en, "Obrázek obsahuje GPS souřadnice!", "This image contains GPS coordinates!")));
                }
                lines.join("\n")
            };
            Ok(Out {
                preview,
                text,
                note: format!("{} {}", summary.tags.len(), tr(en, "štítků", "tags")),
                extension: "txt",
                ..Default::default()
            })
        }
        Action::StripMetadata => {
            let slice: &[std::path::PathBuf] = if save { &plan.files } else { &plan.files[..1] };
            let mut saved = Vec::new();
            let mut preview = None;
            for path in slice {
                check_cancel(cancel, en)?;
                let raw = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
                let ext = path.extension().and_then(|s| s.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
                let cleaned = if let Some(c) = strip_jpeg_metadata(&raw) {
                    (c, "jpg")
                } else if let Some(c) = strip_png_metadata(&raw) {
                    (c, "png")
                } else {
                    let img = load_image(path, en)?;
                    let bytes = super::encode_image_bytes(&img, OutputFormat::Png, 90)?;
                    let _ = ext;
                    (bytes, "png")
                };
                if save {
                    saved.push(save_bytes(&cleaned.0, &format!("{} - clean", stem_of(path)), cleaned.1, output)?);
                }
                if preview.is_none() {
                    preview = image::load_from_memory(&cleaned.0).ok().map(|d| preview_cap(&d.into_rgba8(), 640));
                }
            }
            Ok(Out {
                preview,
                text: tr(en, "Metadata (EXIF, XMP, IPTC, komentáře) odstraněna beze ztráty kvality u JPG/PNG.", "Metadata (EXIF, XMP, IPTC, comments) stripped losslessly for JPG/PNG."),
                note: if save { format!("{} {}", saved.len(), tr(en, "uloženo", "saved")) } else { String::new() },
                extension: "png",
                files: saved,
                ..Default::default()
            })
        }
        Action::StripGps => {
            let slice: &[std::path::PathBuf] = if save { &plan.files } else { &plan.files[..1] };
            let mut saved = Vec::new();
            let mut found_any = false;
            let mut preview = None;
            for path in slice {
                check_cancel(cancel, en)?;
                let raw = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
                let (cleaned, ext, had_gps) = if let Some((patched, had)) = strip_jpeg_gps(&raw) {
                    (patched, "jpg", had)
                } else {
                    let img = load_image(path, en)?;
                    let bytes = super::encode_image_bytes(&img, OutputFormat::Png, 90)?;
                    (bytes, "png", parse_exif(&raw).has_gps)
                };
                found_any |= had_gps;
                if save {
                    saved.push(save_bytes(&cleaned, &format!("{} - no-gps", stem_of(path)), ext, output)?);
                }
                if preview.is_none() {
                    preview = image::load_from_memory(&cleaned).ok().map(|d| preview_cap(&d.into_rgba8(), 640));
                }
            }
            let msg = if found_any {
                tr(en, "GPS souřadnice byly odstraněny.", "GPS coordinates were removed.")
            } else {
                tr(en, "Soubor neobsahoval GPS údaje.", "The file had no GPS data.")
            };
            Ok(Out {
                preview,
                text: msg.clone(),
                note: msg,
                extension: "jpg",
                files: saved,
                ..Default::default()
            })
        }
        _ => Err(tr(en, "Neznámá akce.", "Unknown action.")),
    }
}
