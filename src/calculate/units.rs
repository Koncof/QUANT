use super::{Action::*, *};

pub fn solve(a: Action, s: &str, en: bool, _: &AtomicBool) -> Option<String> {
    let mut parts = s.split(';').map(str::trim);
    let x = number(parts.next()?)?;
    let (from, to) = (parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let table: &[(&str, f64)] = match a {
        Length => &[
            ("mm", 0.001),
            ("cm", 0.01),
            ("m", 1.),
            ("km", 1000.),
            ("in", 0.0254),
            ("ft", 0.3048),
            ("yd", 0.9144),
            ("mi", 1609.344),
        ],
        Mass => &[
            ("mg", 1e-6),
            ("g", 0.001),
            ("kg", 1.),
            ("t", 1000.),
            ("oz", 0.028349523125),
            ("lb", 0.45359237),
        ],
        Area => &[
            ("mm2", 1e-6),
            ("cm2", 0.0001),
            ("m2", 1.),
            ("ha", 1e4),
            ("km2", 1e6),
            ("ft2", 0.09290304),
            ("acre", 4046.8564224),
        ],
        Volume => &[
            ("ml", 0.001),
            ("cl", 0.01),
            ("dl", 0.1),
            ("l", 1.),
            ("cm3", 0.001),
            ("m3", 1000.),
            ("gal", 3.785411784),
        ],
        Speed => &[("m/s", 3.6), ("km/h", 1.), ("mph", 1.609344), ("kn", 1.852)],
        Kitchen => &[
            ("ml", 1.),
            ("l", 1000.),
            ("tsp", 4.92892159375),
            ("tbsp", 14.78676478125),
            ("cup", 236.5882365),
        ],
        Temp => &[("C", 1.), ("F", 5. / 9.), ("K", 1.)],
        Shoes => &[
            ("cm", 1.),
            ("EU", 2. / 3.),
            ("UK", 2.54 / 3.),
            ("US-M", 2.54 / 3.),
            ("US-W", 2.54 / 3.),
        ],
        _ => return None,
    };
    let affine = |unit: &str| {
        let &(u, k) = table.iter().find(|(u, _)| u.eq_ignore_ascii_case(unit))?;
        let offset = match (a, u) {
            (Temp, "F") => -32. * k,
            (Temp, "K") => -273.15,
            (Shoes, "EU") => -1.,
            (Shoes, "UK") => 25. * k - 1.,
            (Shoes, "US-M") => 24. * k - 1.,
            (Shoes, "US-W") => 23. * k - 1.,
            _ => 0.,
        };
        Some((k, offset))
    };
    let (k, b) = affine(from)?;
    let (f, c) = affine(to)?;
    let base = k * x + b;
    if (a == Temp && base < -273.15 - 1e-10) || (a == Shoes && !(15.0..=50.).contains(&base)) {
        return None;
    }
    let result = (base - c) / f;
    Some(format!(
        "{} {to}",
        fmt(if result.abs() < 1e-12 && a == Temp { 0. } else { result }, en)?
    ))
}
