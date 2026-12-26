//! Part C extensions for `file_inspect`:
//! - Apache Parquet viewer (pure-Rust `PAR1` + Thrift Compact Protocol footer,
//!   schema, row groups, codecs, and first 200 rows for UNCOMPRESSED / GZIP)
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use flate2::read::GzDecoder;
use std::io::Read;

// ---------------------------------------------------------------------------
// Minimal Pure-Rust Apache Parquet Reader (schema + first 200 rows)
// ---------------------------------------------------------------------------

struct ThriftCompact<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> ThriftCompact<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn u8(&mut self) -> Result<u8, String> {
        let b = *self.data.get(self.pos).ok_or(crate::form::tell("Soubor Parquet je poškozený.", "The Parquet file is damaged."))?;
        self.pos += 1;
        Ok(b)
    }
    fn varint(&mut self) -> Result<u64, String> {
        let mut res = 0u64;
        let mut shift = 0u32;
        loop {
            let b = self.u8()?;
            res |= ((b & 0x7F) as u64) << shift;
            if b & 0x80 == 0 {
                return Ok(res);
            }
            shift += 7;
            if shift >= 64 {
                return Err(crate::form::tell("Soubor Parquet je poškozený.", "The Parquet file is damaged.").into());
            }
        }
    }
    fn zigzag(&mut self) -> Result<i64, String> {
        let n = self.varint()?;
        Ok(((n >> 1) as i64) ^ (-((n & 1) as i64)))
    }
    fn string(&mut self) -> Result<String, String> {
        let len = self.varint()? as usize;
        let end = self.pos.checked_add(len).ok_or(crate::form::tell("Soubor Parquet je poškozený.", "The Parquet file is damaged."))?;
        let slice = self.data.get(self.pos..end).ok_or(crate::form::tell("Soubor Parquet je poškozený.", "The Parquet file is damaged."))?;
        self.pos = end;
        Ok(String::from_utf8_lossy(slice).into_owned())
    }
    fn field_header(&mut self, last_id: &mut i16) -> Result<Option<(i16, u8)>, String> {
        let b = self.u8()?;
        if b == 0 {
            return Ok(None);
        }
        let delta = (b >> 4) as i16;
        let ftype = b & 0x0F;
        let id = if delta == 0 {
            self.zigzag()? as i16
        } else {
            *last_id + delta
        };
        *last_id = id;
        Ok(Some((id, ftype)))
    }
    fn list_header(&mut self) -> Result<(u8, usize), String> {
        let b = self.u8()?;
        let elem_type = b & 0x0F;
        let hi = (b >> 4) as usize;
        let len = if hi == 0x0F { self.varint()? as usize } else { hi };
        if len > 1_000_000 {
            return Err(crate::form::tell("Soubor Parquet je poškozený.", "The Parquet file is damaged.").into());
        }
        Ok((elem_type, len))
    }
    fn skip(&mut self, ftype: u8, depth: u32) -> Result<(), String> {
        if depth > 32 {
            return Err(crate::form::tell("Soubor Parquet je poškozený.", "The Parquet file is damaged.").into());
        }
        match ftype {
            1 | 2 => Ok(()), // bool true/false encoded in header
            3 => { self.u8()?; Ok(()) }
            4..=6 => { self.varint()?; Ok(()) }
            7 => {
                let end = self.pos.checked_add(8).ok_or("EOF")?;
                if end > self.data.len() { return Err("EOF double".into()); }
                self.pos = end;
                Ok(())
            }
            8 => { self.string()?; Ok(()) }
            9 | 10 => {
                let (et, len) = self.list_header()?;
                for _ in 0..len { self.skip(et, depth + 1)?; }
                Ok(())
            }
            11 => {
                let len = self.varint()? as usize;
                if len == 0 { return Ok(()); }
                let kv = self.u8()?;
                let (kt, vt) = (kv >> 4, kv & 0x0F);
                for _ in 0..len {
                    self.skip(kt, depth + 1)?;
                    self.skip(vt, depth + 1)?;
                }
                Ok(())
            }
            12 => {
                let mut last = 0i16;
                while let Some((_, ft)) = self.field_header(&mut last)? {
                    self.skip(ft, depth + 1)?;
                }
                Ok(())
            }
            _ => Err(format!("Unknown Thrift type {ftype}")),
        }
    }
}

