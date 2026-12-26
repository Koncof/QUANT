//! Read-only APK inspector (ZIP structure, DEX/ABI/signing overview, and
//! bounded Android binary XML `AndroidManifest.xml` parser) plus binary & XML
//! `.plist` viewer. Strictly bounds-checked against crafted/corrupted inputs.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeSet,
    io::{Cursor, Read},
};
use zip::ZipArchive;

// ---- APK Inspector ----

fn read_u16(b: &[u8], off: usize) -> Option<u16> {
    let s = b.get(off..off.checked_add(2)?)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}
fn read_u32(b: &[u8], off: usize) -> Option<u32> {
    let s = b.get(off..off.checked_add(4)?)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn parse_axml_strings(chunk: &[u8]) -> Vec<String> {
    let Some(count) = read_u32(chunk, 8) else { return Vec::new() };
    let count = (count as usize).min(20_000);
    let flags = read_u32(chunk, 16).unwrap_or(0);
    let utf8 = (flags & 0x100) != 0;
    let strings_start = read_u32(chunk, 20).unwrap_or(0) as usize;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let Some(off_rel) = read_u32(chunk, 28 + i * 4) else { break };
        let Some(pos) = strings_start.checked_add(off_rel as usize) else { break };
        if utf8 {
            // Skip char len (1-2 bytes), read byte len (1-2 bytes)
            let Some(&b0) = chunk.get(pos) else { out.push(String::new()); continue };
            let mut p = if b0 & 0x80 != 0 { pos.saturating_add(2) } else { pos.saturating_add(1) };
            let Some(&l0) = chunk.get(p) else { out.push(String::new()); continue };
            let blen = if l0 & 0x80 != 0 {
                let l1 = *chunk.get(p + 1).unwrap_or(&0) as usize;
                p = p.saturating_add(2);
                ((usize::from(l0 & 0x7F)) << 8) | l1
            } else {
                p = p.saturating_add(1);
                usize::from(l0)
            };
            let end = p.saturating_add(blen.min(1024)).min(chunk.len());
            out.push(String::from_utf8_lossy(&chunk[p..end]).into_owned());
        } else {
            let Some(chars_len) = read_u16(chunk, pos) else { out.push(String::new()); continue };
            let chars_len = usize::from(chars_len).min(512);
            let p = pos.saturating_add(2);
            let end = p.saturating_add(chars_len * 2).min(chunk.len());
            let units: Vec<u16> = chunk[p..end].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            out.push(String::from_utf16_lossy(&units));
        }
    }
    out
}

fn parse_manifest_axml(data: &[u8]) -> (Option<String>, Option<String>, Vec<String>, Vec<String>) {
    if read_u16(data, 0) != Some(0x0003) {
        return (None, None, Vec::new(), Vec::new());
    }
    let mut off = read_u16(data, 2).unwrap_or(8) as usize;
    let mut strings = Vec::new();
    let mut pkg = None;
    let mut ver_name = None;
    let mut perms = Vec::new();
    let mut comps = Vec::new();
    let mut guard = 0usize;

    while off + 8 <= data.len() && guard < 20_000 {
        guard += 1;
        let ctype = read_u16(data, off).unwrap_or(0);
        let hsz = read_u16(data, off + 2).unwrap_or(0) as usize;
        let csz = read_u32(data, off + 4).unwrap_or(0) as usize;
        if csz < 8 || off.saturating_add(csz) > data.len() {
            break;
        }
        let chunk = &data[off..off + csz];
        if ctype == 0x0001 && strings.is_empty() {
            strings = parse_axml_strings(chunk);
        } else if ctype == 0x0102 && hsz >= 16 && chunk.len() >= 36 {
            let name_idx = read_u32(chunk, 20).unwrap_or(u32::MAX) as usize;
            let attr_start = read_u16(chunk, 24).unwrap_or(20) as usize;
            let attr_size = read_u16(chunk, 26).unwrap_or(20) as usize;
            let attr_count = read_u16(chunk, 28).unwrap_or(0) as usize;
            let tag = strings.get(name_idx).map(String::as_str).unwrap_or("");
            if attr_size >= 20 {
                for a in 0..attr_count.min(64) {
                    let ao = 16 + attr_start + a * attr_size;
                    if ao + 20 > chunk.len() { break; }
                    let aname_i = read_u32(chunk, ao + 4).unwrap_or(u32::MAX) as usize;
                    let raw_i = read_u32(chunk, ao + 8).unwrap_or(u32::MAX) as usize;
                    let vdata_i = read_u32(chunk, ao + 16).unwrap_or(u32::MAX) as usize;
                    let aname = strings.get(aname_i).map(String::as_str).unwrap_or("");
                    let aval = strings.get(raw_i).or_else(|| strings.get(vdata_i)).map(String::as_str).unwrap_or("");
                    if tag == "manifest" && aname == "package" && !aval.is_empty() {
                        pkg = Some(aval.to_owned());
                    } else if tag == "manifest" && aname == "versionName" && !aval.is_empty() {
                        ver_name = Some(aval.to_owned());
                    } else if tag == "uses-permission" && aname == "name" && !aval.is_empty() {
                        perms.push(aval.to_owned());
                    } else if matches!(tag, "activity" | "service" | "receiver" | "provider") && aname == "name" && !aval.is_empty() {
                        comps.push(format!("[{tag}] {aval}"));
                    }
                }
            }
        }
        off = off.saturating_add(csz);
    }
    (pkg, ver_name, perms, comps)
}

