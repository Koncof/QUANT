//! Adobe `.cube` 1D/3D LUT color grading, color-blindness simulation (linear
//! sRGB matrices for protanopia, deuteranopia, tritanopia and achromatopsia),
//! and two-image diff highlighting with percentage & PSNR statistics.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{
    Action, ColorVisionMode, LutPreset, Out, Plan, check_cancel, load_rgba, save_png, stem_of, tr,
};
use image::{Rgba, RgbaImage, imageops};
use std::{fs, path::Path, sync::atomic::AtomicBool};

pub const MAX_3D_SIZE: usize = 128;
pub const MAX_1D_SIZE: usize = 65_536;

#[derive(Clone, Debug)]
pub struct CubeLut {
    pub title: String,
    pub size_1d: usize,
    pub table_1d: Option<Vec<[f32; 3]>>,
    pub domain_1d_min: [f32; 3],
    pub domain_1d_max: [f32; 3],
    pub size_3d: usize,
    pub table_3d: Option<Vec<[f32; 3]>>,
    pub domain_3d_min: [f32; 3],
    pub domain_3d_max: [f32; 3],
}

fn parse_triple(tokens: &[&str]) -> Result<[f32; 3], String> {
    if tokens.len() != 3 {
        return Err("Očekávány 3 hodnoty RGB.".into());
    }
    let mut out = [0.0f32; 3];
    for i in 0..3 {
        let v: f32 = tokens[i].parse().map_err(|_| "Neplatné číslo v .cube souboru.".to_owned())?;
        if !v.is_finite() {
            return Err("Neplatná nekonečná nebo NaN hodnota v .cube souboru.".into());
        }
        out[i] = v;
    }
    Ok(out)
}

/// Parses an Adobe `.cube` LUT file strictly rejecting oversized/NaN/truncated data.
pub fn parse_cube_lut(content: &str) -> Result<CubeLut, String> {
    let mut title = String::new();
    let mut size_1d = 0usize;
    let mut size_3d = 0usize;
    let mut domain_min = [0.0f32; 3];
    let mut domain_max = [1.0f32; 3];
    let mut rows = Vec::new();

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        match parts[0].to_ascii_uppercase().as_str() {
            "TITLE" => {
                title = trimmed[5..].trim().trim_matches('"').to_owned();
            }
            "LUT_1D_SIZE" if parts.len() >= 2 => {
                let n: usize = parts[1].parse().map_err(|_| "Neplatná LUT_1D_SIZE.".to_owned())?;
                if !(2..=MAX_1D_SIZE).contains(&n) {
                    return Err("LUT_1D_SIZE mimo rozsah 2..=65536.".into());
                }
                size_1d = n;
            }
            "LUT_3D_SIZE" if parts.len() >= 2 => {
                let n: usize = parts[1].parse().map_err(|_| "Neplatná LUT_3D_SIZE.".to_owned())?;
                if !(2..=MAX_3D_SIZE).contains(&n) {
                    return Err("LUT_3D_SIZE mimo rozsah 2..=128.".into());
                }
                size_3d = n;
            }
            "DOMAIN_MIN" => {
                domain_min = parse_triple(&parts[1..])?;
            }
            "DOMAIN_MAX" => {
                domain_max = parse_triple(&parts[1..])?;
            }
            "LUT_1D_INPUT_RANGE" => {}
            _ => {
                rows.push(parse_triple(&parts)?);
                if rows.len() > MAX_3D_SIZE * MAX_3D_SIZE * MAX_3D_SIZE + MAX_1D_SIZE {
                    return Err("Soubor .cube je příliš velký.".into());
                }
            }
        }
    }

    if size_1d == 0 && size_3d == 0 {
        return Err("Chybí LUT_1D_SIZE nebo LUT_3D_SIZE.".into());
    }
    let expected = size_1d + size_3d.saturating_mul(size_3d).saturating_mul(size_3d);
    if rows.len() != expected {
        return Err(format!("Nesouhlasí počet řádků v .cube: očekáváno {expected}, nalezeno {}.", rows.len()));
    }
    let (table_1d, table_3d) = if size_1d > 0 && size_3d > 0 {
        (Some(rows[..size_1d].to_vec()), Some(rows[size_1d..].to_vec()))
    } else if size_1d > 0 {
        (Some(rows), None)
    } else {
        (None, Some(rows))
    };

    Ok(CubeLut {
        title,
        size_1d,
        table_1d,
        domain_1d_min: domain_min,
        domain_1d_max: domain_max,
        size_3d,
        table_3d,
        domain_3d_min: domain_min,
        domain_3d_max: domain_max,
    })
}

