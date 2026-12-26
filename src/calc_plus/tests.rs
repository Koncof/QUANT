use super::*;
use crate::form::{examples, packed};
fn calc(action: Action, values: &[&str]) -> Result<String, String> {
    let text = packed(&values.iter().map(|v| vec![vec![v.to_string()]]).collect::<Vec<_>>());
    apply(&Plan { action, text }, true)
}
fn first(action: Action, values: &[&str]) -> String {
    calc(action, values).unwrap_or_else(|e| panic!("{action:?} {values:?} {e}")).lines().next().unwrap().to_owned()
}

#[test]
fn known_answers() {
    use Action::*;
    for (action, values, answer) in [
        (Big, &["99999999999999999999", "+", "1"][..], "100000000000000000000"),
        (Big, &["1", "-", "100000000000000000000"], "-99999999999999999999"),
        (Big, &["123456789012345678901234567890", "*", "-987654321098765432109876543210"], "-121932631137021795226185032733622923332237463801111263526900"),
        (Big, &["121932631137021795226185032733622923332237463801111263526900", "/", "987654321098765432109876543210"], "123456789012345678901234567890"),
        (Big, &["-7", "/", "2"], "-3"),
        (Big, &["2", "^", "128"], "340282366920938463463374607431768211456"),
        (Big, &["-2", "^", "3"], "-8"),
        (Big, &["5", "^", "0"], "1"),
        (Round, &["1.005", "2", "near", ""], "1.01"),
        (Round, &["-2.5", "0", "near", ""], "-3"),
        (Round, &["2.5", "0", "even", ""], "2"),
        (Round, &["3.5", "0", "even", ""], "4"),
        (Round, &["2.341", "2", "up", ""], "2.35"),
        (Round, &["2.349", "2", "down", ""], "2.34"),
        (Round, &["12.37", "2", "step", "0.05"], "12.35"),
        (Figures, &["0.0045678", "3"], "0.00457"),
        (Figures, &["1234567", "2"], "1200000"),
        (Figures, &["9.996", "3"], "10.0"),
        (Science, &["299792458"], "2.99792458 × 10⁸"),
        (Science, &["0.00015"], "1.5 × 10⁻⁴"),
        (Science, &["1,5e6"], "1.5 × 10⁶"),
        (Chance, &["1", "6", "4"], "16.666667 %"),
        (Journey, &["120", "1:30", ""], "80 km/h"),
        (Journey, &["120", "", "80"], "1:30 h"),
        (Journey, &["", "1,5", "80"], "120 km"),
        (Weeks, &["2026"], "53"),
        (Weeks, &["2025"], "52"),
        (Birth, &["2026-01-01", "28"], "2026-10-08"),
        (Fat, &["M", "180", "38", "85", ""], "16.1 %"),
        (Grades, &["Test;1;5\nÚkol;3;1\nZkoušení;2;3"], "1.56"),
        (Exam, &["2.4", "2", "40", "cz"], "1.40"),
        (Hours, &["po;8:00;16:30;30\nút;22:00;6:00;30", "200"], "15:30 h"),
        (Screen, &["1920", "1080", "24"], "16:9"),
        (Print, &["3508", "2480", "300"], "29.7 × 21.0 cm"),
        (Inflation, &["10000", "3", "10"], "13439.16"),
        (Payback, &["120000", "30000"], "4.00 years"),
        (Double, &["6"], "12.0 years"),
        (Order, &["1000", "200", "10"], "200 pcs"),
        (Commission, &["50000", "5", ""], "2500.00"),
        (Conversion, &["2000", "50"], "2.50 %"),
        (Subscription, &["200", "300", "4", "1500"], "60000.00"),
        (Currency, &["-1234567.5", "EUR"], "-1\u{a0}234\u{a0}567,50 €"),
    ] {
        assert_eq!(first(action, values), answer, "{action:?} {values:?}");
    }
    assert!(calc(Screen, &["1920", "1080", "24"]).unwrap().contains("92 px/inch"));
    assert!(calc(Chance, &["1", "6", "4"]).unwrap().contains("51.774691 %"));
    assert!(calc(Hours, &["po;8:00;16:30;30\nút;22:00;6:00;30", "200"]).unwrap().contains("Pay 3100.00"));
    assert!(calc(Exam, &["4", "1", "10", "cz"]).unwrap().contains("cannot be reached"));
    assert!(calc(Relative, &["2028-02-29", "2027-01-31"]).unwrap().starts_with("in 394 days\n1 year, 1 month"));
    assert!(calc(Relative, &["2026-12-25", "2026-12-26"]).unwrap().starts_with("1 day ago"));
    for (action, values) in [(Big, &["1", "/", "0"][..]), (Big, &["1", "^", "-1"]), (Big, &["9", "^", "99999999"]), (Big, &["1.5", "+", "1"]), (Journey, &["1", "1", "1"]), (Journey, &["1", "", ""]), (Chance, &["7", "6", "1"]), (Weeks, &["0"]), (Hours, &["po;25:00;1:00;0", ""]), (Double, &["0"]), (Grades, &["a;1;0"])] {
        assert!(calc(action, values).is_err(), "{action:?} {values:?}");
    }
}
/// Long division against multiplication, on random numbers.
#[test]
fn large_numbers_agree() {
    let mut rng = rand::thread_rng();
    for _ in 0..300 {
        let mut make = |n: usize| -> String { std::iter::once(rng.gen_range('1'..='9')).chain((1..n).map(|_| rng.gen_range('0'..='9'))).collect() };
        let (a, b) = (make(1 + n_of(70)), make(1 + n_of(40)));
        let out = big::solve(&a, "/", &b, true).unwrap();
        let q = out.lines().next().unwrap();
        let r = out.lines().find_map(|l| l.strip_prefix("Remainder ")).unwrap_or("0");
        let back = big::solve(q, "*", &b, true).unwrap();
        assert_eq!(big::solve(back.lines().next().unwrap(), "+", r, true).unwrap().lines().next().unwrap(), a, "{a} / {b}");
    }
}
fn n_of(most: usize) -> usize {
    rand::thread_rng().gen_range(0..most)
}
#[test]
fn surnames_of_women() {
    for (man, woman) in [("Novák", "Nováková"), ("Svoboda", "Svobodová"), ("Černý", "Černá"), ("Marek", "Marková"), ("Němec", "Němcová"), ("Král", "Králová")] {
        assert_eq!(feminine(man), woman);
    }
}
#[test]
fn malformed_inputs() {
    robustness(&examples(ITEMS), apply);
}
