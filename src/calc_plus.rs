//! More calculations: large numbers, school, work, money and prints.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::calculate::common::*;
use crate::form::{day, unpack, written};
use chrono::{Datelike, Duration, NaiveDate};
use rand::Rng;
use std::sync::atomic::AtomicBool;

mod big;
mod items;
mod panel;
#[cfg(test)]
mod tests;
pub use items::ITEMS;
pub use panel::Panel;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    Big,
    Round,
    Figures,
    Science,
    Chance,
    Journey,
    Formats,
    Relative,
    Weeks,
    Birth,
    Fat,
    Exam,
    Grades,
    Hours,
    Screen,
    Print,
    Inflation,
    Payback,
    Double,
    Order,
    Commission,
    Conversion,
    Subscription,
    Currency,
    Names,
}
pub type Plan = Input<Action>;
pub const ENGINE: crate::form::Engine<Action> = crate::form::Engine { items: ITEMS, run, draw: |_, _, _| {}, save: None };

pub fn apply(plan: &Plan, en: bool) -> Result<String, String> {
    run(plan, en, &AtomicBool::new(false))
}
fn run(plan: &Plan, en: bool, _: &AtomicBool) -> Result<String, String> {
    if plan.text.len() > 100_000 {
        return Err(tr(en, "Text je příliš dlouhý.", "The text is too long.").into());
    }
    solve(plan.action, &unpack(&plan.text), en)
        .ok_or_else(|| tr(en, "Z těchto hodnot nejde nic vytvořit. Zkontroluj, jestli dávají smysl.", "These values give no result. Check that they make sense.").into())
}

/// A number with this many decimals in the notation of the language.
fn show(n: f64, places: usize, en: bool) -> Option<String> {
    if !n.is_finite() || n.abs() > 1e15 {
        return None;
    }
    let s = format!("{n:.places$}");
    let s = if s.trim_start_matches('-').chars().all(|c| matches!(c, '0' | '.')) { s.trim_start_matches('-').to_owned() } else { s };
    Some(if en { s } else { s.replace('.', ",") })
}

/// Names for tests and stories. Czech surnames have a form for women.
const PEOPLE: [[&str; 3]; 2] = [
    ["Jan Petr Tomáš Jakub Lukáš Ondřej Vojtěch Matěj Filip Adam Karel Josef Martin David", "Jana Eva Tereza Anna Lucie Eliška Kateřina Barbora Klára Marie Hana Veronika Adéla Alena", "Novák Svoboda Novotný Dvořák Černý Procházka Kučera Veselý Horák Němec Pokorný Marek Pospíšil Hájek Jelínek Král Růžička Beneš Fiala Sedláček"],
    ["James John Robert Michael William David Thomas Daniel Matthew George Henry Oliver Jack Samuel", "Mary Emma Olivia Sophia Grace Alice Emily Charlotte Lucy Hannah Ella Amelia Chloe Ruby", "Smith Jones Taylor Brown Williams Wilson Johnson Davies Robinson Wright Thompson Evans Walker White Roberts Green Hall Wood Harris Clarke"],
];
fn feminine(name: &str) -> String {
    if let Some(stem) = name.strip_suffix('ý') {
        return format!("{stem}á");
    }
    for (end, new) in [("ek", "ková"), ("ec", "cová"), ("a", "ová")] {
        if let Some(stem) = name.strip_suffix(end) {
            return format!("{stem}{new}");
        }
    }
    format!("{name}ová")
}