pub fn preset_lut(preset: LutPreset) -> CubeLut {
    let n = 17usize;
    let mut table = Vec::with_capacity(n * n * n);
    for b in 0..n {
        let bf = b as f32 / (n - 1) as f32;
        for g in 0..n {
            let gf = g as f32 / (n - 1) as f32;
            for r in 0..n {
                let rf = r as f32 / (n - 1) as f32;
                let (mut or, mut og, mut ob) = (rf, gf, bf);
                match preset {
                    LutPreset::TealOrange => {
                        let luma = 0.299 * rf + 0.587 * gf + 0.114 * bf;
                        let sh = (1.0 - luma).powi(2);
                        let hi = luma.powi(2);
                        or = rf + hi * 0.12 - sh * 0.08;
                        og = gf + hi * 0.03 + sh * 0.02;
                        ob = bf - hi * 0.10 + sh * 0.14;
                    }
                    LutPreset::WarmFilm => {
                        or = (rf * 1.05 + 0.03).powf(0.95);
                        og = (gf * 1.01 + 0.01).powf(0.98);
                        ob = (bf * 0.90).powf(1.06);
                    }
                    LutPreset::CoolFade => {
                        or = rf * 0.88 + 0.04;
                        og = gf * 0.94 + 0.05;
                        ob = bf * 1.02 + 0.09;
                    }
                    LutPreset::CrispBw => {
                        let l = (0.299 * rf + 0.587 * gf + 0.114 * bf).clamp(0.0, 1.0);
                        let c = (l * l * (3.0 - 2.0 * l)).clamp(0.0, 1.0);
                        or = c;
                        og = c;
                        ob = c;
                    }
                    LutPreset::FromFile => {}
                }
                table.push([or.clamp(0.0, 1.0), og.clamp(0.0, 1.0), ob.clamp(0.0, 1.0)]);
            }
        }
    }
    CubeLut {
        title: format!("{preset:?}"),
        size_1d: 0,
        table_1d: None,
        domain_1d_min: [0.0; 3],
        domain_1d_max: [1.0; 3],
        size_3d: n,
        table_3d: Some(table),
        domain_3d_min: [0.0; 3],
        domain_3d_max: [1.0; 3],
    }
}

