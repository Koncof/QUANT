use super::{Action::*, *};
pub fn values(a: Action, s: &str, en: bool) -> Option<Vec<(String, f64)>> {
    if a == Histogram {
        let v = numbers(s)?;
        let lo = v.iter().copied().reduce(f64::min)?;
        let hi = v.iter().copied().reduce(f64::max)?;
        if lo == hi {
            return Some(vec![(fmt(lo, en)?, v.len() as f64)]);
        }
        let n = (v.len() as f64).sqrt().ceil().min(12.) as usize;
        let width = (hi - lo) / n as f64;
        if width == 0. {
            return None;
        }
        let mut bins = vec![0.; n];
        for x in v {
            bins[(((x - lo) / width) as usize).min(n - 1)] += 1.
        }
        return bins
            .into_iter()
            .enumerate()
            .map(|(i, k)| {
                Some((
                    format!(
                        "{}–{}",
                        fmt(lo + width * i as f64, en)?,
                        fmt(lo + width * (i + 1) as f64, en)?
                    ),
                    k,
                ))
            })
            .collect();
    }
    let table = tables::read(s)?;
    if table.head.len() != 2 || table.rows.is_empty() || table.rows.len() > 16 {
        return None;
    }
    let mut rows = vec![];
    for row in table.rows {
        let y = number(&row[1])?;
        if y.abs() > 1e10 || a == Pie && y < 0. || row[0].is_empty() {
            return None;
        }
        if a == Scatter {
            number(&row[0])?;
        }
        rows.push((row[0].clone(), y))
    }
    if a == Bars {
        rows.sort_by(|x, y| {
            crate::data_edit::table::compare(
                &crate::data_edit::table::key(&x.0),
                &crate::data_edit::table::key(&y.0),
                false,
            )
        })
    }
    if a == Pie && rows.iter().all(|r| r.1 == 0.) {
        return None;
    }
    Some(rows)
}
pub fn solve(a: Action, s: &str, en: bool, _: &AtomicBool) -> Option<String> {
    let rows = values(a, s, en)?;
    let total = rows.iter().map(|r| r.1).sum::<f64>();
    rows.into_iter()
        .map(|(k, y)| {
            Some(if a == Pie {
                format!("{k}  {}  {}%", fmt(y, en)?, fmt(y / total * 100., en)?)
            } else {
                format!("{k}  {}", fmt(y, en)?)
            })
        })
        .collect::<Option<Vec<_>>>()
        .map(|v| v.join("\n"))
}