#[derive(Clone, Debug, Default)]
struct SchemaCol {
    name: String,
    ptype: i32,
    rep_type: i32,
    num_children: i32,
}

#[derive(Clone, Debug, Default)]
struct ColChunk {
    codec: i32,
    num_values: i64,
    data_page_offset: i64,
    total_compressed_size: i64,
}

fn ptype_name(t: i32) -> &'static str {
    match t {
        0 => "BOOLEAN",
        1 => "INT32",
        2 => "INT64",
        3 => "INT96",
        4 => "FLOAT",
        5 => "DOUBLE",
        6 => "BYTE_ARRAY/UTF8",
        7 => "FIXED_LEN_BYTE_ARRAY",
        _ => "GROUP",
    }
}

fn codec_name(c: i32) -> &'static str {
    match c {
        0 => "UNCOMPRESSED",
        1 => "SNAPPY",
        2 => "GZIP",
        3 => "LZO",
        4 => "BROTLI",
        5 => "LZ4",
        6 => "ZSTD",
        7 => "LZ4_RAW",
        _ => "UNKNOWN",
    }
}

fn read_schema_elem(t: &mut ThriftCompact<'_>) -> Result<SchemaCol, String> {
    let mut c = SchemaCol { ptype: -1, rep_type: 0, ..Default::default() };
    let mut last = 0i16;
    while let Some((id, ft)) = t.field_header(&mut last)? {
        match (id, ft) {
            (1, 5) => c.ptype = t.zigzag()? as i32,
            (3, 5) => c.rep_type = t.zigzag()? as i32,
            (4, 8) => c.name = t.string()?,
            (5, 5) => c.num_children = t.zigzag()? as i32,
            _ => t.skip(ft, 1)?,
        }
    }
    Ok(c)
}

fn read_col_metadata(t: &mut ThriftCompact<'_>) -> Result<ColChunk, String> {
    let mut cc = ColChunk::default();
    let mut last = 0i16;
    while let Some((id, ft)) = t.field_header(&mut last)? {
        match (id, ft) {
            (4, 5) => cc.codec = t.zigzag()? as i32,
            (5, 6) => cc.num_values = t.zigzag()?,
            (7, 6) => cc.total_compressed_size = t.zigzag()?,
            (9, 6) => cc.data_page_offset = t.zigzag()?,
            _ => t.skip(ft, 1)?,
        }
    }
    Ok(cc)
}

fn read_col_chunk(t: &mut ThriftCompact<'_>) -> Result<ColChunk, String> {
    let mut cc = ColChunk::default();
    let mut last = 0i16;
    while let Some((id, ft)) = t.field_header(&mut last)? {
        match (id, ft) {
            (3, 12) => cc = read_col_metadata(t)?,
            _ => t.skip(ft, 1)?,
        }
    }
    Ok(cc)
}

