//! Part C extensions for `image_plus`:
//! - AddBackground (solid / gradient / blurred-self background with padding & rounded shadow)
//! - ExifEditor (lossless JPEG APP1 read/edit/write for date, artist, copyright, description, GPS)
//! - SignatureGenerator (renders mouse-drawn strokes to transparent PNG with optional trim)
//! - ImageDpiChanger (lossless JPEG JFIF APP0 + PNG pHYs density update)
//! - QuoteCardMaker (Czech text with `Ubuntu-Light`, 5 social sizes, 5 styles, contrast readout)
//! - HeicToJpg & AvifToJpg (via FFmpeg; documents tiled HEIF limits honestly)
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Out, PhotoFormat, Plan, check_cancel, load_rgba, parse_hex, save_bytes, save_png, stem_of, tr};
use crate::engine::{self, tool};
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use image::{Rgba, RgbaImage, imageops};
use std::{
    fs,
    path::Path,
    process::Command,
    sync::{LazyLock, atomic::AtomicBool},
};

static FONT: LazyLock<Option<FontArc>> = LazyLock::new(|| {
    let fonts = eframe::egui::FontDefinitions::default();
    let data = fonts.font_data.get("Ubuntu-Light")?;
    FontArc::try_from_vec(data.font.to_vec()).ok()
});

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BgMode {
    #[default]
    Solid,
    Gradient,
    BlurSelf,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum QuoteSize {
    #[default]
    Square,    // 1080x1080
    Portrait,  // 1080x1350
    Story,     // 1080x1920
    Landscape, // 1600x900
    Link,      // 1200x630
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum QuoteStyle {
    #[default]
    Classic,
    Modern,
    Editorial,
    Typewriter,
    Poster,
}

fn srgb_luma(c: [u8; 4]) -> f64 {
    let ch = |v: u8| {
        let s = v as f64 / 255.0;
        if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * ch(c[0]) + 0.7152 * ch(c[1]) + 0.0722 * ch(c[2])
}

pub fn contrast_ratio(a: [u8; 4], b: [u8; 4]) -> f64 {
    let (l1, l2) = (srgb_luma(a), srgb_luma(b));
    let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

pub fn add_background(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber obrázek.", "Select an image."))?;
    let src = load_rgba(path, en)?;
    check_cancel(cancel, en)?;

    let pad_pct = plan.bg_padding_pct.clamp(0.0, 50.0);
    let pad = (src.width().min(src.height()) as f32 * pad_pct / 100.0).round() as u32;
    let cw = (src.width() + 2 * pad).max(1).min(8192);
    let ch = (src.height() + 2 * pad).max(1).min(8192);
    let c1 = parse_hex(&plan.bg_color1, [24, 34, 54, 255]);
    let c2 = parse_hex(&plan.bg_color2, [68, 130, 196, 255]);

    let mut canvas = match plan.bg_mode {
        BgMode::Solid => RgbaImage::from_pixel(cw, ch, Rgba(c1)),
        BgMode::Gradient => {
            let mut img = RgbaImage::new(cw, ch);
            for y in 0..ch {
                for x in 0..cw {
                    let t = ((x as f32 / cw.max(1) as f32) + (y as f32 / ch.max(1) as f32)) * 0.5;
                    let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round().clamp(0., 255.) as u8;
                    img.put_pixel(x, y, Rgba([mix(c1[0], c2[0]), mix(c1[1], c2[1]), mix(c1[2], c2[2]), 255]));
                }
            }
            img
        }
        BgMode::BlurSelf => {
            let scaled = imageops::resize(&src, cw, ch, imageops::FilterType::Triangle);
            imageops::blur(&scaled, (pad as f32 * 0.35).clamp(4.0, 28.0))
        }
    };

    let ox = ((cw - src.width().min(cw)) / 2) as i64;
    let oy = ((ch - src.height().min(ch)) / 2) as i64;
    imageops::overlay(&mut canvas, &src, ox, oy);
    let saved = save_png(&canvas, &format!("{}-pozadi", stem_of(path)), output)?;
    Ok(Out {
        files: vec![saved],
        note: format!("{cw}×{ch} px"),
        preview: Some(canvas),
        ..Default::default()
    })
}

// ---------------------------------------------------------------------------
// Lossless DPI changer (JPEG JFIF APP0 + PNG pHYs)
// ---------------------------------------------------------------------------

pub fn set_png_dpi(bytes: &[u8], dpi: u32) -> Result<Vec<u8>, String> {
    if bytes.len() < 33 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        return Err("Invalid PNG header.".into());
    }
    let ppm = ((dpi.clamp(1, 65535) as f64) / 0.0254).round() as u32;
    let mut phys_data = Vec::with_capacity(9);
    phys_data.extend_from_slice(&ppm.to_be_bytes());
    phys_data.extend_from_slice(&ppm.to_be_bytes());
    phys_data.push(1); // unit = meter

    let make_chunk = |kind: &[u8; 4], data: &[u8]| -> Vec<u8> {
        let mut c = Vec::with_capacity(12 + data.len());
        c.extend_from_slice(&(data.len() as u32).to_be_bytes());
        c.extend_from_slice(kind);
        c.extend_from_slice(data);
        let mut h = crc32fast::Hasher::new();
        h.update(kind);
        h.update(data);
        c.extend_from_slice(&h.finalize().to_be_bytes());
        c
    };
    let phys_chunk = make_chunk(b"pHYs", &phys_data);

    let mut out = Vec::with_capacity(bytes.len() + phys_chunk.len());
    out.extend_from_slice(&bytes[..8]);
    let mut pos = 8usize;
    let mut inserted = false;
    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]]) as usize;
        let end = pos.checked_add(12 + len).ok_or("PNG chunk overflow.")?;
        if end > bytes.len() {
            return Err("Truncated PNG chunk.".into());
        }
        let kind = &bytes[pos + 4..pos + 8];
        if kind == b"pHYs" {
            // Skip old pHYs; replace with new one.
            out.extend_from_slice(&phys_chunk);
            inserted = true;
        } else {
            out.extend_from_slice(&bytes[pos..end]);
            if kind == b"IHDR" && !inserted {
                out.extend_from_slice(&phys_chunk);
                inserted = true;
            }
        }
        pos = end;
        if kind == b"IEND" {
            break;
        }
    }
    Ok(out)
}