pub fn inspect_apk(bytes: &[u8]) -> Result<String, String> {
    let mut zip = ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| crate::form::tell("Soubor není platný APK/ZIP archiv.", "This is not a valid APK or ZIP archive.").to_owned())?;
    let mut dex_count = 0usize;
    let mut abis = BTreeSet::new();
    let mut sig_files = Vec::new();
    let mut total_unpacked = 0u64;
    let mut manifest_bytes = None;

    for i in 0..zip.len().min(20_000) {
        let Ok(mut entry) = zip.by_index(i) else { continue };
        let name = entry.name().to_owned();
        total_unpacked = total_unpacked.saturating_add(entry.size());
        if name.starts_with("classes") && name.ends_with(".dex") {
            dex_count += 1;
        }
        if let Some(rest) = name.strip_prefix("lib/")
            && let Some(abi) = rest.split('/').next()
            && !abi.is_empty()
        {
            abis.insert(abi.to_owned());
        }
        if name.starts_with("META-INF/")
            && (name.ends_with(".RSA") || name.ends_with(".DSA") || name.ends_with(".EC") || name.ends_with(".SF"))
        {
            sig_files.push(name.clone());
        }
        if name == "AndroidManifest.xml" && entry.size() <= 4 * 1024 * 1024 {
            let mut buf = Vec::new();
            let _ = entry.by_ref().take(4 * 1024 * 1024).read_to_end(&mut buf);
            manifest_bytes = Some(buf);
        }
    }

    let has_v2_block = bytes.windows(16).any(|w| w == b"APK Sig Block 42");
    let mut out = vec![
        crate::form::told!("Položek v APK: {}", "Items in the APK: {}", zip.len()),
        crate::form::told!("Rozbalená velikost (hlavička): {:.2} MB", "Unpacked size (header): {:.2} MB", total_unpacked as f64 / 1_048_576.0),
        crate::form::told!("DEX soubory: {dex_count}", "DEX files: {dex_count}"),
        crate::form::told!("Nativní ABI: {}", "Native ABI: {}", if abis.is_empty() { "-".into() } else { abis.into_iter().collect::<Vec<_>>().join(", ") }),
        crate::form::told!("Podpis v1 (META-INF): {}", "Signature v1 (META-INF): {}", if sig_files.is_empty() { crate::form::tell("ne", "no").into() } else { sig_files.join(", ") }),
        format!("APK Sig Block (v2/v3/v4): {}", if has_v2_block { crate::form::tell("nalezen", "found") } else { crate::form::tell("nenalezen", "not found") }),
    ];

    if let Some(mb) = manifest_bytes {
        let (pkg, ver, perms, comps) = parse_manifest_axml(&mb);
        if let Some(p) = pkg { out.push(crate::form::told!("Balíček: {p}", "Package: {p}")); }
        if let Some(v) = ver { out.push(crate::form::told!("Verze: {v}", "Version: {v}")); }
        if !perms.is_empty() {
            out.push(crate::form::told!("\n=== Oprávnění ({}) ===", "\n=== Permissions ({}) ===", perms.len()));
            out.extend(perms.into_iter().take(120));
        }
        if !comps.is_empty() {
            out.push(crate::form::told!("\n=== Komponenty ({}) ===", "\n=== Components ({}) ===", comps.len()));
            out.extend(comps.into_iter().take(120));
        }
    } else {
        out.push(crate::form::tell("Upozornění: Chybí AndroidManifest.xml (soubor nemusí být APK).", "Warning: AndroidManifest.xml is missing (this may not be an APK).").into());
    }
    Ok(out.join("\n"))
}

