//! Visual PDF actions: compare two PDFs (text diff + red visual diff PNG),
//! grayscale, invert, flatbed scan effect, rasterize, stitch all pages into
//! one tall PNG, letterhead overlay beneath page content, and remove blanks.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{
    Action, Out, Plan, check_cancel, choose_pages, open_pdf, outline::extract_page_subset,
    page_ids, redact::build_image_pdf, render, save_doc, stem_of, tr,
};
use crate::engine;
use image::{Rgba, RgbaImage, imageops};
use lopdf::{Dictionary, Object, ObjectId, Stream, dictionary};
use rand::{Rng, SeedableRng, rngs::StdRng};
use std::{
    collections::BTreeSet,
    fs,
    path::Path,
    sync::atomic::AtomicBool,
};

fn save_png(img: &RgbaImage, name: &str, output: &Path) -> Result<std::path::PathBuf, String> {
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let path = temp.path().join(format!("{name}.png"));
    img.save(&path).map_err(engine::err)?;
    engine::publish(&path, output)
}

fn line_diff_summary(a: &str, b: &str) -> Vec<String> {
    let la: Vec<&str> = a.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let lb: Vec<&str> = b.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if la == lb {
        return Vec::new();
    }
    let mut diffs = Vec::new();
    // Bounded LCS for readable small/medium page diffs.
    if la.len() <= 200 && lb.len() <= 200 {
        let mut dp = vec![vec![0usize; lb.len() + 1]; la.len() + 1];
        for i in (0..la.len()).rev() {
            for j in (0..lb.len()).rev() {
                dp[i][j] = if la[i] == lb[j] {
                    dp[i + 1][j + 1] + 1
                } else {
                    dp[i + 1][j].max(dp[i][j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < la.len() && j < lb.len() {
            if la[i] == lb[j] {
                i += 1;
                j += 1;
            } else if dp[i + 1][j] >= dp[i][j + 1] {
                diffs.push(format!("- {}", la[i]));
                i += 1;
            } else {
                diffs.push(format!("+ {}", lb[j]));
                j += 1;
            }
        }
        while i < la.len() { diffs.push(format!("- {}", la[i])); i += 1; }
        while j < lb.len() { diffs.push(format!("+ {}", lb[j])); j += 1; }
    } else {
        let sa: BTreeSet<&str> = la.iter().copied().collect();
        let sb: BTreeSet<&str> = lb.iter().copied().collect();
        for x in sa.difference(&sb).take(60) { diffs.push(format!("- {x}")); }
        for x in sb.difference(&sa).take(60) { diffs.push(format!("+ {x}")); }
    }
    diffs
}

fn visual_diff(a: &RgbaImage, b: &RgbaImage) -> (RgbaImage, f32) {
    let w = a.width().max(b.width()).max(1);
    let h = a.height().max(b.height()).max(1);
    let mut out = RgbaImage::from_pixel(w, h, Rgba([255, 255, 255, 255]));
    let mut changed = 0u64;
    for y in 0..h {
        for x in 0..w {
            let pa = if x < a.width() && y < a.height() { a.get_pixel(x, y).0 } else { [255, 255, 255, 255] };
            let pb = if x < b.width() && y < b.height() { b.get_pixel(x, y).0 } else { [255, 255, 255, 255] };
            let diff = pa[0].abs_diff(pb[0]).max(pa[1].abs_diff(pb[1])).max(pa[2].abs_diff(pb[2]));
            if diff > 18 {
                changed += 1;
                out.put_pixel(x, y, Rgba([230, 38, 48, 255]));
            } else {
                let gray = (pb[0] as f32 * 0.299 + pb[1] as f32 * 0.587 + pb[2] as f32 * 0.114) as u8;
                let soft = 255 - ((255 - gray) / 2);
                out.put_pixel(x, y, Rgba([soft, soft, soft, 255]));
            }
        }
    }
    let pct = changed as f32 * 100.0 / (w as u64 * h as u64).max(1) as f32;
    (out, pct)
}

pub fn compare_pdfs(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let first = plan.files.first().ok_or_else(|| tr(en, "Vyber první PDF soubor.", "Select the first PDF file."))?;
    let second = plan
        .other_file
        .as_ref()
        .or_else(|| plan.files.get(1))
        .ok_or_else(|| tr(en, "Vyber druhý PDF soubor pro porovnání.", "Select a second PDF file to compare."))?;
    let doc_a = open_pdf(first, &plan.password, en)?;
    let doc_b = open_pdf(second, &plan.password, en)?;
    let pages_a = page_ids(&doc_a);
    let pages_b = page_ids(&doc_b);
    let max_pages = pages_a.len().max(pages_b.len());
    let dpi = plan.render_dpi.clamp(72, 150);

    let mut report = Vec::new();
    report.push(format!("A: {} ({} s.)", first.file_name().unwrap_or_default().to_string_lossy(), pages_a.len()));
    report.push(format!("B: {} ({} s.)", second.file_name().unwrap_or_default().to_string_lossy(), pages_b.len()));
    report.push(String::new());

    let mut diff_images = Vec::new();
    let mut changed_pages = 0usize;
    let mut preview = None;

    for idx in 0..max_pages {
        check_cancel(cancel, en)?;
        let pnum = (idx + 1) as u32;
        let ta = pages_a.get(idx).map(|(_, id)| render::extract_page_text(&doc_a, *id)).unwrap_or_default();
        let tb = pages_b.get(idx).map(|(_, id)| render::extract_page_text(&doc_b, *id)).unwrap_or_default();
        let tdiff = line_diff_summary(&ta, &tb);

        let ia = match pages_a.get(idx) {
            Some((n, _)) => render::render_page(first, &doc_a, *n, dpi, cancel)?,
            None => RgbaImage::from_pixel(400, 560, Rgba([255, 255, 255, 255])),
        };
        let ib = match pages_b.get(idx) {
            Some((n, _)) => render::render_page(second, &doc_b, *n, dpi, cancel)?,
            None => RgbaImage::from_pixel(400, 560, Rgba([255, 255, 255, 255])),
        };
        let (diff_img, pct) = visual_diff(&ia, &ib);
        let differs = !tdiff.is_empty() || pct > 0.05;
        if differs {
            changed_pages += 1;
            report.push(format!(
                "=== {} {pnum} ({:.2}% {}) ===",
                tr(en, "Strana", "Page"),
                pct,
                tr(en, "rozdíl obrazem", "visual diff")
            ));
            for d in tdiff.iter().take(40) {
                report.push(d.clone());
            }
            report.push(String::new());
            if preview.is_none() {
                preview = Some(crate::image_edit::preview_cap(&diff_img, 900));
            }
            if diff_images.len() < 12 {
                diff_images.push((pnum, diff_img));
            }
        }
    }

    if changed_pages == 0 {
        report.push(tr(en, "Obě PDF vypadají textově i obrazově shodně.", "Both PDFs match in text and visual appearance."));
    }

    let mut saved = Vec::new();
    for (pnum, img) in diff_images {
        saved.push(save_png(&img, &format!("{} - diff s{pnum}", stem_of(first)), output)?);
    }

    Ok(Out {
        text: report.join("\n"),
        note: format!("{changed_pages}/{max_pages} {}", tr(en, "stran odlišných", "pages differ")),
        extension: "png",
        files: saved,
        preview,
        ..Default::default()
    })
}

fn apply_grayscale(img: &mut RgbaImage) {
    for p in img.pixels_mut() {
        let g = (p[0] as f32 * 0.299 + p[1] as f32 * 0.587 + p[2] as f32 * 0.114).round().clamp(0.0, 255.0) as u8;
        p.0 = [g, g, g, p[3]];
    }
}

fn apply_invert(img: &mut RgbaImage) {
    for p in img.pixels_mut() {
        p.0 = [255 - p[0], 255 - p[1], 255 - p[2], p[3]];
    }
}

fn apply_scan_effect(src: &RgbaImage, page_num: u32) -> RgbaImage {
    let mut rng = StdRng::seed_from_u64(0x5CA4_0000u64 ^ u64::from(page_num));
    let w = src.width();
    let h = src.height();
    let angle_deg: f32 = if page_num.is_multiple_of(2) { -0.85 } else { 0.95 };
    let rad = angle_deg.to_radians();
    let (sin_a, cos_a) = rad.sin_cos();
    let (cx, cy) = (w as f32 * 0.5, h as f32 * 0.5);
    let mut out = RgbaImage::from_pixel(w, h, Rgba([242, 238, 228, 255]));
    let max_r2 = (cx * cx + cy * cy).max(1.0);

    for y in 0..h {
        for x in 0..w {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let sx = (dx * cos_a + dy * sin_a + cx).round() as i32;
            let sy = (-dx * sin_a + dy * cos_a + cy).round() as i32;
            let base = if sx >= 0 && sy >= 0 && (sx as u32) < w && (sy as u32) < h {
                src.get_pixel(sx as u32, sy as u32).0
            } else {
                [242, 238, 228, 255]
            };
            // Warm paper tint, light vignette and deterministic scanner grain.
            let dist2 = (dx * dx + dy * dy) / max_r2;
            let vig = (1.0 - dist2 * 0.14).clamp(0.75, 1.0);
            let noise: f32 = rng.gen_range(-6.0..6.0);
            let r = (base[0] as f32 * 0.96 * vig + 8.0 + noise).clamp(0.0, 255.0) as u8;
            let g = (base[1] as f32 * 0.94 * vig + 6.0 + noise).clamp(0.0, 255.0) as u8;
            let b = (base[2] as f32 * 0.89 * vig + 2.0 + noise).clamp(0.0, 255.0) as u8;
            out.put_pixel(x, y, Rgba([r, g, b, 255]));
        }
    }
    imageops::blur(&out, 0.45)
}

fn add_letterhead(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let base_path = plan.files.first().ok_or_else(|| tr(en, "Vyber hlavní PDF.", "Select the main PDF."))?;
    let lh_path = plan
        .other_file
        .as_ref()
        .or_else(|| plan.files.get(1))
        .ok_or_else(|| tr(en, "Vyber hlavičkový papír (obrázek nebo PDF).", "Select a letterhead file (image or PDF)."))?;
    let mut doc = open_pdf(base_path, &plan.password, en)?;
    let pages = page_ids(&doc);
    let selected: BTreeSet<u32> = choose_pages(&plan.pages, pages.len() as u32, en)?.into_iter().collect();
    let alpha = plan.letterhead_opacity.clamp(0.05, 1.0);

    let ext = lh_path.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let lh_img_obj: Option<ObjectId> = if ext == "pdf" {
        let lh_doc = open_pdf(lh_path, "", en)?;
        let Some((pnum, _)) = page_ids(&lh_doc).into_iter().next() else {
            return Err(tr(en, "Hlavičkové PDF je prázdné.", "Letterhead PDF is empty."));
        };
        let rendered = render::render_page(lh_path, &lh_doc, pnum, plan.render_dpi.clamp(120, 200), cancel)?;
        let (w, h) = rendered.dimensions();
        let mut rgb = image::RgbImage::new(w, h);
        for (dst, src) in rgb.pixels_mut().zip(rendered.pixels()) {
            let [r, g, b, a] = src.0.map(u32::from);
            dst.0 = [r, g, b].map(|c| ((c * a + 255 * (255 - a)) / 255) as u8);
        }
        let dict = dictionary! {
            "Type" => "XObject", "Subtype" => "Image",
            "Width" => w as i64, "Height" => h as i64,
            "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
        };
        let mut stream = Stream::new(dict, rgb.into_raw());
        stream.compress().map_err(engine::err)?;
        Some(doc.add_object(stream))
    } else {
        let img = image::open(lh_path).map_err(engine::err)?.into_rgba8();
        let (w, h) = img.dimensions();
        let mut rgb = image::RgbImage::new(w, h);
        for (dst, src) in rgb.pixels_mut().zip(img.pixels()) {
            let [r, g, b, a] = src.0.map(u32::from);
            dst.0 = [r, g, b].map(|c| ((c * a + 255 * (255 - a)) / 255) as u8);
        }
        let dict = dictionary! {
            "Type" => "XObject", "Subtype" => "Image",
            "Width" => w as i64, "Height" => h as i64,
            "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
        };
        let mut stream = Stream::new(dict, rgb.into_raw());
        stream.compress().map_err(engine::err)?;
        Some(doc.add_object(stream))
    };

    let Some(img_id) = lh_img_obj else {
        return Err(tr(en, "Hlavičkový papír se nepodařilo načíst.", "Could not load letterhead."));
    };

    for (pnum, pid) in pages {
        if !selected.contains(&pnum) {
            continue;
        }
        check_cancel(cancel, en)?;
        let [left, bottom, pw, ph] = crate::pdf_edit::frame(&doc, pid);
        let mut resources = crate::pdf_edit::inherited(&doc, pid, b"Resources")
            .and_then(|r| r.as_dict().ok().cloned())
            .unwrap_or_default();
        let mut xobjs = resources
            .get(b"XObject")
            .ok()
            .and_then(|s| doc.dereference(s).ok())
            .and_then(|(_, s)| s.as_dict().ok().cloned())
            .unwrap_or_default();
        let mut gstates = resources
            .get(b"ExtGState")
            .ok()
            .and_then(|s| doc.dereference(s).ok())
            .and_then(|(_, s)| s.as_dict().ok().cloned())
            .unwrap_or_default();
        let lh_name = (1..).map(|n| format!("QuantLH{n}")).find(|n| !xobjs.has(n.as_bytes())).unwrap_or_else(|| "QuantLH".into());
        let gs_name = (1..).map(|n| format!("QuantLG{n}")).find(|n| !gstates.has(n.as_bytes())).unwrap_or_else(|| "QuantLG".into());
        xobjs.set(lh_name.clone(), img_id);
        gstates.set(gs_name.clone(), dictionary! { "Type" => "ExtGState", "ca" => alpha });
        resources.set("XObject", xobjs);
        resources.set("ExtGState", gstates);

        // Prepend letterhead so it always renders behind original page text.
        let under = format!("q /{gs_name} gs {pw:.3} 0 0 {ph:.3} {left:.3} {bottom:.3} cm /{lh_name} Do Q\nq\n");
        let start = doc.add_object(Stream::new(Dictionary::new(), under.into_bytes()));
        let end = doc.add_object(Stream::new(Dictionary::new(), b"\nQ\n".to_vec()));
        let old = match doc.get_dictionary(pid).ok().and_then(|d| d.get(b"Contents").ok()) {
            Some(Object::Reference(id)) => match doc.get_object(*id) {
                Ok(Object::Array(list)) => list.clone(),
                _ => vec![Object::Reference(*id)],
            },
            Some(Object::Array(list)) => list.clone(),
            _ => Vec::new(),
        };
        let mut contents = vec![Object::Reference(start)];
        contents.extend(old);
        contents.push(Object::Reference(end));
        if let Ok(pd) = doc.get_dictionary_mut(pid) {
            pd.set("Resources", resources);
            pd.set("Contents", contents);
        }
    }

    let saved = save_doc(&mut doc, &format!("{} - {}", stem_of(base_path), tr(en, "hlavička", "letterhead")), output)?;
    Ok(Out {
        text: tr(en, "Hlavičkový papír byl vložen pod obsah vybraných stránek.", "Letterhead placed beneath the content of selected pages."),
        note: format!("{} {}", selected.len(), tr(en, "stran", "pages")),
        extension: "pdf",
        files: vec![saved],
        ..Default::default()
    })
}

pub fn run(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    if plan.action == Action::Letterhead {
        return add_letterhead(plan, output, en, cancel);
    }
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber PDF soubor.", "Select a PDF file."))?;
    let doc = open_pdf(path, &plan.password, en)?;
    let pages = page_ids(&doc);
    let selected: BTreeSet<u32> = choose_pages(&plan.pages, pages.len() as u32, en)?.into_iter().collect();

    if plan.action == Action::RemoveBlank {
        let thresh = plan.blank_threshold.clamp(0.80, 0.9999);
        let mut keep = Vec::new();
        let mut removed = Vec::new();
        for (pnum, pid) in &pages {
            check_cancel(cancel, en)?;
            if !selected.contains(pnum) {
                keep.push(*pnum);
                continue;
            }
            let has_text = !render::extract_page_runs(&doc, *pid).is_empty();
            let img = render::render_page(path, &doc, *pnum, 72, cancel)?;
            let total_px = (u64::from(img.width()) * u64::from(img.height())).max(1);
            let white_px = img
                .pixels()
                .filter(|p| p[0] > 245 && p[1] > 245 && p[2] > 245)
                .count() as u64;
            let white_ratio = white_px as f32 / total_px as f32;
            if !has_text && white_ratio >= thresh {
                removed.push(*pnum);
            } else {
                keep.push(*pnum);
            }
        }
        if keep.is_empty() {
            return Err(tr(
                en,
                "Všechny stránky vypadají prázdně — nic nebylo odstraněno.",
                "All pages appear blank — nothing was removed.",
            ));
        }
        let mut out_doc = extract_page_subset(&doc, &keep)?;
        let saved = save_doc(&mut out_doc, &format!("{} - {}", stem_of(path), tr(en, "bez prázdných", "no blanks")), output)?;
        return Ok(Out {
            text: format!(
                "{}: {} ({})\n{}: {}",
                tr(en, "Odstraněno prázdných stránek", "Blank pages removed"),
                removed.len(),
                if removed.is_empty() { "-".into() } else { removed.iter().map(u32::to_string).collect::<Vec<_>>().join(", ") },
                tr(en, "Zachováno stránek", "Pages kept"),
                keep.len()
            ),
            note: format!("-{} {}", removed.len(), tr(en, "stran", "pages")),
            extension: "pdf",
            files: vec![saved],
            ..Default::default()
        });
    }

    if plan.action == Action::LongImage {
        let dpi = plan.render_dpi.clamp(72, 200);
        let mut rendered = Vec::new();
        for (pnum, _) in &pages {
            if !selected.contains(pnum) { continue; }
            check_cancel(cancel, en)?;
            rendered.push(render::render_page(path, &doc, *pnum, dpi, cancel)?);
        }
        if rendered.is_empty() {
            return Err(tr(en, "Žádné stránky k vykreslení.", "No pages to render."));
        }
        let sep = 4u32;
        let max_w = rendered.iter().map(RgbaImage::width).max().unwrap_or(1);
        let total_h: u64 = rendered.iter().map(|i| u64::from(i.height())).sum::<u64>()
            + u64::from(sep) * (rendered.len().saturating_sub(1) as u64);
        let scale = if total_h > 24_000 { 24_000.0 / total_h as f32 } else { 1.0 };
        let out_w = ((max_w as f32 * scale).round() as u32).max(16);
        let scaled: Vec<RgbaImage> = rendered
            .into_iter()
            .map(|img| {
                let tw = ((img.width() as f32 * scale).round() as u32).max(1);
                let th = ((img.height() as f32 * scale).round() as u32).max(1);
                if (scale - 1.0).abs() < 0.001 { img } else { imageops::resize(&img, tw, th, imageops::FilterType::Triangle) }
            })
            .collect();
        let out_h = scaled.iter().map(RgbaImage::height).sum::<u32>()
            + sep * (scaled.len().saturating_sub(1) as u32);
        let mut canvas = RgbaImage::from_pixel(out_w, out_h.max(1), Rgba([220, 220, 226, 255]));
        let mut y = 0i64;
        for img in &scaled {
            let x = (i64::from(out_w) - i64::from(img.width())) / 2;
            imageops::overlay(&mut canvas, img, x.max(0), y);
            y += i64::from(img.height()) + i64::from(sep);
        }
        let saved = save_png(&canvas, &format!("{} - {}", stem_of(path), tr(en, "dlouhý obrázek", "long image")), output)?;
        return Ok(Out {
            text: format!("{}×{} px ({} {})", canvas.width(), canvas.height(), scaled.len(), tr(en, "stran", "pages")),
            note: format!("{}×{}", canvas.width(), canvas.height()),
            extension: "png",
            files: vec![saved],
            preview: Some(crate::image_edit::preview_cap(&canvas, 900)),
            ..Default::default()
        });
    }

    // Grayscale, Invert, ScanEffect, Rasterize -> rebuilt image PDF
    let dpi = plan.render_dpi.clamp(72, 240);
    let mut built = Vec::new();
    let mut preview = None;
    for (pnum, pid) in &pages {
        check_cancel(cancel, en)?;
        let frame = crate::pdf_edit::frame(&doc, *pid);
        let mut img = render::render_page(path, &doc, *pnum, dpi, cancel)?;
        if selected.contains(pnum) {
            match plan.action {
                Action::Grayscale => apply_grayscale(&mut img),
                Action::Invert => apply_invert(&mut img),
                Action::ScanEffect => img = apply_scan_effect(&img, *pnum),
                _ => {}
            }
        }
        if preview.is_none() {
            preview = Some(crate::image_edit::preview_cap(&img, 900));
        }
        built.push((img, frame));
    }

    let use_jpeg = matches!(plan.action, Action::ScanEffect | Action::Rasterize);
    let mut out_doc = build_image_pdf(&built, use_jpeg, 84)?;
    let label = match plan.action {
        Action::Grayscale => tr(en, "šedá", "grayscale"),
        Action::Invert => tr(en, "inverze", "inverted"),
        Action::ScanEffect => tr(en, "sken", "scan"),
        _ => tr(en, "obrázkové PDF", "rasterized"),
    };
    let saved = save_doc(&mut out_doc, &format!("{} - {label}", stem_of(path)), output)?;
    Ok(Out {
        text: format!("{}: {}", tr(en, "Zpracováno stránek", "Pages processed"), built.len()),
        note: format!("{} {}", built.len(), tr(en, "stran", "pages")),
        warning: Some(tr(
            en,
            "Stránky byly převedeny na obrázky (text už nebude vybratelný).",
            "Pages were rasterized to images (text is no longer selectable).",
        )),
        extension: "pdf",
        files: vec![saved],
        preview,
    })
}
