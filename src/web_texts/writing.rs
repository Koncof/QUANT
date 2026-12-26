use super::{Action::*, *};
use ab_glyph::{Font, FontArc, PxScale, ScaleFont, point};
use std::collections::{BTreeMap, BTreeSet};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
use unicode_segmentation::UnicodeSegmentation;

fn latin(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let mut lower = c.to_lowercase().next().unwrap_or(c);
        if ('\u{370}'..='\u{3ff}').contains(&lower) {
            lower = lower
                .to_string()
                .nfd()
                .find(|c| !is_combining_mark(*c))
                .unwrap_or(lower)
        }
        let v = match lower {
            'а' | 'α' => "a",
            'б' => "b",
            'в' | 'β' => "v",
            'г' | 'γ' | 'ґ' => "g",
            'д' | 'δ' => "d",
            'е' | 'э' | 'ε' => "e",
            'ё' => "yo",
            'ж' => "zh",
            'з' | 'ζ' => "z",
            'и' | 'і' | 'ι' | 'η' => "i",
            'й' => "y",
            'к' | 'κ' => "k",
            'л' | 'λ' => "l",
            'м' | 'μ' => "m",
            'н' | 'ν' => "n",
            'о' | 'ο' | 'ω' => "o",
            'п' | 'π' => "p",
            'р' | 'ρ' => "r",
            'с' | 'σ' | 'ς' => "s",
            'т' | 'τ' => "t",
            'у' => "u",
            'ф' | 'φ' => "f",
            'х' | 'χ' => "kh",
            'ц' => "ts",
            'ч' => "ch",
            'ш' => "sh",
            'щ' => "shch",
            'ь' | 'ъ' => "",
            'ы' | 'υ' => "y",
            'ю' => "yu",
            'я' => "ya",
            'є' => "ye",
            'ї' => "yi",
            'θ' => "th",
            'ξ' => "x",
            'ψ' => "ps",
            _ => {
                out.push(c);
                continue;
            }
        };
        if c.is_uppercase() && !v.is_empty() {
            out += &v[..1].to_uppercase();
            out += &v[1..]
        } else {
            out += v
        }
    }
    out
}
fn emoji(s: &str, en: bool) -> Option<String> {
    let query = s.to_lowercase();
    let mut rows = vec![];
    for line in include_str!("emoji.txt").lines() {
        let mut p = line.split(';');
        let (icon, cs, eng) = (p.next()?, p.next()?, p.next()?);
        if query == "*" || line.contains(&query) {
            rows.push(format!("{icon}  {}", tr(en, cs, eng)))
        }
    }
    Some(rows.join("\n"))
}
fn banner(s: &str) -> Option<String> {
    if s.chars().count() > 48 || s.contains('\n') {
        return None;
    }
    let fonts = eframe::egui::FontDefinitions::default();
    let font = FontArc::try_from_vec(fonts.font_data.get("Ubuntu-Light")?.font.to_vec()).ok()?;
    let scale = PxScale::from(15.);
    let scaled = font.as_scaled(scale);
    let mut grid = vec![vec![b' '; 1200]; 20];
    let mut x = 1.;
    for c in s.chars() {
        let id = font.glyph_id(c);
        if id.0 == 0 {
            return None;
        }
        let g = id.with_scale_and_position(scale, point(x, 15.));
        if let Some(shape) = font.outline_glyph(g) {
            let bounds = shape.px_bounds();
            shape.draw(|i, j, v| {
                let (i, j) = ((bounds.min.x + i as f32) as usize, (bounds.min.y + j as f32) as usize);
                if v >= 0.33 && j < 20 && i < 1200 {
                    grid[j][i] = b'#'
                }
            });
        }
        x += scaled.h_advance(id) + 2.;
    }
    Some(
        grid.into_iter()
            .map(|line| String::from_utf8_lossy(&line).trim_end().to_owned())
            .collect::<Vec<_>>()
            .join("\n")
            .trim_matches('\n')
            .into(),
    )
}
pub fn words(s: &str) -> Vec<(String, usize)> {
    let mut counts = BTreeMap::new();
    for w in s.unicode_words() {
        *counts.entry(w.to_lowercase()).or_insert(0usize) += 1;
    }
    let mut v: Vec<_> = counts.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    v
}
pub fn speed(reference: &str, typed: &str, seconds: f64, en: bool) -> Option<String> {
    if seconds <= 0. {
        return None;
    }
    let correct = reference
        .graphemes(true)
        .zip(typed.graphemes(true))
        .filter(|(a, b)| a == b)
        .count();
    let n = typed.graphemes(true).count();
    if n == 0 {
        return None;
    }
    Some(format!(
        "{} WPM   {} {}%",
        fmt(correct as f64 * 12. / seconds, en)?,
        tr(en, "Přesnost", "Accuracy"),
        fmt(100. * correct as f64 / n as f64, en)?
    ))
}
pub fn solve(a: Action, s: &str, en: bool, _: &AtomicBool) -> Option<String> {
    match a {
        Translit => Some(latin(s)),
        Emoji => emoji(s, en),
        Ascii => banner(s),
        Emails => {
            let mut rows = BTreeSet::new();
            for addr in s.split(|c: char| c.is_whitespace() || ",;<>".contains(c)) {
                let Some((user, domain)) = addr.split_once('@') else {
                    continue;
                };
                if user.is_empty()
                    || user.len() > 64
                    || user.starts_with('.')
                    || user.ends_with('.')
                    || user.contains("..")
                    || !user
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_{}-".contains(&b))
                {
                    continue;
                }
                let Ok(host) = idna::domain_to_ascii_strict(domain) else {
                    continue;
                };
                if host.contains('.') && !host.ends_with('.') && user.len() + host.len() < 254 {
                    rows.insert(format!("{user}@{host}"));
                }
            }
            let mut rows = rows.into_iter().collect::<Vec<_>>();
            rows.sort_by_cached_key(|x| x.to_lowercase());
            Some(rows.join("\n"))
        }
        Typing => {
            let mut p = s.splitn(3, '\n');
            let seconds = number(p.next()?)?;
            speed(p.next()?, p.next()?, seconds, en)
        }
        Density | Cloud => {
            let v = words(s);
            let n = v.iter().map(|x| x.1).sum::<usize>();
            if n == 0 {
                return None;
            }
            v.iter()
                .take(500)
                .map(|(key, count)| {
                    Some(format!(
                        "{key}   {count}   {}%",
                        fmt(100. * *count as f64 / n as f64, en)?
                    ))
                })
                .collect::<Option<Vec<_>>>()
                .map(|v| v.join("\n"))
        }
        Headline | Subject => {
            let limit = if a == Headline { 60 } else { 50 };
            let len = s.graphemes(true).count();
            let words = s.unicode_words().count();
            let caps = s.chars().filter(|x| x.is_uppercase()).count();
            let mut out = format!(
                "{} {len}   {} {words}\n{}",
                tr(en, "Znaků", "Characters"),
                tr(en, "Slov", "Words"),
                s.graphemes(true).take(limit).collect::<String>()
            );
            if len > limit {
                out += tr(
                    en,
                    "\nNa menším displeji se může zkrátit.",
                    "\nMay truncate on a small display.",
                )
            }
            if caps > len / 2 || s.contains("!!") {
                out += tr(
                    en,
                    "\nOmez verzálky nebo vykřičníky.",
                    "\nReduce capitals or exclamation marks.",
                )
            }
            Some(out)
        }
        _ => None,
    }
}
