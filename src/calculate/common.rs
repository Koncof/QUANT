//! Shared parts of the offline tools.
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub fn tr<'a>(en: bool, cs: &'a str, english: &'a str) -> &'a str {
    if en { english } else { cs }
}

pub fn number(input: &str) -> Option<f64> {
    let n: f64 = input
        .trim()
        .replace([' ', '\u{a0}', '\u{202f}'], "")
        .replace(',', ".")
        .parse()
        .ok()?;
    (n.is_finite() && n.abs() <= 1e100).then_some(n)
}

/// Reads a decimal number exactly, as a whole count of its `places`-th decimal places.
/// Further digits are rounded, halves away from zero.
pub fn decimal(input: &str, places: usize) -> Option<i128> {
    let s: String = input.chars().filter(|c| !c.is_whitespace()).collect::<String>().replace(',', ".");
    let (sign, s) = s.strip_prefix('-').map_or((1, s.as_str()), |s| (-1, s));
    let (whole, part) = s.split_once('.').unwrap_or((s, ""));
    if whole.len() + part.len() == 0 || whole.len() > 18 || part.len() > 30 || !whole.bytes().chain(part.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let digits: String = whole.chars().chain(part.chars().chain(std::iter::repeat('0')).take(places)).collect();
    let up = part.as_bytes().get(places).is_some_and(|d| *d >= b'5');
    Some(sign * (digits.parse::<i128>().unwrap_or(0) + up as i128))
}
/// Divides and rounds halves away from zero.
pub fn divide(a: i128, b: i128) -> i128 {
    (a.abs() + b / 2) / b * a.signum()
}

pub fn numbers(s: &str) -> Option<Vec<f64>> {
    s.split(';').map(number).collect()
}

pub fn fmt(n: f64, en: bool) -> Option<String> {
    if !n.is_finite() {
        return None;
    }
    let s = if n == 0. {
        "0".into()
    } else if n.abs() < 1e-8 || n.abs() > 1e15 {
        format!("{n:e}")
    } else {
        format!("{n:.10}").trim_end_matches('0').trim_end_matches('.').into()
    };
    Some(if en { s } else { s.replace('.', ",") })
}

#[derive(Clone, Default)]
pub struct Input<A> {
    pub action: A,
    pub text: String,
}

#[cfg(test)]
type Answer = Result<String, String>;

#[cfg(test)]
pub fn robustness<A: Copy + std::fmt::Debug>(actions: &[(A, String)], apply: fn(&Input<A>, bool) -> Answer) {
    use rand::{Rng, SeedableRng};
    let mut rng = rand::rngs::StdRng::seed_from_u64(0x5155414e54);
    for (action, example) in actions {
        let action = *action;
        for i in 0..2000 {
            let text = if i % 2 == 0 {
                let alphabet = [
                    '0', '1', '9', 'e', '+', '-', '.', ',', ';', '/', '(', ')', '\n', '<', '>', '&', '[', ']', ' ',
                    'ž', '🙂', '\u{200b}', '\u{001f}',
                ];
                (0..rng.gen_range(1..60))
                    .map(|_| alphabet[rng.gen_range(0..alphabet.len())])
                    .collect()
            } else {
                let mut bytes = example.as_bytes().to_vec();
                for _ in 0..if bytes.is_empty() { 0 } else { rng.gen_range(1..5) } {
                    let pos = rng.gen_range(0..bytes.len());
                    bytes[pos] = rng.r#gen();
                }
                String::from_utf8_lossy(&bytes).into_owned()
            };
            let _ = apply(&Input { action, text }, i % 3 == 0);
        }
        let start = std::time::Instant::now();
        let _ = apply(
            &Input {
                action,
                text: "x".repeat(65536),
            },
            true,
        );
        eprintln!("{action:?} 65536 B {:?}", start.elapsed());
    }
}

pub fn publish(output: &Path, name: &str, bytes: &[u8], cancel: &AtomicBool) -> Result<String, String> {
    use crate::engine;
    std::fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::tempdir_in(output).map_err(engine::err)?;
    let path = temp.path().join(name);
    std::fs::write(&path, bytes).map_err(engine::err)?;
    if cancel.load(Ordering::Relaxed) {
        return Err("×".into());
    }
    Ok(engine::publish(&path, output)?.display().to_string())
}