fn solve(a: Action, v: &[&str], en: bool) -> Option<String> {
    use Action::*;
    let t = |cs: &'static str, text: &'static str| tr(en, cs, text);
    let at = |i: usize| v.get(i).copied().unwrap_or_default().trim();
    let n = |i: usize| number(at(i));
    let least = |i: usize, low: f64| n(i).filter(|x| *x >= low);
    let over = |i: usize| n(i).filter(|x| *x > 0.);
    let whole = |i: usize| at(i).replace([' ', '\u{a0}'], "").parse::<u64>().ok();
    let f = |x: f64| fmt((x * 1e10).round() / 1e10, en);
    let money = |x: f64| show(x, 2, en);
    Some(match a {
        Big => big::solve(at(0), at(1), at(2), en)?,
        Round => {
            let (x, places) = (n(0)?, whole(1).filter(|p| *p <= 12)? as usize);
            // On the decimal digits as they were written, 1.005 is 1.01.
            let exact = |places| decimal(at(0), places).map(|d| d as f64 / 10f64.powi(places as i32));
            let k = 10f64.powi(places as i32);
            let value = match at(2) {
                "up" => (x * k - 1e-9).ceil() / k,
                "down" => (x * k + 1e-9).floor() / k,
                "even" => {
                    let near = (x * k).round_ties_even() / k;
                    if ((x * k).fract().abs() - 0.5).abs() < 1e-9 { ((x * k * 1e6).round() / 1e6).round_ties_even() / k } else { near }
                }
                "step" => {
                    let step = over(3)?;
                    return f((x / step).round() * step);
                }
                _ => exact(places)?,
            };
            show(value, places, en)?
        }
        Figures => {
            let (x, digits) = (n(0)?, whole(1).filter(|d| (1..=15).contains(d))? as usize);
            if x == 0. {
                return Some("0".into());
            }
            let text = format!("{:.*e}", digits - 1, x);
            let (body, power) = text.split_once('e')?;
            let power: i32 = power.parse().ok()?;
            let places = (digits as i32 - 1 - power).max(0) as usize;
            let written = at(0).trim_start_matches(['-', '+']).replace([',', '.'], "");
            let used = written.trim_start_matches('0').len();
            let used = if at(0).contains([',', '.']) { used } else { written.trim_matches('0').len() };
            let plain = show(text.parse().ok()?, places, en)?;
            format!("{plain}\n{}\n{} {used}", science(body, power, en), t("Platných číslic v zadaném čísle:", "Significant figures in the entered number:"))
        }
        Science => {
            // Both ways: a plain number, and one like 1.5e6 or 1.5 × 10^6.
            let s = at(0).replace(' ', "").replace(',', ".").replace("×10^", "e").replace("*10^", "e").replace("x10^", "e");
            let x: f64 = s.parse().ok().filter(|x: &f64| x.is_finite())?;
            let text = format!("{x:e}");
            let (body, power) = text.split_once('e')?;
            let power: i32 = power.parse().ok()?;
            let engineering = power.div_euclid(3) * 3;
            let plain = format!("{x}");
            if plain.len() > 60 {
                return Some(format!("{}\n{text}", science(body, power, en)));
            }
            let shifted = fmt(x / 10f64.powi(engineering), true)?;
            format!("{}\n{} {}\n{} {}\n{text}", science(body, power, en), t("Běžně:", "Plain:"), if en { plain } else { plain.replace('.', ",") }, t("Po tisících:", "Engineering:"), science(&shifted, engineering, en))
        }
        Chance => {
            let (good, all, tries) = (least(0, 0.)?, over(1)?, whole(2).filter(|x| (1..=1_000_000).contains(x))?);
            if good > all {
                return None;
            }
            let p = good / all;
            let percent = |x: f64| Some(format!("{} %", f((x * 1e8).round() / 1e6)?));
            let none = (1. - p).powf(tries as f64);
            format!("{}\n{} {}\n{} {}\n{} {}", percent(p)?, t("Aspoň jednou ze všech pokusů", "At least once in all tries"), percent(1. - none)?, t("Ani jednou", "Not once"), percent(none)?, t("Pokaždé", "Every time"), percent(p.powf(tries as f64))?)
        }
        Journey => {
            let hours = |s: &str| match s.split_once(':') {
                Some((h, m)) => Some(number(h)? + number(m).filter(|m| *m < 60.)? / 60.),
                None => number(s),
            };
            let (way, time, speed) = (over(0), hours(at(1)).filter(|x| *x > 0.), over(2));
            match (way, time, speed) {
                (Some(s), Some(h), None) if at(2).is_empty() => format!("{} km/h\n{} m/s", f(s / h)?, f((s / h / 3.6 * 1e4).round() / 1e4)?),
                (Some(s), None, Some(v)) if at(1).is_empty() => {
                    let minutes = (s / v * 60.).round() as u64;
                    let seconds = (s / v * 3600.).round() as u64;
                    if seconds < 3600 { format!("{}:{:02} min", seconds / 60, seconds % 60) } else { format!("{}:{:02} h", minutes / 60, minutes % 60) }
                }
                (None, Some(h), Some(v)) if at(0).is_empty() => format!("{} km", f(v * h)?),
                _ => return None,
            }
        }
        Formats => {
            let d = day(at(0))?;
            let days = if en { ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"] } else { ["pondělí", "úterý", "středa", "čtvrtek", "pátek", "sobota", "neděle"] };
            let months = ["ledna", "února", "března", "dubna", "května", "června", "července", "srpna", "září", "října", "listopadu", "prosince"];
            let name = days[d.weekday().num_days_from_monday() as usize];
            let long = if en { d.format("%-d %B %Y").to_string() } else { format!("{}. {} {}", d.day(), months[d.month0() as usize], d.year()) };
            let unix = d.and_hms_opt(0, 0, 0)?.and_utc().timestamp();
            format!("{name} {long}\n{}  {}\nISO 8601  {d}\n{}  {}\n{}  {}\n{}  {}\nUnix UTC  {unix}", t("Česky", "Czech"), written(d, false), t("Amerika", "USA"), d.format("%m/%d/%Y"), t("Británie", "UK"), d.format("%d/%m/%Y"), t("Den v roce", "Day of the year"), d.ordinal())
        }
        Relative => {
            let (d, from) = (day(at(0))?, day(at(1))?);
            let days = (d - from).num_days();
            let count = days.abs();
            let (years, months, rest) = apart(from.min(d), from.max(d));
            let word = |n: i64, cs: [&'static str; 3], text: [&'static str; 2]| if en { text[usize::from(n != 1)] } else { cs[match n { 1 => 0, 2..=4 => 1, _ => 2 }] };
            // Czech uses other cases for the past.
            let head = match days {
                0 => t("dnes", "today").into(),
                x if x > 0 => format!("{} {count} {}", t("za", "in"), word(count, ["den", "dny", "dní"], ["day", "days"])),
                _ if en => format!("{count} {} ago", word(count, [""; 3], ["day", "days"])),
                _ => format!("před {count} {}", if count == 1 { "dnem" } else { "dny" }),
            };
            let long = [(years, word(years, ["rok", "roky", "let"], ["year", "years"])), (months, word(months, ["měsíc", "měsíce", "měsíců"], ["month", "months"])), (rest, word(rest, ["den", "dny", "dní"], ["day", "days"]))];
            let long: Vec<String> = long.iter().filter(|p| p.0 > 0).map(|p| format!("{} {}", p.0, p.1)).collect();
            if long.is_empty() { head } else { format!("{head}\n{}\n{} {}", long.join(", "), t("Celých týdnů", "Whole weeks"), count / 7) }
        }
        Weeks => {
            let year = whole(0).filter(|y| (1..=9999).contains(y))? as i32;
            // The 28th of December always lies in the last week.
            let weeks = NaiveDate::from_ymd_opt(year, 12, 28)?.iso_week().week();
            let first = NaiveDate::from_isoywd_opt(year, 1, chrono::Weekday::Mon)?;
            let last = NaiveDate::from_isoywd_opt(year, weeks, chrono::Weekday::Sun)?;
            let leap = NaiveDate::from_ymd_opt(year, 2, 29).is_some();
            format!("{weeks}\n{} {}\n{} {}\n{} {}", t("První týden začíná", "The first week starts"), written(first, en), t("Poslední týden končí", "The last week ends"), written(last, en), t("Dnů v roce", "Days in the year"), if leap { 366 } else { 365 })
        }
        Birth => {
            let (start, cycle) = (day(at(0))?, whole(1).filter(|c| (20..=45).contains(c))? as i64);
            let due = start.checked_add_signed(Duration::days(280 + cycle - 28))?;
            let shift = Duration::days(cycle - 28);
            format!("{}\n{} {}\n{} {}", written(due, en), t("Druhý trimestr od", "Second trimester from"), written(start + shift + Duration::weeks(13), en), t("Třetí trimestr od", "Third trimester from"), written(start + shift + Duration::weeks(27), en))
        }
        Fat => {
            let (height, neck, waist) = (over(1)?, over(2)?, over(3)?);
            // The formula of the US Navy, in centimetres.
            let share = if at(0) == "M" {
                495. / (1.0324 - 0.19077 * (waist - neck).log10() + 0.15456 * height.log10()) - 450.
            } else {
                495. / (1.29579 - 0.35004 * (waist + over(4)? - neck).log10() + 0.22100 * height.log10()) - 450.
            };
            if !(1.0..=75.).contains(&share) {
                return None;
            }
            format!("{} %", show(share, 1, en)?)
        }
        Exam => {
            let (now, goal, share) = (n(0)?, n(1)?, over(2).filter(|x| *x <= 100.)? / 100.);
            let need = (goal - now * (1. - share)) / share;
            let czech = at(3) == "cz";
            let (low, high) = if czech { (1., 5.) } else { (0., 100.) };
            if !(low..=high).contains(&now) || !(low..=high).contains(&goal) {
                return None;
            }
            let verdict = if czech && need < 1. || !czech && need > 100. {
                t("Tohohle průměru už jednou zkouškou dosáhnout nejde.", "This average cannot be reached by one exam.")
            } else if czech && need >= 5. || !czech && need <= 0. {
                t("Vyjde to s jakýmkoli výsledkem.", "Any result is enough.")
            } else if czech {
                t("Tolik nebo lepší známka stačí.", "This grade or a better one is enough.")
            } else {
                t("Tolik procent nebo víc stačí.", "This many percent or more is enough.")
            };
            format!("{}\n{verdict}", show(need, 2, en)?)
        }
        Grades => {
            let (mut sum, mut weights) = (0., 0.);
            for row in at(0).lines() {
                let mut p = row.split(';').map(str::trim);
                let (_, grade, weight) = (p.next()?, number(p.next()?)?, p.next().filter(|w| !w.is_empty()).map_or(Some(1.), number)?);
                if !(0.0..=100.).contains(&grade) || weight <= 0. {
                    return None;
                }
                sum += grade * weight;
                weights += weight;
            }
            (weights > 0.).then_some(())?;
            format!("{}\n{} {}", show(sum / weights, 2, en)?, t("Součet vah", "Sum of weights"), f(weights)?)
        }
        Hours => {
            let clock = |s: &str| {
                let (h, m) = s.split_once(':')?;
                let (h, m): (i64, i64) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
                ((0..24).contains(&h) && (0..60).contains(&m)).then_some(h * 60 + m)
            };
            let time = |m: i64| format!("{}:{:02}", m / 60, m % 60);
            let mut total = 0;
            let mut rows = Vec::new();
            for row in at(0).lines() {
                let p: Vec<&str> = row.split(';').map(str::trim).collect();
                let &[name, from, to, rest] = p.as_slice() else { return None };
                let rest = if rest.is_empty() { 0 } else { rest.parse::<i64>().ok().filter(|r| *r >= 0)? };
                let worked = (clock(to)? + 1440 - clock(from)?) % 1440 - rest;
                if worked < 0 {
                    return None;
                }
                total += worked;
                rows.push(format!("{}  {}", if name.is_empty() { "–" } else { name }, time(worked)));
            }
            let pay = if at(1).is_empty() { String::new() } else { format!("\n{} {} {}", t("Výdělek", "Pay"), money(total as f64 / 60. * least(1, 0.)?)?, t("Kč", "")) };
            format!("{} h{pay}\n{}  {}\n{}", time(total), t("Den", "Day"), t("Odpracováno", "Worked"), rows.join("\n"))
        }
        Screen => {
            let (w, h) = (whole(0).filter(|x| (1..=100_000).contains(x))?, whole(1).filter(|x| (1..=100_000).contains(x))?);
            let mut d = (w, h);
            while d.1 != 0 {
                d = (d.1, d.0 % d.1);
            }
            let mut out = format!("{}:{}\n{} Mpx", w / d.0, h / d.0, f((w * h) as f64 / 1e6)?);
            let near = [(16, 9), (9, 16), (4, 3), (3, 4), (3, 2), (2, 3), (21, 9), (1, 1), (5, 4), (16, 10)].into_iter().find(|(a, b)| ((w as f64 / h as f64) / (*a as f64 / *b as f64) - 1.).abs() < 0.02 && (w / d.0, h / d.0) != (*a, *b));
            if let Some((a, b)) = near {
                out += &format!("\n{} {a}:{b}", t("Blízko poměru", "Close to"));
            }
            if !at(2).is_empty() {
                out += &format!("\n{} px/{}", (((w * w + h * h) as f64).sqrt() / over(2)?).round(), t("palec", "inch"));
            }
            out
        }
        Print => {
            let (w, h, dpi) = (over(0)?, over(1)?, over(2)?);
            let cm = |x: f64| show(x / dpi * 2.54, 1, en);
            let papers = [("A6", 10.5, 14.8), ("A5", 14.8, 21.), ("A4", 21., 29.7), ("A3", 29.7, 42.), ("A2", 42., 59.4), ("A1", 59.4, 84.1), ("A0", 84.1, 118.9)];
            let (short, long) = (w.min(h) / dpi * 2.54, w.max(h) / dpi * 2.54);
            let fits = papers.iter().rev().find(|p| short >= p.1 - 0.05 && long >= p.2 - 0.05);
            format!("{} × {} cm\n{}", cm(w)?, cm(h)?, fits.map_or(t("Na A6 je obrázek malý.", "The picture is too small for A6.").into(), |p| format!("{} {}", t("Ostrý bude až do velikosti", "Sharp up to the size"), p.0)))
        }
        Inflation => {
            let (sum, rate, years) = (over(0)?, n(1).filter(|r| *r > -100.)?, least(2, 0.)?);
            let k = (1. + rate / 100.).powf(years);
            format!("{}\n{} {}", money(sum * k)?, t("Dnešní částka pak koupí jen tolik jako teď", "Today’s sum will then buy as much as now"), money(sum / k)?)
        }
        Payback => {
            let (cost, year) = (over(0)?, over(1)?);
            let months = (cost / year * 12.).ceil();
            format!("{} {}\n{} {}", show(cost / year, 2, en)?, t("roku", "years"), t("Zaplatí se během měsíce číslo", "Paid back in month number"), months)
        }
        Double => {
            let rate = over(0)?;
            let exact = 2f64.ln() / (1. + rate / 100.).ln();
            format!("{} {}\n{} {}", show(72. / rate, 1, en)?, t("let", "years"), t("Přesný výpočet", "Exactly"), show(exact, 2, en)?)
        }
        Order => {
            let (need, order, store) = (over(0)?, over(1)?, over(2)?);
            let best = (2. * need * order / store).sqrt();
            format!("{} {}\n{} {}\n{} {}", best.round(), t("ks", "pcs"), t("Objednávek za rok", "Orders per year"), show(need / best, 1, en)?, t("Dnů mezi objednávkami", "Days between orders"), (365. * best / need).round())
        }
        Commission => {
            let (sale, rate, base) = (least(0, 0.)?, least(1, 0.)?, if at(2).is_empty() { 0. } else { least(2, 0.)? });
            let reward = sale * rate / 100.;
            format!("{}\n{} {}", money(reward)?, t("S pevnou částkou", "With the fixed part"), money(reward + base)?)
        }
        Conversion => {
            let (visits, orders) = (over(0)?, least(1, 0.)?);
            if orders > visits {
                return None;
            }
            let mut out = format!("{} %", show(orders / visits * 100., 2, en)?);
            if orders > 0. {
                out += &format!("\n{} {}", t("Návštěv na jednu objednávku", "Visits per order"), show(visits / orders, 1, en)?);
            }
            out
        }
        Subscription => {
            let (people, price, leave, cost) = (over(0)?, over(1)?, over(2).filter(|x| *x <= 100.)? / 100., at(3));
            let life = 1. / leave;
            let mut out = format!("{}\n{} {}\n{} {}\n{} {}", money(people * price)?, t("Za rok", "Per year"), money(people * price * 12.)?, t("Zákazník zůstane měsíců", "Months a customer stays"), show(life, 1, en)?, t("Za tu dobu zaplatí", "Pays in that time"), money(price * life)?);
            if !cost.is_empty() {
                let cost = over(3)?;
                out += &format!("\n{} {}×\n{} {}", t("Hodnota zákazníka proti ceně získání", "Customer value against the cost to win one"), show(price * life / cost, 1, en)?, t("Získání se vrátí za měsíců", "Months to earn the cost back"), show(cost / price, 1, en)?);
            }
            out
        }
        Currency => {
            let cents = decimal(at(0), 2).filter(|c| c.abs() < 1i128 << 80)?;
            let sign = if cents < 0 { "-" } else { "" };
            let (whole, rest) = ((cents.abs() / 100).to_string(), cents.abs() % 100);
            let group = |mark: &str| {
                let mut out = String::new();
                for (i, c) in whole.chars().enumerate() {
                    if i > 0 && (whole.len() - i) % 3 == 0 {
                        out += mark;
                    }
                    out.push(c);
                }
                out
            };
            let symbol = match at(1) { "CZK" => "Kč", "EUR" => "€", "USD" => "$", "GBP" => "£", "PLN" => "zł", x => x };
            format!("{sign}{},{rest:02} {symbol}\n{}  {sign}{symbol}{}.{rest:02}\n{}  {sign}{}.{rest:02} {}\n{}  {sign}{}.{rest:02} {symbol}", group("\u{a0}"), t("Anglicky", "English"), group(","), t("Pro banky", "For banks"), whole, at(1), t("Švýcarsko", "Swiss"), group("’"))
        }
        Names => {
            let (list, kind, many) = (PEOPLE[usize::from(at(0) == "en")], at(1), whole(2).filter(|x| (1..=500).contains(x))?);
            let mut rng = rand::thread_rng();
            let mut pick = |s: &'static str| {
                let all: Vec<&str> = s.split(' ').collect();
                all[rng.gen_range(0..all.len())]
            };
            let mut out = Vec::new();
            for i in 0..many {
                let woman = match kind { "f" => true, "m" => false, _ => i % 2 == 0 };
                let (first, last) = (pick(list[usize::from(woman)]), pick(list[2]));
                out.push(format!("{first} {}", if woman && at(0) != "en" { feminine(last) } else { last.into() }));
            }
            out.join("\n")
        }
    })
}

fn science(body: &str, power: i32, en: bool) -> String {
    let up: String = power.to_string().chars().map(|c| match c { '-' => '⁻', '0' => '⁰', '1' => '¹', '2' => '²', '3' => '³', c => char::from_u32('⁴' as u32 + c as u32 - '4' as u32).unwrap_or(c) }).collect();
    format!("{} × 10{up}", if en { body.to_owned() } else { body.replace('.', ",") })
}
/// Whole years, months and days between two dates.
fn apart(from: NaiveDate, to: NaiveDate) -> (i64, i64, i64) {
    let mut months = (to.year() - from.year()) as i64 * 12 + to.month() as i64 - from.month() as i64;
    let step = |m: i64| from.checked_add_months(chrono::Months::new(m.max(0) as u32)).unwrap_or(to);
    if step(months) > to {
        months -= 1;
    }
    (months / 12, months % 12, (to - step(months)).num_days())
}