// ---- plist viewer (XML + binary `bplist00`) ----

pub fn inspect_plist(bytes: &[u8]) -> Result<String, String> {
    if bytes.is_empty() {
        return Err(crate::form::tell("Soubor je prázdný.", "The file is empty.").into());
    }
    if bytes.starts_with(b"bplist00") || bytes.starts_with(b"bplist01") {
        let v = parse_bplist(bytes)?;
        let txt = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
        return Ok(crate::form::told!("Formát: Binary plist\n\n{txt}", "Format: Binary plist\n\n{txt}"));
    }
    let text = if bytes.starts_with(&[0xFF, 0xFE]) {
        let u: Vec<u16> = bytes[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&u)
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        let u: Vec<u16> = bytes[2..].chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&u)
    } else {
        String::from_utf8(bytes.to_vec()).map_err(|_| crate::form::tell("Neplatné kódování XML plist.", "The plist is damaged.").to_owned())?
    };
    let v = parse_xml_plist(&text)?;
    let txt = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
    Ok(crate::form::told!("Formát: XML plist\n\n{txt}", "Format: XML plist\n\n{txt}"))
}

fn read_be_usize(slice: &[u8], off: usize, size: usize) -> Option<usize> {
    if size == 0 || size > 8 { return None; }
    let b = slice.get(off..off.checked_add(size)?)?;
    let mut v = 0u64;
    for &x in b {
        v = (v << 8) | u64::from(x);
    }
    usize::try_from(v).ok()
}

