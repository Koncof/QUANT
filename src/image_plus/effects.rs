//! Dithering (Floyd–Steinberg, Bayer 4x4/8x8, Atkinson), angled halftone dots,
//! solarization, histogram plot & levels adjustment, sliding-window median
//! denoise, and paper-shadow-resistant signature extraction to transparent PNG.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Action, DitherMethod, DitherPalette, Out, Plan, check_cancel, load_rgba, save_png, stem_of, tr};
use image::{Rgba, RgbaImage};
use std::{path::Path, sync::atomic::AtomicBool};

const BAYER4: [[u8; 4]; 4] = [
    [0, 8, 2, 10],
    [12, 4, 14, 6],
    [3, 11, 1, 9],
    [15, 7, 13, 5],
];

const BAYER8: [[u8; 8]; 8] = [
    [0, 32, 8, 40, 2, 34, 10, 42],
    [48, 16, 56, 24, 50, 18, 58, 26],
    [12, 44, 4, 36, 14, 46, 6, 38],
    [60, 28, 52, 20, 62, 30, 54, 22],
    [3, 35, 11, 43, 1, 33, 9, 41],
    [51, 19, 59, 27, 49, 17, 57, 25],
    [15, 47, 7, 39, 13, 45, 5, 37],
    [63, 31, 55, 23, 61, 29, 53, 21],
];

fn palette_colors(p: DitherPalette) -> &'static [[u8; 3]] {
    match p {
        DitherPalette::Mono => &[[0, 0, 0], [255, 255, 255]],
        DitherPalette::Gray4 => &[[0, 0, 0], [85, 85, 85], [170, 170, 170], [255, 255, 255]],
        DitherPalette::Green4 => &[[16, 52, 22], [54, 102, 44], [134, 168, 60], [198, 216, 128]],
        DitherPalette::Rgb8 => &[
            [0, 0, 0], [0, 0, 255], [255, 0, 0], [255, 0, 255],
            [0, 255, 0], [0, 255, 255], [255, 255, 0], [255, 255, 255],
        ],
    }
}

fn nearest(rgb: [f32; 3], pal: &[[u8; 3]]) -> [u8; 3] {
    pal.iter()
        .copied()
        .min_by(|a, b| {
            let da = (rgb[0] - a[0] as f32).powi(2) + (rgb[1] - a[1] as f32).powi(2) + (rgb[2] - a[2] as f32).powi(2);
            let db = (rgb[0] - b[0] as f32).powi(2) + (rgb[1] - b[1] as f32).powi(2) + (rgb[2] - b[2] as f32).powi(2);
            da.total_cmp(&db)
        })
        .unwrap_or([0, 0, 0])
}

pub fn apply_dither(src: &RgbaImage, method: DitherMethod, palette: DitherPalette) -> RgbaImage {
    let (w, h) = (src.width() as usize, src.height() as usize);
    let pal = palette_colors(palette);
    let mut out = src.clone();

    if matches!(method, DitherMethod::Bayer4 | DitherMethod::Bayer8) {
        let spread = 64.0f32;
        for y in 0..h {
            for x in 0..w {
                let p = src.get_pixel(x as u32, y as u32).0;
                let t = match method {
                    DitherMethod::Bayer4 => (BAYER4[y & 3][x & 3] as f32 / 16.0) - 0.5,
                    _ => (BAYER8[y & 7][x & 7] as f32 / 64.0) - 0.5,
                };
                let c = nearest(
                    [p[0] as f32 + t * spread, p[1] as f32 + t * spread, p[2] as f32 + t * spread],
                    pal,
                );
                out.put_pixel(x as u32, y as u32, Rgba([c[0], c[1], c[2], p[3]]));
            }
        }
        return out;
    }

    let mut buf: Vec<[f32; 3]> = src
        .pixels()
        .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32])
        .collect();
    let add_err = |buf: &mut [[f32; 3]], x: isize, y: isize, err: [f32; 3], wgt: f32| {
        if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
            let slot = &mut buf[y as usize * w + x as usize];
            slot[0] += err[0] * wgt;
            slot[1] += err[1] * wgt;
            slot[2] += err[2] * wgt;
        }
    };

    for y in 0..h {
        for x in 0..w {
            let cur = buf[y * w + x];
            let q = nearest(cur, pal);
            let a = src.get_pixel(x as u32, y as u32).0[3];
            out.put_pixel(x as u32, y as u32, Rgba([q[0], q[1], q[2], a]));
            let err = [cur[0] - q[0] as f32, cur[1] - q[1] as f32, cur[2] - q[2] as f32];
            let (xi, yi) = (x as isize, y as isize);
            if method == DitherMethod::FloydSteinberg {
                add_err(&mut buf, xi + 1, yi, err, 7.0 / 16.0);
                add_err(&mut buf, xi - 1, yi + 1, err, 3.0 / 16.0);
                add_err(&mut buf, xi, yi + 1, err, 5.0 / 16.0);
                add_err(&mut buf, xi + 1, yi + 1, err, 1.0 / 16.0);
            } else {
                // Atkinson diffusion preserves crisp highlights and shadows.
                add_err(&mut buf, xi + 1, yi, err, 1.0 / 8.0);
                add_err(&mut buf, xi + 2, yi, err, 1.0 / 8.0);
                add_err(&mut buf, xi - 1, yi + 1, err, 1.0 / 8.0);
                add_err(&mut buf, xi, yi + 1, err, 1.0 / 8.0);
                add_err(&mut buf, xi + 1, yi + 1, err, 1.0 / 8.0);
                add_err(&mut buf, xi, yi + 2, err, 1.0 / 8.0);
            }
        }
    }
    out
}

