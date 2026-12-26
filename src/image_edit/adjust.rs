//! Image adjustments & filters: brightness, contrast, saturation, temperature,
//! tone curves, auto white balance (linear light), sepia, duotone, threshold,
//! posterize, noise/grain, vignette, edges (Sobel), emboss, sketch, color
//! replacement, and solid background removal.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{
    Action, BalanceMethod, FilterKind, Out, Plan, check_cancel, load_image, parse_hex_color,
    preview_cap, save_rgba, stem_of, tr,
};
use image::{Rgba, RgbaImage};
use rand::{Rng, SeedableRng};
use std::{path::Path, sync::atomic::AtomicBool};

fn srgb_to_linear(v: u8) -> f32 {
    let c = v as f32 / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn linear_to_srgb(v: f32) -> u8 {
    let c = v.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Builds a 256-entry tone curve LUT from 5 points `(0,0), (64,s), (128,m), (192,h), (255,255)`.
pub fn build_curve_lut(shadows: u8, midtones: u8, highlights: u8) -> [u8; 256] {
    let xs = [0.0f32, 64.0, 128.0, 192.0, 255.0];
    let ys = [0.0f32, shadows as f32, midtones as f32, highlights as f32, 255.0];
    let mut lut = [0u8; 256];
    for (x, slot) in lut.iter_mut().enumerate() {
        let xf = x as f32;
        let seg = if xf < 64.0 { 0 } else if xf < 128.0 { 1 } else if xf < 192.0 { 2 } else { 3 };
        let t = (xf - xs[seg]) / (xs[seg + 1] - xs[seg]);
        // Smoothstep-weighted interpolation avoids sharp kinks.
        let s = t * t * (3.0 - 2.0 * t);
        let y = ys[seg] * (1.0 - s) + ys[seg + 1] * s;
        *slot = y.round().clamp(0.0, 255.0) as u8;
    }
    lut
}

pub fn apply_basic_tone(img: &mut RgbaImage, plan: &Plan) {
    let bright = plan.brightness.clamp(-100.0, 100.0) * 2.55;
    let contrast_f = {
        let c = plan.contrast.clamp(-100.0, 100.0);
        (259.0 * (c + 255.0)) / (255.0 * (259.0 - c))
    };
    let sat = (plan.saturation.clamp(-100.0, 100.0) / 100.0) + 1.0;
    let temp = plan.temperature.clamp(-100.0, 100.0) * 0.6;
    let has_curve = plan.curve_shadows != 64 || plan.curve_midtones != 128 || plan.curve_highlights != 192;
    let lut = has_curve.then(|| build_curve_lut(plan.curve_shadows, plan.curve_midtones, plan.curve_highlights));

    for p in img.pixels_mut() {
        let mut r = p[0] as f32 + bright + temp;
        let mut g = p[1] as f32 + bright;
        let mut b = p[2] as f32 + bright - temp;

        r = contrast_f * (r - 128.0) + 128.0;
        g = contrast_f * (g - 128.0) + 128.0;
        b = contrast_f * (b - 128.0) + 128.0;

        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        r = luma + (r - luma) * sat;
        g = luma + (g - luma) * sat;
        b = luma + (b - luma) * sat;

        let mut ri = r.round().clamp(0.0, 255.0) as u8;
        let mut gi = g.round().clamp(0.0, 255.0) as u8;
        let mut bi = b.round().clamp(0.0, 255.0) as u8;
        if let Some(ref l) = lut {
            ri = l[ri as usize];
            gi = l[gi as usize];
            bi = l[bi as usize];
        }
        p.0 = [ri, gi, bi, p[3]];
    }
}

/// Computes linear-light white balance gains clamped to `[0.25, 4.0]`.
pub fn auto_white_balance(img: &RgbaImage, method: BalanceMethod, strength_pct: f32, neutral_rgb: [u8; 3]) -> RgbaImage {
    let strength = (strength_pct.clamp(0.0, 100.0)) / 100.0;
    let (mut sum_r, mut sum_g, mut sum_b, mut count) = (0.0f64, 0.0f64, 0.0f64, 0u64);
    let ref_rgb = match method {
        BalanceMethod::GrayWorld => {
            for p in img.pixels() {
                if p[3] == 0 { continue; }
                sum_r += srgb_to_linear(p[0]) as f64;
                sum_g += srgb_to_linear(p[1]) as f64;
                sum_b += srgb_to_linear(p[2]) as f64;
                count += 1;
            }
            if count == 0 { return img.clone(); }
            [sum_r / count as f64, sum_g / count as f64, sum_b / count as f64]
        }
        BalanceMethod::WhitePatch => {
            let mut lumas: Vec<(f32, [f32; 3])> = img
                .pixels()
                .filter(|p| p[3] > 0)
                .map(|p| {
                    let lr = srgb_to_linear(p[0]);
                    let lg = srgb_to_linear(p[1]);
                    let lb = srgb_to_linear(p[2]);
                    (0.2126 * lr + 0.7152 * lg + 0.0722 * lb, [lr, lg, lb])
                })
                .collect();
            if lumas.is_empty() { return img.clone(); }
            lumas.sort_by(|a, b| b.0.total_cmp(&a.0));
            let take = (lumas.len() / 100).max(1);
            for (_, [r, g, b]) in &lumas[..take] {
                sum_r += *r as f64;
                sum_g += *g as f64;
                sum_b += *b as f64;
            }
            [sum_r / take as f64, sum_g / take as f64, sum_b / take as f64]
        }
        BalanceMethod::Neutral => [
            srgb_to_linear(neutral_rgb[0]) as f64,
            srgb_to_linear(neutral_rgb[1]) as f64,
            srgb_to_linear(neutral_rgb[2]) as f64,
        ],
    };
    let avg_luma = (0.2126 * ref_rgb[0] + 0.7152 * ref_rgb[1] + 0.0722 * ref_rgb[2]).max(1e-4);
    let gains = [0, 1, 2].map(|i| {
        let g = (avg_luma / ref_rgb[i].max(1e-4)).clamp(0.25, 4.0) as f32;
        1.0 + (g - 1.0) * strength
    });
    let mut out = img.clone();
    for p in out.pixels_mut() {
        p[0] = linear_to_srgb(srgb_to_linear(p[0]) * gains[0]);
        p[1] = linear_to_srgb(srgb_to_linear(p[1]) * gains[1]);
        p[2] = linear_to_srgb(srgb_to_linear(p[2]) * gains[2]);
    }
    out
}

fn luma_u8(p: Rgba<u8>) -> f32 {
    0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32
}

fn sobel_edges(img: &RgbaImage, invert: bool) -> RgbaImage {
    let (w, h) = img.dimensions();
    let mut out = RgbaImage::new(w, h);
    let sample = |x: i32, y: i32| -> f32 {
        let cx = x.clamp(0, w.saturating_sub(1) as i32) as u32;
        let cy = y.clamp(0, h.saturating_sub(1) as i32) as u32;
        luma_u8(*img.get_pixel(cx, cy))
    };
    for y in 0..h {
        for x in 0..w {
            let (xi, yi) = (x as i32, y as i32);
            let gx = -sample(xi - 1, yi - 1) + sample(xi + 1, yi - 1)
                - 2.0 * sample(xi - 1, yi) + 2.0 * sample(xi + 1, yi)
                - sample(xi - 1, yi + 1) + sample(xi + 1, yi + 1);
            let gy = -sample(xi - 1, yi - 1) - 2.0 * sample(xi, yi - 1) - sample(xi + 1, yi - 1)
                + sample(xi - 1, yi + 1) + 2.0 * sample(xi, yi + 1) + sample(xi + 1, yi + 1);
            let mag = (gx * gx + gy * gy).sqrt().clamp(0.0, 255.0);
            let v = if invert { (255.0 - mag) as u8 } else { mag as u8 };
            out.put_pixel(x, y, Rgba([v, v, v, img.get_pixel(x, y)[3]]));
        }
    }
    out
}

fn emboss(img: &RgbaImage) -> RgbaImage {
    let (w, h) = img.dimensions();
    let mut out = RgbaImage::new(w, h);
    let sample = |x: i32, y: i32| -> Rgba<u8> {
        let cx = x.clamp(0, w.saturating_sub(1) as i32) as u32;
        let cy = y.clamp(0, h.saturating_sub(1) as i32) as u32;
        *img.get_pixel(cx, cy)
    };
    for y in 0..h {
        for x in 0..w {
            let (xi, yi) = (x as i32, y as i32);
            let a = sample(xi - 1, yi - 1);
            let b = sample(xi + 1, yi + 1);
            let mut c = [0u8; 4];
            for ch in 0..3 {
                c[ch] = (b[ch] as f32 - a[ch] as f32 + 128.0).round().clamp(0.0, 255.0) as u8;
            }
            c[3] = img.get_pixel(x, y)[3];
            out.put_pixel(x, y, Rgba(c));
        }
    }
    out
}

/// Samples median/average color around the 4 outer edges to detect solid background.
pub fn detect_border_color(img: &RgbaImage) -> [u8; 3] {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return [255, 255, 255];
    }
    let (mut r, mut g, mut b, mut n) = (0u64, 0u64, 0u64, 0u64);
    for x in 0..w {
        for y in [0, h - 1] {
            let p = img.get_pixel(x, y);
            if p[3] > 20 { r += p[0] as u64; g += p[1] as u64; b += p[2] as u64; n += 1; }
        }
    }
    for y in 1..h.saturating_sub(1) {
        for x in [0, w - 1] {
            let p = img.get_pixel(x, y);
            if p[3] > 20 { r += p[0] as u64; g += p[1] as u64; b += p[2] as u64; n += 1; }
        }
    }
    if n == 0 { [255, 255, 255] } else { [(r / n) as u8, (g / n) as u8, (b / n) as u8] }
}

pub fn apply_filter(img: RgbaImage, plan: &Plan) -> RgbaImage {
    let amt = plan.filter_amount.clamp(0.0, 100.0) / 100.0;
    match plan.filter {
        FilterKind::None => img,
        FilterKind::Sepia => {
            let mut out = img;
            for p in out.pixels_mut() {
                let (r, g, b) = (p[0] as f32, p[1] as f32, p[2] as f32);
                let sr = (0.393 * r + 0.769 * g + 0.189 * b).min(255.0);
                let sg = (0.349 * r + 0.686 * g + 0.168 * b).min(255.0);
                let sb = (0.272 * r + 0.534 * g + 0.131 * b).min(255.0);
                p[0] = (r + (sr - r) * amt).round().clamp(0.0, 255.0) as u8;
                p[1] = (g + (sg - g) * amt).round().clamp(0.0, 255.0) as u8;
                p[2] = (b + (sb - b) * amt).round().clamp(0.0, 255.0) as u8;
            }
            out
        }
        FilterKind::Hue => {
            // Turns the colour circle, the lightness people see stays.
            let (sin, cos) = (amt * std::f32::consts::TAU).sin_cos();
            let m = [
                [0.213 + cos * 0.787 - sin * 0.213, 0.715 - cos * 0.715 - sin * 0.715, 0.072 - cos * 0.072 + sin * 0.928],
                [0.213 - cos * 0.213 + sin * 0.143, 0.715 + cos * 0.285 + sin * 0.140, 0.072 - cos * 0.072 - sin * 0.283],
                [0.213 - cos * 0.213 - sin * 0.787, 0.715 - cos * 0.715 + sin * 0.715, 0.072 + cos * 0.928 + sin * 0.072],
            ];
            let mut out = img;
            for p in out.pixels_mut() {
                let v = [p[0] as f32, p[1] as f32, p[2] as f32];
                for c in 0..3 {
                    p[c] = (m[c][0] * v[0] + m[c][1] * v[1] + m[c][2] * v[2]).round().clamp(0., 255.) as u8;
                }
            }
            out
        }
        FilterKind::Tint => {
            // The colour changes, light and shade stay.
            let to = parse_hex_color(&plan.color_hex).unwrap_or([53, 122, 255, 255]);
            let mut out = img;
            for p in out.pixels_mut() {
                let light = luma_u8(*p) / 255.;
                for c in 0..3 {
                    let full = f32::from(to[c]) / 255.;
                    // Dark through the colour to white.
                    let tinted = if light < 0.5 { full * light * 2. } else { full + (1. - full) * (light - 0.5) * 2. };
                    p[c] = (f32::from(p[c]) * (1. - amt) + tinted * 255. * amt).round().clamp(0., 255.) as u8;
                }
            }
            out
        }
        FilterKind::Duotone => {
            let dark = parse_hex_color(&plan.bg_hex).unwrap_or([24, 30, 68, 255]);
            let light = parse_hex_color(&plan.color_hex).unwrap_or([255, 198, 92, 255]);
            let mut out = img;
            for p in out.pixels_mut() {
                let t = (luma_u8(*p) / 255.0).clamp(0.0, 1.0);
                for c in 0..3 {
                    p[c] = (dark[c] as f32 * (1.0 - t) + light[c] as f32 * t).round() as u8;
                }
            }
            out
        }
        FilterKind::Threshold => {
            let thresh = (amt * 255.0).clamp(0.0, 255.0);
            let mut out = img;
            for p in out.pixels_mut() {
                let v = if luma_u8(*p) >= thresh { 255 } else { 0 };
                p.0 = [v, v, v, p[3]];
            }
            out
        }
        FilterKind::Posterize => {
            let levels = (2.0 + (1.0 - amt) * 14.0).round().clamp(2.0, 16.0);
            let step = 255.0 / (levels - 1.0);
            let mut out = img;
            for p in out.pixels_mut() {
                for c in 0..3 {
                    p[c] = ((p[c] as f32 / step).round() * step).clamp(0.0, 255.0) as u8;
                }
            }
            out
        }
        FilterKind::Noise => {
            let mut rng = rand::rngs::StdRng::seed_from_u64(42);
            let amp = amt * 60.0;
            let mut out = img;
            for p in out.pixels_mut() {
                let d = rng.gen_range(-amp..=amp);
                for c in 0..3 {
                    p[c] = (p[c] as f32 + d).round().clamp(0.0, 255.0) as u8;
                }
            }
            out
        }
        FilterKind::Vignette => {
            let (w, h) = img.dimensions();
            let mut out = img;
            let cx = w as f32 / 2.0;
            let cy = h as f32 / 2.0;
            let max_d = cx.hypot(cy).max(1.0);
            for (x, y, p) in out.enumerate_pixels_mut() {
                let d = ((x as f32 - cx).hypot(y as f32 - cy)) / max_d;
                let vig = (1.0 - amt * d * d * 1.15).clamp(0.0, 1.0);
                for c in 0..3 {
                    p[c] = (p[c] as f32 * vig).round() as u8;
                }
            }
            out
        }
        FilterKind::Edges => sobel_edges(&img, false),
        FilterKind::Emboss => emboss(&img),
        FilterKind::Sketch => sobel_edges(&img, true),
        FilterKind::ReplaceColor => {
            let from = parse_hex_color(&plan.color_hex).unwrap_or([255, 0, 0, 255]);
            let to = parse_hex_color(&plan.color2_hex).unwrap_or([0, 128, 255, 255]);
            let tol = plan.tolerance.clamp(0.0, 100.0) * 4.41; // max RGB distance ~441.6
            let soft = plan.softness.clamp(0.0, 100.0) * 2.2;
            let mut out = img;
            for p in out.pixels_mut() {
                let dist = ((p[0] as f32 - from[0] as f32).powi(2)
                    + (p[1] as f32 - from[1] as f32).powi(2)
                    + (p[2] as f32 - from[2] as f32).powi(2))
                .sqrt();
                let w = if dist <= tol {
                    1.0
                } else if soft > 0.0 && dist < tol + soft {
                    1.0 - (dist - tol) / soft
                } else {
                    0.0
                };
                if w > 0.0 {
                    for c in 0..3 {
                        p[c] = (p[c] as f32 * (1.0 - w) + to[c] as f32 * w).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
            out
        }
        FilterKind::RemoveSolidBg => {
            let bg = if plan.color_hex.trim().is_empty() || plan.color_hex == "#auto" {
                detect_border_color(&img)
            } else {
                let c = parse_hex_color(&plan.color_hex).unwrap_or_else(|| {
                    let d = detect_border_color(&img);
                    [d[0], d[1], d[2], 255]
                });
                [c[0], c[1], c[2]]
            };
            let tol = plan.tolerance.clamp(0.0, 100.0) * 4.41;
            let soft = plan.softness.clamp(0.0, 100.0) * 2.2;
            let mut out = img;
            for p in out.pixels_mut() {
                let dist = ((p[0] as f32 - bg[0] as f32).powi(2)
                    + (p[1] as f32 - bg[1] as f32).powi(2)
                    + (p[2] as f32 - bg[2] as f32).powi(2))
                .sqrt();
                let alpha = if dist <= tol {
                    0.0
                } else if soft > 0.0 && dist < tol + soft {
                    (dist - tol) / soft
                } else {
                    1.0
                };
                p[3] = (p[3] as f32 * alpha).round().clamp(0.0, 255.0) as u8;
            }
            out
        }
    }
}

pub fn run(plan: &Plan, output: &Path, save: bool, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    if plan.files.is_empty() {
        return Err(tr(en, "Vyber obrázek.", "Select an image."));
    }
    let slice: &[std::path::PathBuf] = if save { &plan.files } else { &plan.files[..1] };
    let mut saved = Vec::new();
    let mut preview = None;
    let neutral = parse_hex_color(&plan.color_hex).map(|c| [c[0], c[1], c[2]]).unwrap_or([128, 128, 128]);
    for path in slice {
        check_cancel(cancel, en)?;
        let mut img = load_image(path, en)?;
        if plan.action == Action::AutoWhiteBalance {
            img = auto_white_balance(&img, plan.balance_method, plan.balance_strength, neutral);
        } else {
            apply_basic_tone(&mut img, plan);
            img = apply_filter(img, plan);
        }
        if save {
            let suffix = if plan.action == Action::AutoWhiteBalance { "balanced" } else { "edit" };
            saved.push(save_rgba(&img, &format!("{} - {suffix}", stem_of(path)), plan.output_format, output)?);
        }
        if preview.is_none() {
            preview = Some(preview_cap(&img, 900));
        }
    }
    Ok(Out {
        preview,
        note: if save { format!("{} {}", saved.len(), tr(en, "uloženo", "saved")) } else { String::new() },
        extension: super::format_ext(plan.output_format),
        files: saved,
        ..Default::default()
    })
}
