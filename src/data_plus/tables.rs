use super::{Action::*, *};
use crate::data_edit::table::{self, Table};
use rand::seq::SliceRandom;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::Ordering;

pub(crate) fn read(s: &str) -> Option<Table> {
    let (rows, error) = table::read(s, table::separator(s).unwrap_or(';'));
    let w = rows.first()?.len();
    if error.is_some() || w == 0 || w > 256 || rows.len() > 20001 || rows.iter().any(|r| r.len() != w) {
        return None;
    }
    Some(Table::new(rows, true))
}
fn index(t: &Table, key: &str) -> Option<usize> {
    t.head.iter().position(|k| k == key)
}
fn sort(rows: &mut [Vec<String>]) {
    rows.sort_by(|x, y| table::compare(&table::key(&x[0]), &table::key(&y[0]), false));
}
fn two(a: Action, head: &str, body: &str, en: bool, cancel: &AtomicBool) -> Option<Table> {
    let (mode, key) = if a == Diff {
        ("diff", head)
    } else {
        head.split_once(';')?
    };
    const LINE: &str = "\n---\n";
    // The same line inside a quoted cell does not divide the tables.
    let at = body.match_indices(LINE).map(|m| m.0).find(|at| body[..*at].matches('"').count() % 2 == 0)?;
    let (left, right) = (&body[..at], &body[at + LINE.len()..]);
    let (l, r) = (read(left)?, read(right)?);
    let mode = mode.trim();
    if !matches!(mode, "inner" | "left" | "right" | "full" | "diff") {
        return None;
    }
    let (i, j) = (index(&l, key.trim())?, index(&r, key.trim())?);
    let mut by_key: HashMap<&str, Vec<usize>> = HashMap::new();
    for (n, row) in r.rows.iter().enumerate() {
        by_key.entry(&row[j]).or_default().push(n)
    }
    let mut used = vec![false; r.rows.len()];
    let mut result = Table::default();
    let extra = |row: &Vec<String>| {
        row.iter()
            .enumerate()
            .filter(|(k, _)| *k != j)
            .map(|(_, x)| x.clone())
            .collect::<Vec<_>>()
    };
    result.head = l.head.clone();
    if a == Diff {
        if l.head != r.head {
            return None;
        }
        result.head.insert(0, tr(en, "Změna", "Change").into());
    } else {
        result.head.extend(extra(&r.head))
    }
    let mut size = 0usize;
    let mut add = |row: Vec<String>| {
        size += row.iter().map(|x| x.len() + 1).sum::<usize>();
        if size > 800000 || cancel.load(Ordering::Relaxed) {
            return None;
        }
        result.rows.push(row);
        Some(())
    };
    for row in &l.rows {
        if let Some(matches) = by_key.get(row[i].as_str()) {
            for &n in matches {
                if a == Diff && (matches.len() != 1 || used[n]) {
                    return None;
                }
                used[n] = true;
                let other = &r.rows[n];
                if a == Diff {
                    if row != other {
                        let mut d = other.clone();
                        d.insert(0, tr(en, "změněno", "changed").into());
                        add(d)?
                    }
                } else {
                    let mut d = row.clone();
                    d.extend(extra(other));
                    add(d)?
                }
            }
        } else if matches!(mode, "full" | "left" | "diff") {
            let mut d = row.clone();
            if a == Diff {
                d.insert(0, "-".into())
            } else {
                d.resize(l.head.len() + r.head.len() - 1, String::new())
            }
            add(d)?
        }
    }
    if matches!(mode, "full" | "right" | "diff") {
        for (_, row) in r.rows.iter().enumerate().filter(|(n, _)| !used[*n]) {
            let d = if a == Diff {
                let mut x = row.clone();
                x.insert(0, "+".into());
                x
            } else {
                let mut x = vec![String::new(); l.head.len()];
                x[i] = row[j].clone();
                x.extend(extra(row));
                x
            };

            add(d)?
        }
    }
    Some(result)
}
pub fn solve(a: Action, s: &str, en: bool, cancel: &AtomicBool) -> Option<String> {
    let s = s.replace("\r\n", "\n");
    let (cmd, data) = s.split_once('\n')?;
    if matches!(a, Diff | Join) {
        return Some(two(a, cmd, data, en, cancel)?.csv(';', true));
    }
    let mut t = read(data)?;
    if t.rows.is_empty() {
        return None;
    }
    match a {
        Sample | Split => {
            let count = cmd.parse::<usize>().ok()?;
            if count == 0 {
                return None;
            }
            if a == Sample {
                if count > t.rows.len() {
                    return None;
                }
                t.rows.shuffle(&mut rand::thread_rng());
                t.rows.truncate(count);
            } else {
                let parts = t.rows.len().div_ceil(count);
                if parts > 200
                    || parts * t.head.iter().map(String::len).sum::<usize>() > 500000
                    || data.contains("\n---\n")
                {
                    return None;
                }
                return Some(
                    t.rows
                        .chunks(count)
                        .map(|rows| {
                            Table {
                                head: t.head.clone(),
                                rows: rows.to_vec(),
                            }
                            .csv(';', true)
                        })
                        .collect::<Vec<_>>()
                        .join("\n---\n"),
                );
            }
        }
        Freq => {
            let k = index(&t, cmd)?;
            let mut counts = BTreeMap::new();
            for row in t.rows {
                *counts.entry(row[k].clone()).or_insert(0usize) += 1;
            }
            t.head = vec![cmd.into(), tr(en, "Počet", "Count").into()];
            t.rows = counts.into_iter().map(|(key, n)| vec![key, n.to_string()]).collect();
            sort(&mut t.rows);
        }
        Pivot => {
            if !(2..=3).contains(&t.head.len()) {
                return None;
            }
            let mut groups: BTreeMap<String, BTreeMap<String, Vec<f64>>> = BTreeMap::new();
            let mut columns = std::collections::BTreeSet::new();
            for row in t.rows {
                let col = if row.len() == 3 { row[1].clone() } else { cmd.into() };
                columns.insert(col.clone());
                let x = if cmd == "count" { 1. } else { number(row.last()?)? };
                groups
                    .entry(row[0].clone())
                    .or_default()
                    .entry(col)
                    .or_default()
                    .push(x);
            }
            if groups.len() * columns.len() > 30000 {
                return None;
            }
            t.head.truncate(1);
            t.head.extend(columns.iter().cloned());
            t.rows = vec![];
            for (key, values) in groups {
                let mut row = vec![key];
                for c in &columns {
                    let Some(v) = values.get(c) else {
                        row.push(String::new());
                        continue;
                    };
                    let n = match cmd {
                        "sum" | "count" => v.iter().sum(),
                        "avg" => v.iter().sum::<f64>() / v.len() as f64,
                        "min" => v.iter().copied().reduce(f64::min)?,
                        "max" => v.iter().copied().reduce(f64::max)?,
                        _ => return None,
                    };
                    row.push(fmt(n, en)?)
                }
                t.rows.push(row);
            }
            sort(&mut t.rows);
        }
        _ => return None,
    }
    Some(t.csv(';', true))
}