fn parse_bplist(d: &[u8]) -> Result<Value, String> {
    if d.len() < 40 {
        return Err(crate::form::tell("Poškozený binární plist (příliš krátký).", "The plist is damaged.").into());
    }
    let tr = &d[d.len() - 32..];
    let offset_size = tr[6] as usize;
    let ref_size = tr[7] as usize;
    let num_objects = read_be_usize(tr, 8, 8).ok_or(crate::form::tell("Neplatný počet objektů v plist.", "The plist is damaged."))?;
    let top_object = read_be_usize(tr, 16, 8).ok_or(crate::form::tell("Neplatný kořenový index plist.", "The plist is damaged."))?;
    let offset_table_off = read_be_usize(tr, 24, 8).ok_or(crate::form::tell("Neplatná tabulka offsetů plist.", "The plist is damaged."))?;
    if offset_size == 0 || offset_size > 8 || ref_size == 0 || ref_size > 8 || num_objects == 0 || num_objects > 100_000 {
        return Err(crate::form::tell("Neplatná hlavička binárního plistu.", "The plist is damaged.").into());
    }
    let table_len = num_objects.checked_mul(offset_size).ok_or(crate::form::tell("Přetečení tabulky offsetů.", "The plist is damaged."))?;
    if offset_table_off.checked_add(table_len).is_none_or(|end| end > d.len() - 32) {
        return Err(crate::form::tell("Tabulka offsetů plistu míří mimo soubor.", "The plist is damaged.").into());
    }

    let mut offsets = Vec::with_capacity(num_objects);
    for i in 0..num_objects {
        let o = read_be_usize(d, offset_table_off + i * offset_size, offset_size)
            .ok_or(crate::form::tell("Chybný offset objektu.", "The plist is damaged."))?;
        if o >= offset_table_off {
            return Err("Offset objektu plistu je mimo oblast dat.".into());
        }
        offsets.push(o);
    }

    fn read_len(d: &[u8], off: usize, nibble: u8) -> Option<(usize, usize)> {
        if nibble != 0x0F {
            return Some((usize::from(nibble), off));
        }
        let &m = d.get(off)?;
        if (m & 0xF0) != 0x10 { return None; }
        let sz = 1usize << (m & 0x0F);
        let len = read_be_usize(d, off + 1, sz)?;
        Some((len, off + 1 + sz))
    }

    fn decode(d: &[u8], offsets: &[usize], ref_size: usize, idx: usize, depth: usize, budget: &mut usize) -> Result<Value, String> {
        if depth > 48 || *budget == 0 {
            return Err(crate::form::tell("Plist je příliš hluboký nebo složitý.", "The plist is damaged.").into());
        }
        *budget -= 1;
        let &off = offsets.get(idx).ok_or("Index objektu plist mimo rozsah.")?;
        let &marker = d.get(off).ok_or(crate::form::tell("Chybí marker objektu.", "The plist is damaged."))?;
        let hi = marker >> 4;
        let lo = marker & 0x0F;
        match hi {
            0x0 => match lo {
                0x0 => Ok(Value::Null),
                0x8 => Ok(Value::Bool(false)),
                0x9 => Ok(Value::Bool(true)),
                _ => Ok(Value::Null),
            },
            0x1 => {
                let sz = 1usize << lo;
                let v = read_be_usize(d, off + 1, sz).ok_or(crate::form::tell("Neplatné číslo v plistu.", "The plist is damaged."))?;
                Ok(json!(v))
            }
            0x2 => {
                let sz = 1usize << lo;
                let b = d.get(off + 1..off + 1 + sz).ok_or(crate::form::tell("Neplatný float v plistu.", "The plist is damaged."))?;
                if sz == 4 {
                    Ok(json!(f32::from_be_bytes([b[0], b[1], b[2], b[3]])))
                } else if sz == 8 {
                    let mut a = [0u8; 8];
                    a.copy_from_slice(b);
                    Ok(json!(f64::from_be_bytes(a)))
                } else {
                    Ok(Value::Null)
                }
            }
            0x4 => {
                let (len, s) = read_len(d, off + 1, lo).ok_or(crate::form::tell("Neplatná délka data v plistu.", "The plist is damaged."))?;
                let bytes = d.get(s..s.checked_add(len).ok_or(crate::form::tell("Přetečení.", "The plist is damaged."))?).ok_or("Data mimo soubor.")?;
                Ok(Value::String(format!("base64:{}", STANDARD.encode(bytes))))
            }
            0x5 => {
                let (len, s) = read_len(d, off + 1, lo).ok_or(crate::form::tell("Neplatná délka ASCII řetězce.", "The plist is damaged."))?;
                let bytes = d.get(s..s.checked_add(len).ok_or(crate::form::tell("Přetečení.", "The plist is damaged."))?).ok_or(crate::form::tell("Řetězec mimo soubor.", "The plist is damaged."))?;
                Ok(Value::String(String::from_utf8_lossy(bytes).into_owned()))
            }
            0x6 => {
                let (len, s) = read_len(d, off + 1, lo).ok_or(crate::form::tell("Neplatná délka UTF-16 řetězce.", "The plist is damaged."))?;
                let blen = len.checked_mul(2).ok_or(crate::form::tell("Přetečení.", "The plist is damaged."))?;
                let bytes = d.get(s..s.checked_add(blen).ok_or(crate::form::tell("Přetečení.", "The plist is damaged."))?).ok_or("UTF-16 mimo soubor.")?;
                let u: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
                Ok(Value::String(String::from_utf16_lossy(&u)))
            }
            0xA => {
                let (count, s) = read_len(d, off + 1, lo).ok_or(crate::form::tell("Neplatná délka pole.", "The plist is damaged."))?;
                let mut arr = Vec::with_capacity(count.min(4096));
                for i in 0..count.min(4096) {
                    let ri = read_be_usize(d, s.saturating_add(i.saturating_mul(ref_size)), ref_size).ok_or(crate::form::tell("Neplatný odkaz v poli.", "The plist is damaged."))?;
                    arr.push(decode(d, offsets, ref_size, ri, depth + 1, budget)?);
                }
                Ok(Value::Array(arr))
            }
            0xD => {
                let (count, s) = read_len(d, off + 1, lo).ok_or(crate::form::tell("Neplatná délka slovníku.", "The plist is damaged."))?;
                let mut map = Map::new();
                let vals_base = s.saturating_add(count.saturating_mul(ref_size));
                for i in 0..count.min(4096) {
                    let ki = read_be_usize(d, s.saturating_add(i.saturating_mul(ref_size)), ref_size).ok_or(crate::form::tell("Neplatný klíč.", "The plist is damaged."))?;
                    let vi = read_be_usize(d, vals_base.saturating_add(i.saturating_mul(ref_size)), ref_size).ok_or(crate::form::tell("Neplatná hodnota.", "The plist is damaged."))?;
                    let k = decode(d, offsets, ref_size, ki, depth + 1, budget)?;
                    let v = decode(d, offsets, ref_size, vi, depth + 1, budget)?;
                    let ks = match k { Value::String(s) => s, other => other.to_string() };
                    map.insert(ks, v);
                }
                Ok(Value::Object(map))
            }
            _ => Ok(Value::Null),
        }
    }

    let mut budget = 25_000usize;
    decode(d, &offsets, ref_size, top_object, 0, &mut budget)
}

