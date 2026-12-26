//! Matrices, triangles, energy of the body and writing off property.
use crate::calculate::common::{fmt, number, tr};

/// A fraction in its lowest terms with a positive bottom.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Part(i128, i128);
impl Part {
    fn new(a: i128, b: i128) -> Option<Self> {
        let (mut x, mut y) = (a.unsigned_abs(), b.unsigned_abs());
        while y > 0 {
            (x, y) = (y, x % y);
        }
        let g = i128::try_from(x).ok().filter(|_| b != 0)?;
        let sign = if b < 0 { -1 } else { 1 };
        Some(Self(a / g * sign, b / g * sign))
    }
    fn read(s: &str) -> Option<Self> {
        if let Some((a, b)) = s.split_once('/') {
            return Self::read(a)?.over(Self::read(b)?);
        }
        let s = s.trim().replace(',', ".");
        let (whole, rest) = s.split_once('.').unwrap_or((&s, ""));
        if rest.len() > 12 || whole.len() > 16 {
            return None;
        }
        Self::new(format!("{whole}{rest}").parse().ok()?, 10_i128.pow(rest.len() as u32))
    }
    fn plus(self, o: Self) -> Option<Self> {
        Self::new(self.0.checked_mul(o.1)?.checked_add(o.0.checked_mul(self.1)?)?, self.1.checked_mul(o.1)?)
    }
    fn times(self, o: Self) -> Option<Self> {
        Self::new(self.0.checked_mul(o.0)?, self.1.checked_mul(o.1)?)
    }
    fn over(self, o: Self) -> Option<Self> {
        Self::new(self.0.checked_mul(o.1)?, self.1.checked_mul(o.0)?)
    }
    fn minus(self) -> Self {
        Self(-self.0, self.1)
    }
    fn show(self) -> String {
        if self.1 == 1 { self.0.to_string() } else { format!("{}/{}", self.0, self.1) }
    }
}
type Grid = Vec<Vec<Part>>;

fn read(s: &str) -> Option<Grid> {
    let rows: Grid = s.lines().filter(|l| !l.trim().is_empty()).map(|l| l.split([' ', '\t', ';']).filter(|c| !c.is_empty()).map(Part::read).collect()).collect::<Option<_>>()?;
    let wide = rows.first()?.len();
    (wide > 0 && wide <= 12 && rows.len() <= 12 && rows.iter().all(|r| r.len() == wide)).then_some(rows)
}
fn show(g: &Grid) -> String {
    let cells: Vec<Vec<String>> = g.iter().map(|r| r.iter().map(|c| c.show()).collect()).collect();
    let wide: Vec<usize> = (0..cells[0].len()).map(|c| cells.iter().map(|r| r[c].len()).max().unwrap_or(0)).collect();
    cells.iter().map(|r| r.iter().zip(&wide).map(|(c, w)| format!("{c:>w$}")).collect::<Vec<_>>().join("  ")).collect::<Vec<_>>().join("\n")
}
fn product(a: &Grid, b: &Grid) -> Option<Grid> {
    if a[0].len() != b.len() {
        return None;
    }
    a.iter().map(|r| (0..b[0].len()).map(|c| r.iter().zip(b).try_fold(Part(0, 1), |sum, (x, y)| sum.plus(x.times(y[c])?))).collect()).collect()
}
/// Gauss: the rows without anything below the diagonal, the determinant and the rank.
fn solve(mut g: Grid) -> Option<(Grid, Part, usize)> {
    let (rows, columns) = (g.len(), g[0].len());
    let (mut det, mut rank) = (Part(1, 1), 0);
    for c in 0..columns {
        let Some(at) = (rank..rows).find(|r| g[*r][c].0 != 0) else {
            det = Part(0, 1);
            continue;
        };
        if at != rank {
            g.swap(at, rank);
            det = det.minus();
        }
        let first = g[rank][c];
        det = det.times(first)?;
        for x in &mut g[rank] {
            *x = x.over(first)?;
        }
        for r in (0..rows).filter(|r| *r != rank) {
            let k = g[r][c].minus();
            for i in 0..columns {
                g[r][i] = g[r][i].plus(g[rank][i].times(k)?)?;
            }
        }
        rank += 1;
        if rank == rows {
            break;
        }
    }
    Some((g, det, rank))
}

