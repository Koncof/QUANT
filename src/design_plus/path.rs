//! Reads the `d` of an SVG path, moves and scales it.
use crate::calculate::common::fmt;

fn numbers(s: &str) -> Option<Vec<(char, Vec<f64>)>> {
    let c: Vec<char> = s.chars().collect();
    let mut out: Vec<(char, Vec<f64>)> = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if c[i].is_whitespace() || c[i] == ',' {
            i += 1;
        } else if "MmLlHhVvCcSsQqTtAaZz".contains(c[i]) {
            out.push((c[i], vec![]));
            i += 1;
        } else {
            let (command, list) = out.last_mut()?;
            // Flags of an arc may be written without spaces.
            if command.eq_ignore_ascii_case(&'a') && matches!(list.len() % 7, 3 | 4) {
                list.push(match c[i] { '0' => 0., '1' => 1., _ => return None });
                i += 1;
                continue;
            }
            let from = i;
            i += usize::from(matches!(c[i], '+' | '-'));
            let mut dot = false;
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.' && !dot) {
                dot |= c[i] == '.';
                i += 1;
            }
            if i < c.len() && matches!(c[i], 'e' | 'E') {
                i += 1;
                i += usize::from(i < c.len() && matches!(c[i], '+' | '-'));
                while i < c.len() && c[i].is_ascii_digit() {
                    i += 1;
                }
            }
            list.push(c[from..i].iter().collect::<String>().parse().ok().filter(|n: &f64| n.is_finite())?);
        }
    }
    Some(out)
}

/// The path in absolute commands, scaled by `k` and moved.
pub fn change(d: &str, k: f64, dx: f64, dy: f64, places: usize) -> Option<String> {
    let mut out = String::new();
    let (mut x, mut y, mut sx, mut sy) = (0., 0., 0., 0.);
    let list = numbers(d)?;
    if !matches!(list.first()?.0, 'M' | 'm') {
        return None;
    }
    let step = 10f64.powi(places as i32);
    for (command, values) in list {
        let upper = command.to_ascii_uppercase();
        let relative = command.is_ascii_lowercase();
        let size = match upper { 'M' | 'L' | 'T' => 2, 'H' | 'V' => 1, 'S' | 'Q' => 4, 'C' => 6, 'A' => 7, _ => 0 };
        if size == 0 {
            if !values.is_empty() {
                return None;
            }
            out.push('Z');
            (x, y) = (sx, sy);
            continue;
        }
        if values.is_empty() || values.len() % size != 0 {
            return None;
        }
        for (n, part) in values.chunks(size).enumerate() {
            let mut p = part.to_vec();
            let (ox, oy) = if relative { (x, y) } else { (0., 0.) };
            match upper {
                'H' => {
                    p[0] += ox;
                    x = p[0];
                }
                'V' => {
                    p[0] += oy;
                    y = p[0];
                }
                _ => {
                    let from = if upper == 'A' { 5 } else { 0 };
                    for (i, v) in p[from..].iter_mut().enumerate() {
                        *v += if i % 2 == 0 { ox } else { oy };
                    }
                    (x, y) = (p[size - 2], p[size - 1]);
                }
            }
            if upper == 'M' && n == 0 {
                (sx, sy) = (x, y);
            }
            let round = |v: f64| fmt((v * step).round() / step, true);
            let shown: Vec<String> = p
                .iter()
                .enumerate()
                .map(|(i, v)| match (upper, i) {
                    ('H', _) => round(v * k + dx),
                    ('V', _) => round(v * k + dy),
                    ('A', 0 | 1) => round(v * k.abs()),
                    ('A', 2) => round(*v),
                    ('A', 3 | 4) => Some(format!("{}", *v as u8)),
                    ('A', _) => round(if i == 5 { v * k + dx } else { v * k + dy }),
                    _ => round(if i % 2 == 0 { v * k + dx } else { v * k + dy }),
                })
                .collect::<Option<_>>()?;
            // Further pairs after a move are lines.
            if !out.is_empty() {
                out.push(' ');
            }
            out.push(if upper == 'M' && n > 0 { 'L' } else { upper });
            out += &shown.join(" ");
        }
    }
    Some(out)
}
