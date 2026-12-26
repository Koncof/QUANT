use super::{
    invoice::{Party, Row, Sheet, following, payment, pdf, remarks, totals},
    *,
};

fn simple() -> Vec<(Action, String)> {
    ITEMS.iter().filter(|i| i.tool != "invoices").map(|i| (i.action, i.example())).collect()
}
fn row(name: &str, count: &str, price: &str, rate: &str) -> Row {
    Row { name: name.into(), count: count.into(), unit: "ks".into(), price: price.into(), rate: rate.into() }
}
fn sheet(kind: Action, rows: &[(&str, &str, &str, &str)]) -> Sheet {
    let party = |name: &str| Party { name: name.into(), address: "Žlutá 1\n602 00 Brno".into(), ico: "27074358".into(), dic: "CZ27074358".into(), contact: "ř@example.cz".into() };
    Sheet {
        kind,
        number: "2026-001".into(),
        original: "2025-009".into(),
        issued: "1. 7. 2026".into(),
        taxed: "1. 7. 2026".into(),
        due: "15. 7. 2026".into(),
        supplier: party("Dílny Šťastný"),
        customer: party("Jan Novák"),
        account: "19-2000145399/0800".into(),
        vs: "2026001".into(),
        rows: rows.iter().map(|r| row(r.0, r.1, r.2, r.3)).collect(),
        note: "Děkujeme za objednávku.\nPěkný den!".into(),
        ..Default::default()
    }
}
const PAPERS: [Action; 9] = [
    Action::Invoice, Action::Proforma, Action::Credit, Action::Quote, Action::Order, Action::Delivery, Action::Receipt, Action::Expense, Action::Timesheet,
];

#[test]
fn examples_and_limits() {
    for (action, example) in simple() {
        let expected = match action {
            Action::Ico => "27074358",
            Action::Dic => "CZ27074358",
            Action::Iban => "GB82WEST12345698765432",
            Action::Account => "CZ6508000000192000145399",
            Action::Cv => "Dílny Brno",
            Action::Letter => "technika",
            Action::Card => "jan@example.org",
            Action::Labels => "Krabice 2",
            other => panic!("{other:?}"),
        };
        let mut plan = Plan { action, text: example };
        let value = apply(&plan, true).unwrap_or_else(|e| panic!("{action:?}: {e}"));
        assert!(value.contains(expected), "{action:?}: {value:?}, expected {expected:?}");
        assert!(apply(&plan, false).is_ok(), "{action:?}");
        for bad in [String::new(), "ž".repeat(32769), "a\0b".into()] {
            plan.text = bad;
            assert!(apply(&plan, false).is_err(), "{action:?}");
        }
    }
}

fn check_pdf(bytes: &[u8]) -> usize {
    let doc = lopdf::Document::load_mem(bytes).unwrap();
    assert!(doc.objects.values().any(|o| o.as_dict().is_ok_and(|d| d.has(b"FontFile2"))));
    doc.get_pages().len()
}

#[test]
fn export_every_form() {
    let dir = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);
    for (action, text) in simple() {
        for en in [false, true] {
            let plan = Plan { action, text: text.clone() };
            let path = pdf::save(&plan, en, &cancel, dir.path()).unwrap_or_else(|e| panic!("{action:?} {e}"));
            assert_eq!(check_pdf(&std::fs::read(path).unwrap()), 1);
        }
    }
    for kind in PAPERS {
        for en in [false, true] {
            for payer in [false, true] {
                let mut s = sheet(kind, &[("Součástka s dlouhým popisem, který se musí zalomit na víc řádků, aby se vešel", "2", "100", "21"), ("Práce → hotovo", "1,5", "400,50", "12")]);
                s.payer = payer;
                assert_eq!(check_pdf(&pdf(&s, en).unwrap_or_else(|e| panic!("{kind:?} {e}"))), 1);
            }
        }
    }
    // Two hundred items go over more pages and none is lost.
    let many: Vec<_> = (0..200).map(|_| ("Šroub", "3", "1,10", "21")).collect();
    assert!(check_pdf(&pdf(&sheet(Action::Invoice, &many), false).unwrap()) >= 5);
}

#[test]
fn sums_of_the_papers() {
    let sums = |s: &Sheet| totals(s, true).unwrap();
    let s = sums(&sheet(Action::Invoice, &[("A", "2", "100", "21"), ("B", "1", "1000", "12"), ("C", "5", "20", "0")]));
    assert_eq!((s.net, s.tax, s.total), (130_000, 16_200, 146_200));
    assert_eq!(s.rates, [(2100, 20_000, 4_200), (1200, 100_000, 12_000), (0, 10_000, 0)]);
    let credit = sums(&sheet(Action::Credit, &[("A", "1", "100", "21")]));
    assert_eq!((credit.net, credit.tax, credit.total), (-10_000, -2_100, -12_100));
    assert_eq!(sums(&sheet(Action::Invoice, &[("A", "1", "2 059,00", "8.25")])).tax, 16_987);
    let mut round = sheet(Action::Invoice, &[("A", "1", "1.50", "0")]);
    round.round = true;
    assert_eq!((sums(&round).rounding, sums(&round).total), (50, 200));
    // A price with tax stays the same after the tax is taken out and added again.
    let mut gross = sheet(Action::Receipt, &[("A", "3", "33,33", "21")]);
    gross.gross = true;
    assert_eq!((sums(&gross).net, sums(&gross).tax, sums(&gross).total), (8_264, 1_735, 9_999));
    let mut free = sheet(Action::Invoice, &[("A", "1", "100", "21")]);
    free.payer = false;
    assert_eq!((sums(&free).tax, sums(&free).total), (0, 10_000));
    for bad in [("", "1", "1", "21"), ("A", "0", "1", "21"), ("A", "1", "x", "21"), ("A", "1", "1", "101"), ("A", "1,2345", "1", "21"), ("A", "-1", "1", "21")] {
        assert!(totals(&sheet(Action::Invoice, &[bad]), true).is_err(), "{bad:?}");
    }
    assert!(totals(&sheet(Action::Invoice, &[]), true).is_err());
}

