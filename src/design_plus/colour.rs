//! Colours beyond sRGB and the filter that recolours a black icon.
//! The filter search follows Open Jellykit (MIT), see THIRD_PARTY.md.
use rand::{Rng, SeedableRng};

pub type Rgb = [f64; 3];
type Table = [[f64; 3]; 3];

fn times(m: &Table, v: Rgb) -> Rgb {
    m.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2])
}
const SRGB_XYZ: Table = [[0.41239079926595934, 0.357584339383878, 0.1804807884018343], [0.21263900587151027, 0.715168678767756, 0.07219231536073371], [0.01933081871559182, 0.11919477979462598, 0.9505321522496607]];
const XYZ_SRGB: Table = [[3.2409699419045226, -1.537383177570094, -0.4986107602930034], [-0.9692436362808796, 1.8759675015077202, 0.04155505740717559], [0.05563007969699366, -0.20397695888897652, 1.0569715142428786]];
const P3_XYZ: Table = [[0.4865709486482162, 0.26566769316909306, 0.1982172852343625], [0.2289745640697488, 0.6917385218365064, 0.079286914093745], [0., 0.04511338185890264, 1.043944368900976]];
const XYZ_P3: Table = [[2.493496911941425, -0.9313836179191239, -0.40271078445071684], [-0.8294889695615747, 1.7626640603183463, 0.023624685841943577], [0.03584583024378447, -0.07617238926804182, 0.9568845240076872]];
const XYZ_REC: Table = [[1.7166511879712674, -0.35567078377639233, -0.25336628137365974], [-0.6666843518324892, 1.6164812366349395, 0.01576854581391113], [0.017639857445310783, -0.042770613257808524, 0.9421031212354738]];

fn linear(c: f64) -> f64 {
    let a = c.abs();
    c.signum() * if a <= 0.04045 { a / 12.92 } else { ((a + 0.055) / 1.055).powf(2.4) }
}
fn curve(c: f64) -> f64 {
    let a = c.abs();
    c.signum() * if a <= 0.0031308 { a * 12.92 } else { 1.055 * a.powf(1. / 2.4) - 0.055 }
}
/// OKLab of linear sRGB, also outside its range.
fn lab(v: Rgb) -> Rgb {
    let [l, m, s] = [
        0.4122214708 * v[0] + 0.5363325363 * v[1] + 0.0514459929 * v[2],
        0.2119034982 * v[0] + 0.6806995451 * v[1] + 0.1073969566 * v[2],
        0.0883024619 * v[0] + 0.2817188376 * v[1] + 0.6299787005 * v[2],
    ].map(f64::cbrt);
    [0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s, 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s, 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s]
}
fn unlab(v: Rgb) -> Rgb {
    let [l, m, s] = [v[0] + 0.3963377774 * v[1] + 0.2158037573 * v[2], v[0] - 0.1055613458 * v[1] - 0.0638541728 * v[2], v[0] - 0.0894841775 * v[1] - 1.291485548 * v[2]].map(|x| x * x * x);
    [4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s, -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s, -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s]
}

