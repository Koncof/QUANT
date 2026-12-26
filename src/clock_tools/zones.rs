use super::{Action::*, *};
use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, TimeZone, Timelike, Utc};
use chrono_tz::Tz;

fn time(s: &str) -> Option<NaiveDateTime> {
    let t = NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").ok()?;
    (1..=9999).contains(&t.year()).then_some(t)
}
fn local(s: &str, zone: &str) -> Option<DateTime<Utc>> {
    Some(
        zone.parse::<Tz>()
            .ok()?
            .from_local_datetime(&time(s)?)
            .single()?
            .to_utc(),
    )
}
fn utc(s: &str) -> Option<DateTime<Utc>> {
    if s == "now" {
        Some(Utc::now())
    } else {
        Some(time(s)?.and_utc())
    }
}
pub fn duration(seconds: i64) -> String {
    let t = seconds.max(0);
    format!("{:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
}
fn calendar(s: &str, en: bool) -> Option<String> {
    use crate::calculate::dates::holiday;
    let mut date = format!("{s}-01").parse::<NaiveDate>().ok()?;
    if !(2001..=9999).contains(&date.year()) {
        return None;
    }
    let month = date.month();
    let mut out = format!("{} {s}\n", tr(en, "Kalendář", "Calendar"));
    while date.month() == month {
        let i = date.weekday().num_days_from_monday() as usize;
        let day = tr(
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
        );
        let note = if holiday(date) {
            tr(en, "  •  svátek", "  •  Czech holiday")
        } else {
            ""
        };
        out += &format!("{}  {day}{note}\n", date.format("%d.%m."));
        date = date.succ_opt()?;
    }
    Some(out)
}
pub fn config(s: &str) -> Option<[u64; 3]> {
    let mut p = s
        .split(';')
        .map(|x| x.trim().parse::<u64>().ok().filter(|v| (1..=180).contains(v)));
    let arr = [p.next()??, p.next()??, p.next()??];
    p.next().is_none().then_some(arr)
}
fn fold(line: &str) -> String {
    let mut out = String::new();
    let mut n = 0;
    for c in line.chars() {
        if n + c.len_utf8() > 75 {
            out += "\r\n ";
            n = 1
        }
        out.push(c);
        n += c.len_utf8();
    }
    out
}
pub fn solve(a: Action, s: &str, en: bool, _: &AtomicBool) -> Option<String> {
    let p: Vec<_> = s.split(';').map(str::trim).collect();
    if p.len() > 17 {
        return None;
    }
    match (a, p.as_slice()) {
        (Calendar, _) => calendar(s, en),
        (Pomodoro, _) => {
            let [work, short, long] = config(s)?;
            Some(format!("{work}:00 / {short}:00 / {long}:00"))
        }
        (Countdown, &[end, start]) => {
            let left = (utc(end)? - utc(start)?).num_seconds().max(0);
            let days = left / 86400;
            let word = if en { if days == 1 { "day" } else { "days" } } else { match days { 1 => "den", 2..=4 => "dny", _ => "dní" } };
            Some(if days > 0 { format!("{days} {word} {}", duration(left % 86400)) } else { duration(left) })
        }
        (World, [start, zones @ ..]) => {
            let stamp = utc(start)?;
            zones
                .iter()
                .map(|z| {
                    Some(format!(
                        "{z}   {}",
                        stamp.with_timezone(&z.parse::<Tz>().ok()?).format("%Y-%m-%d %H:%M %:z")
                    ))
                })
                .collect::<Option<Vec<_>>>()
                .map(|v| v.join("\n"))
        }
        (Convert, &[when, from, to]) => Some(
            local(when, from)?
                .with_timezone(&to.parse::<Tz>().ok()?)
                .format("%Y-%m-%d %H:%M %:z")
                .to_string(),
        ),
        (Meeting, [d, zones @ ..]) if zones.len() >= 2 => {
            let date = d.parse::<NaiveDate>().ok()?;
            let zones = zones.iter().map(|v| v.parse::<Tz>().ok()).collect::<Option<Vec<_>>>()?;
            let mut rows = vec![];
            for i in 0..48 {
                let t = date.and_hms_opt(i / 2, 30 * (i % 2), 0)?.and_utc();
                let times: Vec<_> = zones.iter().map(|z| t.with_timezone(z)).collect();
                if times.iter().all(|x| {
                    x.weekday().number_from_monday() <= 5
                        && (9..17).contains(&x.hour())
                        && (x.hour() < 16 || x.minute() <= 30)
                }) {
                    rows.push(format!(
                        "{} UTC  {}",
                        t.format("%H:%M"),
                        times
                            .iter()
                            .map(|v| format!("{} {}", v.timezone(), v.format("%H:%M")))
                            .collect::<Vec<_>>()
                            .join("   ")
                    ));
                }
            }
            Some(if rows.is_empty() {
                tr(en, "Bez společného termínu", "No common slot").into()
            } else {
                rows.join("\n")
            })
        }
        (Ics, &[title, start, zone, mins]) if !title.is_empty() && !title.contains(['\n', '\r']) => {
            let t = local(start, zone)?;
            let n = mins.parse::<i64>().ok()?;
            if !(1..=525600).contains(&n) {
                return None;
            }
            let end = t.checked_add_signed(Duration::minutes(n))?;
            let pattern = "%Y%m%dT%H%M%SZ";
            let title = fold(&format!("SUMMARY:{}", title.replace('\\', "\\\\").replace(',', "\\,")));
            Some(format!(
                "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//QUANT//Calendar//EN\r\nBEGIN:VEVENT\r\nUID:{}@quant.local\r\nDTSTAMP:{}\r\nDTSTART:{}\r\nDTEND:{}\r\n{title}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
                uuid::Uuid::new_v4(),
                Utc::now().format(pattern),
                t.format(pattern),
                end.format(pattern)
            ))
        }
        _ => None,
    }
}