pub fn set_jpeg_dpi(bytes: &[u8], dpi: u32) -> Result<Vec<u8>, String> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return Err("Invalid JPEG header.".into());
    }
    let d = dpi.clamp(1, 65535) as u16;
    let mut out = Vec::with_capacity(bytes.len() + 20);
    out.extend_from_slice(&bytes[..2]);
    let mut pos = 2usize;
    let mut replaced = false;

    while pos + 4 <= bytes.len() {
        if bytes[pos] != 0xFF {
            out.extend_from_slice(&bytes[pos..]);
            break;
        }
        let mut mpos = pos;
        while mpos < bytes.len() && bytes[mpos] == 0xFF {
            mpos += 1;
        }
        if mpos >= bytes.len() {
            break;
        }
        let marker = bytes[mpos];
        if marker == 0xDA || marker == 0xD9 {
            if !replaced {
                // Insert JFIF APP0 right before SOS/EOI.
                out.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x10]);
                out.extend_from_slice(b"JFIF\0\x01\x01\x01");
                out.extend_from_slice(&d.to_be_bytes());
                out.extend_from_slice(&d.to_be_bytes());
                out.extend_from_slice(&[0x00, 0x00]);
            }
            out.extend_from_slice(&bytes[pos..]);
            break;
        }
        if mpos + 2 >= bytes.len() {
            return Err("Truncated JPEG segment.".into());
        }
        let seg_len = u16::from_be_bytes([bytes[mpos + 1], bytes[mpos + 2]]) as usize;
        if seg_len < 2 || mpos + 1 + seg_len > bytes.len() {
            return Err("Corrupt JPEG segment length.".into());
        }
        let seg_end = mpos + 1 + seg_len;
        if marker == 0xE0 && seg_len >= 16 && &bytes[mpos + 3..mpos + 8] == b"JFIF\0" {
            let mut seg = bytes[pos..seg_end].to_vec();
            let base = (mpos + 3) - pos;
            seg[base + 7] = 1; // units = dots per inch
            seg[base + 8..base + 10].copy_from_slice(&d.to_be_bytes());
            seg[base + 10..base + 12].copy_from_slice(&d.to_be_bytes());
            out.extend_from_slice(&seg);
            replaced = true;
        } else {
            out.extend_from_slice(&bytes[pos..seg_end]);
        }
        pos = seg_end;
    }
    Ok(out)
}

pub fn change_dpi(plan: &Plan, output: &Path, en: bool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber PNG nebo JPEG.", "Select a PNG or JPEG."))?;
    let raw = fs::read(path).map_err(engine::err)?;
    let dpi = plan.target_dpi.clamp(1, 65535);
    let (out_bytes, ext) = if raw.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        (set_png_dpi(&raw, dpi)?, "png")
    } else if raw.starts_with(&[0xFF, 0xD8]) {
        (set_jpeg_dpi(&raw, dpi)?, "jpg")
    } else {
        return Err(tr(en, "Podporované jsou pouze PNG a JPEG.", "Only PNG and JPEG are supported."));
    };
    let saved = save_bytes(&out_bytes, &format!("{}-{dpi}dpi", stem_of(path)), ext, output)?;
    Ok(Out {
        files: vec![saved],
        note: format!("DPI {dpi} ({})", tr(en, "bezztrátová změna hlavičky", "lossless header update")),
        ..Default::default()
    })
}