fn unescape_xml(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn parse_xml_plist(xml: &str) -> Result<Value, String> {
    if !xml.contains("<plist") {
        return Err(crate::form::tell("Soubor neobsahuje značku <plist>.", "The file has no <plist> tag.").into());
    }
    let start = xml.find("<plist").and_then(|i| xml[i..].find('>').map(|j| i + j + 1)).unwrap_or(0);
    let mut pos = start;
    fn read_node(s: &str, pos: &mut usize, depth: usize) -> Result<Option<Value>, String> {
        if depth > 48 {
            return Err(crate::form::tell("XML plist je příliš hluboký.", "The plist is damaged.").into());
        }
        while *pos < s.len() {
            let Some(lt) = s[*pos..].find('<') else { return Ok(None) };
            *pos += lt + 1;
            let Some(gt) = s[*pos..].find('>') else { return Err(crate::form::tell("Neuzavřená XML značka.", "The plist is damaged.").into()) };
            let tag = s[*pos..*pos + gt].trim();
            *pos += gt + 1;
            if tag.starts_with('/') {
                return Ok(None);
            }
            if tag.starts_with('?') || tag.starts_with('!') {
                continue;
            }
            match tag {
                "true/" | "true /" => return Ok(Some(Value::Bool(true))),
                "false/" | "false /" => return Ok(Some(Value::Bool(false))),
                "dict/" | "dict /" => return Ok(Some(Value::Object(Map::new()))),
                "array/" | "array /" => return Ok(Some(Value::Array(Vec::new()))),
                "dict" => {
                    let mut map = Map::new();
                    loop {
                        let Some(k_lt) = s[*pos..].find('<') else { break };
                        *pos += k_lt + 1;
                        let Some(k_gt) = s[*pos..].find('>') else { break };
                        let ktag = s[*pos..*pos + k_gt].trim();
                        *pos += k_gt + 1;
                        if ktag == "/dict" { break; }
                        if ktag == "key" {
                            let Some(end_k) = s[*pos..].find("</key>") else { break };
                            let key = unescape_xml(&s[*pos..*pos + end_k]);
                            *pos += end_k + 6;
                            if let Some(val) = read_node(s, pos, depth + 1)? {
                                map.insert(key, val);
                            }
                        }
                    }
                    return Ok(Some(Value::Object(map)));
                }
                "array" => {
                    let mut arr = Vec::new();
                    while let Some(v) = read_node(s, pos, depth + 1)? {
                        arr.push(v);
                        if arr.len() >= 10_000 { break; }
                    }
                    return Ok(Some(Value::Array(arr)));
                }
                "string" | "data" | "date" => {
                    let close = format!("</{tag}>");
                    let Some(end) = s[*pos..].find(&close) else { return Err(crate::form::tell("Neuzavřený textový uzel plistu.", "The plist is damaged.").into()) };
                    let raw = unescape_xml(s[*pos..*pos + end].trim());
                    *pos += end + close.len();
                    return Ok(Some(Value::String(raw)));
                }
                "integer" => {
                    let Some(end) = s[*pos..].find("</integer>") else { return Err(crate::form::tell("Neuzavřený <integer>.", "The plist is damaged.").into()) };
                    let v = s[*pos..*pos + end].trim().parse::<i64>().unwrap_or(0);
                    *pos += end + 10;
                    return Ok(Some(json!(v)));
                }
                "real" => {
                    let Some(end) = s[*pos..].find("</real>") else { return Err(crate::form::tell("Neuzavřený <real>.", "The plist is damaged.").into()) };
                    let v = s[*pos..*pos + end].trim().parse::<f64>().unwrap_or(0.0);
                    *pos += end + 7;
                    return Ok(Some(json!(v)));
                }
                _ => continue,
            }
        }
        Ok(None)
    }
    read_node(xml, &mut pos, 0)?.ok_or_else(|| crate::form::tell("V XML plistu nebyl nalezen žádný kořenový uzel.", "The plist is damaged.").into())
}