#[test]
fn nalez_large_amount_still_makes_an_invoice() {
    let qr = |s: &Sheet| payment(s, &totals(s, true).unwrap(), true).unwrap();
    let small = sheet(Action::Invoice, &[("A", "1", "100", "21")]);
    assert_eq!(qr(&small).unwrap(), "SPD*1.0*ACC:CZ6508000000192000145399*AM:121.00*CC:CZK*DT:20260715*X-VS:2026001*MSG:FAKTURA 2026-001");
    assert!(remarks(&small, &totals(&small, true).unwrap(), true).is_empty());
    let last = sheet(Action::Invoice, &[("A", "1", "9999999,99", "0")]);
    assert!(qr(&last).unwrap().contains("*AM:9999999.99*"));
    let large = sheet(Action::Invoice, &[("A", "1", "10000000", "0")]);
    assert_eq!(qr(&large), None);
    assert_eq!(remarks(&large, &totals(&large, true).unwrap(), true).len(), 1);
    assert_eq!(check_pdf(&pdf(&large, false).unwrap()), 1);
    let mut spaced = small.clone();
    spaced.account = "19 - 2000145399 / 0800".into();
    assert_eq!(qr(&spaced), qr(&small));
    spaced.account = "19-2000145398/0800".into();
    assert!(pdf(&spaced, false).is_err());
}

#[test]
fn nalez_text_never_reads_a_file_and_bad_characters_are_named() {
    let mut s = sheet(Action::Invoice, &[("A", "1", "1", "21")]);
    s.note = "LOGO=/etc/passwd\nACC=x\nROUND=1".into();
    assert_eq!(check_pdf(&pdf(&s, false).unwrap()), 1);
    s.note = "漢".into();
    assert!(pdf(&s, false).unwrap_err().contains("漢"));
    s.note.clear();
    s.logo = Some("/etc/passwd".into());
    assert!(pdf(&s, false).is_err());
    let save = |action, text: &str| {
        let dir = tempfile::tempdir().unwrap();
        let plan = Plan { action, text: text.into() };
        pdf::save(&plan, false, &AtomicBool::new(false), dir.path()).map(|p| check_pdf(&std::fs::read(p).unwrap()))
    };
    let long = "Nejneobhospodařovávatelnějšímu a ještě mnohem delšímu názvu firmy s ručením omezeným";
    assert_eq!(save(Action::Card, &format!("{long}\n{long}")), Ok(1));
    assert!(save(Action::Card, &[long; 30].join("\n")).is_err());
    assert_eq!(save(Action::Labels, &format!("{long}\n{long}")), Ok(1));
    assert_eq!(save(Action::Labels, &["Eva Malá\nBrno"; 25].join("\n\n")), Ok(2));
}

#[test]
fn numbers_follow() {
    assert_eq!(following("2026-001", 2026), "2026-002");
    assert_eq!(following("2026-099", 2027), "2027-001");
    assert_eq!(following("FV2026/0999", 2026), "FV2026/1000");
    assert_eq!(following("17", 2026), "18");
    assert_eq!(following("", 2026), "2026-001");
    assert_eq!(following("abc", 2026), "2026-001");
}

#[test]
fn banking() {
    let run = |action, text: &str| apply(&Plan { action, text: text.into() }, true);
    assert!(run(Action::Iban, "GB82 WEST 1234 5698 7654 33").is_err());
    assert!(run(Action::Account, "19-2000145398/0800").is_err());
    assert!(run(Action::Ico, "27074359").is_err());
}

#[test]
fn seeded_malformed_inputs() {
    robustness(&simple(), apply);
}

#[test]
fn nalez_iban_lengths_follow_the_registry() {
    // Published examples of the SWIFT IBAN registry.
    for iban in [
        "DO28BAGR00000001212453611324", "RS35260005601001611379", "ME25505000012345678951", "MK07250120000058984",
        "KZ86125KZT5004100100", "LB62099900000001001901229114", "EG380019000500000000263180002",
        "SI56263300012039086", "GT82TRAJ01020000001210029690", "NO9386011117947", "MT84MALT011000012345MTLCAST001S",
        "SK3112000000198742637541", "PL61109010140000071219812874", "SC18SSCB11010000000000001497USD",
        "LC55HEMM000100010012001200023015", "BE68539007547034", "CH9300762011623852957",
    ] {
        assert_eq!(bank::iban(iban).as_deref(), Some(iban));
        assert!(bank::iban(&iban[..iban.len() - 1]).is_none());
    }
    assert!(bank::iban("ZZ28BAGR00000001212453611324").is_none());
}
#[test]
fn nalez_account_ignores_spaces() {
    assert_eq!(bank::account(" 19 - 2000145399 / 0800 "), bank::account("19-2000145399/0800"));
    assert!(bank::account("19-2000145399/0800").is_some());
}
