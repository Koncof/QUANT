//! AcroForm inspection, filling (including Czech UTF-16BE text, checkboxes and
//! dropdown/radio choices), and flattening (burns text as vector glyph outlines
//! using embedded Ubuntu font so diacritics render without external fonts).
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{
    Out, Plan, check_cancel, decode_pdf_string, encode_pdf_string, open_pdf, page_ids, save_doc,
    stem_of, tr,
};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::atomic::AtomicBool,
};

#[derive(Clone, Debug)]
pub struct FormField {
    pub id: ObjectId,
    pub name: String,
    pub field_type: String,
    pub value: String,
    pub options: Vec<String>,
    pub read_only: bool,
    pub is_checkbox: bool,
    pub is_radio: bool,
}

fn read_string_or_name(doc: &Document, obj: &Object) -> String {
    let resolved = doc.dereference(obj).map(|(_, o)| o).unwrap_or(obj);
    match resolved {
        Object::String(bytes, _) => decode_pdf_string(bytes),
        Object::Name(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        Object::Array(arr) => arr
            .iter()
            .map(|x| read_string_or_name(doc, x))
            .collect::<Vec<_>>()
            .join(", "),
        _ => String::new(),
    }
}

pub(super) fn collect_fields(doc: &Document) -> Vec<FormField> {
    let mut fields = Vec::new();
    let mut seen = BTreeSet::new();

    fn walk(
        doc: &Document,
        id: ObjectId,
        prefix: &str,
        inherited_ft: &str,
        inherited_ff: i64,
        depth: usize,
        seen: &mut BTreeSet<ObjectId>,
        out: &mut Vec<FormField>,
    ) {
        if depth > 16 || !seen.insert(id) || out.len() >= 2000 {
            return;
        }
        let Ok(dict) = doc.get_dictionary(id) else {
            return;
        };
        let part = dict
            .get(b"T")
            .ok()
            .map(|o| read_string_or_name(doc, o))
            .unwrap_or_default();
        let full_name = match (prefix.is_empty(), part.is_empty()) {
            (_, true) => prefix.to_owned(),
            (true, false) => part,
            (false, false) => format!("{prefix}.{part}"),
        };
        let ft = dict
            .get(b"FT")
            .ok()
            .map(|o| read_string_or_name(doc, o))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| inherited_ft.to_owned());
        let ff = dict.get(b"Ff").and_then(Object::as_i64).unwrap_or(inherited_ff);

        let kids = dict.get(b"Kids").ok().and_then(|o| doc.dereference(o).ok()).and_then(|(_, o)| o.as_array().ok());
        let is_radio = ft == "Btn" && (ff & (1 << 15)) != 0;
        let has_field_kids = kids.is_some_and(|list| {
            list.iter().any(|k| {
                k.as_reference()
                    .ok()
                    .and_then(|kid| doc.get_dictionary(kid).ok())
                    .is_some_and(|d| d.has(b"T"))
            })
        });

        if has_field_kids && let Some(list) = kids {
            for k in list {
                if let Ok(kid) = k.as_reference() {
                    walk(doc, kid, &full_name, &ft, ff, depth + 1, seen, out);
                }
            }
            return;
        }

        if !ft.is_empty() && !full_name.is_empty() {
            let value = dict
                .get(b"V")
                .or_else(|_| dict.get(b"AS"))
                .ok()
                .map(|o| read_string_or_name(doc, o))
                .unwrap_or_default();
            let options = dict
                .get(b"Opt")
                .ok()
                .and_then(|o| doc.dereference(o).ok())
                .and_then(|(_, o)| o.as_array().ok())
                .map(|arr| {
                    arr.iter()
                        .map(|item| {
                            let r = doc.dereference(item).map(|(_, o)| o).unwrap_or(item);
                            if let Object::Array(pair) = r && let Some(last) = pair.last() {
                                read_string_or_name(doc, last)
                            } else {
                                read_string_or_name(doc, r)
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            let is_push = ft == "Btn" && (ff & (1 << 16)) != 0;
            let is_checkbox = ft == "Btn" && !is_radio && !is_push;
            out.push(FormField {
                id,
                name: full_name,
                field_type: ft,
                value,
                options,
                read_only: (ff & 1) != 0,
                is_checkbox,
                is_radio,
            });
        }
    }

    if let Ok(cat) = doc.catalog()
        && let Ok(acro_obj) = cat.get(b"AcroForm")
        && let Ok((_, Object::Dictionary(acro))) = doc.dereference(acro_obj)
        && let Ok(fields_arr) = acro.get(b"Fields").and_then(|o| doc.dereference(o)).map(|(_, o)| o)
        && let Ok(list) = fields_arr.as_array()
    {
        for item in list {
            if let Ok(id) = item.as_reference() {
                walk(doc, id, "", "", 0, 0, &mut seen, &mut fields);
            }
        }
    }
    // Also pick up orphan widget annotations not listed in AcroForm/Fields.
    for (_, page_id) in page_ids(doc) {
        if let Ok(pd) = doc.get_dictionary(page_id)
            && let Ok(annots) = pd.get(b"Annots").and_then(|o| doc.dereference(o)).map(|(_, o)| o)
            && let Ok(list) = annots.as_array()
        {
            for item in list {
                if let Ok(id) = item.as_reference()
                    && let Ok(d) = doc.get_dictionary(id)
                    && d.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Widget")
                {
                    walk(doc, id, "", "", 0, 0, &mut seen, &mut fields);
                }
            }
        }
    }
    fields
}

fn on_state_name(doc: &Document, widget_id: ObjectId) -> Vec<u8> {
    if let Ok(dict) = doc.get_dictionary(widget_id)
        && let Ok(ap) = dict.get(b"AP").and_then(|o| doc.dereference(o)).map(|(_, o)| o)
        && let Ok(ap_d) = ap.as_dict()
        && let Ok(n) = ap_d.get(b"N").and_then(|o| doc.dereference(o)).map(|(_, o)| o)
        && let Ok(n_d) = n.as_dict()
    {
        for (k, _) in n_d.iter() {
            if k != b"Off" {
                return k.clone();
            }
        }
    }
    b"Yes".to_vec()
}

pub(super) fn is_truthy(val: &str) -> bool {
    matches!(
        val.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "ano" | "on" | "x" | "checked" | "zaškrtnuto"
    )
}

fn flatten_widgets(doc: &mut Document) -> Result<usize, String> {
    let font = crate::pdf_edit::font()?;
    let pages = page_ids(doc);
    let mut burned = 0usize;

    for (_, page_id) in pages {
        let annot_refs: Vec<Object> = doc
            .get_dictionary(page_id)
            .ok()
            .and_then(|d| d.get(b"Annots").ok())
            .and_then(|o| doc.dereference(o).ok())
            .and_then(|(_, o)| o.as_array().ok().cloned())
            .unwrap_or_default();
        if annot_refs.is_empty() {
            continue;
        }
        let mut keep_annots = Vec::new();
        let mut looks = Vec::new();
        let mut overlay = String::new();

        for item in annot_refs {
            let Ok(wid) = item.as_reference() else {
                keep_annots.push(item);
                continue;
            };
            let is_widget = doc
                .get_dictionary(wid)
                .ok()
                .and_then(|d| d.get(b"Subtype").ok())
                .and_then(|o| o.as_name().ok())
                == Some(b"Widget");
            if !is_widget {
                keep_annots.push(item);
                continue;
            }
            let Ok(wdict) = doc.get_dictionary(wid).cloned() else {
                continue;
            };
            // The field's own picture has the right font, size and place. Text that
            // was just filled in has none.
            if let Some(look) = crate::pdf_edit::layout::look(doc, &wdict) {
                burned += usize::from(look.is_some());
                looks.extend(look);
                continue;
            }
            let rect: Vec<f32> = wdict
                .get(b"Rect")
                .ok()
                .and_then(|o| o.as_array().ok())
                .map(|a| a.iter().filter_map(|v| v.as_float().ok()).collect())
                .unwrap_or_default();
            if rect.len() != 4 {
                continue;
            }
            let (x0, y0, x1, y1) = (rect[0].min(rect[2]), rect[1].min(rect[3]), rect[0].max(rect[2]), rect[1].max(rect[3]));
            let (rw, rh) = ((x1 - x0).max(4.0), (y1 - y0).max(4.0));

            let parent_val = wdict
                .get(b"Parent")
                .and_then(Object::as_reference)
                .ok()
                .and_then(|pid| doc.get_dictionary(pid).ok());
            let ft = wdict
                .get(b"FT")
                .ok()
                .or_else(|| parent_val.and_then(|p| p.get(b"FT").ok()))
                .map(|o| read_string_or_name(doc, o))
                .unwrap_or_default();
            let raw_val = wdict
                .get(b"V")
                .or_else(|_| wdict.get(b"AS"))
                .ok()
                .or_else(|| parent_val.and_then(|p| p.get(b"V").ok()))
                .map(|o| read_string_or_name(doc, o))
                .unwrap_or_default();

            if ft == "Btn" {
                let checked = !raw_val.is_empty() && raw_val != "Off";
                overlay.push_str(&format!("q 1 g {x0:.2} {y0:.2} {rw:.2} {rh:.2} re f 0 G 0.8 w {x0:.2} {y0:.2} {rw:.2} {rh:.2} re S "));
                if checked {
                    overlay.push_str(&format!(
                        "1.5 w {:.2} {:.2} m {:.2} {:.2} l {:.2} {:.2} l S ",
                        x0 + rw * 0.2,
                        y0 + rh * 0.5,
                        x0 + rw * 0.42,
                        y0 + rh * 0.22,
                        x0 + rw * 0.82,
                        y0 + rh * 0.8
                    ));
                }
                overlay.push_str("Q\n");
                burned += 1;
            } else if !raw_val.is_empty() {
                let size = (rh * 0.62).clamp(6.0, 14.0);
                let (paths, text_w) = crate::pdf_edit::shapes(&font, &raw_val);
                let sx = if text_w * size > (rw - 4.0).max(4.0) {
                    (rw - 4.0).max(4.0) / text_w.max(0.01)
                } else {
                    size
                };
                let ty = y0 + (rh - sx * 0.72) * 0.5;
                overlay.push_str(&format!(
                    "q 0 g {sx:.4} 0 0 {sx:.4} {:.2} {ty:.2} cm\n{paths}\nQ\n",
                    x0 + 2.0
                ));
                burned += 1;
            }
        }

        if !looks.is_empty() {
            let own = crate::pdf_edit::inherited(doc, page_id, b"Resources").and_then(|r| r.as_dict().ok().cloned());
            let mut own = own.unwrap_or_default();
            overlay.push_str(&crate::pdf_edit::layout::place(doc, &mut own, &looks));
            if let Ok(page) = doc.get_dictionary_mut(page_id) {
                page.set("Resources", own);
            }
        }
        if !overlay.is_empty() {
            let (before, after) = crate::pdf_edit::balance(&doc.get_page_content(page_id));
            let start = doc.add_object(Stream::new(Dictionary::new(), "q\n".repeat(before).into_bytes()));
            let mut end = Stream::new(Dictionary::new(), format!("\n{}\n{overlay}", "Q ".repeat(after)).into_bytes());
            let _ = end.compress();
            let end_id = doc.add_object(end);
            let old = match doc.get_dictionary(page_id).ok().and_then(|d| d.get(b"Contents").ok()) {
                Some(Object::Reference(id)) => match doc.get_object(*id) {
                    Ok(Object::Array(list)) => list.clone(),
                    _ => vec![Object::Reference(*id)],
                },
                Some(Object::Array(list)) => list.clone(),
                _ => Vec::new(),
            };
            let mut contents = vec![Object::Reference(start)];
            contents.extend(old);
            contents.push(Object::Reference(end_id));
            if let Ok(pd) = doc.get_dictionary_mut(page_id) {
                pd.set("Contents", contents);
            }
        }
        if let Ok(pd) = doc.get_dictionary_mut(page_id) {
            if keep_annots.is_empty() {
                pd.remove(b"Annots");
            } else {
                pd.set("Annots", keep_annots);
            }
        }
    }

    if let Ok(cat) = doc.catalog_mut() {
        cat.remove(b"AcroForm");
    }
    Ok(burned)
}

pub fn run(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    check_cancel(cancel, en)?;
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber PDF soubor.", "Select a PDF file."))?;
    let mut doc = open_pdf(path, &plan.password, en)?;
    let fields = collect_fields(&doc);

    if plan.action == super::Action::FormsInspect {
        if fields.is_empty() {
            return Ok(Out {
                text: tr(en, "PDF neobsahuje žádná interaktivní formulářová pole (AcroForm).", "This PDF contains no interactive form fields (AcroForm)."),
                note: tr(en, "0 polí", "0 fields"),
                ..Default::default()
            });
        }
        let mut lines = Vec::with_capacity(fields.len() + 2);
        lines.push(format!("{}: {}", tr(en, "Počet polí", "Field count"), fields.len()));
        lines.push(String::new());
        for f in &fields {
            let kind = if f.is_checkbox {
                tr(en, "zaškrtávací", "checkbox")
            } else if f.is_radio {
                tr(en, "přepínač", "radio")
            } else {
                match f.field_type.as_str() {
                    "Tx" => tr(en, "text", "text"),
                    "Ch" => tr(en, "výběr", "choice"),
                    "Sig" => tr(en, "podpis", "signature"),
                    other => other.to_owned(),
                }
            };
            let opts = if f.options.is_empty() {
                String::new()
            } else {
                format!(" [{}]", f.options.join(" | "))
            };
            let ro = if f.read_only { tr(en, " (jen ke čtení)", " (read-only)") } else { String::new() };
            lines.push(format!("{}={}  # {kind}{ro}{opts}", f.name, f.value));
        }
        return Ok(Out {
            text: lines.join("\n"),
            note: format!("{} {}", fields.len(), tr(en, "polí", "fields")),
            ..Default::default()
        });
    }

    // FormsFill (+ optional flatten)
    let mut values: BTreeMap<String, String> = BTreeMap::new();
    for line in plan.form_values.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            values.insert(k.trim().to_owned(), v.trim().to_owned());
        }
    }

    values.extend(plan.form_fields.iter().cloned());

    let mut updated = 0usize;
    let mut missing = Vec::new();
    for (key, val) in &values {
        check_cancel(cancel, en)?;
        let Some(field) = fields.iter().find(|f| f.name == *key) else {
            missing.push(key.clone());
            continue;
        };
        if field.is_checkbox {
            let yes = on_state_name(&doc, field.id);
            let name = if is_truthy(val) { yes } else { b"Off".to_vec() };
            if let Ok(dict) = doc.get_dictionary_mut(field.id) {
                dict.set("V", Object::Name(name.clone()));
                dict.set("AS", Object::Name(name));
                updated += 1;
            }
        } else if field.is_radio {
            let name = val.as_bytes().to_vec();
            let kid_ids: Vec<ObjectId> = doc
                .get_dictionary(field.id)
                .ok()
                .and_then(|d| d.get(b"Kids").ok())
                .and_then(|o| o.as_array().ok())
                .map(|a| a.iter().filter_map(|x| x.as_reference().ok()).collect())
                .unwrap_or_default();
            if let Ok(dict) = doc.get_dictionary_mut(field.id) {
                dict.set("V", Object::Name(name.clone()));
                updated += 1;
            }
            for kid in kid_ids {
                let on = on_state_name(&doc, kid);
                let state = if on == name { on } else { b"Off".to_vec() };
                if let Ok(kd) = doc.get_dictionary_mut(kid) {
                    kd.set("AS", Object::Name(state));
                }
            }
        } else if let Ok(dict) = doc.get_dictionary_mut(field.id) {
            dict.set("V", encode_pdf_string(val));
            dict.remove(b"AP");
            updated += 1;
        }
    }

    // Request viewer appearance regeneration when not flattened.
    if !plan.form_flatten
        && let Ok(cat) = doc.catalog()
        && let Ok(Object::Reference(acro_id)) = cat.get(b"AcroForm")
    {
        let acro_id = *acro_id;
        if let Ok(acro) = doc.get_dictionary_mut(acro_id) {
            acro.set("NeedAppearances", true);
        }
    }

    let flattened = if plan.form_flatten { flatten_widgets(&mut doc)? } else { 0 };
    let suffix = if plan.form_flatten { tr(en, "vyplněno a zploštěno", "filled and flattened") } else { tr(en, "vyplněno", "filled") };
    let saved = save_doc(&mut doc, &format!("{} - {suffix}", stem_of(path)), output)?;

    let warning = if !missing.is_empty() {
        Some(format!(
            "{}: {}",
            tr(en, "Nenalezená pole", "Fields not found"),
            missing.join(", ")
        ))
    } else if fields.is_empty() {
        Some(tr(en, "V PDF nebyla nalezena žádná formulářová pole.", "No form fields found in PDF."))
    } else {
        None
    };

    Ok(Out {
        text: format!(
            "{}: {updated}\n{}: {flattened}",
            tr(en, "Vyplněných polí", "Fields updated"),
            tr(en, "Zploštěných widgetů", "Widgets flattened")
        ),
        note: format!("{updated} {}", tr(en, "polí aktualizováno", "fields updated")),
        warning,
        extension: "pdf",
        files: vec![saved],
        ..Default::default()
    })
}