fn decode_plain_values(buf: &[u8], ptype: i32, max_vals: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while out.len() < max_vals && pos < buf.len() {
        match ptype {
            1 if pos + 4 <= buf.len() => {
                let v = i32::from_le_bytes([buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]]);
                out.push(v.to_string());
                pos += 4;
            }
            2 if pos + 8 <= buf.len() => {
                let v = i64::from_le_bytes(buf[pos..pos + 8].try_into().unwrap_or([0; 8]));
                out.push(v.to_string());
                pos += 8;
            }
            4 if pos + 4 <= buf.len() => {
                let v = f32::from_le_bytes([buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]]);
                out.push(format!("{v}"));
                pos += 4;
            }
            5 if pos + 8 <= buf.len() => {
                let v = f64::from_le_bytes(buf[pos..pos + 8].try_into().unwrap_or([0; 8]));
                out.push(format!("{v}"));
                pos += 8;
            }
            6 if pos + 4 <= buf.len() => {
                let len = u32::from_le_bytes([buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]]) as usize;
                pos += 4;
                if pos + len > buf.len() { break; }
                out.push(String::from_utf8_lossy(&buf[pos..pos + len]).into_owned());
                pos += len;
            }
            0 => {
                let byte = buf[pos];
                for bit in 0..8 {
                    if out.len() >= max_vals { break; }
                    out.push(if (byte >> bit) & 1 == 1 { "true" } else { "false" }.into());
                }
                pos += 1;
            }
            _ => break,
        }
    }
    out
}