/// Matrices with exact fractions: operation, first and second one.
pub fn matrix(v: &[&str], en: bool) -> Option<String> {
    let at = |i: usize| v.get(i).copied().unwrap_or_default().trim();
    let a = read(at(1))?;
    let square = a.len() == a[0].len();
    let second = || read(at(2));
    let one = |n: usize| -> Grid { (0..n).map(|r| (0..n).map(|c| Part(i128::from(r == c), 1)).collect()).collect() };
    let each = |f: fn(Part, Part) -> Option<Part>| {
        let b = second().filter(|b| b.len() == a.len() && b[0].len() == a[0].len())?;
        a.iter().zip(&b).map(|(x, y)| x.iter().zip(y).map(|(x, y)| f(*x, *y)).collect()).collect::<Option<Grid>>()
    };
    Some(match at(0) {
        "add" => show(&each(Part::plus)?),
        "sub" => show(&each(|x, y| x.plus(y.minus()))?),
        "mul" => show(&product(&a, &second()?)?),
        "turn" => show(&(0..a[0].len()).map(|c| a.iter().map(|r| r[c]).collect()).collect()),
        "power" if square => {
            let n: u32 = at(2).parse().ok().filter(|n| *n <= 64)?;
            show(&(0..n).try_fold(one(a.len()), |g, _| product(&g, &a))?)
        }
        "solve" => {
            let (_, det, rank) = solve(a.clone())?;
            let mut out = vec![format!("{}  {rank}", tr(en, "Hodnost", "Rank"))];
            if square {
                out.push(format!("{}  {}", tr(en, "Determinant", "Determinant"), det.show()));
                let trace = a.iter().enumerate().try_fold(Part(0, 1), |s, (i, r)| s.plus(r[i]))?;
                out.push(format!("{}  {}", tr(en, "Stopa", "Trace"), trace.show()));
                if det.0 == 0 {
                    out.push(tr(en, "Inverzní matice neexistuje.", "There is no inverse matrix.").into());
                } else {
                    let n = a.len();
                    let wide: Grid = a.iter().zip(one(n)).map(|(r, i)| r.iter().copied().chain(i).collect()).collect();
                    let (g, ..) = solve(wide)?;
                    out.push(format!("{}\n{}", tr(en, "Inverzní matice", "Inverse matrix"), show(&g.iter().map(|r| r[n..].to_vec()).collect())));
                }
            }
            out.join("\n")
        }
        "eigen" if square => eigen(&a, en)?,
        _ => return None,
    })
}