pub fn apply_halftone(src: &RgbaImage, cell: u32, angle_deg: f32) -> RgbaImage {
    let cs = cell.clamp(3, 64) as f32;
    let rad = angle_deg.to_radians();
    let (sa, ca) = rad.sin_cos();
    let (w, h) = src.dimensions();
    let mut out = RgbaImage::from_pixel(w, h, Rgba([250, 248, 242, 255]));
    for y in 0..h {
        for x in 0..w {
            let fx = x as f32;
            let fy = y as f32;
            let u = fx * ca + fy * sa;
            let v = -fx * sa + fy * ca;
            let cu = (u / cs).floor() * cs + cs * 0.5;
            let cv = (v / cs).floor() * cs + cs * 0.5;
            let sx = ((cu * ca - cv * sa).round() as i32).clamp(0, w.saturating_sub(1) as i32) as u32;
            let sy = ((cu * sa + cv * ca).round() as i32).clamp(0, h.saturating_sub(1) as i32) as u32;
            let p = src.get_pixel(sx, sy).0;
            let luma = (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) / 255.0;
            let darkness = (1.0 - luma).clamp(0.0, 1.0);
            let dot_r = darkness.sqrt() * cs * 0.56;
            let dist = (u - cu).hypot(v - cv);
            let cov = (dot_r + 0.5 - dist).clamp(0.0, 1.0);
            let ink = 18.0f32;
            let r = (250.0 + (ink - 250.0) * cov).round() as u8;
            let g = (248.0 + (ink - 248.0) * cov).round() as u8;
            let b = (242.0 + (ink - 242.0) * cov).round() as u8;
            out.put_pixel(x, y, Rgba([r, g, b, p[3]]));
        }
    }
    out
}

pub fn apply_solarize(src: &RgbaImage, threshold: u8) -> RgbaImage {
    let mut out = src.clone();
    for p in out.pixels_mut() {
        for c in 0..3 {
            if p[c] >= threshold {
                p[c] = 255 - p[c];
            }
        }
    }
    out
}

