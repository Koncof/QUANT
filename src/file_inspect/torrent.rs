//! Safe read-only `.torrent` inspector with strict bencode decoding, exact
//! `info` SHA-1 (v1) / SHA-256 (v2) info-hash calculation, tracker list, file
//! tree, piece size, private flag and BEP-47 padding handling.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use sha1::{Digest as _, Sha1};
use sha2::Sha256;

#[derive(Clone, Debug)]
enum BVal<'a> {
    Int(i64),
    Bytes(&'a [u8]),
    List(Vec<BVal<'a>>),
    Dict(Vec<(&'a [u8], BVal<'a>, &'a [u8])>), // (key, value, raw slice of value)
}

fn decode_bencode<'a>(data: &'a [u8], pos: &mut usize, depth: usize, budget: &mut usize) -> Result<BVal<'a>, String> {
    if depth > 48 || *budget == 0 {
        return Err(crate::form::tell("Torrent je příliš hluboký nebo složitý.", "The torrent is damaged.").into());
    }
    *budget -= 1;
    let &ch = data.get(*pos).ok_or_else(|| crate::form::tell("Neúplná bencode struktura.", "The torrent is damaged.").to_owned())?;
    match ch {
        b'i' => {
            *pos += 1;
            let rel_end = data[*pos..].iter().position(|&b| b == b'e').ok_or(crate::form::tell("Chybí ukončení čísla 'e'.", "The torrent is damaged."))?;
            let num_str = std::str::from_utf8(&data[*pos..*pos + rel_end]).map_err(|_| crate::form::tell("Neplatné číslo v bencode.", "The torrent is damaged."))?;
            let val = num_str.parse::<i64>().map_err(|_| crate::form::tell("Neplatné celé číslo v torrentu.", "The torrent is damaged."))?;
            *pos += rel_end + 1;
            Ok(BVal::Int(val))
        }
        b'l' => {
            *pos += 1;
            let mut items = Vec::new();
            while *pos < data.len() && data[*pos] != b'e' {
                items.push(decode_bencode(data, pos, depth + 1, budget)?);
            }
            if data.get(*pos) != Some(&b'e') { return Err(crate::form::tell("Neuzavřený seznam v bencode.", "The torrent is damaged.").into()); }
            *pos += 1;
            Ok(BVal::List(items))
        }
        b'd' => {
            *pos += 1;
            let mut entries = Vec::new();
            while *pos < data.len() && data[*pos] != b'e' {
                let k = match decode_bencode(data, pos, depth + 1, budget)? {
                    BVal::Bytes(b) => b,
                    _ => return Err(crate::form::tell("Klíč slovníku v bencode musí být řetězec.", "The torrent is damaged.").into()),
                };
                let val_start = *pos;
                let v = decode_bencode(data, pos, depth + 1, budget)?;
                let raw_val = &data[val_start..*pos];
                entries.push((k, v, raw_val));
            }
            if data.get(*pos) != Some(&b'e') { return Err(crate::form::tell("Neuzavřený slovník v bencode.", "The torrent is damaged.").into()); }
            *pos += 1;
            Ok(BVal::Dict(entries))
        }
        b'0'..=b'9' => {
            let rel_colon = data[*pos..].iter().position(|&b| b == b':').ok_or(crate::form::tell("Chybí ':' za délkou řetězce.", "The torrent is damaged."))?;
            let len_str = std::str::from_utf8(&data[*pos..*pos + rel_colon]).map_err(|_| crate::form::tell("Neplatná délka.", "The torrent is damaged."))?;
            let len = len_str.parse::<usize>().map_err(|_| crate::form::tell("Přetečení délky v bencode.", "The torrent is damaged."))?;
            let start = pos.checked_add(rel_colon + 1).ok_or(crate::form::tell("Přetečení offsetu.", "The torrent is damaged."))?;
            let end = start.checked_add(len).ok_or(crate::form::tell("Délka přesahuje soubor.", "The torrent is damaged."))?;
            let slice = data.get(start..end).ok_or(crate::form::tell("Řetězec v bencode míří za konec souboru.", "The torrent is damaged."))?;
            *pos = end;
            Ok(BVal::Bytes(slice))
        }
        _ => Err(crate::form::told!("Neočekávaný znak v bencode na pozici {pos}.", "Unexpected character at {pos}.")),
    }
}

fn dict_get<'a>(entries: &'a [(&'a [u8], BVal<'a>, &'a [u8])], key: &[u8]) -> Option<(&'a BVal<'a>, &'a [u8])> {
    entries.iter().find(|(k, _, _)| *k == key).map(|(_, v, raw)| (v, *raw))
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn inspect_torrent(data: &[u8]) -> Result<String, String> {
    let mut pos = 0usize;
    let mut budget = 100_000usize;
    let root = decode_bencode(data, &mut pos, 0, &mut budget)?;
    let BVal::Dict(top) = root else {
        return Err(crate::form::tell("Kořen torrent souboru musí být bencode slovník.", "This is not a torrent file.").into());
    };
    let Some((BVal::Dict(info), raw_info)) = dict_get(&top, b"info") else {
        return Err(crate::form::tell("V torrentu chybí sekce 'info'.", "The torrent has no 'info' section.").into());
    };

    let info_hash_v1 = to_hex(&Sha1::digest(raw_info));
    let meta_ver = dict_get(&info, b"meta version").and_then(|(v, _)| match v { BVal::Int(n) => Some(*n), _ => None });
    let info_hash_v2 = if meta_ver == Some(2) { Some(to_hex(&Sha256::digest(raw_info))) } else { None };

    let name = dict_get(&info, b"name")
        .and_then(|(v, _)| match v { BVal::Bytes(b) => Some(String::from_utf8_lossy(b).into_owned()), _ => None })
        .unwrap_or_else(|| crate::form::tell("(bez názvu)", "(no name)").into());
    let piece_len = dict_get(&info, b"piece length")
        .and_then(|(v, _)| match v { BVal::Int(n) if *n > 0 => Some(*n as u64), _ => None })
        .unwrap_or(0);
    let piece_count = dict_get(&info, b"pieces").and_then(|(v, _)| match v {
        BVal::Bytes(b) => Some(b.len() / 20),
        _ => None,
    });
    let is_private = dict_get(&info, b"private").is_some_and(|(v, _)| matches!(v, BVal::Int(1)));

    let mut files = Vec::new();
    let mut total_size = 0u64;
    if let Some((BVal::Int(len), _)) = dict_get(&info, b"length") {
        let sz = (*len).max(0) as u64;
        total_size = sz;
        files.push((name.clone(), sz, false));
    } else if let Some((BVal::List(list), _)) = dict_get(&info, b"files") {
        for item in list.iter().take(10_000) {
            if let BVal::Dict(fd) = item {
                let sz = dict_get(fd, b"length").and_then(|(v, _)| match v { BVal::Int(n) => Some((*n).max(0) as u64), _ => None }).unwrap_or(0);
                let path_parts: Vec<String> = dict_get(fd, b"path")
                    .and_then(|(v, _)| match v { BVal::List(ps) => Some(ps), _ => None })
                    .map(|ps| ps.iter().filter_map(|p| match p { BVal::Bytes(b) => Some(String::from_utf8_lossy(b).into_owned()), _ => None }).collect())
                    .unwrap_or_default();
                let padding = dict_get(fd, b"attr")
                    .is_some_and(|(v, _)| matches!(v, BVal::Bytes(b) if b.contains(&b'p')));
                if !padding { total_size = total_size.saturating_add(sz); }
                files.push((path_parts.join("/"), sz, padding));
            }
        }
    }

    let mut trackers = Vec::new();
    if let Some((BVal::Bytes(b), _)) = dict_get(&top, b"announce") {
        trackers.push(String::from_utf8_lossy(b).into_owned());
    }
    if let Some((BVal::List(tiers), _)) = dict_get(&top, b"announce-list") {
        for tier in tiers {
            if let BVal::List(urls) = tier {
                for u in urls {
                    if let BVal::Bytes(b) = u {
                        let s = String::from_utf8_lossy(b).into_owned();
                        if !trackers.contains(&s) { trackers.push(s); }
                    }
                }
            }
        }
    }

    let mut out = vec![
        crate::form::told!("Název: {name}", "Name: {name}"),
        format!("Info-hash (v1 SHA-1): {info_hash_v1}"),
    ];
    if let Some(v2) = info_hash_v2 { out.push(format!("Info-hash (v2 SHA-256): {v2}")); }
    out.push(crate::form::told!("Celková velikost: {:.2} MB ({total_size} B)", "Total size: {:.2} MB ({total_size} B)", total_size as f64 / 1_048_576.0));
    out.push(crate::form::told!("Velikost kusu: {} kB", "Piece size: {} kB", piece_len / 1024));
    if let Some(pc) = piece_count { out.push(crate::form::told!("Počet kusů: {pc}", "Pieces: {pc}")); }
    out.push(crate::form::told!("Soukromý torrent: {}", "Private torrent: {}", if is_private { crate::form::tell("ano", "yes") } else { crate::form::tell("ne", "no") }));
    if let Some((BVal::Bytes(cb), _)) = dict_get(&top, b"created by") {
        out.push(crate::form::told!("Vytvořil: {}", "Created by: {}", String::from_utf8_lossy(cb)));
    }
    if let Some((BVal::Bytes(cm), _)) = dict_get(&top, b"comment") {
        out.push(crate::form::told!("Komentář: {}", "Comment: {}", String::from_utf8_lossy(cm)));
    }
    if !trackers.is_empty() {
        out.push(format!("\n=== Trackery ({}) ===", trackers.len()));
        out.extend(trackers.into_iter().take(50));
    }
    out.push(crate::form::told!("\n=== Soubory ({}) ===", "\n=== Files ({}) ===", files.len()));
    for (p, sz, pad) in files.iter().take(200) {
        let tag = if *pad { " [padding]" } else { "" };
        out.push(format!("- {p} ({sz} B){tag}"));
    }
    Ok(out.join("\n"))
}