fn norm_domain(v: f32, dmin: f32, dmax: f32) -> f32 {
    let span = dmax - dmin;
    if span.abs() < 1e-6 { 0.0 } else { ((v - dmin) / span).clamp(0.0, 1.0) }
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

pub fn apply_lut(src: &RgbaImage, lut: &CubeLut, strength: f32) -> RgbaImage {
    let k = strength.clamp(0.0, 1.0);
    let mut out = src.clone();
    for p in out.pixels_mut() {
        let orig = [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0];
        let mut rgb = orig;
        if let Some(t1) = &lut.table_1d && lut.size_1d >= 2 {
            let max_i = (lut.size_1d - 1) as f32;
            for c in 0..3 {
                let f = norm_domain(rgb[c], lut.domain_1d_min[c], lut.domain_1d_max[c]) * max_i;
                let i0 = (f.floor() as usize).min(lut.size_1d - 1);
                let i1 = (i0 + 1).min(lut.size_1d - 1);
                let frac = f - i0 as f32;
                rgb[c] = t1[i0][c] + (t1[i1][c] - t1[i0][c]) * frac;
            }
        }
        if let Some(t3) = &lut.table_3d && lut.size_3d >= 2 {
            let s = lut.size_3d;
            let max_i = (s - 1) as f32;
            let rf = norm_domain(rgb[0], lut.domain_3d_min[0], lut.domain_3d_max[0]) * max_i;
            let gf = norm_domain(rgb[1], lut.domain_3d_min[1], lut.domain_3d_max[1]) * max_i;
            let bf = norm_domain(rgb[2], lut.domain_3d_min[2], lut.domain_3d_max[2]) * max_i;
            let (r0, g0, b0) = ((rf.floor() as usize).min(s - 1), (gf.floor() as usize).min(s - 1), (bf.floor() as usize).min(s - 1));
            let (r1, g1, b1) = ((r0 + 1).min(s - 1), (g0 + 1).min(s - 1), (b0 + 1).min(s - 1));
            let (dr, dg, db) = (rf - r0 as f32, gf - g0 as f32, bf - b0 as f32);
            let at = |r: usize, g: usize, b: usize| t3[(b * s + g) * s + r];
            let c00 = lerp3(at(r0, g0, b0), at(r1, g0, b0), dr);
            let c10 = lerp3(at(r0, g1, b0), at(r1, g1, b0), dr);
            let c01 = lerp3(at(r0, g0, b1), at(r1, g0, b1), dr);
            let c11 = lerp3(at(r0, g1, b1), at(r1, g1, b1), dr);
            let c0 = lerp3(c00, c10, dg);
            let c1 = lerp3(c01, c11, dg);
            rgb = lerp3(c0, c1, db);
        }
        p[0] = ((orig[0] + (rgb[0].clamp(0.0, 1.0) - orig[0]) * k) * 255.0).round().clamp(0.0, 255.0) as u8;
        p[1] = ((orig[1] + (rgb[1].clamp(0.0, 1.0) - orig[1]) * k) * 255.0).round().clamp(0.0, 255.0) as u8;
        p[2] = ((orig[2] + (rgb[2].clamp(0.0, 1.0) - orig[2]) * k) * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    out
}

fn srgb_to_lin(c: u8) -> f32 {
    let x = c as f32 / 255.0;
    if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
}

fn lin_to_srgb(x: f32) -> u8 {
    let v = x.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Simulates color vision deficiency using Machado/Viénot linear sRGB matrices.
pub fn simulate_cvd(src: &RgbaImage, mode: ColorVisionMode) -> RgbaImage {
    let mat: [[f32; 3]; 3] = match mode {
        ColorVisionMode::Protanopia => [
            [0.152_286, 1.052_583, -0.204_868],
            [0.114_503, 0.786_281, 0.099_216],
            [-0.003_882, -0.048_116, 1.051_998],
        ],
        ColorVisionMode::Deuteranopia => [
            [0.367_322, 0.860_646, -0.227_968],
            [0.280_085, 0.672_501, 0.047_413],
            [-0.011_820, 0.042_940, 0.968_881],
        ],
        ColorVisionMode::Tritanopia => [
            [1.255_528, -0.076_749, -0.178_779],
            [-0.078_411, 0.930_809, 0.147_602],
            [0.004_733, 0.691_367, 0.303_900],
        ],
        ColorVisionMode::Achromatopsia => [
            [0.212_6, 0.715_2, 0.072_2],
            [0.212_6, 0.715_2, 0.072_2],
            [0.212_6, 0.715_2, 0.072_2],
        ],
        ColorVisionMode::SheetAll => return build_cvd_sheet(src, false),
    };
    let mut out = src.clone();
    for p in out.pixels_mut() {
        let r = srgb_to_lin(p[0]);
        let g = srgb_to_lin(p[1]);
        let b = srgb_to_lin(p[2]);
        p[0] = lin_to_srgb(mat[0][0] * r + mat[0][1] * g + mat[0][2] * b);
        p[1] = lin_to_srgb(mat[1][0] * r + mat[1][1] * g + mat[1][2] * b);
        p[2] = lin_to_srgb(mat[2][0] * r + mat[2][1] * g + mat[2][2] * b);
    }
    out
}

pub fn build_cvd_sheet(src: &RgbaImage, en: bool) -> RgbaImage {
    let max_pane = 520.0f32;
    let longest = src.width().max(src.height()).max(1) as f32;
    let scale = (max_pane / longest).min(1.0);
    let pw = ((src.width() as f32 * scale).round() as u32).max(16);
    let ph = ((src.height() as f32 * scale).round() as u32).max(16);
    let pane = imageops::resize(src, pw, ph, imageops::FilterType::Triangle);

    let views: [(&str, Option<ColorVisionMode>); 4] = [
        (if en { "Original" } else { "Originál" }, None),
        (if en { "Protanopia (no red)" } else { "Protanopie (bez červené)" }, Some(ColorVisionMode::Protanopia)),
        (if en { "Deuteranopia (no green)" } else { "Deuteranopie (bez zelené)" }, Some(ColorVisionMode::Deuteranopia)),
        (if en { "Tritanopia (no blue)" } else { "Tritanopie (bez modré)" }, Some(ColorVisionMode::Tritanopia)),
    ];
    let gap = 12u32;
    let label_h = 30u32;
    let cw = pw * 2 + gap * 3;
    let ch = (ph + label_h) * 2 + gap * 3;
    let mut sheet = RgbaImage::from_pixel(cw, ch, Rgba([24, 24, 30, 255]));
    for (i, (label, mode)) in views.iter().enumerate() {
        let col = (i % 2) as u32;
        let row = (i / 2) as u32;
        let x = gap + col * (pw + gap);
        let y = gap + row * (ph + label_h + gap);
        crate::image_edit::text::draw_text_line(&mut sheet, label, x as f32 + 4.0, y as f32 + 5.0, 16.0, [240, 240, 245, 255], 1.0, None);
        let rendered = match mode {
            Some(m) => simulate_cvd(&pane, *m),
            None => pane.clone(),
        };
        imageops::overlay(&mut sheet, &rendered, i64::from(x), i64::from(y + label_h));
    }
    sheet
}

pub fn diff_images(a: &RgbaImage, b: &RgbaImage, tolerance_pct: f32) -> (RgbaImage, u64, f32, f32) {
    let (w, h) = (a.width().max(1), a.height().max(1));
    let b_fit = if b.dimensions() == (w, h) {
        std::borrow::Cow::Borrowed(b)
    } else {
        std::borrow::Cow::Owned(imageops::resize(b, w, h, imageops::FilterType::Triangle))
    };
    let tol = ((tolerance_pct.clamp(0.0, 100.0) / 100.0) * 255.0).round() as u8;
    let mut out = RgbaImage::new(w, h);
    let mut changed = 0u64;
    let mut mse = 0.0f64;

    for y in 0..h {
        for x in 0..w {
            let pa = a.get_pixel(x, y).0;
            let pb = b_fit.get_pixel(x, y).0;
            let dr = i32::from(pa[0]) - i32::from(pb[0]);
            let dg = i32::from(pa[1]) - i32::from(pb[1]);
            let db = i32::from(pa[2]) - i32::from(pb[2]);
            let max_d = dr.unsigned_abs().max(dg.unsigned_abs()).max(db.unsigned_abs()) as u8;
            mse += (dr * dr + dg * dg + db * db) as f64 / 3.0;
            if max_d > tol {
                changed += 1;
                out.put_pixel(x, y, Rgba([238, 42, 62, 255]));
            } else {
                let g = (pb[0] as f32 * 0.299 + pb[1] as f32 * 0.587 + pb[2] as f32 * 0.114) as u8;
                let soft = (g as f32 * 0.35 + 165.0) as u8;
                out.put_pixel(x, y, Rgba([soft, soft, soft, 255]));
            }
        }
    }
    let total = u64::from(w) * u64::from(h);
    let pct = changed as f32 * 100.0 / total.max(1) as f32;
    let mean_mse = mse / total.max(1) as f64;
    let psnr = if mean_mse < 1e-9 { 99.9 } else { (10.0 * (255.0_f64 * 255.0 / mean_mse).log10()) as f32 };
    (out, changed, pct, psnr)
}

pub fn run(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber obrázek.", "Select an image."))?;
    let src = load_rgba(path, en)?;
    check_cancel(cancel, en)?;

    match plan.action {
        Action::CubeLut => {
            let lut = if plan.lut_preset == LutPreset::FromFile {
                let lp = plan.lut_file.as_ref().ok_or_else(|| tr(en, "Vyber soubor .cube.", "Select a .cube LUT file."))?;
                let raw = fs::read_to_string(lp).map_err(|_| tr(en, "Nelze přečíst .cube soubor.", "Cannot read .cube file."))?;
                parse_cube_lut(&raw)?
            } else {
                preset_lut(plan.lut_preset)
            };
            let img = apply_lut(&src, &lut, plan.lut_strength);
            let saved = save_png(&img, &format!("{} - lut", stem_of(path)), output)?;
            Ok(Out {
                text: format!("LUT: {} ({}%)", lut.title, (plan.lut_strength * 100.0).round() as i32),
                note: tr(en, "LUT použito", "LUT applied"),
                extension: "png",
                files: vec![saved],
                preview: Some(crate::image_edit::preview_cap(&img, 900)),
                ..Default::default()
            })
        }
        Action::ColorBlindness => {
            let img = if plan.vision_mode == ColorVisionMode::SheetAll {
                build_cvd_sheet(&src, en)
            } else {
                simulate_cvd(&src, plan.vision_mode)
            };
            let saved = save_png(&img, &format!("{} - barvoslepost", stem_of(path)), output)?;
            Ok(Out {
                text: tr(en, "Náhled barevného vidění vytvořen (simulace v lineárním sRGB).", "Color-vision preview generated (linear sRGB simulation)."),
                note: format!("{}×{}", img.width(), img.height()),
                extension: "png",
                files: vec![saved],
                preview: Some(crate::image_edit::preview_cap(&img, 900)),
                ..Default::default()
            })
        }
        Action::ImageDiff => {
            let other_p = plan
                .other_file
                .as_ref()
                .or_else(|| plan.files.get(1))
                .ok_or_else(|| tr(en, "Vyber druhý obrázek k porovnání.", "Select a second image to compare."))?;
            let other = load_rgba(other_p, en)?;
            let resized_note = if other.dimensions() != src.dimensions() {
                format!(
                    "\n{}",
                    tr(en, "Druhý obrázek byl přizpůsoben rozměrům prvního.", "Second image was resized to match the first.")
                )
            } else {
                String::new()
            };
            let (diff_img, changed, pct, psnr) = diff_images(&src, &other, plan.diff_tolerance_pct);
            let saved = save_png(&diff_img, &format!("{} - rozdíly", stem_of(path)), output)?;
            Ok(Out {
                text: format!(
                    "{}: {changed} px ({pct:.2} %)\nPSNR: {psnr:.1} dB{resized_note}",
                    tr(en, "Rozdílné pixely", "Changed pixels")
                ),
                note: format!("{pct:.2} %"),
                extension: "png",
                files: vec![saved],
                preview: Some(crate::image_edit::preview_cap(&diff_img, 900)),
                ..Default::default()
            })
        }
        _ => Err(tr(en, "Neznámá barevná akce.", "Unknown color action.")),
    }
}