/// Reads a CSS colour as linear sRGB without cutting it.
pub fn read(text: &str) -> Option<Rgb> {
    let s = text.trim().trim_end_matches(';').to_lowercase();
    let (name, inner) = match s.split_once('(') {
        Some((n, i)) => (n.trim(), i.strip_suffix(')')?),
        None => {
            let c = crate::form::hex(&s)?;
            return Some([c.r(), c.g(), c.b()].map(|v| linear(v as f64 / 255.)));
        }
    };
    let inner = inner.split('/').next()?.replace(',', " ");
    let mut words = inner.split_whitespace();
    let space = if name == "color" { words.next()? } else { name };
    let raw: Vec<&str> = words.collect();
    let value = |i: usize, percent: f64| -> Option<f64> {
        let w = raw.get(i)?;
        let n = if *w == "none" { 0. } else if let Some(p) = w.strip_suffix('%') { p.parse::<f64>().ok()? / 100. * percent } else { w.trim_end_matches("deg").parse().ok()? };
        n.is_finite().then_some(n)
    };
    if raw.len() != 3 {
        return None;
    }
    Some(match space {
        "srgb" => [value(0, 1.)?, value(1, 1.)?, value(2, 1.)?].map(linear),
        "display-p3" => times(&XYZ_SRGB, times(&P3_XYZ, [value(0, 1.)?, value(1, 1.)?, value(2, 1.)?].map(linear))),
        "rgb" | "rgba" => [value(0, 255.)?, value(1, 255.)?, value(2, 255.)?].map(|v| linear((v / 255.).clamp(0., 1.))),
        "oklab" => unlab([value(0, 1.)?, value(1, 0.4)?, value(2, 0.4)?]),
        "oklch" => {
            let (l, c, h) = (value(0, 1.)?, value(1, 0.4)?.max(0.), value(2, 360.)?.to_radians());
            unlab([l, c * h.cos(), c * h.sin()])
        }
        "hsl" | "hsla" => {
            let (h, s, l) = (value(0, 360.)?, raw[1].trim_end_matches('%').parse::<f64>().ok()? / 100., raw[2].trim_end_matches('%').parse::<f64>().ok()? / 100.);
            let (s, l) = (s.clamp(0., 1.), l.clamp(0., 1.));
            let part = |n: f64| {
                let k = (n + h / 30.).rem_euclid(12.);
                l - s * l.min(1. - l) * (k - 3.).min(9. - k).clamp(-1., 1.)
            };
            [part(0.), part(8.), part(4.)].map(linear)
        }
        _ => return None,
    })
}
fn within(v: Rgb) -> bool {
    v.iter().all(|c| (-1e-4..=1.0001).contains(c))
}
pub struct Gamut {
    pub srgb: bool,
    pub p3: bool,
    pub rec: bool,
    /// The nearest colour for common screens, with less chroma.
    pub hex: String,
    pub wide: String,
}
pub fn hex(v: Rgb) -> String {
    let b = v.map(|c| (curve(c).clamp(0., 1.) * 255.).round() as u8);
    format!("#{:02X}{:02X}{:02X}", b[0], b[1], b[2])
}
pub fn gamut(v: Rgb) -> Gamut {
    let to = |m: &Table, v: Rgb| times(m, times(&SRGB_XYZ, v));
    // Lightness and hue stay, chroma goes down until the colour fits.
    let fit = |inside: &dyn Fn(Rgb) -> bool| {
        if inside(v) {
            return v;
        }
        let [l, a, b] = lab(v);
        let l = l.clamp(0., 1.);
        let (mut low, mut high) = (0., 1.);
        for _ in 0..40 {
            let k = (low + high) / 2.;
            if inside(unlab([l, a * k, b * k])) { low = k } else { high = k }
        }
        unlab([l, a * low, b * low])
    };
    let p3 = to(&XYZ_P3, fit(&|v| within(to(&XYZ_P3, v)))).map(|c| (curve(c).clamp(0., 1.) * 1e4).round() / 1e4);
    Gamut { srgb: within(v), p3: within(to(&XYZ_P3, v)), rec: within(to(&XYZ_REC, v)), hex: hex(fit(&|v| within(v))), wide: format!("color(display-p3 {} {} {})", p3[0], p3[1], p3[2]) }
}

/// Colour of a glowing body, after Tanner Helland.
pub fn kelvin(k: f64) -> [u8; 3] {
    let t = k.clamp(1000., 40000.) / 100.;
    let r = if t <= 66. { 255. } else { 329.698727446 * (t - 60.).powf(-0.1332047592) };
    let g = if t <= 66. { 99.4708025861 * t.ln() - 161.1195681661 } else { 288.1221695283 * (t - 60.).powf(-0.0755148492) };
    let b = if t >= 66. { 255. } else if t <= 19. { 0. } else { 138.5177312231 * (t - 10.).ln() - 305.0447927307 };
    [r, g, b].map(|c| c.clamp(0., 255.).round() as u8)
}