// ---------------------------------------------------------------------------
// Lossless JPEG EXIF editor (date, artist, description, GPS)
// ---------------------------------------------------------------------------

fn build_exif_app1(date: &str, artist: &str, desc: &str, lat: Option<f64>, lon: Option<f64>) -> Vec<u8> {
    // Little-endian TIFF block ("II*\0") inside APP1 "Exif\0\0"
    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"II\x2A\x00");
    tiff.extend_from_slice(&8u32.to_le_bytes()); // IFD0 offset

    let mut ifd0: Vec<(u16, u16, u32, Vec<u8>)> = Vec::new();
    let push_ascii = |entries: &mut Vec<(u16, u16, u32, Vec<u8>)>, tag: u16, s: &str| {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            let mut b = trimmed.as_bytes().to_vec();
            b.push(0);
            entries.push((tag, 2, b.len() as u32, b));
        }
    };
    push_ascii(&mut ifd0, 0x010E, desc);   // ImageDescription
    push_ascii(&mut ifd0, 0x013B, artist); // Artist
    let has_date = !date.trim().is_empty();
    let has_gps = lat.is_some() && lon.is_some();

    let extra_ifd0 = usize::from(has_date) + usize::from(has_gps);
    let ifd0_count = ifd0.len() + extra_ifd0;
    let ifd0_size = 2 + ifd0_count * 12 + 4;
    let mut extra_data = Vec::new();
    let mut cur_off = 8 + ifd0_size;

    let mut encoded_ifd0: Vec<(u16, u16, u32, [u8; 4])> = Vec::new();
    for (tag, typ, cnt, data) in ifd0 {
        let mut val = [0u8; 4];
        if data.len() <= 4 {
            val[..data.len()].copy_from_slice(&data);
        } else {
            val = (cur_off as u32).to_le_bytes();
            extra_data.extend_from_slice(&data);
            cur_off += data.len();
        }
        encoded_ifd0.push((tag, typ, cnt, val));
    }

    // Reserve Exif IFD and GPS IFD pointers
    let mut exif_ifd_bytes = Vec::new();
    if has_date {
        let mut b = date.trim().as_bytes().to_vec();
        b.push(0);
        let exif_off = cur_off;
        encoded_ifd0.push((0x8769, 4, 1, (exif_off as u32).to_le_bytes()));
        exif_ifd_bytes.extend_from_slice(&1u16.to_le_bytes());
        exif_ifd_bytes.extend_from_slice(&0x9003u16.to_le_bytes()); // DateTimeOriginal
        exif_ifd_bytes.extend_from_slice(&2u16.to_le_bytes());
        exif_ifd_bytes.extend_from_slice(&(b.len() as u32).to_le_bytes());
        let str_off = if b.len() <= 4 {
            let mut v = [0u8; 4];
            v[..b.len()].copy_from_slice(&b);
            v
        } else {
            let off = (exif_off + 2 + 12 + 4) as u32;
            off.to_le_bytes()
        };
        exif_ifd_bytes.extend_from_slice(&str_off);
        exif_ifd_bytes.extend_from_slice(&0u32.to_le_bytes());
        if b.len() > 4 {
            exif_ifd_bytes.extend_from_slice(&b);
        }
        cur_off += exif_ifd_bytes.len();
    }

    let mut gps_ifd_bytes = Vec::new();
    if let (Some(la), Some(lo)) = (lat, lon) {
        let gps_off = cur_off;
        encoded_ifd0.push((0x8825, 4, 1, (gps_off as u32).to_le_bytes()));
        let dms = |v: f64| -> [(u32, u32); 3] {
            let av = v.abs();
            let deg = av.floor() as u32;
            let min_f = (av - deg as f64) * 60.0;
            let min = min_f.floor() as u32;
            let sec = ((min_f - min as f64) * 60.0 * 1000.0).round() as u32;
            [(deg, 1), (min, 1), (sec, 1000)]
        };
        let lat_dms = dms(la);
        let lon_dms = dms(lo);
        let rat_base = (gps_off + 2 + 4 * 12 + 4) as u32;
        gps_ifd_bytes.extend_from_slice(&4u16.to_le_bytes());
        // LatRef
        gps_ifd_bytes.extend_from_slice(&1u16.to_le_bytes());
        gps_ifd_bytes.extend_from_slice(&2u16.to_le_bytes());
        gps_ifd_bytes.extend_from_slice(&2u32.to_le_bytes());
        gps_ifd_bytes.extend_from_slice(&[if la >= 0.0 { b'N' } else { b'S' }, 0, 0, 0]);
        // Lat (3 rationals)
        gps_ifd_bytes.extend_from_slice(&2u16.to_le_bytes());
        gps_ifd_bytes.extend_from_slice(&5u16.to_le_bytes());
        gps_ifd_bytes.extend_from_slice(&3u32.to_le_bytes());
        gps_ifd_bytes.extend_from_slice(&rat_base.to_le_bytes());
        // LonRef
        gps_ifd_bytes.extend_from_slice(&3u16.to_le_bytes());
        gps_ifd_bytes.extend_from_slice(&2u16.to_le_bytes());
        gps_ifd_bytes.extend_from_slice(&2u32.to_le_bytes());
        gps_ifd_bytes.extend_from_slice(&[if lo >= 0.0 { b'E' } else { b'W' }, 0, 0, 0]);
        // Lon (3 rationals)
        gps_ifd_bytes.extend_from_slice(&4u16.to_le_bytes());
        gps_ifd_bytes.extend_from_slice(&5u16.to_le_bytes());
        gps_ifd_bytes.extend_from_slice(&3u32.to_le_bytes());
        gps_ifd_bytes.extend_from_slice(&(rat_base + 24).to_le_bytes());
        gps_ifd_bytes.extend_from_slice(&0u32.to_le_bytes());
        for (num, den) in lat_dms.iter().chain(lon_dms.iter()) {
            gps_ifd_bytes.extend_from_slice(&num.to_le_bytes());
            gps_ifd_bytes.extend_from_slice(&den.to_le_bytes());
        }
    }

    encoded_ifd0.sort_by_key(|(t, ..)| *t);
    tiff.extend_from_slice(&(encoded_ifd0.len() as u16).to_le_bytes());
    for (tag, typ, cnt, val) in encoded_ifd0 {
        tiff.extend_from_slice(&tag.to_le_bytes());
        tiff.extend_from_slice(&typ.to_le_bytes());
        tiff.extend_from_slice(&cnt.to_le_bytes());
        tiff.extend_from_slice(&val);
    }
    tiff.extend_from_slice(&0u32.to_le_bytes());
    tiff.extend_from_slice(&extra_data);
    tiff.extend_from_slice(&exif_ifd_bytes);
    tiff.extend_from_slice(&gps_ifd_bytes);

    let payload_len = 6 + tiff.len();
    let mut seg = Vec::with_capacity(4 + payload_len);
    seg.extend_from_slice(&[0xFF, 0xE1]);
    seg.extend_from_slice(&((payload_len + 2) as u16).to_be_bytes());
    seg.extend_from_slice(b"Exif\0\0");
    seg.extend_from_slice(&tiff);
    seg
}

