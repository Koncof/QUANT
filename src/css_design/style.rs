use super::{Action::*, *};
use colors::{hex, parse};

pub fn polygon(n: usize) -> Vec<[f64; 2]> {
    (0..n)
        .map(|i| {
            let angle = std::f64::consts::TAU * i as f64 / n as f64;
            [50. + 50. * angle.sin(), 50. - 50. * angle.cos()]
        })
        .collect()
}
pub fn solve(a: Action, s: &str, _: bool, _: &AtomicBool) -> Option<String> {
    let p: Vec<_> = s.split(';').map(str::trim).collect();
    let val = |v: &str| number(v).filter(|x| x.abs() <= 10000.);
    let pos = |v: &str| val(v).filter(|x| *x >= 0.);
    let color = |v: &str| Some(hex(parse(v)?));
    let count = |v: &str| v.parse::<usize>().ok().filter(|n| (1..=32).contains(n));
    Some(match (a, p.as_slice()) {
        (Shadow, &[x, y, b, c]) => format!("box-shadow: {}px {}px {}px {};", val(x)?, val(y)?, pos(b)?, color(c)?),
        (Radius, &[r]) => format!("border-radius: {}px;", pos(r)?),
        (Glass, &[b, o]) if pos(o)? <= 100. => format!(
            "background: rgb(255 255 255 / {}%);\nbackdrop-filter: blur({}px);",
            pos(o)?,
            pos(b)?
        ),
        (Neo, &[d, b]) => {
            let (d, b) = (pos(d)?, pos(b)?);
            format!("background: #e0e5ec;\nbox-shadow: {d}px {d}px {b}px #a3b1c6, -{d}px -{d}px {b}px white;")
        }
        (Button, &[bg, fg, r]) => format!(
            "background: {}; color: {}; border: 0; padding: 12px 24px; border-radius: {}px;",
            color(bg)?,
            color(fg)?,
            pos(r)?
        ),
        (Clip, &[n]) if count(n)? >= 3 => format!(
            "clip-path: polygon({});",
            polygon(count(n)?)
                .iter()
                .map(|[x, y]| format!("{x:.3}% {y:.3}%"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        (Wave, &[h]) if pos(h)? <= 50. => format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 240 100\"><path d=\"M 0 50 C 80 {} 160 {} 240 50 V100 H0 Z\"/></svg>",
            50. - pos(h)?,
            50. + pos(h)?
        ),
        (Blob, &[h]) if pos(h)? <= 40. => format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\"><path d=\"M 50 10 C 98 0 98 {} 50 90 C 2 98 2 20 50 10 Z\"/></svg>",
            50. + pos(h)?
        ),
        (Curve, &[x, y, z, w]) if pos(x)? <= 1. && pos(z)? <= 1. => {
            format!("cubic-bezier({}, {}, {}, {})", pos(x)?, val(y)?, pos(z)?, val(w)?)
        }
        (Clamp | Fluid, &[l, h, x, y]) if pos(y)? > pos(x)? && pos(h)? >= pos(l)? => {
            let slope = (pos(h)? - pos(l)?) / (pos(y)? - pos(x)?);
            let rule = format!(
                "clamp({}px, {}px + {}vw, {}px)",
                pos(l)?,
                fmt(pos(l)? - slope * pos(x)?, true)?,
                fmt(100. * slope, true)?,
                pos(h)?
            );
            if a == Fluid {
                format!("font-size: {rule};")
            } else {
                rule
            }
        }
        (Scale, &[b, r, k]) if pos(r)? > 0. && pos(r)? <= 5. => {
            let (b, r) = (pos(b)?, pos(r)?);
            (0..count(k)?)
                .map(|i| format!("--type-{i}: {:.2}px;", b * r.powi(i as i32)).replace(".00px", "px"))
                .collect::<Vec<_>>()
                .join("\n")
        }
        (Spacing, &[b, k]) => {
            let b = pos(b)?;
            (1..=count(k)?)
                .map(|i| format!("--space-{i}: {}px;", b * i as f64))
                .collect::<Vec<_>>()
                .join("\n")
        }
        (Rem, &[x, b]) if pos(b)? > 0. => format!("{}rem", fmt(val(x)? / pos(b)?, true)?),
        (Grid, &[n, g]) => format!(
            "display: grid;\ngrid-template-columns: repeat({}, 1fr);\ngap: {}px;",
            count(n)?,
            pos(g)?
        ),
        (Pattern, &[d, r, c]) if pos(d)? >= 4. && pos(r)? <= pos(d)? / 2. => {
            let d = pos(d)?;
            format!(
                "background: radial-gradient({} {}px, transparent 0) 0 0 / {d}px {d}px;",
                color(c)?,
                pos(r)?
            )
        }
        _ => return None,
    })
}
