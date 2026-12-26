//! Whole numbers of any length.
use crate::calculate::common::tr;
use std::cmp::Ordering;

const BASE: u64 = 1_000_000_000;

/// Digits in groups of nine, the lowest first. Zero has none.
#[derive(Clone, PartialEq, Debug)]
struct Big(Vec<u32>);
impl Big {
    fn read(s: &str) -> Option<Self> {
        if s.is_empty() || s.len() > 20_000 || !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let groups = s.as_bytes().rchunks(9).map(|c| std::str::from_utf8(c).ok()?.parse().ok()).collect::<Option<Vec<u32>>>()?;
        Some(Self(groups).trim())
    }
    fn trim(mut self) -> Self {
        while self.0.last() == Some(&0) {
            self.0.pop();
        }
        self
    }
    fn text(&self) -> String {
        let mut out = self.0.last().map_or("0".into(), u32::to_string);
        for g in self.0.iter().rev().skip(1) {
            out += &format!("{g:09}");
        }
        out
    }
    fn compare(&self, o: &Self) -> Ordering {
        self.0.len().cmp(&o.0.len()).then_with(|| self.0.iter().rev().cmp(o.0.iter().rev()))
    }
    fn add(&self, o: &Self) -> Self {
        let mut out = Vec::new();
        let mut carry = 0;
        for i in 0..self.0.len().max(o.0.len()) {
            let s = *self.0.get(i).unwrap_or(&0) as u64 + *o.0.get(i).unwrap_or(&0) as u64 + carry;
            out.push((s % BASE) as u32);
            carry = s / BASE;
        }
        out.push(carry as u32);
        Self(out).trim()
    }
    /// `o` must not be larger.
    fn sub(&self, o: &Self) -> Self {
        let mut out = Vec::new();
        let mut debt = 0i64;
        for i in 0..self.0.len() {
            let mut d = self.0[i] as i64 - *o.0.get(i).unwrap_or(&0) as i64 - debt;
            debt = i64::from(d < 0);
            if d < 0 {
                d += BASE as i64;
            }
            out.push(d as u32);
        }
        Self(out).trim()
    }
    fn mul(&self, o: &Self) -> Self {
        let mut out = vec![0u64; self.0.len() + o.0.len() + 1];
        for (i, a) in self.0.iter().enumerate() {
            let mut carry = 0;
            for (j, b) in o.0.iter().enumerate() {
                let s = out[i + j] + *a as u64 * *b as u64 + carry;
                out[i + j] = s % BASE;
                carry = s / BASE;
            }
            out[i + o.0.len()] += carry;
        }
        Self(out.into_iter().map(|g| g as u32).collect()).trim()
    }
    fn small(&self, k: u32) -> Self {
        self.mul(&Self(vec![k]).trim())
    }
    fn divide(&self, o: &Self) -> Option<(Self, Self)> {
        if o.0.is_empty() {
            return None;
        }
        let mut rest = Self(vec![]);
        let mut out = vec![0; self.0.len()];
        for i in (0..self.0.len()).rev() {
            rest.0.insert(0, self.0[i]);
            rest = rest.trim();
            // The largest digit that still fits.
            let (mut low, mut high) = (0, BASE as u32 - 1);
            while low < high {
                let middle = low + (high - low).div_ceil(2);
                if o.small(middle).compare(&rest) == Ordering::Greater { high = middle - 1 } else { low = middle }
            }
            out[i] = low;
            rest = rest.sub(&o.small(low));
        }
        Some((Self(out).trim(), rest))
    }
}

fn signed(s: &str) -> Option<(bool, Big)> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    let (minus, digits) = s.strip_prefix(['-', '−']).map_or((false, s.as_str()), |d| (true, d));
    let n = Big::read(digits)?;
    Some((minus && !n.0.is_empty(), n))
}
pub fn solve(a: &str, op: &str, b: &str, en: bool) -> Option<String> {
    let ((an, a), (bn, b)) = (signed(a)?, signed(b)?);
    let show = |minus: bool, n: &Big| format!("{}{}", if minus && !n.0.is_empty() { "-" } else { "" }, n.text());
    let sum = |bn: bool| {
        if an == bn {
            show(an, &a.add(&b))
        } else if a.compare(&b) == Ordering::Less {
            show(bn, &b.sub(&a))
        } else {
            show(an, &a.sub(&b))
        }
    };
    let out = match op {
        "+" => sum(bn),
        "-" => sum(!bn),
        "*" => show(an != bn, &a.mul(&b)),
        "/" => {
            let (q, r) = a.divide(&b)?;
            let rest = if r.0.is_empty() { String::new() } else { format!("\n{} {}", tr(en, "Zbytek", "Remainder"), show(an, &r)) };
            show(an != bn, &q) + &rest
        }
        "^" => {
            let power: u32 = b.text().parse().ok().filter(|p| !bn && *p <= 20_000)?;
            // Longer results are of no use to anyone.
            if a.text().len() as u64 * power as u64 > 60_000 {
                return None;
            }
            let mut out = Big(vec![1]);
            for bit in (0..32 - power.leading_zeros()).rev() {
                out = out.mul(&out);
                if power >> bit & 1 == 1 {
                    out = out.mul(&a);
                }
            }
            show(an && power % 2 == 1, &out)
        }
        _ => return None,
    };
    let digits = out.lines().next()?.trim_start_matches('-').len();
    Some(if digits > 15 { format!("{out}\n{} {digits}", tr(en, "Počet číslic", "Digits")) } else { out })
}
