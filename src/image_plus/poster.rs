//! Splits a large image across multiple printable A4 PDF sheets with configurable
//! width, orientation, margins, overlap for taping, cut marks and sheet labels
//! (`A1`, `B1`, ...), capped at 300 sheets.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Out, Plan, check_cancel, load_rgba, stem_of, tr};
use crate::engine;
use image::{RgbImage, Rgba, imageops};
use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use std::{fs, path::Path, sync::atomic::AtomicBool};

const MAX_SHEETS: usize = 300;
const MM_TO_PT: f32 = 72.0 / 25.4;

fn col_code(mut idx: usize) -> String {
    let mut s = String::new();
    loop {
        s.insert(0, (b'A' + (idx % 26) as u8) as char);
        if idx < 26 {
            break;
        }
        idx = idx / 26 - 1;
    }
    s
}

pub fn run(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber obrázek plakátu.", "Select a poster image."))?;
    let src = load_rgba(path, en)?;
    check_cancel(cancel, en)?;

    let (sw, sh) = (src.width().max(1), src.height().max(1));
    let poster_w_mm = plan.poster_width_mm.clamp(100.0, 4000.0);
    let poster_h_mm = poster_w_mm * sh as f32 / sw as f32;

    let (sheet_w_mm, sheet_h_mm) = if plan.poster_landscape { (297.0f32, 210.0f32) } else { (210.0f32, 297.0f32) };
    let margin_mm = plan.poster_margin_mm.clamp(5.0, 30.0);
    let printable_w = (sheet_w_mm - 2.0 * margin_mm).max(30.0);
    let printable_h = (sheet_h_mm - 2.0 * margin_mm).max(30.0);
    let overlap_mm = plan.poster_overlap_mm.clamp(0.0, (printable_w.min(printable_h) * 0.4).min(30.0));
    let step_x = (printable_w - overlap_mm).max(20.0);
    let step_y = (printable_h - overlap_mm).max(20.0);

    let cols = if poster_w_mm <= printable_w { 1 } else { ((poster_w_mm - overlap_mm) / step_x).ceil() as usize };
    let rows = if poster_h_mm <= printable_h { 1 } else { ((poster_h_mm - overlap_mm) / step_y).ceil() as usize };
    let total_sheets = cols.saturating_mul(rows);
    if total_sheets > MAX_SHEETS {
        return Err(format!(
            "{} ({total_sheets} > {MAX_SHEETS}).",
            tr(en, "Plakát by zabral příliš mnoho listů A4", "Poster would require too many A4 sheets")
        ));
    }

    let eff_dpi = sw as f32 / (poster_w_mm / 25.4);
    let mut doc = Document::with_version("1.7");
    let tree = doc.new_object_id();
    let mut kids = Vec::with_capacity(total_sheets);
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let sheet_w_pt = sheet_w_mm * MM_TO_PT;
    let sheet_h_pt = sheet_h_mm * MM_TO_PT;
    let margin_pt = margin_mm * MM_TO_PT;
    let mut preview = None;

    for r in 0..rows {
        for c in 0..cols {
            check_cancel(cancel, en)?;
            let code = format!("{}{}", col_code(c), r + 1);
            let x0_mm = c as f32 * step_x;
            let y0_mm = r as f32 * step_y;
            let slice_w_mm = (poster_w_mm - x0_mm).min(printable_w).max(1.0);
            let slice_h_mm = (poster_h_mm - y0_mm).min(printable_h).max(1.0);

            let px0 = ((x0_mm / poster_w_mm) * sw as f32).floor().clamp(0.0, (sw - 1) as f32) as u32;
            let py0 = ((y0_mm / poster_h_mm) * sh as f32).floor().clamp(0.0, (sh - 1) as f32) as u32;
            let pw = ((slice_w_mm / poster_w_mm) * sw as f32).ceil().max(1.0) as u32;
            let ph = ((slice_h_mm / poster_h_mm) * sh as f32).ceil().max(1.0) as u32;
            let crop_w = pw.min(sw.saturating_sub(px0)).max(1);
            let crop_h = ph.min(sh.saturating_sub(py0)).max(1);
            let tile = imageops::crop_imm(&src, px0, py0, crop_w, crop_h).to_image();

            if preview.is_none() {
                // Draw a visual grid preview of the whole poster split.
                let mut prev = crate::image_edit::preview_cap(&src, 600);
                let (rw, rh) = prev.dimensions();
                for cc in 1..cols {
                    let gx = ((cc as f32 * step_x / poster_w_mm) * rw as f32).round() as u32;
                    if gx < rw {
                        for gy in 0..rh { prev.put_pixel(gx, gy, Rgba([220, 45, 55, 255])); }
                    }
                }
                for rr in 1..rows {
                    let gy = ((rr as f32 * step_y / poster_h_mm) * rh as f32).round() as u32;
                    if gy < rh {
                        for gx in 0..rw { prev.put_pixel(gx, gy, Rgba([220, 45, 55, 255])); }
                    }
                }
                preview = Some(prev);
            }

            let mut rgb = RgbImage::new(tile.width(), tile.height());
            for (dst, s) in rgb.pixels_mut().zip(tile.pixels()) {
                let [rr, gg, bb, aa] = s.0.map(u32::from);
                dst.0 = [rr, gg, bb].map(|v| ((v * aa + 255 * (255 - aa)) / 255) as u8);
            }
            let mut jpg = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 90)
                .encode_image(&rgb)
                .map_err(engine::err)?;
            let img_id = doc.add_object(
                Stream::new(
                    dictionary! {
                        "Type" => "XObject",
                        "Subtype" => "Image",
                        "Width" => tile.width() as i64,
                        "Height" => tile.height() as i64,
                        "ColorSpace" => "DeviceRGB",
                        "BitsPerComponent" => 8,
                        "Filter" => "DCTDecode",
                    },
                    jpg,
                )
                .with_compression(false),
            );

            let dw = slice_w_mm * MM_TO_PT;
            let dh = slice_h_mm * MM_TO_PT;
            let ix = margin_pt;
            let iy = sheet_h_pt - margin_pt - dh;
            let ops = format!(
                "q {dw:.2} 0 0 {dh:.2} {ix:.2} {iy:.2} cm /Im Do Q \
                 q 0.4 G 0.5 w [3 2] 0 d {ix:.2} {iy:.2} {dw:.2} {dh:.2} re S Q \
                 BT /F1 8 Tf 0.35 g 1 0 0 1 {ix:.2} {:.2} Tm ({code} - {poster_w_mm:.0}x{poster_h_mm:.0}mm) Tj ET",
                (iy - 11.0).max(6.0)
            );
            let content_id = doc.add_object(Stream::new(Dictionary::new(), ops.into_bytes()));
            let page_id = doc.add_object(dictionary! {
                "Type" => "Page",
                "Parent" => tree,
                "MediaBox" => vec![0.into(), 0.into(), sheet_w_pt.into(), sheet_h_pt.into()],
                "Contents" => content_id,
                "Resources" => dictionary! {
                    "XObject" => dictionary! { "Im" => img_id },
                    "Font" => dictionary! { "F1" => font_id },
                },
            });
            kids.push(Object::Reference(page_id));
        }
    }

    doc.objects.insert(tree, dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => total_sheets as i64 }.into());
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    doc.trailer.set("Root", root);

    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let out_path = temp.path().join(format!("{} - plakát {}x{}.pdf", stem_of(path), cols, rows));
    let mut f = std::io::BufWriter::new(fs::File::create(&out_path).map_err(engine::err)?);
    doc.save_to(&mut f).map_err(engine::err)?;
    drop(f);
    let saved = engine::publish(&out_path, output)?;

    let warning = if eff_dpi < 100.0 {
        Some(format!(
            "{} ({eff_dpi:.0} DPI).",
            tr(en, "Rozlišení plakátu je nízké — zblízka bude měkký", "Poster resolution is low — print may look soft up close")
        ))
    } else {
        None
    };

    Ok(Out {
        text: format!(
            "{}: {cols}×{rows} = {total_sheets} A4\n{}: {poster_w_mm:.0}×{poster_h_mm:.0} mm\nDPI: {eff_dpi:.0}",
            tr(en, "Listy", "Sheets"),
            tr(en, "Rozměr plakátu", "Poster size")
        ),
        note: format!("{cols}×{rows} A4 ({eff_dpi:.0} DPI)"),
        warning,
        extension: "pdf",
        files: vec![saved],
        preview,
    })
}
