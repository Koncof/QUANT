use super::{Action::*, *};
pub fn solve(a: Action, s: &str, en: bool, _: &AtomicBool) -> Option<String> {
    let f = |v| fmt(v, en);
    if matches!(a, Regression | Weighted) {
        let pairs = s
            .lines()
            .map(|line| {
                let (x, y) = line.split_once(';')?;
                Some((number(x)?, number(y)?))
            })
            .collect::<Option<Vec<_>>>()?;
        let n = pairs.len() as f64;
        if n == 0. {
            return None;
        }
        let (sx, sy) = pairs.iter().fold((0., 0.), |(x, y), (a, b)| (x + a, y + b));
        if a == Weighted {
            if sy <= 0. || pairs.iter().any(|p| p.1 < 0.) {
                return None;
            }
            return f(pairs.iter().map(|(x, y)| x * y).sum::<f64>() / sy);
        }
        let (mx, my) = (sx / n, sy / n);
        let xx = pairs.iter().map(|(x, _)| (x - mx).powi(2)).sum::<f64>();
        if xx <= 0. {
            return None;
        }
        let slope = pairs.iter().map(|(x, y)| (x - mx) * (y - my)).sum::<f64>() / xx;
        return Some(format!("y = {}x + {}", f(slope)?, f(my - slope * mx)?));
    }
    let mut v = numbers(s)?;
    if a == Normal {
        let &[x, m, sd] = v.as_slice() else { return None };
        if sd <= 0. {
            return None;
        }
        let z = (x - m) / sd;
        let density = (-z * z / 2.).exp() / (2. * std::f64::consts::PI).sqrt();
        let k = 1. / (1. + 0.2316419 * z.abs());
        let tail =
            density * k * (0.31938153 + k * (-0.356563782 + k * (1.781477937 + k * (-1.821255978 + k * 1.330274429))));
        return Some(format!(
            "P(X ≤ x) = {}\nf(x) = {}",
            f(if z == 0. {
                0.5
            } else if z < 0. {
                tail
            } else {
                1. - tail
            })?,
            f(density / sd)?
        ));
    }
    let p = if a == Percentile { v.remove(0) } else { 0. };
    if v.is_empty() || !(0.0..=100.).contains(&p) {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let q = |x: f64| {
        let i = x / 100. * (v.len() - 1) as f64;
        f(v[i.floor() as usize] * (1. - i.fract()) + v[i.ceil() as usize] * i.fract())
    };
    if a == Percentile {
        q(p)
    } else {
        Some(format!("{} / {} / {}", q(25.)?, q(50.)?, q(75.)?))
    }
}
