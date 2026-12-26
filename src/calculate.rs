//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
pub(crate) mod common;
use common::*;
use std::sync::atomic::AtomicBool;
mod panel;
pub use panel::Panel;
pub(crate) mod dates;
mod finance;
mod math;
mod other;

/// One size in bits, in units by a thousand and in units by 1024.
pub fn data_sizes(value: f64, unit: &str, en: bool) -> Option<String> {
    const TENS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    const TWOS: [&str; 4] = ["KiB", "MiB", "GiB", "TiB"];
    let bytes = if unit == "bit" {
        value / 8.
    } else if let Some(i) = TENS.iter().position(|u| *u == unit) {
        value * 1000_f64.powi(i as i32)
    } else {
        value * 1024_f64.powi(TWOS.iter().position(|u| *u == unit)? as i32 + 1)
    };
    let show = |x: f64, unit: &str| {
        // Six valid digits are enough, whole numbers stay whole.
        let text = if x.fract() == 0. && x < 1e15 { format!("{x}") } else { format!("{:.*}", (6 - x.abs().max(1e-12).log10().floor() as i32).clamp(0, 14) as usize, x).trim_end_matches('0').trim_end_matches('.').to_owned() };
        format!("{} {unit}", if en { text } else { text.replace('.', ",") })
    };
    if !(0. ..1e24).contains(&bytes) {
        return None;
    }
    let mut out = vec![show(bytes * 8., if en { "bits" } else { "bitů" })];
    out.extend(TENS.iter().enumerate().map(|(i, u)| show(bytes / 1000_f64.powi(i as i32), u)));
    out.extend(TWOS.iter().enumerate().map(|(i, u)| show(bytes / 1024_f64.powi(i as i32 + 1), u)));
    Some(out.join("\n"))
}

#[cfg(test)]
mod tests;
mod units;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    Loan,
    Mortgage,
    Simple,
    Compound,
    Savings,
    Goal,
    Vat,
    Net,
    Margin,
    BreakEven,
    Roi,
    Cagr,
    Npv,
    Irr,
    Wage,
    Hourly,
    Split,
    Unit,
    Power,
    Fuel,
    Cpc,
    Cpm,
    Ctr,
    Roas,
    Length,
    Mass,
    Area,
    Volume,
    Speed,
    Temp,
    Kitchen,
    Shoes,
    Diff,
    Add,
    Age,
    Work,
    Week,
    Day,
    SumTime,
    Shift,
    Expr,
    Fraction,
    Rule,
    Exp,
    Root,
    Log,
    Mod,
    Gcd,
    Factors,
    Fact,
    Linear,
    Quad,
    Base,
    Bits,
    Roman,
    Words,
    Choose,
    Stats,
    Circle,
    Box3,
    Ball,
    Cylinder,
    Rect,
    Bmi,
    Pace,
    Sleep,
    Ohm,
    Bands,
    Draw,
    Dice,
    Coin,
    Teams,
}

pub type Plan = Input<Action>;
mod items;
pub use items::ITEMS;
pub const ENGINE: crate::form::Engine<Action> = crate::form::Engine { items: ITEMS, run, draw: |_, _, _| {}, save: None };

pub fn apply(plan: &Plan, en: bool) -> Result<String, String> {
    run(plan, en, &AtomicBool::new(false))
}

fn run(plan: &Plan, en: bool, cancel: &AtomicBool) -> Result<String, String> {
    use Action::*;
    let text = plan.text.trim();
    if text.is_empty() || text.len() > 65536 || text.contains('\0') {
        return Err(tr(
            en,
            "Zadej 1 až 65 536 bajtů bez nulového znaku.",
            "Enter 1 to 65,536 bytes without NUL.",
        )
        .into());
    }
    let result = match plan.action {
        Loan | Mortgage | Simple | Compound | Savings | Goal | Vat | Net | Margin | BreakEven | Roi | Cagr | Npv
        | Irr | Wage | Hourly | Split | Unit | Power | Fuel | Cpc | Cpm | Ctr | Roas => {
            finance::solve(plan.action, text, en, cancel)
        }
        Length | Mass | Area | Volume | Speed | Temp | Kitchen | Shoes => units::solve(plan.action, text, en, cancel),
        Diff | Add | Age | Work | Week | Day | SumTime | Shift => dates::solve(plan.action, text, en, cancel),
        Expr | Fraction | Rule | Exp | Root | Log | Mod | Gcd | Factors | Fact | Linear | Quad | Base
        | Bits | Roman | Words | Choose | Stats | Circle | Box3 | Ball | Cylinder | Rect => {
            math::solve(plan.action, text, en, cancel)
        }
        Bmi | Pace | Sleep | Ohm | Bands | Draw | Dice | Coin | Teams => {
            other::solve(plan.action, text, en, cancel)
        }
    };
    result.filter(|s| !s.is_empty() && s.len() <= 2_000_000).ok_or_else(|| {
        tr(
            en,
            "Z těchto hodnot nejde nic vytvořit. Zkontroluj, jestli dávají smysl.",
            "These values give no result. Check that they make sense.",
        )
        .into()
    })
}
mod expression;
pub(crate) mod words;
