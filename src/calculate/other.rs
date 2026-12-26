use super::{Action::*, *};
use rand::{
    Rng,
    seq::{SliceRandom, index},
};

pub fn solve(a: Action, s: &str, en: bool, _: &AtomicBool) -> Option<String> {
    let v: Vec<_> = s.split(';').map(str::trim).collect();
    let mut rng = rand::thread_rng();
    let u = |s: &str| s.parse::<usize>().ok();
    match (a, v.as_slice()) {
        (Bmi, &[x, y]) if number(x)? > 0. && number(y)? > 0. && (number(y)? / 100.).powi(2) > 0. => {
            fmt(number(x)? / (number(y)? / 100.).powi(2), en)
        }
        (Pace, &[x, y]) if number(x)? > 0. && number(y)? > 0. => {
            let t = (number(y)? * 60. / number(x)?).round();
            if t > 1e8 {
                return None;
            }
            Some(format!("{}:{:02} min/km", t as u64 / 60, t as u64 % 60))
        }
        (Sleep, &[x, y, z]) => {
            let (h, m) = x.split_once(':')?;
            let (h, m, k, d) = (u(h)?, u(m)?, u(y)?, u(z)?);
            if h >= 24 || m >= 60 || !(1..=12).contains(&k) || d > 300 {
                return None;
            }
            let t = (1440 + h * 60 + m - 90 * k - d) % 1440;
            Some(format!("{:02}:{:02}", t / 60, t % 60))
        }
        (Ohm, &[x, y, z]) => {
            let positive = |x| number(x).filter(|n| *n > 0.);
            let (n, unit) = match (x, y, z) {
                ("?", i, r) => (positive(i)? * positive(r)?, "V"),
                (v, "?", r) => (positive(v)? / positive(r)?, "A"),
                (v, i, "?") => (positive(v)? / positive(i)?, "Ω"),
                _ => return None,
            };
            Some(format!("{} {unit}", fmt(n, en)?))
        }
        (Bands, &[x]) => {
            let mut r = u(x)?;
            let mut k = 0;
            while r >= 100 && r % 10 == 0 {
                r /= 10;
                k += 1;
            }
            if !(10..100).contains(&r) || k > 9 {
                return None;
            }
            let colors = if en {
                [
                    "black", "brown", "red", "orange", "yellow", "green", "blue", "violet", "grey", "white",
                ]
            } else {
                [
                    "černá",
                    "hnědá",
                    "červená",
                    "oranžová",
                    "žlutá",
                    "zelená",
                    "modrá",
                    "fialová",
                    "šedá",
                    "bílá",
                ]
            };
            Some(format!("{} {} {}", colors[r / 10], colors[r % 10], colors[k]))
        }
        (Draw, &[x, y, z]) => {
            let (l, h, n) = (x.parse::<i32>().ok()?, y.parse::<i32>().ok()?, u(z)?);
            let len = h as i64 - l as i64 + 1;
            if !(1..=10000000).contains(&len) || !(1..=10000).contains(&n) || n > len as usize {
                return None;
            }
            Some(
                index::sample(&mut rng, len as usize, n)
                    .iter()
                    .map(|i| (l as i64 + i as i64).to_string())
                    .collect::<Vec<_>>()
                    .join("; "),
            )
        }
        (Dice, &[x, y]) => {
            let (n, d) = (u(x)?, u(y)?);
            if !(1..=10000).contains(&n) || !(2..=10000).contains(&d) {
                return None;
            }
            let rolls: Vec<_> = (0..n).map(|_| rng.gen_range(1..=d).to_string()).collect();
            Some(format!("{n} × d{d} → {}", rolls.join(", ")))
        }
        (Coin, &[x]) => {
            let n = u(x)?;
            if !(1..=100000).contains(&n) {
                return None;
            }
            let h = (0..n).filter(|_| rng.gen_bool(0.5)).count();
            Some(format!(
                "{} {h} / {} {}",
                tr(en, "Hlava", "Heads"),
                tr(en, "Orel", "Tails"),
                n - h
            ))
        }
        (Teams, [x, names @ ..]) => {
            let n = u(x)?;
            if !(1..=names.len()).contains(&n) || names.contains(&"") {
                return None;
            }
            let mut names = names.to_vec();
            names.shuffle(&mut rng);
            let mut groups = vec![vec![]; n];
            for (i, name) in names.into_iter().enumerate() {
                groups[i % n].push(name);
            }
            Some(
                groups
                    .iter()
                    .enumerate()
                    .map(|(i, g)| format!("{}. {}", i + 1, g.join(", ")))
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        }
        _ => None,
    }
}
