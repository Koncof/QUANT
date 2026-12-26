use super::*;

#[test]
fn examples_and_limits() {
    for (action, example) in crate::form::examples(ITEMS) {
        let expected = match action {
            Action::Loan => "1199.10",
            Action::Mortgage => "21472.86",
            Action::Simple => "1100",
            Action::Compound => "16288.95",
            Action::Savings => "140909.59",
            Action::Goal => "2658.12",
            Action::Vat => "121.00",
            Action::Net => "82.64",
            Action::Margin => "25",
            Action::BreakEven => "100",
            Action::Roi => "25",
            Action::Cagr => "10",
            Action::Npv => "10",
            Action::Irr => "10",
            Action::Wage => "416000",
            Action::Hourly => "200",
            Action::Split => "55",
            Action::Unit => "30",
            Action::Power => "12",
            Action::Fuel => "480",
            Action::Cpc => "3",
            Action::Cpm => "20",
            Action::Ctr => "2",
            Action::Roas => "4",
            Action::Length => "25.4",
            Action::Mass => "1000",
            Action::Area => "10000",
            Action::Volume => "1000",
            Action::Speed => "10",
            Action::Temp => "0",
            Action::Kitchen => "16",
            Action::Shoes => "42",
            Action::Diff => "2",
            Action::Add => "2024-02-29",
            Action::Age => "25",
            Action::Work => "2",
            Action::Week => "2020-W53",
            Action::Day => "Monday",
            Action::SumTime => "3:15",
            Action::Shift => "7:30",
            Action::Expr => "14",
            Action::Fraction => "3/4",
            Action::Rule => "10",
            Action::Exp => "1024",
            Action::Root => "-3",
            Action::Log => "2",
            Action::Mod => "3",
            Action::Gcd => "6 / 36",
            Action::Factors => "2 × 2 × 3 × 7",
            Action::Fact => "120",
            Action::Linear => "3",
            Action::Quad => "2",
            Action::Base => "11111111",
            Action::Bits => "XOR 6",
            Action::Roman => "MCMXCIV",
            Action::Words => "forty-two",
            Action::Choose => "10 / 20",
            Action::Stats => "2.5",
            Action::Circle => "12.56637",
            Action::Box3 => "24",
            Action::Ball => "113.097",
            Action::Cylinder => "37.699",
            Action::Rect => "12",
            Action::Bmi => "25",
            Action::Pace => "5:30",
            Action::Sleep => "23:15",
            Action::Ohm => "2 A",
            Action::Bands => "yellow violet red",
            Action::Draw => "; ",
            Action::Dice => "2 × d6",
            Action::Coin => "Heads",
            Action::Teams => "Eva",
        };
        let mut plan = Plan {
            action,
            text: example.into(),
        };
        let value = apply(&plan, true).unwrap_or_else(|e| panic!("{action:?}: {e}"));
        assert!(value.contains(expected), "{action:?}: {value:?}, expected {expected:?}");
        assert!(apply(&plan, false).is_ok(), "{action:?}");
        for bad in [String::new(), "ž".repeat(32769), "a\0b".into()] {
            plan.text = bad;
            assert!(apply(&plan, false).is_err(), "{action:?}");
        }
    }
}

#[test]
fn regressions() {
    use Action::*;
    let run = |action, text: &str| {
        apply(
            &Plan {
                action,
                text: text.into(),
            },
            false,
        )
    };
    assert_eq!(run(Expr, "-2^2 + 1 234,50").unwrap(), "1230,5");
    assert_eq!(run(Work, "2026-12-24;2026-12-27").unwrap(), "0");
    assert_eq!(run(Savings, "500;100;0;12").unwrap(), "1700,00");
    assert_eq!(run(Goal, "500;1700;0;12").unwrap(), "100,00");
    assert!(run(Mortgage, "400000;80000;6.5;30").unwrap().contains("2022,62"));
    assert!(run(Net, "100;20").unwrap().contains("83,33"));
    assert_eq!(run(Draw, "7;7;1").unwrap(), "7");
    assert!(run(Loan, "12000;0;24").unwrap().contains("500,00"));
    assert!(run(Net, "121;21").unwrap().contains("100,00"));
    for (a, x) in [
        (Base, "ff;99;2"),
        (Loan, "1;0;0"),
        (Expr, "1/0"),
        (Expr, "🙂"),
        (Irr, "-10;-5"),
        (Temp, "-1;K;C"),
        (Shift, "10:00;11:00;61"),
        (Roman, "IC"),
        (Draw, "1;2;3"),
        (Fact, "35"),
        (Fraction, "1;0"),
        (Add, "9999-12-31;1"),
    ] {
        assert!(run(a, x).is_err(), "{a:?}");
    }
    assert!(run(Expr, &"(".repeat(4096)).is_err());
}

#[test]
fn seeded_malformed_inputs() {
    robustness(&crate::form::examples(ITEMS), apply);
}

#[test]
fn exact_remainders() {
    let run = |action, text: &str| {
        apply(
            &Plan {
                action,
                text: text.into(),
            },
            true,
        )
        .unwrap()
    };
    assert_eq!(run(Action::Fraction, "1;2;+;1;3"), "5/6");
    assert_eq!(run(Action::Fraction, "1;2;/;3;4"), "2/3");
    assert!(run(Action::Split, "100;0;3").contains("2 × 33.33\n1 × 33.34"));
}

fn calc(action: Action, text: &str) -> Result<String, String> {
    apply(&Plan { action, text: text.into() }, true)
}
#[test]
fn nalez_vat_rounds_half_cents_in_decimal() {
    for (text, gross) in [("1,005;0", "1.01"), ("1.015;0", "1.02"), ("8.575;0", "8.58"), ("0.5;21", "0.61")] {
        let out = calc(Action::Vat, text).unwrap();
        assert!(out.starts_with(&format!("Gross {gross}\n")), "{text}: {out}");
    }
    // Net, tax and gross always add up.
    for cents in 1..3000 {
        for a in [Action::Vat, Action::Net] {
            let out = calc(a, &format!("{}.{:02};21", cents / 100, cents % 100)).unwrap();
            let mut v: Vec<i64> = out.lines().map(|l| l.rsplit(' ').next().unwrap().replace('.', "").parse().unwrap()).collect();
            if a == Action::Vat {
                v.reverse();
            }
            assert_eq!(v[0] + v[1], v[2], "{out}");
        }
    }
}
#[test]
fn nalez_czech_dates_with_spaces() {
    assert_eq!(calc(Action::Diff, "28. 2. 2024;1. 3. 2024").unwrap(), calc(Action::Diff, "2024-02-28;2024-03-01").unwrap());
    assert!(calc(Action::Week, "3.\u{a0}1. 2021").unwrap().contains("2020-W53"));
    assert!(calc(Action::Day, "31. 2. 2024").is_err());
}
