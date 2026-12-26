use super::{Action::*, *};
pub type Rgb = [f64; 3];

fn gamma(v: f64) -> f64 {
    if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * v.powf(1. / 2.4) - 0.055
    }
}
fn linear(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}
fn lch([r, g, b]: Rgb) -> Rgb {
    let [r, g, b] = [r, g, b].map(linear);
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    let a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
    let b = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
    [
        0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
        a.hypot(b),
        b.atan2(a).to_degrees().rem_euclid(360.),
    ]
}
fn from_lch(v: f64, c: f64, h: f64) -> Rgb {
    let (a, b) = (c * h.to_radians().cos(), c * h.to_radians().sin());
    let l = (v + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let m = (v - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let s = (v - 0.0894841775 * a - 1.291485548 * b).powi(3);
    [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
    ]
    .map(|x| gamma(x).clamp(0., 1.))
}
fn hue(h: f64) -> Rgb {
    [0., 8., 4.].map(|k: f64| (((k + h / 30.).rem_euclid(12.) - 6.).abs() - 3.).clamp(-1., 1.) * 0.5 + 0.5)
}
fn hsl(h: f64, s: f64, l: f64) -> Rgb {
    hue(h).map(|x| l + (2. * x - 1.) * s * l.min(1. - l))
}
fn hsv([r, g, b]: Rgb) -> Rgb {
    let (min, max) = (r.min(g).min(b), r.max(g).max(b));
    let d = max - min;
    let h = if d == 0. {
        0.
    } else if max == r {
        (g - b) / d
    } else if max == g {
        2. + (b - r) / d
    } else {
        4. + (r - g) / d
    };
    [(60. * h).rem_euclid(360.), min, max]
}
pub fn parse(input: &str) -> Option<Rgb> {
    let s = input.trim().to_ascii_lowercase();
    if let Some(raw) = s.strip_prefix('#') {
        if !raw.is_ascii() {
            return None;
        }
        let full = if raw.len() == 3 {
            raw.chars().flat_map(|x| [x, x]).collect::<String>()
        } else {
            raw.to_owned()
        };
        if full.len() != 6 || !full.bytes().all(|x| x.is_ascii_hexdigit()) {
            return None;
        }
        let n = u32::from_str_radix(&full, 16).ok()?;
        return Some([n >> 16, (n >> 8) & 255, n & 255].map(|x| x as f64 / 255.));
    }
    let (kind, body) = s.strip_suffix(')')?.split_once('(')?;
    let fields = body.replace(',', " ");
    let mut args = fields.split_whitespace();
    let mut value = |scale: f64| {
        let v = args.next()?;
        if let Some(x) = v.strip_suffix('%') {
            Some(number(x)? / 100.)
        } else {
            Some(number(v)? / scale)
        }
    };
    let rgb = match kind {
        "rgb" => [value(255.)?, value(255.)?, value(255.)?],
        "hsl" => hsl(value(1.)?, value(100.)?, value(100.)?),
        "hwb" => {
            let (h, w, b) = (value(1.)?, value(100.)?, value(100.)?);
            if w + b >= 1. {
                [w / (w + b); 3]
            } else {
                hue(h).map(|v| w + v * (1. - w - b))
            }
        }
        "oklch" => from_lch(value(1.)?, value(1.)?, value(1.)?),
        _ => return None,
    };
    (args.next().is_none() && rgb.iter().all(|v| v.is_finite())).then(|| rgb.map(|x| x.clamp(0., 1.)))
}
pub fn bytes(rgb: Rgb) -> [u8; 3] {
    rgb.map(|v| (255. * v).round() as u8)
}
pub fn hex(rgb: Rgb) -> String {
    let [r, g, b] = bytes(rgb);
    format!("#{r:02X}{g:02X}{b:02X}")
}
pub fn swatches(a: Action, s: &str) -> Option<Vec<Rgb>> {
    let mut p = s.split(';').map(str::trim);
    let x = parse(p.next()?)?;
    let result = match a {
        Color => vec![x],
        Mix => {
            let y = parse(p.next()?)?;
            let k = number(p.next()?)? / 100.;
            if !(0.0..=1.).contains(&k) {
                return None;
            }
            vec![std::array::from_fn(|i| x[i] * (1. - k) + y[i] * k)]
        }
        Palette => {
            let [h, min, max] = hsv(x);
            (0..6)
                .map(|i| hue(h + 60. * i as f64).map(|v| min + v * (max - min)))
                .collect()
        }
        Dark => return s.split(';').map(|v| Some(parse(v)?.map(|c| c * 0.28))).collect(),
        Blind => {
            let mat = match p.next()? {
                "protan" => [[0.567, 0.433, 0.], [0.558, 0.442, 0.], [0., 0.242, 0.758]],
                "deutan" => [[0.625, 0.375, 0.], [0.7, 0.3, 0.], [0., 0.3, 0.7]],
                "tritan" => [[0.95, 0.05, 0.], [0., 0.433, 0.567], [0., 0.475, 0.525]],
                _ => return None,
            };
            vec![mat.map(|r| r[0] * x[0] + r[1] * x[1] + r[2] * x[2])]
        }
        _ => return None,
    };
    p.next().is_none().then_some(result)
}
pub fn solve(a: Action, s: &str, _: bool, _: &AtomicBool) -> Option<String> {
    let list = swatches(a, s)?;
    if a != Color {
        return Some(list.into_iter().map(hex).collect::<Vec<_>>().join("  "));
    }
    let x = *list.first()?;
    let [r, g, b] = bytes(x);
    let [h, min, max] = hsv(x);
    let l = (min + max) / 2.;
    let sat = if min == max {
        0.
    } else {
        (max - min) / (1. - (2. * l - 1.).abs())
    };
    let [light, c, angle] = lch(x);
    Some(format!(
        "{}\nrgb({r} {g} {b})\nhsl({h:.2} {:.2}% {:.2}%)\nhwb({h:.2} {:.2}% {:.2}%)\noklch({light:.6} {c:.6} {angle:.3})",
        hex(x),
        sat * 100.,
        l * 100.,
        min * 100.,
        (1. - max) * 100.
    ))
}