pub fn apply_levels(src: &RgbaImage, black: u8, white: u8, gamma: f32) -> RgbaImage {
    let lo = black.min(254) as f32;
    let hi = white.max(black.saturating_add(1)) as f32;
    let g = gamma.clamp(0.1, 5.0);
    let mut lut = [0u8; 256];
    for (i, slot) in lut.iter_mut().enumerate() {
        let norm = ((i as f32 - lo) / (hi - lo)).clamp(0.0, 1.0);
        *slot = (norm.powf(1.0 / g) * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    let mut out = src.clone();
    for p in out.pixels_mut() {
        p[0] = lut[p[0] as usize];
        p[1] = lut[p[1] as usize];
        p[2] = lut[p[2] as usize];
    }
    out
}

pub fn render_histogram(src: &RgbaImage) -> (RgbaImage, String) {
    let mut luma_h = [0u64; 256];
    let mut rh = [0u64; 256];
    let mut gh = [0u64; 256];
    let mut bh = [0u64; 256];
    let mut sum_l = 0f64;
    for p in src.pixels() {
        let l = (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32).round().clamp(0.0, 255.0) as usize;
        luma_h[l] += 1;
        rh[p[0] as usize] += 1;
        gh[p[1] as usize] += 1;
        bh[p[2] as usize] += 1;
        sum_l += l as f64;
    }
    let total = (u64::from(src.width()) * u64::from(src.height())).max(1) as f64;
    let mean = sum_l / total;
    let clip_lo = luma_h[0] as f64 * 100.0 / total;
    let clip_hi = luma_h[255] as f64 * 100.0 / total;

    let (pw, ph) = (512u32, 220u32);
    let mut canvas = RgbaImage::from_pixel(pw, ph, Rgba([22, 24, 30, 255]));
    let max_bin = luma_h.iter().chain(rh.iter()).chain(gh.iter()).chain(bh.iter()).copied().max().unwrap_or(1).max(1) as f32;
    let draw_bins = |img: &mut RgbaImage, bins: &[u64; 256], col: [u8; 3], fill_alpha: f32| {
        for x in 0..256usize {
            let h = ((bins[x] as f32 / max_bin) * (ph - 20) as f32).round() as u32;
            let px0 = x as u32 * 2;
            for py in (ph - 10).saturating_sub(h)..(ph - 10) {
                for ox in 0..2 {
                    let cur = img.get_pixel_mut(px0 + ox, py);
                    for c in 0..3 {
                        cur[c] = (cur[c] as f32 * (1.0 - fill_alpha) + col[c] as f32 * fill_alpha).round() as u8;
                    }
                }
            }
        }
    };
    draw_bins(&mut canvas, &rh, [235, 80, 90], 0.35);
    draw_bins(&mut canvas, &gh, [80, 215, 115], 0.35);
    draw_bins(&mut canvas, &bh, [80, 150, 245], 0.35);
    draw_bins(&mut canvas, &luma_h, [235, 235, 240], 0.50);

    let report = format!(
        "Průměrný jas: {mean:.1}/255\nOřez stínů (0): {clip_lo:.2} %\nOřez světel (255): {clip_hi:.2} %"
    );
    (canvas, report)
}

/// Fast sliding-window median filter (Huang's histogram method) preserving alpha.
pub fn apply_median_denoise(src: &RgbaImage, radius: u32) -> RgbaImage {
    let r = radius.clamp(1, 4) as i32;
    let (w, h) = (src.width() as i32, src.height() as i32);
    if w == 0 || h == 0 {
        return src.clone();
    }
    let k = ((2 * r + 1) * (2 * r + 1)) / 2;
    let mut out = src.clone();
    let sample = |x: i32, y: i32| -> [u8; 4] {
        let sx = x.clamp(0, w - 1) as u32;
        let sy = y.clamp(0, h - 1) as u32;
        src.get_pixel(sx, sy).0
    };

    for y in 0..h {
        let mut hist = [[0i32; 256]; 3];
        for dy in -r..=r {
            for dx in -r..=r {
                let p = sample(dx, y + dy);
                for c in 0..3 { hist[c][p[c] as usize] += 1; }
            }
        }
        for x in 0..w {
            if x > 0 {
                for dy in -r..=r {
                    let old_p = sample(x - r - 1, y + dy);
                    let new_p = sample(x + r, y + dy);
                    for c in 0..3 {
                        hist[c][old_p[c] as usize] -= 1;
                        hist[c][new_p[c] as usize] += 1;
                    }
                }
            }
            let mut med = [0u8; 4];
            for c in 0..3 {
                let mut acc = 0i32;
                for (val, &cnt) in hist[c].iter().enumerate() {
                    acc += cnt;
                    if acc > k {
                        med[c] = val as u8;
                        break;
                    }
                }
            }
            med[3] = src.get_pixel(x as u32, y as u32).0[3];
            out.put_pixel(x as u32, y as u32, Rgba(med));
        }
    }
    out
}

/// Extracts a handwritten signature from a photo onto a transparent PNG by
/// estimating local paper brightness and stripping uneven shadows.
pub fn extract_signature(src: &RgbaImage, sensitivity: f32, blue_ink: bool, trim: bool, padding: u32) -> (RgbaImage, u64) {
    let (w, h) = (src.width(), src.height());
    // Estimate paper brightness using a downscaled blur so uneven lighting cancels out.
    let bg_small = image::imageops::resize(
        src,
        (w / 16).max(8),
        (h / 16).max(8),
        image::imageops::FilterType::Triangle,
    );
    let bg_blur = image::imageops::blur(&bg_small, 2.5);
    let bg = image::imageops::resize(&bg_blur, w.max(1), h.max(1), image::imageops::FilterType::Triangle);

    let sens = sensitivity.clamp(0.1, 0.95);
    let ink_rgb = if blue_ink { [29u8, 58, 154] } else { [12u8, 12, 16] };
    let thresh = (0.45 - sens * 0.35).clamp(0.05, 0.40);

    let mut out = RgbaImage::from_pixel(w, h, Rgba([ink_rgb[0], ink_rgb[1], ink_rgb[2], 0]));
    let mut ink_px = 0u64;
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0u32, 0u32);

    for y in 0..h {
        for x in 0..w {
            let p = src.get_pixel(x, y).0;
            let bp = bg.get_pixel(x, y).0;
            let lum = (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) / 255.0;
            let bg_lum = ((0.299 * bp[0] as f32 + 0.587 * bp[1] as f32 + 0.114 * bp[2] as f32) / 255.0).max(0.2);
            let darkness = (1.0 - lum / bg_lum).clamp(0.0, 1.0);
            if darkness > thresh {
                let alpha = (((darkness - thresh) / (0.65 - thresh).max(0.15)).clamp(0.0, 1.0) * 255.0).round() as u8;
                if alpha > 8 {
                    out.put_pixel(x, y, Rgba([ink_rgb[0], ink_rgb[1], ink_rgb[2], alpha]));
                    ink_px += 1;
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
    }

    if trim && ink_px > 0 {
        let pad = padding.min(200);
        let cx0 = min_x.saturating_sub(pad);
        let cy0 = min_y.saturating_sub(pad);
        let cx1 = (max_x + 1 + pad).min(w);
        let cy1 = (max_y + 1 + pad).min(h);
        out = image::imageops::crop_imm(&out, cx0, cy0, (cx1 - cx0).max(1), (cy1 - cy0).max(1)).to_image();
    }
    (out, ink_px)
}

pub fn run(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber obrázek.", "Select an image."))?;
    let src = load_rgba(path, en)?;
    check_cancel(cancel, en)?;

    match plan.action {
        Action::Dither => {
            let img = apply_dither(&src, plan.dither_method, plan.dither_palette);
            let saved = save_png(&img, &format!("{} - dither", stem_of(path)), output)?;
            Ok(Out {
                text: format!("{:?} / {:?}", plan.dither_method, plan.dither_palette),
                note: tr(en, "Rozptýleno", "Dithered"),
                extension: "png",
                files: vec![saved],
                preview: Some(crate::image_edit::preview_cap(&img, 900)),
                ..Default::default()
            })
        }
        Action::Halftone => {
            let img = apply_halftone(&src, plan.halftone_cell, plan.halftone_angle);
            let saved = save_png(&img, &format!("{} - polotón", stem_of(path)), output)?;
            Ok(Out {
                note: tr(en, "Polotón hotov", "Halftone complete"),
                extension: "png",
                files: vec![saved],
                preview: Some(crate::image_edit::preview_cap(&img, 900)),
                ..Default::default()
            })
        }
        Action::Solarize => {
            let img = apply_solarize(&src, plan.solarize_threshold);
            let saved = save_png(&img, &format!("{} - solarizace", stem_of(path)), output)?;
            Ok(Out {
                note: format!("{} {}", tr(en, "Práh", "Threshold"), plan.solarize_threshold),
                extension: "png",
                files: vec![saved],
                preview: Some(crate::image_edit::preview_cap(&img, 900)),
                ..Default::default()
            })
        }
        Action::HistogramLevels => {
            let target = if plan.apply_levels {
                apply_levels(&src, plan.level_black, plan.level_white, plan.level_gamma)
            } else {
                src
            };
            let (hist_img, report) = render_histogram(&target);
            let saved = if plan.apply_levels {
                save_png(&target, &format!("{} - úrovně", stem_of(path)), output)?
            } else {
                save_png(&hist_img, &format!("{} - histogram", stem_of(path)), output)?
            };
            Ok(Out {
                text: report,
                note: if plan.apply_levels { tr(en, "Úrovně upraveny", "Levels adjusted") } else { tr(en, "Histogram vypočten", "Histogram computed") },
                extension: "png",
                files: vec![saved],
                preview: Some(if plan.apply_levels { crate::image_edit::preview_cap(&target, 900) } else { hist_img }),
                ..Default::default()
            })
        }
        Action::Denoise => {
            let img = apply_median_denoise(&src, plan.denoise_radius);
            let saved = save_png(&img, &format!("{} - odšuměno", stem_of(path)), output)?;
            Ok(Out {
                note: format!("r = {}", plan.denoise_radius.clamp(1, 4)),
                extension: "png",
                files: vec![saved],
                preview: Some(crate::image_edit::preview_cap(&img, 900)),
                ..Default::default()
            })
        }
        Action::SignatureExtract => {
            let (img, ink_px) = extract_signature(&src, plan.sig_sensitivity, plan.sig_blue_ink, plan.sig_trim, plan.sig_padding);
            let saved = save_png(&img, &format!("{} - podpis", stem_of(path)), output)?;
            let warning = if ink_px < 10 {
                Some(tr(en, "Podpis nebyl téměř zachycen — zkus zvýšit citlivost.", "Almost no ink was detected — try raising sensitivity."))
            } else {
                None
            };
            Ok(Out {
                text: format!("{}×{} px ({ink_px} px {})", img.width(), img.height(), tr(en, "inkoustu", "ink")),
                note: format!("{ink_px} px"),
                warning,
                extension: "png",
                files: vec![saved],
                preview: Some(crate::image_edit::preview_cap(&img, 900)),
                ..Default::default()
            })
        }
        _ => Err(tr(en, "Neznámá obrazová akce.", "Unknown effect action.")),
    }
}