fn at_point(poly: &[Part], x: Part) -> Option<Part> {
    poly.iter().try_fold(Part(0, 1), |sum, c| sum.times(x)?.plus(*c))
}
/// The nearest fraction with a small bottom.
fn nearest(x: f64) -> Option<Part> {
    let (mut h, mut k, mut rest) = ([1_i128, 0], [0_i128, 1], x);
    for _ in 0..24 {
        let whole = rest.floor();
        if whole.abs() > 1e12 {
            break;
        }
        h = [(whole as i128).checked_mul(h[0])?.checked_add(h[1])?, h[0]];
        k = [(whole as i128).checked_mul(k[0])?.checked_add(k[1])?, k[0]];
        if (h[0] as f64 / k[0] as f64 - x).abs() < 1e-10 * x.abs().max(1.) || k[0] > 100_000_000 {
            break;
        }
        rest = 1. / (rest - whole);
    }
    Part::new(h[0], k[0])
}
/// All roots at once by Durand and Kerner: real and imaginary parts.
fn roots(poly: &[f64]) -> Vec<(f64, f64)> {
    let n = poly.len() - 1;
    let size = 1. + poly[1..].iter().fold(0_f64, |m, c| m.max(c.abs()));
    let times = |a: (f64, f64), b: (f64, f64)| (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0);
    let mut z: Vec<(f64, f64)> = (0..n).map(|i| { let a = 0.4 + std::f64::consts::TAU * i as f64 / n as f64; (size.min(1e3) * 0.7 * a.cos(), size.min(1e3) * 0.7 * a.sin()) }).collect();
    for _ in 0..2000 {
        let mut moved = 0_f64;
        for i in 0..n {
            let top = poly.iter().fold((0., 0.), |s, c| { let t = times(s, z[i]); (t.0 + c, t.1) });
            let low = (0..n).filter(|j| *j != i).fold((1., 0.), |p, j| times(p, (z[i].0 - z[j].0, z[i].1 - z[j].1)));
            let m = low.0 * low.0 + low.1 * low.1;
            if m == 0. {
                continue;
            }
            let step = ((top.0 * low.0 + top.1 * low.1) / m, (top.1 * low.0 - top.0 * low.1) / m);
            z[i] = (z[i].0 - step.0, z[i].1 - step.1);
            moved = moved.max(step.0.abs() + step.1.abs());
        }
        if moved < 1e-14 * size {
            break;
        }
    }
    z
}
fn eigen(a: &Grid, en: bool) -> Option<String> {
    let n = a.len();
    // Faddeev and LeVerrier: exact coefficients of the characteristic polynomial.
    let mut poly = vec![Part(1, 1)];
    let mut m: Grid = vec![vec![Part(0, 1); n]; n];
    for k in 1..=n {
        for (i, row) in m.iter_mut().enumerate() {
            row[i] = row[i].plus(poly[k - 1])?;
        }
        m = product(a, &m)?;
        let trace = (0..n).try_fold(Part(0, 1), |s, i| s.plus(m[i][i]))?;
        poly.push(trace.over(Part(-(k as i128), 1))?);
    }
    let show_x = |x: f64| fmt(format!("{x:.11e}").parse().unwrap_or(x), en).unwrap_or_default();
    let mut out = Vec::new();
    let written: Vec<String> = poly.iter().enumerate().filter(|(i, c)| c.0 != 0 || *i == 0).map(|(i, c)| {
        let power = match n - i { 0 => String::new(), 1 => "λ".into(), p => format!("λ^{p}") };
        let size = Part(c.0.abs(), c.1).show();
        let size = if size == "1" && !power.is_empty() { String::new() } else { size };
        format!("{}{size}{power}", if i == 0 { "" } else if c.0 < 0 { " - " } else { " + " })
    }).collect();
    out.push(format!("{}  {}", tr(en, "Charakteristický polynom", "Characteristic polynomial"), written.concat()));
    // Fractions are found exactly and divided out, the rest stays rounded.
    let mut left = poly;
    let mut exact: Vec<(Part, usize)> = Vec::new();
    'more: while left.len() > 1 {
        let numbers: Vec<f64> = left.iter().map(|c| c.0 as f64 / c.1 as f64).collect();
        let found = if left.len() == 2 { vec![(-numbers[1], 0.)] } else { roots(&numbers) };
        for (re, im) in found {
            // Repeated roots are found less exactly, so nearby whole numbers are tried too.
            if im.abs() > 1e-3 * re.abs().max(1.) {
                continue;
            }
            for x in [nearest(re), Some(Part(re.round() as i128, 1)), nearest((re * 5040.).round() / 5040.)].into_iter().flatten() {
                if at_point(&left, x).is_some_and(|v| v.0 == 0) {
                    let mut next = Vec::new();
                    let mut carry = Part(0, 1);
                    for c in &left[..left.len() - 1] {
                        carry = carry.times(x)?.plus(*c)?;
                        next.push(carry);
                    }
                    left = next;
                    match exact.iter_mut().find(|e| e.0 == x) {
                        Some(e) => e.1 += 1,
                        None => exact.push((x, 1)),
                    }
                    continue 'more;
                }
            }
        }
        break;
    }
    exact.sort_by(|a, b| (b.0.0 as f64 / b.0.1 as f64).total_cmp(&(a.0.0 as f64 / a.0.1 as f64)));
    let vector = tr(en, "vektory", "vectors");
    for (x, times) in exact {
        let shifted: Grid = a.iter().enumerate().map(|(i, r)| r.iter().enumerate().map(|(j, c)| if i == j { c.plus(x.minus()) } else { Some(*c) }).collect()).collect::<Option<_>>()?;
        let (g, ..) = solve(shifted)?;
        let lead: Vec<Option<usize>> = g.iter().map(|r| r.iter().position(|c| c.0 != 0)).collect();
        let free: Vec<usize> = (0..n).filter(|c| !lead.contains(&Some(*c))).collect();
        let list: Vec<String> = free.iter().map(|f| {
            let mut v = vec![Part(0, 1); n];
            v[*f] = Part(1, 1);
            for (r, l) in lead.iter().enumerate() {
                if let Some(l) = l { v[*l] = g[r][*f].minus(); }
            }
            format!("({})", v.iter().map(|c| c.show()).collect::<Vec<_>>().join("; "))
        }).collect();
        out.push(format!("λ = {}{}  {vector} {}", x.show(), if times > 1 { format!("  {times}×") } else { String::new() }, list.join(", ")));
    }
    if left.len() > 1 {
        let numbers: Vec<f64> = left.iter().map(|c| c.0 as f64 / c.1 as f64).collect();
        let mut rest = roots(&numbers);
        rest.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.total_cmp(&a.1)));
        for (re, im) in rest {
            let re = if re.abs() < 1e-11 { 0. } else { re };
            if im.abs() > 1e-9 * re.abs().max(1.) {
                out.push(format!("λ = {} {} {}i", show_x(re), if im < 0. { "-" } else { "+" }, show_x(im.abs())));
                continue;
            }
            // The vector by inverse iteration: solving a nearly singular system twice.
            let m: Vec<Vec<f64>> = a.iter().enumerate().map(|(i, r)| r.iter().enumerate().map(|(j, c)| c.0 as f64 / c.1 as f64 - if i == j { re + 1e-9 * re.abs().max(1.) } else { 0. }).collect()).collect();
            let mut v = vec![1.; n];
            for _ in 0..4 {
                v = linear(&m, &v)?;
                let big = v.iter().copied().fold(0_f64, |b, x| if x.abs() > b.abs() { x } else { b });
                v.iter_mut().for_each(|x| *x /= big);
            }
            let v: Vec<String> = v.iter().map(|x| fmt((x * 1e6).round() / 1e6, en).unwrap_or_default()).collect();
            out.push(format!("λ = {}  {vector} ({})", show_x(re), v.join("; ")));
        }
    }
    Some(out.join("\n"))
}
/// Solves `m · x = b` by Gauss with the largest pivot.
fn linear(m: &[Vec<f64>], b: &[f64]) -> Option<Vec<f64>> {
    let n = b.len();
    let mut g: Vec<Vec<f64>> = m.iter().zip(b).map(|(r, b)| r.iter().copied().chain([*b]).collect()).collect();
    for c in 0..n {
        let at = (c..n).max_by(|a, b| g[*a][c].abs().total_cmp(&g[*b][c].abs()))?;
        g.swap(c, at);
        if g[c][c].abs() < 1e-300 {
            g[c][c] = 1e-300;
        }
        for r in (0..n).filter(|r| *r != c) {
            let k = g[r][c] / g[c][c];
            for i in c..=n {
                g[r][i] -= k * g[c][i];
            }
        }
    }
    let x: Vec<f64> = (0..n).map(|i| g[i][n] / g[i][i]).collect();
    x.iter().all(|x| x.is_finite()).then_some(x)
}

