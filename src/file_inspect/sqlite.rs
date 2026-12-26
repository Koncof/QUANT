//! Pure-Rust read-only SQLite 3 reader: validates header, lists schema tables
//! from `sqlite_master` (page 1), and reads up to the first 10 rows per table
//! directly from B-tree pages. Physically cannot modify the database, and is
//! strictly bounds- and cycle-checked against corrupted files.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use std::collections::BTreeSet;

fn read_u16_be(d: &[u8], off: usize) -> Option<u16> {
    let b = d.get(off..off.checked_add(2)?)?;
    Some(u16::from_be_bytes([b[0], b[1]]))
}
fn read_u32_be(d: &[u8], off: usize) -> Option<u32> {
    let b = d.get(off..off.checked_add(4)?)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn read_varint(d: &[u8], pos: &mut usize) -> Option<u64> {
    let mut val = 0u64;
    for i in 0..9 {
        let &b = d.get(*pos)?;
        *pos += 1;
        if i == 8 {
            val = (val << 8) | u64::from(b);
            return Some(val);
        }
        val = (val << 7) | u64::from(b & 0x7F);
        if (b & 0x80) == 0 {
            return Some(val);
        }
    }
    Some(val)
}

fn parse_record(payload: &[u8]) -> Vec<String> {
    let mut pos = 0usize;
    let Some(hdr_len) = read_varint(payload, &mut pos).map(|v| v as usize) else {
        return Vec::new();
    };
    if hdr_len == 0 || hdr_len > payload.len() {
        return Vec::new();
    }
    let mut stypes = Vec::new();
    while pos < hdr_len && stypes.len() < 128 {
        let Some(st) = read_varint(payload, &mut pos) else { break };
        stypes.push(st);
    }
    let mut data_pos = hdr_len;
    let mut cols = Vec::with_capacity(stypes.len());
    for st in stypes {
        let cell = match st {
            0 => "NULL".into(),
            1 => {
                let s = payload.get(data_pos..data_pos + 1).map(|b| (b[0] as i8).to_string()).unwrap_or_default();
                data_pos = data_pos.saturating_add(1);
                s
            }
            2 => {
                let s = payload.get(data_pos..data_pos + 2).map(|b| i16::from_be_bytes([b[0], b[1]]).to_string()).unwrap_or_default();
                data_pos = data_pos.saturating_add(2);
                s
            }
            3 => {
                let s = payload.get(data_pos..data_pos + 3).map(|b| {
                    let v = ((i32::from(b[0] as i8)) << 16) | (i32::from(b[1]) << 8) | i32::from(b[2]);
                    v.to_string()
                }).unwrap_or_default();
                data_pos = data_pos.saturating_add(3);
                s
            }
            4 => {
                let s = payload.get(data_pos..data_pos + 4).map(|b| i32::from_be_bytes([b[0], b[1], b[2], b[3]]).to_string()).unwrap_or_default();
                data_pos = data_pos.saturating_add(4);
                s
            }
            5 => {
                let s = payload.get(data_pos..data_pos + 6).map(|b| {
                    let mut v = i64::from(b[0] as i8);
                    for &x in &b[1..] { v = (v << 8) | i64::from(x); }
                    v.to_string()
                }).unwrap_or_default();
                data_pos = data_pos.saturating_add(6);
                s
            }
            6 => {
                let s = payload.get(data_pos..data_pos + 8).map(|b| {
                    let mut a = [0u8; 8];
                    a.copy_from_slice(b);
                    i64::from_be_bytes(a).to_string()
                }).unwrap_or_default();
                data_pos = data_pos.saturating_add(8);
                s
            }
            7 => {
                let s = payload.get(data_pos..data_pos + 8).map(|b| {
                    let mut a = [0u8; 8];
                    a.copy_from_slice(b);
                    format!("{}", f64::from_be_bytes(a))
                }).unwrap_or_default();
                data_pos = data_pos.saturating_add(8);
                s
            }
            8 => "0".into(),
            9 => "1".into(),
            n if n >= 12 && n.is_multiple_of(2) => {
                let len = ((n - 12) / 2) as usize;
                let end = data_pos.saturating_add(len).min(payload.len());
                data_pos = end;
                format!("<BLOB {len} B>")
            }
            n if n >= 13 && !n.is_multiple_of(2) => {
                let len = ((n - 13) / 2) as usize;
                let end = data_pos.saturating_add(len).min(payload.len());
                let txt = String::from_utf8_lossy(&payload[data_pos..end]).replace('\n', " ");
                data_pos = end;
                if txt.chars().count() > 80 {
                    format!("{}…", txt.chars().take(80).collect::<String>())
                } else {
                    txt
                }
            }
            _ => "?".into(),
        };
        cols.push(cell);
    }
    cols
}

fn collect_table_rows(
    db: &[u8],
    page_size: usize,
    page_num: u32,
    limit: usize,
    visited: &mut BTreeSet<u32>,
    depth: usize,
    out: &mut Vec<Vec<String>>,
) {
    if page_num == 0 || depth > 24 || out.len() >= limit || !visited.insert(page_num) {
        return;
    }
    let Some(p_off) = (page_num as usize).checked_sub(1).and_then(|i| i.checked_mul(page_size)) else {
        return;
    };
    let Some(page) = db.get(p_off..p_off.saturating_add(page_size)) else {
        return;
    };
    let hdr = if page_num == 1 { 100usize } else { 0usize };
    let Some(&ptype) = page.get(hdr) else { return };
    let cell_count = read_u16_be(page, hdr + 3).unwrap_or(0) as usize;

    match ptype {
        0x0D => {
            // Table B-tree leaf page
            let ptrs_start = hdr + 8;
            for i in 0..cell_count.min(4096) {
                if out.len() >= limit { break; }
                let Some(coff) = read_u16_be(page, ptrs_start + i * 2).map(usize::from) else { break };
                if coff >= page.len() { continue; }
                let mut pos = coff;
                let Some(payload_len) = read_varint(page, &mut pos).map(|v| v as usize) else { continue };
                let Some(_rowid) = read_varint(page, &mut pos) else { continue };
                // Inline payload (handles non-overflow records directly; truncates cleanly on huge blobs).
                let avail = page.len().saturating_sub(pos);
                let take = payload_len.min(avail).min(65_536);
                let rec = parse_record(&page[pos..pos + take]);
                if !rec.is_empty() {
                    out.push(rec);
                }
            }
        }
        0x05 => {
            // Table B-tree interior page
            let ptrs_start = hdr + 12;
            for i in 0..cell_count.min(4096) {
                if out.len() >= limit { break; }
                let Some(coff) = read_u16_be(page, ptrs_start + i * 2).map(usize::from) else { break };
                if let Some(child) = read_u32_be(page, coff) {
                    collect_table_rows(db, page_size, child, limit, visited, depth + 1, out);
                }
            }
            if out.len() < limit
                && let Some(right) = read_u32_be(page, hdr + 8)
            {
                collect_table_rows(db, page_size, right, limit, visited, depth + 1, out);
            }
        }
        _ => {}
    }
}

pub fn inspect_sqlite(db: &[u8]) -> Result<String, String> {
    if db.len() < 100 || !db.starts_with(b"SQLite format 3\0") {
        return Err(crate::form::tell("Soubor není platná databáze SQLite 3.", "This is not a valid SQLite 3 database.").into());
    }
    let raw_ps = read_u16_be(db, 16).ok_or(crate::form::tell("Chybí velikost stránky.", "The database is damaged."))?;
    let page_size = if raw_ps == 1 { 65_536usize } else { usize::from(raw_ps) };
    if !(512..=65_536).contains(&page_size) || !page_size.is_power_of_two() {
        return Err(crate::form::tell("Neplatná velikost stránky SQLite.", "The database is damaged.").into());
    }
    let pages_header = read_u32_be(db, 28).unwrap_or(0);
    let encoding = match read_u32_be(db, 56).unwrap_or(1) {
        1 => "UTF-8",
        2 => "UTF-16LE",
        3 => "UTF-16BE",
        _ => crate::form::tell("neznámé", "unknown"),
    };

    let mut schema_rows = Vec::new();
    let mut visited = BTreeSet::new();
    collect_table_rows(db, page_size, 1, 200, &mut visited, 0, &mut schema_rows);

    let mut out = vec![
        crate::form::told!("Formát: SQLite 3 (jen pro čtení)", "Format: SQLite 3 (read-only)"),
        crate::form::told!("Velikost stránky: {page_size} B, stránek: {pages_header}, kódování: {encoding}", "Page size: {page_size} B, pages: {pages_header}, encoding: {encoding}"),
        crate::form::told!("Objektů ve schématu: {}", "Objects in the schema: {}", schema_rows.len()),
        String::new(),
    ];

    let mut tables = Vec::new();
    for row in &schema_rows {
        if row.len() >= 5 {
            let kind = &row[0];
            let name = &row[1];
            let root: u32 = row[3].parse().unwrap_or(0);
            let sql = &row[4];
            if kind == "table" && root > 0 {
                tables.push((name.clone(), root, sql.clone()));
            } else {
                out.push(format!("[{kind}] {name}"));
            }
        }
    }

    for (tname, root, sql) in tables.into_iter().take(30) {
        out.push(format!("=== Tabulka: {tname} (str. {root}) ==="));
        if !sql.is_empty() && sql != "NULL" {
            out.push(format!("SQL: {sql}"));
        }
        let mut rows = Vec::new();
        let mut v = BTreeSet::new();
        collect_table_rows(db, page_size, root, 10, &mut v, 0, &mut rows);
        if rows.is_empty() {
            out.push(crate::form::tell("  (prázdná nebo nečitelná tabulka)", "  (empty or unreadable table)").into());
        } else {
            for r in rows {
                out.push(format!("  | {} |", r.join(" | ")));
            }
        }
        out.push(String::new());
    }
    Ok(out.join("\n"))
}
