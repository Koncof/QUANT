use super::*;
use crate::form::{examples, packed};
fn get(action: Action, values: &[&str]) -> Result<String, String> {
    apply(&Plan { action, text: packed(&values.iter().map(|v| vec![vec![v.to_string()]]).collect::<Vec<_>>()) }, true)
}

#[test]
fn known_answers() {
    use Action::*;
    let tags = get(Suggest, &["Pečeme domácí chleba. Domácí chleba s kváskem voní, pečení v Brně. #už @kdo https://a.cz/xyz", "4", "keep"]).unwrap();
    assert_eq!(tags, "#DomácíChleba #domácí #chleba #brně");
    assert!(get(Suggest, &["Příliš žluťoučký", "5", "plain"]).unwrap().contains("#zlutoucky"));
    assert_eq!(get(Blank, &["2800", "3"]).unwrap(), "\u{2800}\u{2800}\u{2800}");
    assert!(get(Palindrome, &["Jelenovi pivo nelej"]).unwrap().starts_with("Yes, it is"));
    assert!(get(Palindrome, &["Kobyla má malý bok"]).unwrap().starts_with("Yes, if accents"));
    assert!(get(Palindrome, &["QUANT"]).unwrap().starts_with("No"));
    assert_eq!(get(Forms, &["nfc", "r\u{30c}"]).unwrap(), "ř");
    assert_eq!(get(Forms, &["nfkc", "①ﬁ"]).unwrap(), "1fi");
    assert_eq!(get(Table, &["right", "a|b;c;;;\n1;22222;;;"]).unwrap(), "| a\\|b | c     |\n| ---: | ----: |\n| 1    | 22222 |");
    let feed = get(Feed, &["<rss><channel><title>T</title><item><title>A &amp; B</title><link>https://a/1</link><pubDate>Sat, 26 Dec 2026 10:00:00 +0100</pubDate><description>&lt;b&gt;x&lt;/b&gt; y</description></item></channel></rss>"]).unwrap();
    assert_eq!(feed, "T\n\nA & B\n2026-12-26  https://a/1\nx y");
    let atom = get(Feed, &["<feed xmlns='http://www.w3.org/2005/Atom'><title>F</title><entry><title>E</title><link rel='self' href='no'/><link href='https://b/2'/><updated>2026-01-02T03:04:05Z</updated></entry></feed>"]).unwrap();
    assert!(atom.contains("E\n2026-01-02  https://b/2"), "{atom}");
    assert!(get(Feed, &["<!DOCTYPE x [<!ENTITY a 'b'>]><rss/>"]).is_err());
    assert!(get(Rich, &["<h2>N</h2><p>a <b>b</b></p>"]).unwrap().contains("## N"));
}
#[test]
fn pages_cannot_carry_scripts() {
    let page = get(Action::Links, &["<script>alert(1)</script>", "\"><img>", "Web;example.org\nMail;a@b.cz\nTel;+420 123", "#000000", "#ffffff"]).unwrap();
    assert!(!page.contains("<script") && !page.contains("<img"));
    for part in ["href=\"https://example.org/\"", "href=\"mailto:a@b.cz\"", "href=\"tel:+420123\""] {
        assert!(page.contains(part), "{part} {page}");
    }
    assert!(get(Action::Links, &["A", "", "x;javascript:alert(1)", "#000000", "#ffffff"]).is_err());
    assert!(get(Action::Signature, &["A", "", "", "", "", "data:text/html,x", "#000000"]).is_err());
}
#[test]
fn shapes_and_zones() {
    let text = examples(ITEMS).into_iter().find(|e| e.0 == Action::Map).unwrap().1;
    let out = apply(&Plan { action: Action::Map, text: text.clone() }, true).unwrap();
    assert!(out.starts_with("points: 1, lines: 0, areas: 1\nLongitude 14.3–14.6, latitude 50–50.2"), "{out}");
    assert!(resvg::usvg::Tree::from_data(map::svg(&text).unwrap().as_bytes(), &Default::default()).is_ok());
    assert!(get(Action::Map, &["{\"type\":\"Point\"}"]).is_err());
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.png");
    image::RgbImage::new(540, 960).save(&file).unwrap();
    assert_eq!(get(Action::Zones, &[file.to_str().unwrap(), "tiktok"]).unwrap(), "435 × 675 px\nStarts from the left 30 px, from the top 75 px");
}
#[test]
fn malformed_inputs() {
    robustness(&examples(ITEMS), apply);
}
