use super::{Action::*, *};
use chrono::{Datelike, Days, NaiveDate as Date};
use std::sync::atomic::Ordering;

pub(crate) fn holiday(date: Date) -> bool {
    if matches!(
        (date.month(), date.day()),
        (1, 1) | (5, 1 | 8) | (7, 5 | 6) | (9, 28) | (10, 28) | (11, 17) | (12, 24..=26)
    ) {
        return true;
    }
    let y = date.year();
    // Gregorian computus.
    let (a, b, c) = (y % 19, y / 100, y % 100);
    let g = (b - (b + 8) / 25 + 1) / 3;
    let h = (19 * a + b - b / 4 - g + 15) % 30;
    let l = (32 + 2 * (b % 4) + 2 * (c / 4) - h - c % 4) % 7;
    let n = h + l - 7 * ((a + 11 * h + 22 * l) / 451) + 114;
    let Some(easter) = Date::from_ymd_opt(y, (n / 31) as u32, (n % 31 + 1) as u32) else {
        return false;
    };
    let delta = (date - easter).num_days();
    delta == 1 || (delta == -2 && y >= 2016)
}
fn minutes(s: &str) -> Option<u64> {
    let (h, m) = s.split_once(':')?;
    let (h, m) = (h.parse::<u64>().ok()?, m.parse::<u64>().ok()?);
    if h > 1_000_000 || m >= 60 {
        return None;
    }
    Some(h * 60 + m)
}
fn time(n: u64) -> String {
    format!("{}:{:02}", n / 60, n % 60)
}
fn date(s: &str) -> Option<Date> {
    let d = s
        .parse::<Date>()
        .ok()
        .or_else(|| Date::parse_from_str(s, "%d.%m.%Y").ok())?;
    (1..=9999).contains(&d.year()).then_some(d)
}
pub fn solve(a: Action, s: &str, en: bool, cancel: &AtomicBool) -> Option<String> {
    let parts: Vec<_> = s.split(';').map(str::trim).collect();
    if a == SumTime {
        return Some(time(
            parts.iter().try_fold(0u64, |sum, p| sum.checked_add(minutes(p)?))?,
        ));
    }
    if a == Shift {
        let &[x, y, b] = parts.as_slice() else { return None };
        let (x, y) = (minutes(x)?, minutes(y)?);
        if x >= 1440 || y >= 1440 {
            return None;
        }
        return Some(time(((y + 1440 - x) % 1440).checked_sub(b.parse().ok()?)?));
    }
    let mut start = date(parts.first()?)?;
    if parts.len() == 1 {
        let i = start.weekday().num_days_from_monday() as usize;
        return match a {
            Week => Some(start.format("%G-W%V").to_string()),
            Day => Some(
                tr(
                    en,
                    ["pondělí", "úterý", "středa", "čtvrtek", "pátek", "sobota", "neděle"][i],
                    [
                        "Monday",
                        "Tuesday",
                        "Wednesday",
                        "Thursday",
                        "Friday",
                        "Saturday",
                        "Sunday",
                    ][i],
                )
                .into(),
            ),
            _ => None,
        };
    }
    let &[_, second] = parts.as_slice() else { return None };
    if a == Add {
        let n = second.parse::<i32>().ok()?;
        let d = Days::new(n.unsigned_abs() as u64);
        let x = if n < 0 {
            start.checked_sub_days(d)?
        } else {
            start.checked_add_days(d)?
        };
        if !(1..=9999).contains(&x.year()) {
            return None;
        }
        let day = solve(Day, &x.to_string(), en, cancel)?;
        return Some(format!("{}, {day}", crate::form::written(x, en)));
    }
    let end = date(second)?;
    match a {
        Diff => Some((end - start).num_days().to_string()),
        Age if end >= start => Some(
            (end.year() - start.year() - i32::from((end.month(), end.day()) < (start.month(), start.day())))
                .to_string(),
        ),
        Work if start.year() >= 2001 && end >= start => {
            let mut days = 0;
            while start <= end {
                if cancel.load(Ordering::Relaxed) {
                    return None;
                }
                if start.weekday().number_from_monday() <= 5 && !holiday(start) {
                    days += 1
                }
                start = start.succ_opt()?;
            }
            Some(days.to_string())
        }
        _ => None,
    }
}