/// Sides and angles in degrees of every triangle that fits the known values.
pub fn triangles(v: &[&str]) -> Option<Vec<([f64; 3], [f64; 3])>> {
    let mut known = [None; 6];
    for (i, k) in known.iter_mut().enumerate() {
        let s = v.get(i).copied().unwrap_or_default().trim();
        if !s.is_empty() {
            *k = Some(number(s).filter(|x| *x > 0. && if i < 3 { *x < 1e9 } else { *x < 180. })?);
        }
    }
    let sides = [known[0], known[1], known[2]];
    let angles = [known[3], known[4], known[5]].map(|a| a.map(f64::to_radians));
    let (ns, na) = (sides.iter().flatten().count(), angles.iter().flatten().count());
    if ns == 0 || ns + na != 3 {
        return None;
    }
    let turn = std::f64::consts::PI;
    let angle = |a: f64, b: f64, c: f64| ((b * b + c * c - a * a) / (2. * b * c)).clamp(-1., 1.).acos();
    let finish = |s: [f64; 3]| {
        let [a, b, c] = s;
        (a + b > c && a + c > b && b + c > a).then(|| (s, [angle(a, b, c), angle(b, a, c), angle(c, a, b)].map(f64::to_degrees)))
    };
    let mut out = Vec::new();
    if ns == 3 {
        out.extend(finish([sides[0]?, sides[1]?, sides[2]?]));
    } else if na == 2 {
        let missing = turn - angles.iter().flatten().sum::<f64>();
        if missing <= 1e-9 {
            return None;
        }
        let all = angles.map(|a| a.unwrap_or(missing));
        let i = sides.iter().position(Option::is_some)?;
        let k = sides[i]? / all[i].sin();
        out.extend(finish(all.map(|a| a.sin() * k)));
    } else {
        let i = angles.iter().position(Option::is_some)?;
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        let t = angles[i]?;
        if let (Some(b), Some(c)) = (sides[j], sides[k]) {
            let mut s = [0.; 3];
            (s[i], s[j], s[k]) = ((b * b + c * c - 2. * b * c * t.cos()).sqrt(), b, c);
            out.extend(finish(s));
        } else {
            // Two sides and an angle that is not between them can fit twice.
            let (own, other) = (sides[i]?, if sides[j].is_some() { j } else { k });
            let b = sides[other]?;
            let last = 3 - i - other;
            let sin = b * t.sin() / own;
            if sin > 1. + 1e-12 {
                return None;
            }
            let first = sin.min(1.).asin();
            for beta in [first, turn - first] {
                let rest = turn - t - beta;
                if rest > 1e-9 && out.iter().all(|(_, o): &([f64; 3], [f64; 3])| (o[other] - beta.to_degrees()).abs() > 1e-6) {
                    let mut s = [0.; 3];
                    (s[i], s[other], s[last]) = (own, b, own * rest.sin() / t.sin());
                    out.extend(finish(s));
                }
            }
        }
    }
    (!out.is_empty()).then_some(out)
}
pub fn triangle(v: &[&str], en: bool) -> Option<String> {
    let f = |x: f64| fmt((x * 1e6).round() / 1e6, en);
    let all = triangles(v)?;
    let one = |(s, t): &([f64; 3], [f64; 3])| {
        let around: f64 = s.iter().sum();
        let half = around / 2.;
        let area = (half * (half - s[0]) * (half - s[1]) * (half - s[2])).max(0.).sqrt();
        Some(format!(
            "a, b, c  {}; {}; {}\nα, β, γ  {}°; {}°; {}°\n{}  {}\n{}  {}\n{}  {}; {}; {}",
            f(s[0])?, f(s[1])?, f(s[2])?, f(t[0])?, f(t[1])?, f(t[2])?,
            tr(en, "Obsah", "Area"), f(area)?, tr(en, "Obvod", "Perimeter"), f(around)?,
            tr(en, "Výšky", "Heights"), f(2. * area / s[0])?, f(2. * area / s[1])?, f(2. * area / s[2])?
        ))
    };
    let made: Vec<String> = all.iter().map(one).collect::<Option<_>>()?;
    Some(if made.len() > 1 { format!("{}\n\n{}", tr(en, "Zadání splňují dva trojúhelníky.", "Two triangles fit the values."), made.join("\n\n")) } else { made.join("") })
}

