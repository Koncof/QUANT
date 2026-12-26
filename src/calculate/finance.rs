use super::{Action::*, *};
use std::sync::atomic::Ordering;

fn money(x: f64, en: bool) -> Option<String> {
    if !x.is_finite() || x.abs() > 1e14 {
        return None;
    }
    let s = format!("{x:.2}");
    Some(if en { s } else { s.replace('.', ",") })
}

fn schedule(principal: f64, rate: f64, months: f64, en: bool, cancel: &AtomicBool) -> Option<String> {
    if principal <= 0. || months.fract() != 0. || !(1.0..=1200.).contains(&months) {
        return None;
    }
    let r = rate / 1200.;
    let payment = if r < 1e-16 {
        principal / months
    } else {
        principal * r / -(-months * r.ln_1p()).exp_m1()
    };
    let m = |n| money(n, en);
    let mut out = format!(
        "{} {}\n{} {}\n{}\n",
        tr(en, "Splátka", "Payment"),
        m(payment)?,
        tr(en, "Úrok celkem", "Total interest"),
        m((payment * months - principal).max(0.))?,
        tr(en, "Měsíc  Jistina  Úrok  Zbývá", "Month  Principal  Interest  Balance")
    );
    let mut balance = principal;
    for i in 1..=months as u32 {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let interest = balance * r;
        let paid = if i == months as u32 {
            balance
        } else {
            (payment - interest).clamp(0., balance)
        };
        balance -= paid;
        out.push_str(&format!("{i}  {}  {}  {}\n", m(paid)?, m(interest)?, m(balance)?));
    }
    Some(out)
}

fn npv(flows: &[f64], rate: f64) -> f64 {
    flows.iter().rev().fold(0., |sum, x| sum / (1. + rate) + x)
}

pub fn solve(a: Action, s: &str, en: bool, cancel: &AtomicBool) -> Option<String> {
    let v = numbers(s)?;
    let t = |cs: &'static str, eng: &'static str| tr(en, cs, eng);
    if a == Npv && v.len() >= 3 && v[0] > -100. {
        return fmt(npv(&v[1..], v[0] / 100.), en);
    }
    if a == Irr {
        // Conventional cash flows have a unique root.
        if v.len() < 2 || v[0] >= 0. || v[1..].iter().any(|x| *x < 0.) || !v.iter().any(|x| *x > 0.) {
            return None;
        }
        let (mut l, mut h) = (-0.99999999, 1e6);
        if npv(&v, l) < 0. || npv(&v, h) > 0. {
            return None;
        }
        for _ in 0..100 {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let mid = (l + h) / 2.;
            if npv(&v, mid) > 0. { l = mid } else { h = mid }
        }
        return Some(format!("{} %", fmt(if h.abs() < 1e-14 { 0. } else { h * 100. }, en)?));
    }
    if v.iter().any(|x| *x < 0.) {
        return None;
    }
    let m = |n| money(n, en);
    let n = match (a, v.as_slice()) {
        (Loan, &[p, r, k]) => return schedule(p, r, k, en, cancel),
        (Mortgage, &[p, d, r, y]) => return schedule(p - d, r, y * 12., en, cancel),
        (Simple, &[p, r, y]) => p * (1. + r * y / 100.),
        (Compound, &[p, r, y, k]) if k > 0. && k.fract() == 0. => p * ((r / (100. * k)).ln_1p() * k * y).exp(),
        (Savings | Goal, &[p, d, r, k]) if k > 0. && k.fract() == 0. && k <= 12000. => {
            let i = r / 1200.;
            let growth = (k * i.ln_1p()).exp_m1();
            let factor = if i < 1e-16 { k } else { growth / i };
            let balance = p * (1. + growth);
            if !balance.is_finite() {
                return None;
            }
            if a == Goal {
                ((d - balance) / factor).max(0.)
            } else {
                balance + d * factor
            }
        }
        (Vat | Net, &[..]) if v.len() == 2 => {
            const ONE: i128 = 100_000_000;
            let (price, rate) = s.split_once(';')?;
            let (cents, rate) = (decimal(price, 2)?, ONE + decimal(rate, 6)?);
            let (net, gross) = if a == Vat { (cents, divide(cents * rate, ONE)) } else { (divide(cents * ONE, rate), cents) };
            let (net, gross) = (net as f64, gross as f64);
            let mut lines = [
                format!("{} {}", t("Bez DPH", "Net"), m(net / 100.)?),
                format!("{} {}", t("DPH", "VAT"), m((gross - net) / 100.)?),
                format!("{} {}", t("S DPH", "Gross"), m(gross / 100.)?),
            ];
            // The asked price comes first.
            if a == Vat {
                lines.reverse();
            }
            return Some(lines.join("\n"));
        }
        (Margin, &[c, p]) if c > 0. && p > 0. => {
            return Some(format!(
                "{} {} %\n{} {} %",
                t("Marže", "Margin"),
                fmt((p - c) / p * 100., en)?,
                t("Přirážka", "Markup"),
                fmt((p - c) / c * 100., en)?
            ));
        }
        (BreakEven, &[f, p, c]) if p > c => return fmt((f / (p - c)).ceil(), en),
        (Roi, &[p, v]) if p > 0. => (v / p - 1.) * 100.,
        (Cagr, &[p, v, y]) if p > 0. && y > 0. => ((v / p).powf(1. / y) - 1.) * 100.,
        (Wage, &[w, h, k]) => w * h * k,
        (Hourly, &[w, h, k]) if h * k > 0. => w / (h * k),
        (Split, &[p, r, k]) if k > 0. && k <= 1_000_000. && k.fract() == 0. => {
            let tip = (p * r).round();
            let cents = (p * 100.).round() + tip;
            if cents > 9e15 {
                return None;
            }
            let people = k as u64;
            let share = cents as u64 / people;
            let extra = cents as u64 % people;
            let mut out = format!(
                "{} {}\n{} × {}",
                t("Spropitné", "Tip"),
                m(tip / 100.)?,
                people - extra,
                m(share as f64 / 100.)?
            );
            if extra > 0 {
                out += &format!("\n{extra} × {}", m((share + 1) as f64 / 100.)?);
            }
            return Some(out);
        }
        (Unit | Cpc | Roas, &[x, y]) if y > 0. => x / y,
        (Cpm, &[x, y]) if y > 0. => x * 1000. / y,
        (Ctr, &[x, y]) if y > 0. => x * 100. / y,
        (Power, &[w, h, c]) => w * h * c / 1000.,
        (Fuel, &[d, l, c]) => d * l * c / 100.,
        _ => return None,
    };
    if matches!(a, Roi | Cagr | Ctr) {
        Some(format!("{} %", fmt(n, en)?))
    } else {
        m(n)
    }
}
