use super::{Action, Action::*, container::*, number};
use chrono::NaiveDate;
fn column(mut n: usize) -> String {
    let mut s = String::new();
    while n > 0 {
        n -= 1;
        s.insert(0, (b'A' + (n % 26) as u8) as char);
        n /= 26;
    }
    s
}
pub fn create(s: &str) -> Option<Vec<u8>> {
    let t = crate::data_plus::tables::read(s)?;
    let mut sheet =
        String::from(r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cols>"#);
    for (i, key) in t.head.iter().enumerate() {
        let w = t
            .rows
            .iter()
            .map(|r| r[i].chars().count())
            .max()
            .unwrap_or(0)
            .max(key.chars().count())
            .clamp(10, 48)
            + 3;
        let c = i + 1;
        sheet += &format!(r#"<col min="{c}" max="{c}" width="{w}" customWidth="1"/>"#);
    }
    sheet += "</cols><sheetData>";
    for (i, row) in std::iter::once(&t.head).chain(t.rows.iter()).enumerate() {
        let n = i + 1;
        sheet += &format!("<row r=\"{n}\">");
        for (j, text) in row.iter().enumerate() {
            let cell = format!("{}{n}", column(j + 1));
            if i > 0 {
                if let Ok(date) = text.parse::<NaiveDate>() {
                    let days = (date - NaiveDate::from_ymd_opt(1899, 12, 30)?).num_days();
                    if days >= 61 {
                        sheet += &format!(r#"<c r="{cell}" s="2"><v>{days}</v></c>"#);
                        continue;
                    }
                }
                if let Some(x) = number(text).filter(|_| {
                    text.len() <= 15
                        && !(text.starts_with('0') && text.len() > 1 && text.bytes().all(|b| b.is_ascii_digit()))
                }) {
                    sheet += &format!(r#"<c r="{cell}"><v>{x}</v></c>"#);
                    continue;
                }
            }
            sheet += &format!(
                r#"<c r="{cell}" s="{}" t="inlineStr"><is><t xml:space="preserve">{}</t></is></c>"#,
                u8::from(i == 0),
                escape(text)
            );
        }
        sheet += "</row>";
    }
    package("xlsx", &(sheet + "</sheetData></worksheet>"))
}
/// Whether a format of numbers shows a day or an hour: `d. m. yyyy`.
fn shows_time(code: &str) -> bool {
    let (mut quoted, mut skip, mut inside) = (false, false, false);
    code.chars().any(|c| {
        if std::mem::take(&mut skip) {
            return false;
        }
        match c {
            '"' => quoted = !quoted,
            '\\' | '_' | '*' => skip = true,
            '[' => inside = true,
            ']' => inside = false,
            _ => return !quoted && !inside && matches!(c.to_ascii_lowercase(), 'd' | 'm' | 'y' | 'h' | 's'),
        }
        false
    })
}
fn text(n: roxmltree::Node<'_, '_>) -> String {
    n.descendants()
        .filter(|n| n.has_tag_name("t") && !n.ancestors().any(|a| a.has_tag_name("rPh")))
        .filter_map(|n| n.text())
        .collect()
}
pub fn read(parts: &Parts, sheet: &str, a: Action) -> Option<String> {
    let book = xml(parts.get("xl/workbook.xml")?)?;
    let links = xml(parts.get("xl/_rels/workbook.xml.rels")?)?;
    let sheets: Vec<_> = book.descendants().filter(|n| n.has_tag_name("sheet")).collect();
    if a == Sheets {
        return Some(
            sheets
                .iter()
                .filter_map(|n| n.attribute("name"))
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
    let selected = if sheet.is_empty() {
        sheets.first()?
    } else {
        sheets.iter().find(|n| n.attribute("name") == Some(sheet))?
    };
    let id = selected.attributes().find(|v| v.name() == "id")?.value();
    let link = links.descendants().find(|n| n.attribute("Id") == Some(id))?;
    if link.attribute("TargetMode") == Some("External") {
        return None;
    }
    let target = link.attribute("Target")?;
    let path = if target.starts_with('/') {
        target[1..].to_string()
    } else {
        format!("xl/{target}")
    };
    let doc = xml(parts.get(&path)?)?;
    let shared = if let Some(source) = parts.get("xl/sharedStrings.xml") {
        xml(source)?
            .descendants()
            .filter(|n| n.has_tag_name("si"))
            .map(text)
            .collect::<Vec<_>>()
    } else {
        vec![]
    };
    let mut styles = vec![];
    if let Some(data) = parts.get("xl/styles.xml") {
        let styles_xml = xml(data)?;
        // Dates in the Czech form are the author's own format, not one of the built-in.
        let own: std::collections::HashSet<&str> = styles_xml
            .descendants()
            .filter(|n| n.has_tag_name("numFmt"))
            .filter(|n| n.attribute("formatCode").is_some_and(shows_time))
            .filter_map(|n| n.attribute("numFmtId"))
            .collect();
        if let Some(xfs) = styles_xml.descendants().find(|n| n.has_tag_name("cellXfs")) {
            styles = xfs
                .children()
                .filter(|n| n.has_tag_name("xf"))
                .map(|n| n.attribute("numFmtId").is_some_and(|f| matches!(f, "14" | "15" | "16" | "17" | "18" | "19" | "20" | "21" | "22" | "45" | "46" | "47") || own.contains(f)))
                .collect()
        }
    }
    let date1904 = book
        .descendants()
        .any(|n| matches!(n.attribute("date1904"), Some("1" | "true")));
    let mut rows = vec![];
    let mut size = 0;
    let mut width = 0;
    for row in doc.descendants().filter(|n| n.has_tag_name("row")) {
        let number = row
            .attribute("r")
            .map(str::parse::<usize>)
            .transpose()
            .ok()?
            .unwrap_or(rows.len() + 1);
        if number <= rows.len() || number > 1_048_576 {
            return None;
        }
        rows.resize_with(number - 1, Vec::new);
        let mut cells = vec![];
        for c in row.children().filter(|n| n.has_tag_name("c")) {
            let mut k = 0usize;
            if let Some(id) = c.attribute("r") {
                for b in id.bytes().take_while(u8::is_ascii_uppercase) {
                    k = k * 26 + (b - b'A') as usize + 1;
                    if k > 16_384 {
                        return None;
                    }
                }
                if k <= cells.len()
                    || id
                        .trim_start_matches(|c: char| c.is_ascii_uppercase())
                        .parse::<usize>()
                        .ok()?
                        != number
                {
                    return None;
                }
            }
            if cells.len() >= 16_384 {
                return None;
            }
            if k > 0 {
                cells.resize(k - 1, String::new())
            }
            let raw = c
                .children()
                .find(|n| n.has_tag_name("v"))
                .and_then(|n| n.text())
                .unwrap_or("");
            let date = c
                .attribute("s")
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(|i| styles.get(i))
                .copied()
                .unwrap_or(false);
            let value = match c.attribute("t") {
                Some("s") => shared.get(raw.parse::<usize>().ok()?)?.clone(),
                Some("inlineStr") => text(c),
                Some("b") => {
                    if raw == "1" {
                        "true".into()
                    } else {
                        "false".into()
                    }
                }
                _ if date && !raw.is_empty() => {
                    let n = raw.parse::<f64>().ok()?;
                    if !(0. ..2_958_466.).contains(&n) {
                        cells.push(raw.into());
                        continue;
                    }
                    // Half a second more, as the fraction is never exact.
                    let seconds = ((n.fract() * 86_400.).round() as u32).min(86_399);
                    let clock = if seconds % 60 == 0 { format!("{:02}:{:02}", seconds / 3600, seconds / 60 % 60) } else { format!("{:02}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60) };
                    if n < 1. {
                        cells.push(clock);
                        continue;
                    }
                    let base = if date1904 {
                        NaiveDate::from_ymd_opt(1904, 1, 1)?
                    } else {
                        NaiveDate::from_ymd_opt(1899, 12, if n < 60. { 31 } else { 30 })?
                    };
                    let day = base.checked_add_days(chrono::Days::new(n as u64))?;
                    if seconds > 0 { format!("{day} {clock}") } else { day.to_string() }
                }
                // `0.30000000000000004` is 0.3 also in Excel.
                _ if raw.len() > 16 && raw.contains('.') => raw.parse::<f64>().ok().and_then(|n| format!("{n:.14e}").parse::<f64>().ok()).map_or(raw.into(), |n| n.to_string()),
                _ => raw.into(),
            };
            size += value.len() + 1;
            if size > 50_000_000 {
                return None;
            }
            cells.push(value);
        }
        width = width.max(cells.len());
        rows.push(cells);
        if rows.len() * width > 4_000_000 {
            return None;
        }
    }
    write(rows, a)
}
/// Rows as a table for the screen or as JSON with columns in their order.
pub fn write(rows: Vec<Vec<String>>, a: Action) -> Option<String> {
    if rows.is_empty() {
        return None;
    }
    let t = crate::data_edit::table::Table::new(rows, true);
    Some(if a == XlsxJson { t.json(false).write(true) } else { t.csv(';', true) })
}