/// Weight, height, age, sex, activity and goal.
pub fn energy(v: &[&str], en: bool) -> Option<String> {
    let at = |i: usize| v.get(i).copied().unwrap_or_default().trim();
    let (w, h, age) = (number(at(0))?, number(at(1))?, number(at(2))?);
    if !(20. ..=500.).contains(&w) || !(80. ..=260.).contains(&h) || !(18. ..=120.).contains(&age) {
        return None;
    }
    let rest = 10. * w + 6.25 * h - 5. * age + match at(3) { "M" => 5., "F" => -161., _ => return None };
    let day = rest * number(at(4)).filter(|a| (1. ..=2.5).contains(a))?;
    let goal = day + number(at(5)).filter(|g| (-1000. ..=1000.).contains(g))?;
    if rest <= 0. {
        return None;
    }
    let kcal = |x: f64| Some(format!("{} kcal", fmt(x.round(), en)?));
    let mut out = vec![
        format!("{}  {}", tr(en, "V klidu", "At rest"), kcal(rest)?),
        format!("{}  {}", tr(en, "Při tvém pohybu", "With your activity"), kcal(day)?),
    ];
    if goal != day {
        out.push(format!("{}  {}", tr(en, "Pro tvůj cíl", "For your goal"), kcal(goal)?));
        if goal < rest {
            out.push(tr(en, "To je méně, než tělo spálí v klidu. Poraď se s lékařem.", "This is less than the body burns at rest. Ask a doctor.").into());
        }
    }
    Some(out.join("\n"))
}

/// Cost, value at the end, years and the way of counting. A table year by year.
pub fn write_off(v: &[&str], en: bool) -> Option<String> {
    let at = |i: usize| v.get(i).copied().unwrap_or_default().trim();
    let (cost, end) = (number(at(0)).filter(|x| *x > 0. && *x < 1e13)?, number(at(1)).filter(|x| *x >= 0.)?);
    let years = number(at(2)).filter(|y| (1. ..=60.).contains(y) && y.fract() == 0.)? as usize;
    if end >= cost {
        return None;
    }
    let money = |x: f64| { let s = format!("{x:.2}"); if en { s } else { s.replace('.', ",") } };
    let mut out = vec![tr(en, "Rok;Odpis;Oprávky celkem;Zůstatková cena", "Year;Depreciation;Total;Book value").to_owned()];
    let mut value = cost;
    for year in 1..=years {
        let left = (years - year + 1) as f64;
        let part = match at(3) {
            "even" => (cost - end) / years as f64,
            // Twice the even rate from what is left, then evenly to the end value.
            "fast" => (value * 2. / years as f64).max((value - end) / left).min(value - end),
            "digits" => (cost - end) * left / (years * (years + 1) / 2) as f64,
            _ => return None,
        };
        value = if year == years { end } else { value - part };
        out.push(format!("{year};{};{};{}", money(part), money(cost - value), money(value)));
    }
    Some(out.join("\n"))
}
