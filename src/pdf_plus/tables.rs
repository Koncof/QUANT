//! Multi-PDF text search (with page number and snippet context) and PDF
//! table-to-CSV extraction based on baseline y-grouping and column x-clustering,
//! with explicit uncertainty warnings when table alignment is ambiguous.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Out, Plan, check_cancel, choose_pages, open_pdf, page_ids, render, stem_of, tr};
use crate::engine;
use std::{fs, path::Path, sync::atomic::AtomicBool};

fn csv_escape(cell: &str) -> String {
    if cell.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_owned()
    }
}

fn snippet_around(text: &str, match_start: usize, match_len: usize, ctx_chars: usize) -> String {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let start_idx = chars.iter().position(|(b, _)| *b >= match_start).unwrap_or(0);
    let end_idx = chars
        .iter()
        .position(|(b, _)| *b >= match_start.saturating_add(match_len))
        .unwrap_or(chars.len());
    let s = start_idx.saturating_sub(ctx_chars);
    let e = (end_idx + ctx_chars).min(chars.len());
    let mut out = String::new();
    if s > 0 { out.push('…'); }
    for &(_, ch) in &chars[s..e] {
        out.push(if ch == '\n' || ch == '\r' || ch == '\t' { ' ' } else { ch });
    }
    if e < chars.len() { out.push('…'); }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn search_multi(plan: &Plan, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    if plan.files.is_empty() {
        return Err(tr(en, "Vyber aspoň jeden PDF soubor.", "Select at least one PDF file."));
    }
    let query = plan.search_query.trim();
    if query.is_empty() {
        return Err(tr(en, "Zadej hledaný text.", "Enter a search query."));
    }
    let needle = query.to_lowercase();
    let mut lines = Vec::new();
    let mut errors = Vec::new();
    let mut hits = 0usize;

    for path in &plan.files {
        check_cancel(cancel, en)?;
        let fname = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let doc = match open_pdf(path, &plan.password, en) {
            Ok(d) => d,
            Err(e) => {
                errors.push(format!("{fname}: {e}"));
                continue;
            }
        };
        for (pnum, pid) in page_ids(&doc) {
            check_cancel(cancel, en)?;
            let text = render::extract_page_text(&doc, pid);
            let lower = text.to_lowercase();
            let mut from = 0usize;
            while let Some(pos) = lower.get(from..).and_then(|s| s.find(&needle)) {
                let start = from + pos;
                let snip = snippet_around(&lower, start, needle.len(), 32);
                // Keep original casing when byte offsets align.
                let display_snip = if lower.len() == text.len() {
                    snippet_around(&text, start, needle.len(), 32)
                } else {
                    snip
                };
                lines.push(format!("{fname} | s. {pnum} | {display_snip}"));
                hits += 1;
                if hits >= 2_000 {
                    break;
                }
                from = start.saturating_add(needle.len().max(1));
                if from >= lower.len() { break; }
            }
            if hits >= 2_000 { break; }
        }
        if hits >= 2_000 { break; }
    }

    let mut report = Vec::new();
    if hits == 0 {
        report.push(tr(en, "Nenalezen žádný výskyt.", "No matches found."));
    } else {
        report.push(format!(
            "{}: {hits} ({} {})",
            tr(en, "Nalezeno", "Matches"),
            plan.files.len(),
            tr(en, "souborů", "files")
        ));
        report.push(String::new());
        report.extend(lines);
    }
    if !errors.is_empty() {
        report.push(String::new());
        report.push(format!("=== {} ===", tr(en, "Přeskočené soubory", "Skipped files")));
        report.extend(errors);
    }
    let warning = if hits >= 2_000 {
        Some(tr(en, "Zobrazeno prvních 2 000 výskytů.", "Showing first 2,000 matches."))
    } else {
        None
    };

    Ok(Out {
        text: report.join("\n"),
        note: format!("{hits} {}", tr(en, "výskytů", "matches")),
        warning,
        ..Default::default()
    })
}

pub fn extract_tables(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber PDF soubor.", "Select a PDF file."))?;
    let doc = open_pdf(path, &plan.password, en)?;
    let pages = page_ids(&doc);
    let selected = choose_pages(&plan.pages, pages.len() as u32, en)?;

    let mut all_rows: Vec<Vec<String>> = Vec::new();
    let mut uncertain = false;
    let mut multi_col_rows = 0usize;
    let mut total_rows = 0usize;

    for (pnum, pid) in pages {
        if !selected.contains(&pnum) { continue; }
        check_cancel(cancel, en)?;
        let mut runs = render::extract_page_runs(&doc, pid);
        runs.retain(|r| !r.text.trim().is_empty());
        if runs.is_empty() {
            uncertain = true;
            continue;
        }
        // Group text runs into rows by baseline `y`.
        runs.sort_by(|a, b| b.y.total_cmp(&a.y).then_with(|| a.x.total_cmp(&b.x)));
        let mut heights: Vec<f32> = runs.iter().map(|r| r.height).collect();
        heights.sort_by(f32::total_cmp);
        let med_h = heights.get(heights.len() / 2).copied().unwrap_or(10.0).max(6.0);
        let row_tol = med_h * 0.55;

        let mut rows: Vec<Vec<render::TextRun>> = Vec::new();
        for run in runs {
            if let Some(last_row) = rows.last_mut()
                && let Some(first) = last_row.first()
                && (first.y - run.y).abs() <= row_tol
            {
                last_row.push(run);
            } else {
                rows.push(vec![run]);
            }
        }
        for row in &mut rows {
            row.sort_by(|a, b| a.x.total_cmp(&b.x));
        }

        // Cluster starting x coordinates across rows to find columns.
        let mut xs: Vec<f32> = rows.iter().flat_map(|r| r.iter().map(|c| c.x)).collect();
        xs.sort_by(f32::total_cmp);
        let mut col_anchors: Vec<f32> = Vec::new();
        let col_tol = (med_h * 1.8).max(18.0);
        for x in xs {
            if let Some(last) = col_anchors.last_mut() {
                if (x - *last).abs() <= col_tol {
                    *last = *last * 0.8 + x * 0.2;
                } else {
                    col_anchors.push(x);
                }
            } else {
                col_anchors.push(x);
            }
        }

        if col_anchors.len() < 2 {
            uncertain = true;
        }
        let n_cols = col_anchors.len().max(1);
        let mut col_counts = std::collections::BTreeMap::<usize, usize>::new();

        for row in rows {
            let mut cells = vec![String::new(); n_cols];
            for run in row {
                let ci = col_anchors
                    .iter()
                    .enumerate()
                    .min_by(|a, b| (a.1 - run.x).abs().total_cmp(&(b.1 - run.x).abs()))
                    .map_or(0, |(i, _)| i);
                if !cells[ci].is_empty() {
                    cells[ci].push(' ');
                }
                cells[ci].push_str(run.text.trim());
            }
            let filled = cells.iter().filter(|c| !c.is_empty()).count();
            if filled >= 2 {
                multi_col_rows += 1;
            }
            *col_counts.entry(filled).or_default() += 1;
            total_rows += 1;
            all_rows.push(cells);
        }
        let consistent = col_counts.values().max().copied().unwrap_or(0);
        if total_rows > 0 && (consistent as f32 / total_rows as f32) < 0.65 {
            uncertain = true;
        }
    }

    if total_rows < 2 || multi_col_rows == 0 || (multi_col_rows as f32 / total_rows.max(1) as f32) < 0.6 {
        uncertain = true;
    }

    let csv = all_rows
        .iter()
        .map(|row| row.iter().map(|c| csv_escape(c)).collect::<Vec<_>>().join(","))
        .collect::<Vec<_>>()
        .join("\n");

    let mut saved = Vec::new();
    if !csv.is_empty() {
        fs::create_dir_all(output).map_err(engine::err)?;
        let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
        let out_path = temp.path().join(format!("{} - {}.csv", stem_of(path), tr(en, "tabulka", "table")));
        fs::write(&out_path, csv.as_bytes()).map_err(engine::err)?;
        saved.push(engine::publish(&out_path, output)?);
    }

    let warning = if uncertain {
        Some(tr(
            en,
            "Rozpoznání tabulky není jisté (sloupce se nepravidelně zarovnávají nebo PDF neobsahuje jasnou mřížku). Výsledek před použitím zkontroluj.",
            "Table detection is uncertain (columns align irregularly or PDF lacks a clear grid). Review the CSV before relying on it.",
        ))
    } else {
        None
    };

    Ok(Out {
        text: if csv.is_empty() {
            tr(en, "V PDF nebyl nalezen žádný text pro tabulku.", "No extractable text found for tables.")
        } else {
            csv
        },
        note: format!("{} {}", all_rows.len(), tr(en, "řádků", "rows")),
        warning,
        extension: "csv",
        files: saved,
        ..Default::default()
    })
}
