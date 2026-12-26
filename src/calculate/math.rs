use super::{Action::*, *};
use std::f64::consts::PI;

fn gcd(mut x: u64, mut y: u64) -> u64 {
    while y != 0 {
        (x, y) = (y, x % y);
    }
    x
}
fn roman(s: &str) -> Option<String> {
    let table = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let encode = |mut n: i32| {
        let mut out = String::new();
        for (k, c) in table {
            while n >= k {
                out += c;
                n -= k;
            }
        }
        out
    };
    if let Ok(n) = s.parse::<i32>() {
        return (1..4000).contains(&n).then(|| encode(n));
    }
    if s.len() > 15 {
        return None;
    }
    let input = s.to_ascii_uppercase();
    let mut tail = input.as_str();
    let mut n = 0;
    for (k, c) in table {
        while let Some(t) = tail.strip_prefix(c) {
            tail = t;
            n += k;
        }
    }
    (n < 4000 && encode(n) == input).then(|| n.to_string())
}
fn base(s: &str) -> Option<String> {
    let mut p = s.split(';').map(str::trim);
    let value = p.next()?;
    let mut radix = || p.next()?.parse::<u32>().ok().filter(|x| (2..=36).contains(x));
    let (from, to) = (radix()?, radix()?);
    if p.next().is_some() {
        return None;
    }
    let mut n = u128::from_str_radix(value, from).ok()?;
    let mut out = String::new();
    loop {
        out.push(char::from_digit((n % to as u128) as u32, to)?.to_ascii_uppercase());
        n /= to as u128;
        if n == 0 {
            return Some(out.chars().rev().collect());
        }
    }
}

pub fn solve(a: Action, s: &str, en: bool, cancel: &AtomicBool) -> Option<String> {
    let f = |v| fmt(v, en);
    match a {
        Expr => return f(expression::eval(s)?),
        Roman => return roman(s),
        Base => return base(s),
        Words => {
            let n = s.parse().ok()?;
            return Some(format!("{}\n{}", words::render(n, false)?, words::render(n, true)?));
        }
        Bits | Gcd | Choose | Fact | Factors => {
            let mut p = s.split(';').map(|x| x.trim().parse::<u64>().ok());
            let mut x = p.next()??;
            if a == Factors {
                if p.next().is_some() || !(2..=1_000_000_000_000).contains(&x) {
                    return None;
                }
                let mut out = vec![];
                let mut i = 2;
                while i * i <= x {
                    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                        return None;
                    }
                    while x % i == 0 {
                        out.push(i.to_string());
                        x /= i;
                    }
                    i += 1;
                }
                if x > 1 {
                    out.push(x.to_string())
                }
                return Some(out.join(" × "));
            }
            let y = if a == Fact { x } else { p.next()?? };
            if p.next().is_some() {
                return None;
            }
            return match a {
                Bits => Some(format!("AND {}  OR {}  XOR {}  NOT {}", x & y, x | y, x ^ y, !x)),
                Gcd if x != 0 || y != 0 => {
                    let g = gcd(x, y);
                    Some(format!("{g} / {}", (x / g) as u128 * y as u128))
                }
                Choose | Fact if y <= x && y <= 34 => {
                    let mut product = 1u128;
                    for i in 0..y {
                        product = product.checked_mul((x - i) as u128)?;
                    }
                    let permutations = (1..=y as u128).product::<u128>();
                    Some(if a == Fact {
                        product.to_string()
                    } else {
                        format!("{} / {product}", product / permutations)
                    })
                }
                _ => None,
            };
        }
        Fraction => {
            let args: Vec<_> = s.split(';').map(str::trim).collect();
            let n = |s: &str| s.parse::<i64>().ok().map(i128::from);
            let (x, y) = match args.as_slice() {
                &[x, y] => (n(x)?, n(y)?),
                &[x, y, op, z, w] => {
                    let (x, y, z, w) = (n(x)?, n(y)?, n(z)?, n(w)?);
                    if y == 0 || w == 0 {
                        return None;
                    }
                    match op {
                        "+" => ((x * w).checked_add(y * z)?, y * w),
                        "-" => ((x * w).checked_sub(y * z)?, y * w),
                        "*" => (x * z, y * w),
                        "/" => (x * w, y * z),
                        _ => return None,
                    }
                }
                _ => return None,
            };
            if y == 0 {
                return None;
            }
            let (mut l, mut r) = (x.unsigned_abs(), y.unsigned_abs());
            while r > 0 {
                (l, r) = (r, l % r);
            }
            let d = i128::try_from(l).ok()? * y.signum();
            return Some(format!("{}/{}", x.checked_div(d)?, y.checked_div(d)?));
        }
        _ => {}
    }
    let mut v = numbers(s)?;
    if a == Stats {
        v.sort_by(f64::total_cmp);
        let k = v.len();
        let mean = v.iter().sum::<f64>() / k as f64;
        let sd = (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / k as f64).sqrt();
        return Some(format!(
            "{} {}\n{} {}\nσ {}",
            tr(en, "Průměr", "Mean"),
            f(mean)?,
            tr(en, "Medián", "Median"),
            f((v[k / 2] + v[(k - 1) / 2]) / 2.)?,
            f(sd)?
        ));
    }
    let shape = |area, other, flat| {
        Some(if flat {
            format!("{} {}\n{} {}", tr(en, "Obsah", "Area"), f(area)?, tr(en, "Obvod", "Perimeter"), f(other)?)
        } else {
            format!("{} {}\n{} {}", tr(en, "Objem", "Volume"), f(other)?, tr(en, "Povrch", "Surface"), f(area)?)
        })
    };
    match (a, v.as_slice()) {
        (Rule, &[x, y, z]) if x != 0. => f(y * z / x),
        (Exp, &[x, y]) if x != 0. || y >= 0. => f(x.powf(y)),
        (Root, &[x, y]) if y > 0. && y.fract() == 0. && (x >= 0. || y % 2. == 1.) => {
            f(x.signum() * x.abs().powf(1. / y))
        }
        (Log, &[x, y]) if x > 0. && y > 0. && y != 1. => f(x.log(y)),
        (Mod, &[x, y]) if y != 0. => f(x % y),
        (Linear, &[x, y]) if x != 0. => f(-y / x),
        (Quad, &[x, y, z]) if x != 0. => {
            let d = y * y - 4. * x * z;
            if d < 0. {
                return Some(format!("{} ± {}i", f(-y / (2. * x))?, f((-d).sqrt() / (2. * x.abs()))?));
            }
            let q = -0.5 * (y + d.sqrt().copysign(y));
            if q == 0. {
                return f(0.);
            }
            Some(format!("{} / {}", f(q / x)?, f(z / q)?))
        }
        (Circle, &[r]) if r > 0. => shape(PI * r * r, 2. * PI * r, true),
        (Ball, &[r]) if r > 0. => shape(4. * PI * r * r, 4. * PI * r * r * r / 3., false),
        (Rect, &[x, y]) if x > 0. && y > 0. => shape(x * y, 2. * (x + y), true),
        (Box3, &[x, y, z]) if x > 0. && y > 0. && z > 0. => shape(2. * (x * y + y * z + x * z), x * y * z, false),
        (Cylinder, &[r, h]) if r > 0. && h > 0. => shape(2. * PI * r * (r + h), PI * r * r * h, false),
        _ => None,
    }
}