pub fn inspect_parquet(data: &[u8]) -> Result<String, String> {
    if data.len() < 12 {
        return Err(crate::form::tell("Soubor je na Parquet příliš malý.", "File is too small to be Apache Parquet.").into());
    }
    let tail_magic = &data[data.len() - 4..];
    if tail_magic == b"PARE" {
        return Err(crate::form::tell("Zašifrovaný Parquet (PARE) nejde přečíst.", "Encrypted Parquet file (PARE) cannot be inspected.").into());
    }
    if &data[..4] != b"PAR1" || tail_magic != b"PAR1" {
        return Err(crate::form::tell("Tohle není soubor Parquet.", "Invalid Parquet magic header/footer (expected PAR1).").into());
    }
    let footer_len = u32::from_le_bytes([
        data[data.len() - 8], data[data.len() - 7], data[data.len() - 6], data[data.len() - 5],
    ]) as usize;
    if footer_len > data.len() - 12 {
        return Err(crate::form::tell("Soubor Parquet je neúplný.", "Parquet footer length exceeds file size.").into());
    }
    let footer = &data[data.len() - 8 - footer_len..data.len() - 8];
    let mut t = ThriftCompact::new(footer);

    let mut version = 0i32;
    let mut num_rows = 0i64;
    let mut schema: Vec<SchemaCol> = Vec::new();
    let mut row_groups: Vec<(i64, Vec<ColChunk>)> = Vec::new();
    let mut created_by = String::new();

    let mut last = 0i16;
    while let Some((id, ft)) = t.field_header(&mut last)? {
        match (id, ft) {
            (1, 5) => version = t.zigzag()? as i32,
            (2, 9) => {
                let (_, len) = t.list_header()?;
                for _ in 0..len {
                    schema.push(read_schema_elem(&mut t)?);
                }
            }
            (3, 6) => num_rows = t.zigzag()?,
            (4, 9) => {
                let (_, rglen) = t.list_header()?;
                for _ in 0..rglen {
                    let mut rg_rows = 0i64;
                    let mut chunks = Vec::new();
                    let mut rgl = 0i16;
                    while let Some((rid, rft)) = t.field_header(&mut rgl)? {
                        match (rid, rft) {
                            (1, 9) => {
                                let (_, clen) = t.list_header()?;
                                for _ in 0..clen {
                                    chunks.push(read_col_chunk(&mut t)?);
                                }
                            }
                            (3, 6) => rg_rows = t.zigzag()?,
                            _ => t.skip(rft, 2)?,
                        }
                    }
                    row_groups.push((rg_rows, chunks));
                }
            }
            (6, 8) => created_by = t.string()?,
            _ => t.skip(ft, 1)?,
        }
    }

    let leaves: Vec<&SchemaCol> = schema.iter().skip(1).filter(|c| c.num_children == 0).collect();
    let mut lines = vec![
        format!("=== Apache Parquet v{version} ==="),
        crate::form::told!("Řádků: {num_rows} | skupin řádků: {} | sloupců: {}", "Rows: {num_rows} | Row groups: {} | Columns: {}", row_groups.len(), leaves.len()),
    ];
    if !created_by.is_empty() {
        lines.push(crate::form::told!("Vytvořil: {created_by}", "Created by: {created_by}"));
    }
    lines.push("\n--- Schema ---".into());
    for (i, col) in leaves.iter().enumerate() {
        let codec = row_groups.first().and_then(|(_, cs)| cs.get(i)).map(|c| codec_name(c.codec)).unwrap_or("?");
        lines.push(format!("  {}. {} : {} [{}]", i + 1, col.name, ptype_name(col.ptype), codec));
    }

    // Attempt preview of first up to 200 rows from row group 0 for UNCOMPRESSED / GZIP PLAIN data pages.
    if let Some((_, chunks)) = row_groups.first() {
        let mut col_vals: Vec<Vec<String>> = Vec::new();
        let preview_limit = 200usize;
        let mut decoded_any = false;
        for (i, chunk) in chunks.iter().enumerate() {
            let Some(col) = leaves.get(i) else { break };
            let off = chunk.data_page_offset as usize;
            let mut vals = Vec::new();
            if off > 0 && off < data.len() && matches!(chunk.codec, 0 | 2) {
                let mut pt = ThriftCompact::new(&data[off..]);
                let (mut page_type, mut uncomp_sz, mut comp_sz, mut num_vals, mut encoding) = (-1, 0usize, 0usize, 0usize, -1);
                let mut pl = 0i16;
                while let Some((pid, pft)) = pt.field_header(&mut pl)? {
                    match (pid, pft) {
                        (1, 5) => page_type = pt.zigzag()? as i32,
                        (2, 5) => uncomp_sz = pt.zigzag()?.max(0) as usize,
                        (3, 5) => comp_sz = pt.zigzag()?.max(0) as usize,
                        (5, 12) => {
                            let mut hl = 0i16;
                            while let Some((hid, hft)) = pt.field_header(&mut hl)? {
                                match (hid, hft) {
                                    (1, 5) => num_vals = pt.zigzag()?.max(0) as usize,
                                    (2, 5) => encoding = pt.zigzag()? as i32,
                                    _ => pt.skip(hft, 2)?,
                                }
                            }
                        }
                        _ => pt.skip(pft, 1)?,
                    }
                }
                let payload_start = off + pt.pos;
                if page_type == 0 && encoding == 0 && payload_start + comp_sz <= data.len() && uncomp_sz <= 16_000_000 {
                    let raw_page = &data[payload_start..payload_start + comp_sz];
                    let decoded = if chunk.codec == 2 {
                        let mut out = Vec::new();
                        GzDecoder::new(raw_page).take(16_000_000).read_to_end(&mut out).ok().map(|_| out)
                    } else {
                        Some(raw_page.to_vec())
                    };
                    if let Some(mut buf) = decoded {
                        // Skip definition-level prefix for OPTIONAL/REPEATED columns when present.
                        if col.rep_type != 0 && buf.len() >= 4 {
                            let dl_len = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
                            if 4 + dl_len <= buf.len() {
                                buf.drain(..4 + dl_len);
                            }
                        }
                        vals = decode_plain_values(&buf, col.ptype, num_vals.min(preview_limit));
                        if !vals.is_empty() {
                            decoded_any = true;
                        }
                    }
                }
            }
            col_vals.push(vals);
        }
        if decoded_any {
            let max_r = col_vals.iter().map(|v| v.len()).max().unwrap_or(0).min(preview_limit);
            lines.push(format!("\n--- Preview (first {max_r} rows) ---"));
            lines.push(leaves.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(" | "));
            for r in 0..max_r {
                let row_str: Vec<&str> = col_vals.iter().map(|v| v.get(r).map(|s| s.as_str()).unwrap_or("")).collect();
                lines.push(row_str.join(" | "));
            }
        } else {
            lines.push("\n(Preview requires UNCOMPRESSED/GZIP PLAIN v1 data pages; schema and metadata shown above.)".into());
        }
    }

    Ok(lines.join("\n"))
}