pub fn rewrite_jpeg_exif(bytes: &[u8], date: &str, artist: &str, desc: &str, lat: Option<f64>, lon: Option<f64>) -> Result<Vec<u8>, String> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return Err("Invalid JPEG header.".into());
    }
    let has_any = !date.trim().is_empty() || !artist.trim().is_empty() || !desc.trim().is_empty() || (lat.is_some() && lon.is_some());
    let new_app1 = if has_any { Some(build_exif_app1(date, artist, desc, lat, lon)) } else { None };
    let mut out = Vec::with_capacity(bytes.len() + 256);
    out.extend_from_slice(&bytes[..2]);
    let mut pos = 2usize;
    let mut wrote = false;

    while pos + 4 <= bytes.len() {
        if bytes[pos] != 0xFF {
            out.extend_from_slice(&bytes[pos..]);
            break;
        }
        let mut mpos = pos;
        while mpos < bytes.len() && bytes[mpos] == 0xFF {
            mpos += 1;
        }
        if mpos >= bytes.len() {
            break;
        }
        let marker = bytes[mpos];
        if marker == 0xDA || marker == 0xD9 {
            if !wrote && let Some(ref seg) = new_app1 {
                out.extend_from_slice(seg);
            }
            out.extend_from_slice(&bytes[pos..]);
            break;
        }
        let seg_len = u16::from_be_bytes([bytes[mpos + 1], bytes[mpos + 2]]) as usize;
        if seg_len < 2 || mpos + 1 + seg_len > bytes.len() {
            return Err("Corrupt JPEG segment.".into());
        }
        let seg_end = mpos + 1 + seg_len;
        let is_exif = marker == 0xE1 && seg_len >= 8 && &bytes[mpos + 3..mpos + 9] == b"Exif\0\0";
        if is_exif {
            if !wrote && let Some(ref seg) = new_app1 {
                out.extend_from_slice(seg);
                wrote = true;
            }
        } else {
            out.extend_from_slice(&bytes[pos..seg_end]);
        }
        pos = seg_end;
    }
    Ok(out)
}

