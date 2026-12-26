use super::{Action::*, *};
use std::io::Read;
pub fn load(s: &str) -> Option<Vec<u8>> {
    let p = Path::new(s);
    if !p.is_absolute() || s.starts_with("//") || s.starts_with(char::from(92)) {
        return None;
    }
    let meta = p.metadata().ok()?;
    if !meta.is_file() || meta.len() > 100_000_000 || meta.len() == 0 {
        return None;
    }
    let mut buf = vec![];
    std::fs::File::open(p).ok()?.take(100_000_001).read_to_end(&mut buf).ok()?;
    (buf.len() <= 100_000_000).then_some(buf)
}
pub fn solve(a: Action, s: &str, _: bool, cancel: &AtomicBool) -> Option<String> {
    if a == CreateXlsx {
        sheets::create(s)?;
        return Some(s.to_string());
    }
    let mut lines = s.lines();
    if a == SheetPdf {
        let data = load(lines.next()?)?;
        let chosen = lines.next().unwrap_or("").trim();
        let names = book(&data, "", Sheets, cancel)?;
        let mut out = String::new();
        for name in names.lines().filter(|n| chosen.is_empty() || *n == chosen) {
            let table = book(&data, name, XlsxCsv, cancel).unwrap_or_default();
            if table.trim().is_empty() {
                continue;
            }
            let table = crate::data_plus::tables::read(&table)?;
            if !out.is_empty() {
                out += &format!("\n\n{}\n\n", word::NEXT);
            }
            let table = crate::data_edit::table::Table { head: table.head, rows: table.rows };
            let safe = |s: &String| s.replace('*', "\\*").replace('_', "\\_").replace('`', "\\`").replace('[', "\\[");
            let table = crate::data_edit::table::Table { head: table.head.iter().map(safe).collect(), rows: table.rows.iter().map(|r| r.iter().map(safe).collect()).collect() };
            out += &format!("# {}\n\n{}", name.replace(['*', '_', '`', '['], " "), crate::data_edit::markdown_table(&table));
        }
        return (!out.is_empty()).then_some(out);
    }
    let data = load(lines.next()?)?;
    book(&data, lines.next().unwrap_or("").trim(), a, cancel)
}

/// Reads a workbook of any kind. Excel's own files keep their exact way.
fn book(data: &[u8], sheet: &str, a: Action, cancel: &AtomicBool) -> Option<String> {
    use calamine::{Data, Reader};
    if let Some(parts) = container::read(data, cancel).filter(|p| p.contains_key("xl/workbook.xml")) {
        return sheets::read(&parts, sheet, a);
    }
    let mut book = calamine::open_workbook_auto_from_rs(std::io::Cursor::new(data)).ok()?;
    let names = book.sheet_names();
    if a == Sheets {
        return Some(names.join("\n"));
    }
    let name = if sheet.is_empty() { names.first()? } else { names.iter().find(|n| *n == sheet)? };
    let range = book.worksheet_range(name).ok()?;
    let (high, wide) = range.end()?;
    if (u64::from(high) + 1) * (u64::from(wide) + 1) > 4_000_000 {
        return None;
    }
    let show = |d: &Data| match d {
        Data::Empty => String::new(),
        Data::String(s) => s.clone(),
        Data::Bool(b) => b.to_string(),
        Data::Int(n) => n.to_string(),
        Data::Float(n) => format!("{n:.14e}").parse::<f64>().unwrap_or(*n).to_string(),
        Data::DateTime(t) => t.as_datetime().map_or_else(|| t.as_f64().to_string(), |t| {
            let text = t.format("%Y-%m-%d %H:%M:%S").to_string();
            text.strip_suffix(" 00:00:00").or(text.strip_suffix(":00")).unwrap_or(&text).to_owned()
        }),
        Data::DateTimeIso(s) | Data::DurationIso(s) => s.replace('T', " "),
        Data::Error(e) => e.to_string(),
    };
    let rows = (0..=high).map(|r| (0..=wide).map(|c| range.get_value((r, c)).map(show).unwrap_or_default()).collect()).collect();
    sheets::write(rows, a)
}
