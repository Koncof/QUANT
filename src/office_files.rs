//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::calculate::common::*;
use std::sync::atomic::AtomicBool;
mod panel;
pub use panel::Panel;
mod documents;
mod slides;
mod typeset;
mod word;
mod files;
mod mail;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    Sheets,
    XlsxCsv,
    XlsxJson,
    CreateXlsx,
    DocText,
    DocMd,
    DocPdf,
    SlidesPdf,
    SheetPdf,
    CreateDoc,
    Notebook,
    Pdf,
    PdfMd,
    PdfHtml,
    Merge,
    Email,
    Attachment,
}

pub type Plan = Input<Action>;
mod items;
pub use items::ITEMS;
pub const ENGINE: crate::form::Engine<Action> = crate::form::Engine { items: ITEMS, run, draw: |_, _, _| {}, save: Some(|p, en, c, d, _| save(p, en, c, d)) };

pub fn apply(plan: &Plan, en: bool) -> Result<String, String> {
    run(plan, en, &AtomicBool::new(false))
}

fn run(plan: &Plan, en: bool, cancel: &AtomicBool) -> Result<String, String> {
    use Action::*;
    let text = plan.text.trim();
    let most = if matches!(plan.action, PdfHtml | PdfMd) { 20_000_000 } else { 65536 };
    if text.is_empty() || text.len() > most || text.contains('\0') {
        return Err(tr(
            en,
            "Zadej 1 až 65 536 bajtů bez nulového znaku.",
            "Enter 1 to 65,536 bytes without NUL.",
        )
        .into());
    }
    let result = match plan.action {
        SlidesPdf => slides::convert(text, en, cancel).map(|d| d.1),
        Sheets | XlsxCsv | XlsxJson | CreateXlsx | SheetPdf => files::solve(plan.action, text, en, cancel),
        DocText | DocMd | DocPdf | CreateDoc | Notebook | Pdf | PdfMd | PdfHtml | Merge => {
            documents::solve(plan.action, text, en, cancel)
        }
        Email | Attachment => mail::solve(plan.action, text, en, cancel),
    };
    result.filter(|s| !s.is_empty() && s.len() <= 20_000_000).ok_or_else(|| {
        tr(
            en,
            "Z těchto hodnot nejde nic vytvořit. Zkontroluj, jestli dávají smysl.",
            "These values give no result. Check that they make sense.",
        )
        .into()
    })
}
mod container;
mod sheets;
use std::path::Path;
fn save(plan: &Plan, en: bool, cancel: &AtomicBool, path: &Path) -> Result<String, String> {
    if plan.action == Action::SlidesPdf {
        let (pdf, report) = slides::convert(plan.text.trim(), en, cancel).ok_or_else(|| tr(en, "Prezentaci nejde přečíst. Zkontroluj soubor a čísla snímků.", "The presentation can't be read. Check the file and the slide numbers."))?;
        let source = crate::form::unpack(plan.text.trim()).first().map(|p| Path::new(p.trim()).file_stem().unwrap_or_default().to_string_lossy().chars().take(80).collect::<String>()).unwrap_or_default();
        let _ = report;
        return publish(path, &format!("{source}.pdf"), &pdf, cancel);
    }
    let out = run(plan, en, cancel)?;
    match plan.action {
        Action::Attachment => mail::save_attachment(plan.text.trim(), path, cancel),
        Action::CreateXlsx => publish(path, "Data.xlsx", &sheets::create(&plan.text).ok_or("XLSX")?, cancel),
        Action::XlsxCsv => publish(path, "Data.csv", out.as_bytes(), cancel),
        Action::XlsxJson => publish(path, "Data.json", out.as_bytes(), cancel),
        Action::CreateDoc => publish(path, "Text.docx", &documents::docx(&plan.text).ok_or("DOCX")?, cancel),
        Action::Notebook | Action::DocMd => publish(path, "Text.md", out.as_bytes(), cancel),
        Action::PdfMd | Action::PdfHtml | Action::DocPdf | Action::SheetPdf => {
            // Tables with many columns need the paper turned.
            let wide = plan.action == Action::SheetPdf && out.lines().filter(|l| l.starts_with('|')).any(|l| l.replace("\\|", "").matches('|').count() > 7);
            let source = std::path::Path::new(plan.text.lines().next().unwrap_or_default().trim());
            let name = source.file_stem().filter(|_| matches!(plan.action, Action::DocPdf | Action::SheetPdf)).map_or("Text".into(), |s| s.to_string_lossy().chars().take(80).collect::<String>());
            let (out, media) = match plan.action {
                Action::DocPdf => documents::whole(plan.text.trim(), cancel).unwrap_or((out, Default::default())),
                Action::PdfHtml => (out, documents::page(plan.text.trim()).map(|p| p.1).unwrap_or_default()),
                _ => (out, Default::default()),
            };
            publish(path, &format!("{name}.pdf"), &typeset::pdf(&out, wide, &media, en, cancel)?, cancel)
        }
        Action::Pdf => publish(
            path,
            "Text.pdf",
            &crate::paperwork::pdf::plain(&out, en, cancel)?,
            cancel,
        ),
        Action::Merge => {
            let mut paths = vec![];
            for (i, s) in documents::merge(&plan.text.trim().replace("\r\n", "\n"))
                .ok_or("CSV")?
                .iter()
                .enumerate()
            {
                paths.push(publish(path, &format!("letter-{}.txt", i + 1), s.as_bytes(), cancel)?)
            }
            Ok(paths.join("\n"))
        }
        _ => publish(path, "Text.txt", out.as_bytes(), cancel),
    }
}