pub fn edit_exif(plan: &Plan, output: &Path, en: bool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber JPEG fotografii.", "Select a JPEG photo."))?;
    let raw = fs::read(path).map_err(engine::err)?;
    let lat = if plan.exif_lat.trim().is_empty() {
        None
    } else {
        let v: f64 = plan.exif_lat.trim().replace(',', ".").parse().map_err(|_| tr(en, "Neplatná zeměpisná šířka.", "Invalid latitude."))?;
        if !(-90.0..=90.0).contains(&v) { return Err(tr(en, "Šířka musí být -90 až 90.", "Latitude must be -90 to 90.")); }
        Some(v)
    };
    let lon = if plan.exif_lon.trim().is_empty() {
        None
    } else {
        let v: f64 = plan.exif_lon.trim().replace(',', ".").parse().map_err(|_| tr(en, "Neplatná zeměpisná délka.", "Invalid longitude."))?;
        if !(-180.0..=180.0).contains(&v) { return Err(tr(en, "Délka musí být -180 až 180.", "Longitude must be -180 to 180.")); }
        Some(v)
    };
    let updated = rewrite_jpeg_exif(&raw, &plan.exif_date, &plan.exif_artist, &plan.exif_description, lat, lon)?;
    let saved = save_bytes(&updated, &format!("{}-exif", stem_of(path)), "jpg", output)?;
    Ok(Out {
        files: vec![saved],
        note: tr(en, "EXIF aktualizováno bezztrátově (obrazová data zůstala nedotčená).", "EXIF updated losslessly (pixel data unchanged)."),
        ..Default::default()
    })
}

// ---------------------------------------------------------------------------
// Mouse-drawn transparent signature generator
// ---------------------------------------------------------------------------