/// invert, sepia, saturate, hue-rotate, brightness and contrast.
pub type Chain = [f64; 6];
/// What the filters make of black, as the Filter Effects specification says.
pub fn filtered(c: Chain) -> Rgb {
    let unit = |v: Rgb| v.map(|x| x.clamp(0., 1.));
    let mut v = [c[0].clamp(0., 1.); 3];
    let k = 1. - c[1].clamp(0., 1.);
    v = unit(times(&[[0.393 + 0.607 * k, 0.769 - 0.769 * k, 0.189 - 0.189 * k], [0.349 - 0.349 * k, 0.686 + 0.314 * k, 0.168 - 0.168 * k], [0.272 - 0.272 * k, 0.534 - 0.534 * k, 0.131 + 0.869 * k]], v));
    let s = c[2].max(0.);
    v = unit(times(&[[0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s], [0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s], [0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s]], v));
    let (sin, cos) = c[3].to_radians().sin_cos();
    v = unit(times(
        &[
            [0.213 + cos * 0.787 - sin * 0.213, 0.715 - cos * 0.715 - sin * 0.715, 0.072 - cos * 0.072 + sin * 0.928],
            [0.213 - cos * 0.213 + sin * 0.143, 0.715 + cos * 0.285 + sin * 0.14, 0.072 - cos * 0.072 - sin * 0.283],
            [0.213 - cos * 0.213 - sin * 0.787, 0.715 - cos * 0.715 + sin * 0.715, 0.072 + cos * 0.928 + sin * 0.072],
        ],
        v,
    ));
    v = unit(v.map(|x| x * c[4].max(0.)));
    unit(v.map(|x| x * c[5].max(0.) + 0.5 - 0.5 * c[5].max(0.)))
}
/// Distance as people see it, about 2 is the smallest that most of them notice.
pub fn distance(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (lab(a.map(linear)), lab(b.map(linear)));
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt() * 100.
}
/// Finds filters that turn black into the colour, by a downhill simplex from more starts.
pub fn solve(target: Rgb) -> (Chain, f64) {
    let chain = |u: &[f64; 6]| [u[0], u[1], u[2] * u[2] * 80., u[3] * 360., u[4] * 2., u[5] * 2.];
    let error = |u: &[f64; 6]| distance(filtered(chain(u)), target);
    let mut rng = rand::rngs::StdRng::seed_from_u64(7919);
    let mut best = ([0., 0., 0., 0., 0.5, 0.5], f64::MAX);
    for round in 0..24 {
        if best.1 < 0.5 {
            break;
        }
        // The last rounds look around the best place found so far.
        let start: [f64; 6] = if round < 20 { std::array::from_fn(|_| rng.gen_range(0.0..1.)) } else { best.0 };
        let mut points: Vec<([f64; 6], f64)> = (0..7)
            .map(|i| {
                let mut p = start;
                if i > 0 {
                    p[i - 1] += if p[i - 1] > 0.5 { -0.2 } else { 0.2 };
                }
                (p, error(&p))
            })
            .collect();
        for _ in 0..260 {
            points.sort_by(|a, b| a.1.total_cmp(&b.1));
            if points[0].1 < 0.5 {
                break;
            }
            let worst = points[6];
            let middle: [f64; 6] = std::array::from_fn(|k| points[..6].iter().map(|p| p.0[k]).sum::<f64>() / 6.);
            let along = |t: f64| {
                let p: [f64; 6] = std::array::from_fn(|k| (middle[k] + t * (middle[k] - worst.0[k])).clamp(0., 1.));
                (p, error(&p))
            };
            let mirrored = along(1.);
            if mirrored.1 < points[0].1 {
                let far = along(2.);
                points[6] = if far.1 < mirrored.1 { far } else { mirrored };
            } else if mirrored.1 < points[5].1 {
                points[6] = mirrored;
            } else {
                let near = along(if mirrored.1 < worst.1 { 0.5 } else { -0.5 });
                if near.1 < mirrored.1.min(worst.1) {
                    points[6] = near;
                } else {
                    let first = points[0].0;
                    for p in &mut points[1..] {
                        p.0 = std::array::from_fn(|k| first[k] + 0.5 * (p.0[k] - first[k]));
                        p.1 = error(&p.0);
                    }
                }
            }
        }
        points.sort_by(|a, b| a.1.total_cmp(&b.1));
        if points[0].1 < best.1 {
            best = points[0];
        }
    }
    let c = chain(&best.0);
    // Rounded the way it will be written.
    let tenth = |x: f64| (x * 1000.).round() / 1000.;
    let c = [tenth(c[0]), tenth(c[1]), (c[2] * 100.).round() / 100., (c[3] * 10.).round() / 10., tenth(c[4]), tenth(c[5])];
    (c, distance(filtered(c), target))
}
