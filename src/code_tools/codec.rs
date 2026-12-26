use super::{Action::*, *};
const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const BTC: &[u8] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

pub(super) fn decode32(s: &str) -> Option<Vec<u8>> {
    let clean = s.replace([' ', '-'], "").to_ascii_uppercase();
    let raw = clean.trim_end_matches('=');
    let mut buffer = 0u32;
    let mut bits = 0;
    let mut out = vec![];
    for c in raw.bytes() {
        buffer = (buffer << 5) | ALPHABET.iter().position(|&b| b == c)? as u32;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    let encoded = encode32(&out);
    (encoded == clean || encoded.trim_end_matches('=') == clean).then_some(out)
}
fn encode32(s: &[u8]) -> String {
    let mut buffer = 0u32;
    let mut bits = 0;
    let mut out = String::new();
    for &b in s {
        buffer = (buffer << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHABET[((buffer >> bits) & 31) as usize] as char);
        }
    }
    if bits != 0 {
        out.push(ALPHABET[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    while out.len() % 8 != 0 {
        out.push('=')
    }
    out
}
fn base58(s: &str, decode: bool, cancel: &AtomicBool) -> Option<Vec<u8>> {
    if s.len() > 4096 {
        return None;
    }
    let (from, to) = if decode { (58, 256) } else { (256, 58) };
    let mut out = vec![];
    let leading = s.bytes().take_while(|&b| b == if decode { b'1' } else { 0 }).count();
    for b in s.bytes() {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        let mut carry = if decode {
            BTC.iter().position(|&v| v == b)?
        } else {
            b as usize
        };
        for d in &mut out {
            carry += *d as usize * from;
            *d = (carry % to) as u8;
            carry /= to;
        }
        while carry > 0 {
            out.push((carry % to) as u8);
            carry /= to;
        }
    }
    out.resize(out.len() + leading, 0);
    out.reverse();
    if !decode {
        for b in &mut out {
            *b = BTC[*b as usize]
        }
    }
    Some(out)
}
fn ascii85(s: &str, decode: bool) -> Option<Vec<u8>> {
    let mut out = vec![];
    if !decode {
        for chunk in s.as_bytes().chunks(4) {
            let mut word = [0; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            let mut n = u32::from_be_bytes(word);
            if n == 0 && chunk.len() == 4 {
                out.push(b'z');
                continue;
            }
            let mut group = [0; 5];
            for v in group.iter_mut().rev() {
                *v = (n % 85) as u8 + 33;
                n /= 85;
            }
            out.extend(&group[..chunk.len() + 1]);
        }
    } else {
        let mut group = vec![];
        let s = s.strip_prefix("<~").and_then(|t| t.strip_suffix("~>")).unwrap_or(s);
        for b in s.bytes().filter(|c| !c.is_ascii_whitespace()).chain([0]) {
            if b == b'z' && group.is_empty() {
                out.extend([0; 4]);
                continue;
            }
            if b != 0 {
                if !(33..=117).contains(&b) {
                    return None;
                }
                group.push(b - 33);
            }
            if group.len() == 5 || b == 0 && !group.is_empty() {
                let k = group.len();
                if k == 1 {
                    return None;
                }
                group.resize(5, 84);
                let n = group
                    .iter()
                    .try_fold(0u32, |v, &b| v.checked_mul(85)?.checked_add(b as u32))?;
                out.extend(&n.to_be_bytes()[..k - 1]);
                group.clear();
            }
        }
    }
    Some(out)
}

pub fn solve(a: Action, s: &str, en: bool, cancel: &AtomicBool) -> Option<String> {
    match a {
        Unicode => {
            return Some(
                s.chars()
                    .map(|c| format!("{c} U+{:04X} {}", c as u32, c.escape_unicode()))
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
        Unescape => {
            let mut text = String::new();
            for item in s.strip_prefix("\\u")?.split("\\u") {
                let digits = item.strip_prefix('{').and_then(|t| t.strip_suffix('}')).unwrap_or(item);
                text.push(char::from_u32(u32::from_str_radix(digits, 16).ok()?)?);
            }
            return Some(text);
        }
        Ascii => {
            return Some(
                (0u8..128)
                    .filter(|n| s == "*" || s.parse().ok() == Some(*n))
                    .map(|n| format!("{n:3} {n:02X} {:?}", n as char))
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
        Hidden => {
            let rows: Vec<_>=s.char_indices().filter(|(_,c)| c.is_control() || matches!(*c,'\u{ad}'|'\u{a0}'|'\u{200b}'..='\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}'))
                .map(|(i,c)|format!("{i} U+{:04X}",c as u32)).collect();
            return Some(if rows.is_empty() {
                tr(en, "Bez skrytých znaků", "No hidden characters").into()
            } else {
                rows.join("\n")
            });
        }
        _ => {}
    }
    let decode = s.starts_with('-');
    let body = s.strip_prefix(['+', '-'])?;
    let out = match a {
        B32 if !decode => return Some(encode32(body.as_bytes())),
        B32 => decode32(body)?,
        B58 => base58(body, decode, cancel)?,
        B85 => ascii85(body, decode)?,
        Hex | Binary | Octal => {
            let (k, r) = match a {
                Hex => (2, 16),
                Binary => (8, 2),
                _ => (3, 8),
            };
            if !decode {
                return Some(
                    body.bytes()
                        .map(|b| match a {
                            Hex => format!("{b:02X}"),
                            Binary => format!("{b:08b}"),
                            _ => format!("{b:03o}"),
                        })
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            }
            let raw = body.replace(char::is_whitespace, "");
            if raw.len() % k != 0 {
                return None;
            }
            raw.as_bytes()
                .chunks(k)
                .map(|p| u8::from_str_radix(std::str::from_utf8(p).ok()?, r).ok())
                .collect::<Option<Vec<_>>>()?
        }
        _ => return None,
    };
    String::from_utf8(out).ok()
}