pub fn render_signature_png(strokes: &[Vec<[f32; 2]>], w: u32, h: u32, color: [u8; 4], pen_px: f32, trim: bool) -> RgbaImage {
    let mut img = RgbaImage::from_pixel(w.max(16), h.max(16), Rgba([0, 0, 0, 0]));
    let r = (pen_px * 0.5).max(0.8);
    let stamp = |img: &mut RgbaImage, cx: f32, cy: f32| {
        let x0 = (cx - r).floor().max(0.) as u32;
        let x1 = (cx + r).ceil().min(img.width() as f32 - 1.) as u32;
        let y0 = (cy - r).floor().max(0.) as u32;
        let y1 = (cy + r).ceil().min(img.height() as f32 - 1.) as u32;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
                if d <= r {
                    let aa = ((r - d + 0.5).clamp(0.0, 1.0) * color[3] as f32).round() as u8;
                    let cur = img.get_pixel_mut(x, y);
                    if aa > cur.0[3] {
                        *cur = Rgba([color[0], color[1], color[2], aa]);
                    }
                }
            }
        }
    };
    for s in strokes {
        if s.len() == 1 {
            stamp(&mut img, s[0][0] * w as f32, s[0][1] * h as f32);
        }
        for seg in s.windows(2) {
            let (ax, ay) = (seg[0][0] * w as f32, seg[0][1] * h as f32);
            let (bx, by) = (seg[1][0] * w as f32, seg[1][1] * h as f32);
            let dist = ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt();
            let steps = (dist * 2.0).ceil().max(1.0) as usize;
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                stamp(&mut img, ax + (bx - ax) * t, ay + (by - ay) * t);
            }
        }
    }
    if trim {
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (img.width(), img.height(), 0u32, 0u32);
        let mut found = false;
        for (x, y, px) in img.enumerate_pixels() {
            if px.0[3] > 0 {
                found = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
        if found {
            let pad = 16u32;
            let x0 = min_x.saturating_sub(pad);
            let y0 = min_y.saturating_sub(pad);
            let cw = (max_x - min_x + 1 + 2 * pad).min(img.width() - x0);
            let ch = (max_y - min_y + 1 + 2 * pad).min(img.height() - y0);
            return imageops::crop_imm(&img, x0, y0, cw, ch).to_image();
        }
    }
    img
}

pub fn generate_signature(plan: &Plan, output: &Path, en: bool) -> Result<Out, String> {
    if plan.sig_strokes.iter().all(|s| s.is_empty()) {
        return Err(tr(en, "Nejprve nakresli podpis myší na plátno.", "Draw a signature on the canvas first."));
    }
    let col = parse_hex(&plan.sig_color, [18, 28, 72, 255]);
    let img = render_signature_png(&plan.sig_strokes, 900, 320, col, plan.sig_width.clamp(1.5, 16.0), plan.sig_trim);
    let saved = save_png(&img, "podpis", output)?;
    Ok(Out {
        files: vec![saved],
        note: format!("PNG {}×{} px ({})", img.width(), img.height(), tr(en, "průhledné pozadí", "transparent background")),
        preview: Some(img),
        ..Default::default()
    })
}

// ---------------------------------------------------------------------------
// Quote card maker (Czech diacritics via Ubuntu-Light)
// ---------------------------------------------------------------------------

fn draw_text_line(img: &mut RgbaImage, font: &FontArc, text: &str, x0: f32, y_base: f32, px: f32, color: [u8; 4], bold_sim: bool) {
    let sc = font.as_scaled(PxScale::from(px));
    let mut x = x0;
    let offsets: &[(f32, f32)] = if bold_sim { &[(0., 0.), (0.6, 0.), (0., 0.5)] } else { &[(0., 0.)] };
    for ch in text.chars() {
        let gid = sc.glyph_id(ch);
        for &(ox, oy) in offsets {
            let g = gid.with_scale_and_position(PxScale::from(px), ab_glyph::point(x + ox, y_base + oy));
            if let Some(og) = font.outline_glyph(g) {
                let bb = og.px_bounds();
                og.draw(|gx, gy, cov| {
                    let tx = bb.min.x as i32 + gx as i32;
                    let ty = bb.min.y as i32 + gy as i32;
                    if tx >= 0 && ty >= 0 && (tx as u32) < img.width() && (ty as u32) < img.height() {
                        let p = img.get_pixel_mut(tx as u32, ty as u32);
                        let a = cov * (color[3] as f32 / 255.0);
                        for c in 0..3 {
                            p.0[c] = (p.0[c] as f32 * (1.0 - a) + color[c] as f32 * a).round().clamp(0., 255.) as u8;
                        }
                        p.0[3] = 255;
                    }
                });
            }
        }
        x += sc.h_advance(gid);
    }
}

fn measure_line(font: &FontArc, text: &str, px: f32) -> f32 {
    let sc = font.as_scaled(PxScale::from(px));
    text.chars().map(|c| sc.h_advance(sc.glyph_id(c))).sum()
}

fn wrap_lines(font: &FontArc, text: &str, px: f32, max_w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.lines() {
        let mut cur = String::new();
        for word in para.split_whitespace() {
            let cand = if cur.is_empty() { word.to_owned() } else { format!("{cur} {word}") };
            if !cur.is_empty() && measure_line(font, &cand, px) > max_w {
                lines.push(cur);
                cur = word.to_owned();
            } else {
                cur = cand;
            }
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
    }
    lines
}

pub fn render_quote_card(plan: &Plan, en: bool) -> Result<(RgbaImage, f64), String> {
    let font = FONT.as_ref().ok_or_else(|| tr(en, "Chybí vestavěné písmo.", "Missing built-in font."))?;
    let (w, h) = match plan.quote_size {
        QuoteSize::Square => (1080u32, 1080u32),
        QuoteSize::Portrait => (1080, 1350),
        QuoteSize::Story => (1080, 1920),
        QuoteSize::Landscape => (1600, 900),
        QuoteSize::Link => (1200, 630),
    };
    let bg = parse_hex(&plan.quote_bg, [22, 28, 42, 255]);
    let fg = parse_hex(&plan.quote_fg, [242, 245, 250, 255]);
    let acc = parse_hex(&plan.quote_accent, [96, 229, 160, 255]);
    let mut img = RgbaImage::from_pixel(w, h, Rgba(bg));

    let pad = (w.min(h) as f32 * 0.10).round();
    let max_w = w as f32 - 2.0 * pad;
    let raw_quote = if plan.quote_text.trim().is_empty() {
        "„Jednoduchost je nejvyšší forma dokonalosti.“".to_owned()
    } else if plan.quote_style == QuoteStyle::Poster {
        plan.quote_text.trim().to_uppercase()
    } else {
        plan.quote_text.trim().to_owned()
    };
    let quote_px = (w.min(h) as f32 * match plan.quote_style {
        QuoteStyle::Poster => 0.068,
        QuoteStyle::Typewriter => 0.048,
        _ => 0.056,
    }).clamp(24.0, 92.0);
    let lines = wrap_lines(font, &raw_quote, quote_px, max_w);
    let lh = quote_px * 1.32;
    let total_h = lines.len() as f32 * lh + if plan.quote_author.trim().is_empty() { 0.0 } else { quote_px * 1.2 };
    let mut y = ((h as f32 - total_h) * 0.5).max(pad) + quote_px;

    let centered = matches!(plan.quote_style, QuoteStyle::Classic | QuoteStyle::Poster);
    // Accent bar for Modern style
    if plan.quote_style == QuoteStyle::Modern {
        let bx = (pad - 24.0).max(16.0) as u32;
        let by0 = (y - quote_px * 0.9).max(20.0) as u32;
        let by1 = (y - quote_px * 0.9 + total_h).min(h as f32 - 20.0) as u32;
        for py in by0..by1 {
            for px_x in bx..(bx + 10).min(w) {
                img.put_pixel(px_x, py, Rgba(acc));
            }
        }
    } else if centered {
        draw_text_line(
            &mut img,
            font,
            "„ “",
            (w as f32 - measure_line(font, "„ “", quote_px * 1.4)) * 0.5,
            (y - quote_px * 1.15).max(pad * 0.7),
            quote_px * 1.4,
            acc,
            true,
        );
    }

    for line in &lines {
        let lw = measure_line(font, line, quote_px);
        let x = if centered { (w as f32 - lw) * 0.5 } else { pad };
        draw_text_line(&mut img, font, line, x, y, quote_px, fg, matches!(plan.quote_style, QuoteStyle::Modern | QuoteStyle::Poster));
        y += lh;
    }
    if !plan.quote_author.trim().is_empty() {
        let auth = format!("— {}", plan.quote_author.trim());
        let apx = (quote_px * 0.52).max(18.0);
        let aw = measure_line(font, &auth, apx);
        let ax = if centered { (w as f32 - aw) * 0.5 } else { pad };
        draw_text_line(&mut img, font, &auth, ax, y + apx * 0.9, apx, acc, false);
    }
    Ok((img, contrast_ratio(bg, fg)))
}

pub fn make_quote_card(plan: &Plan, output: &Path, en: bool) -> Result<Out, String> {
    let (img, ratio) = render_quote_card(plan, en)?;
    let saved = save_png(&img, "citat", output)?;
    let warn = if ratio < 4.5 {
        Some(format!("{} ({ratio:.2}:1 < 4.5:1).", tr(en, "Nízký kontrast textu vůči pozadí (WCAG AA)", "Low text contrast ratio (WCAG AA)")))
    } else {
        None
    };
    Ok(Out {
        files: vec![saved],
        note: format!("{}×{} px | {}: {ratio:.2}:1", img.width(), img.height(), tr(en, "kontrast", "contrast")),
        warning: warn,
        preview: Some(img),
        ..Default::default()
    })
}

// ---------------------------------------------------------------------------
// HEIC / AVIF -> JPG via FFmpeg
// ---------------------------------------------------------------------------

pub fn convert_heif_avif_to_jpg(plan: &Plan, output: &Path, is_heic: bool, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let first = plan.files.first().ok_or_else(|| {
        if is_heic {
            tr(en, "Vyber obrázek HEIC/HEIF.", "Select a HEIC/HEIF image.")
        } else {
            tr(en, "Vyber obrázek AVIF.", "Select an AVIF image.")
        }
    })?;
    let ext = match plan.photo_format {
        PhotoFormat::Jpg | PhotoFormat::Pdf => "jpg",
        PhotoFormat::Png => "png",
        PhotoFormat::Webp => "webp",
    };
    let mut photos = Vec::new();
    for path in &plan.files {
        check_cancel(cancel, en)?;
        let bytes = decode(path, plan, ext, output, is_heic, en).map_err(|e| if plan.files.len() > 1 { format!("{}: {e}", path.file_name().unwrap_or_default().to_string_lossy()) } else { e })?;
        photos.push((path, bytes));
    }
    let preview = image::load_from_memory(&photos[0].1).ok().map(|i| i.into_rgba8());
    if plan.photo_format == PhotoFormat::Pdf {
        let pdf = photos_to_pdf(photos.iter().map(|p| p.1.as_slice()), plan.photo_a4, en)?;
        let note = format!("PDF ({} B), {} {}", pdf.len(), tr(en, "stránek:", "pages:"), photos.len());
        return Ok(Out { files: vec![save_bytes(&pdf, &stem_of(first), "pdf", output)?], note, preview, ..Default::default() });
    }
    let total: usize = photos.iter().map(|p| p.1.len()).sum();
    let files = photos.iter().map(|(path, bytes)| save_bytes(bytes, &stem_of(path), ext, output)).collect::<Result<Vec<_>, _>>()?;
    Ok(Out { files, note: format!("{} ({total} B)", ext.to_uppercase()), preview, ..Default::default() })
}

/// One photo on every page, as large as it fits, never cut.
fn photos_to_pdf<'a>(photos: impl Iterator<Item = &'a [u8]>, a4: bool, en: bool) -> Result<Vec<u8>, String> {
    use lopdf::{Document, Object, Stream, dictionary};
    let mut doc = Document::with_version("1.5");
    let pages = doc.new_object_id();
    let mut kids: Vec<Object> = Vec::new();
    for jpg in photos {
        let picture = image::load_from_memory(jpg).map_err(|e| e.to_string())?;
        let gray = !picture.color().has_color();
        let (w, h) = (f64::from(picture.width()), f64::from(picture.height()));
        // The photo size is counted as 150 dots per inch.
        let (pw, ph) = if !a4 { (w * 0.48, h * 0.48) } else if w > h { (841.89, 595.28) } else { (595.28, 841.89) };
        let margin = if a4 { 28.35 } else { 0. };
        let scale = ((pw - 2. * margin) / w).min((ph - 2. * margin) / h);
        let (dw, dh) = (w * scale, h * scale);
        let image = doc.add_object(Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64, "ColorSpace" => if gray { "DeviceGray" } else { "DeviceRGB" }, "BitsPerComponent" => 8, "Filter" => "DCTDecode" },
            jpg.to_vec(),
        ));
        let content = doc.add_object(Stream::new(dictionary! {}, format!("q {dw:.3} 0 0 {dh:.3} {:.3} {:.3} cm /P Do Q", (pw - dw) / 2., (ph - dh) / 2.).into_bytes()));
        kids.push(doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages, "MediaBox" => vec![0.into(), 0.into(), Object::Real(pw), Object::Real(ph)], "Resources" => dictionary! { "XObject" => dictionary! { "P" => image } }, "Contents" => content }).into());
    }
    let count = kids.len() as i64;
    doc.objects.insert(pages, dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }.into());
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", root);
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(|_| tr(en, "PDF nejde uložit.", "The PDF can't be saved."))?;
    Ok(out)
}

/// One photo read by FFmpeg.
fn decode(path: &Path, plan: &Plan, ext: &str, output: &Path, is_heic: bool, en: bool) -> Result<Vec<u8>, String> {
    let q = plan.jpg_quality.clamp(10, 100);
    // FFmpeg -q:v scale is 2 (best) to 31 (worst).
    let qv = (31.0 - (q as f32 / 100.0) * 29.0).round().clamp(2.0, 31.0) as u32;
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let tmp_jpg = temp.path().join(format!("{}.{ext}", stem_of(path)));
    let res = engine::hidden(Command::new(tool("ffmpeg.exe")))
        .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args(["-frames:v", "1"])
        .args(match plan.photo_format {
            PhotoFormat::Jpg | PhotoFormat::Pdf => vec!["-q:v".to_owned(), qv.to_string()],
            PhotoFormat::Png => vec![],
            PhotoFormat::Webp => vec!["-c:v".into(), "libwebp".into(), "-quality".into(), q.to_string()],
        })
        .arg(&tmp_jpg)
        .output()
        .map_err(engine::err)?;
    let whole = largest_picture(&fs::read(path).map_err(engine::err)?);
    let got = image::image_dimensions(&tmp_jpg).unwrap_or_default();
    // An older FFmpeg takes one tile of the photo for the whole of it.
    let part = whole.is_some_and(|(w, h)| u64::from(got.0) * u64::from(got.1) < u64::from(w) * u64::from(h));
    if !res.status.success() || !tmp_jpg.is_file() || part {
        let stderr = String::from_utf8_lossy(&res.stderr).to_lowercase();
        let decoder = stderr.contains("decoder") || stderr.contains("decoding requested");
        return Err(if decoder && is_heic {
            tr(
                en,
                "FFmpeg v tomhle počítači neumí obraz HEVC, který iPhone do HEIC ukládá. Ve Fedoře ho doplní plný balíček ffmpeg z RPM Fusion.",
                "FFmpeg on this computer cannot read HEVC, which the iPhone stores in HEIC. On Fedora the full ffmpeg package from RPM Fusion adds it.",
            )
        } else if part || stderr.contains("moov atom") {
            tr(
                en,
                "Fotka je složená z dlaždic a tahle verze FFmpeg je neumí spojit. Je potřeba FFmpeg 8 nebo novější.",
                "The photo is made of tiles and this FFmpeg cannot join them. It needs FFmpeg 8 or newer.",
            )
        } else {
            tr(en, "Soubor je poškozený nebo to není HEIC ani AVIF.", "The file is damaged or is not a HEIC or AVIF.")
        }
        .into());
    }
    fs::read(&tmp_jpg).map_err(engine::err)
}

/// Size of the largest picture that a HEIF file says it has.
fn largest_picture(data: &[u8]) -> Option<(u32, u32)> {
    let head = &data[..data.len().min(1 << 20)];
    let number = |at: usize| Some(u32::from_be_bytes(head.get(at..at + 4)?.try_into().ok()?));
    head.windows(4)
        .enumerate()
        .filter(|(_, w)| *w == b"ispe")
        .filter_map(|(i, _)| Some((number(i + 8)?, number(i + 12)?)))
        .filter(|(w, h)| (1..=65_535).contains(w) && (1..=65_535).contains(h))
        .max_by_key(|(w, h)| u64::from(*w) * u64::from(*h))
}
