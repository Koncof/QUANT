use super::*;

fn sample(options: [&str; 3], en: bool) -> (lopdf::Document, Vec<u8>, String) {
    let data = include_bytes!("../samples/ukazka.pptx");
    let cancel = AtomicBool::new(false);
    let (pdf, report) = deck(&container::read(data, &cancel).unwrap(), &container::media(data, &cancel), options, en, &cancel).unwrap();
    (lopdf::Document::load_mem(&pdf).unwrap(), pdf, report)
}

#[test]
fn slides_become_pages() {
    let (doc, pdf, report) = sample(["", "no", "after"], false);
    let pages: Vec<_> = doc.get_pages().into_values().collect();
    // Four slides, the hidden one is left out, and one page of notes.
    assert_eq!(pages.len(), 5, "{report}");
    let text = |i: usize| crate::pdf_text::text(&doc, pages[i]).split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(text(0).contains("Příliš žluťoučký kůň") && text(0).contains("Podnadpis"), "{}", text(0));
    assert!(text(1).contains("Poznámky ke snímku 1") && text(1).contains("Druhý řádek."));
    assert!(text(2).contains("Seznam věcí") && text(2).contains("• První bod"), "{}", text(2));
    assert!(text(4).contains("Město") && text(4).contains("řádek 3/1"));
    assert!(report.starts_with("Snímků 4, stránek 5") && report.contains("Grafy  snímek 4"), "{report}");
    // Nothing may leave the slide.
    for page in &pages {
        let [_, _, w, h] = crate::pdf_edit::frame(&doc, *page);
        assert!((w - 960.).abs() < 0.5 && (h - 540.).abs() < 0.5);
        for g in crate::pdf_text::glyphs(&doc, *page) {
            let (x, y) = crate::pdf_text::place(&g);
            assert!(x > 0. && x < w && y > 0. && y < h, "{:?} {x} {y}", g.text);
        }
    }
    if let Ok(path) = std::env::var("QUANT_SLIDES") {
        std::fs::write(path, pdf).unwrap();
    }
    assert_eq!(sample(["2-3", "no", "none"], true).0.get_pages().len(), 2);
    assert_eq!(sample(["", "yes", "end"], true).0.get_pages().len(), 6);
}

/// Damaged and made up files never stop the application.
#[test]
fn odd_files_end_well() {
    use rand::{Rng, SeedableRng};
    let cancel = AtomicBool::new(false);
    let data = include_bytes!("../samples/ukazka.pptx");
    let (parts, media) = (container::read(data, &cancel).unwrap(), container::media(data, &cancel));
    let mut rng = rand::rngs::StdRng::seed_from_u64(7);
    let numbers = regex::Regex::new(r#""-?\d+""#).unwrap();
    for _ in 0..60 {
        let mut parts = parts.clone();
        for (name, text) in &mut parts {
            if name.contains("slides/") || name.contains("Master") {
                let changed = numbers.replace_all(text, |c: &regex::Captures| match rng.gen_range(0..40) { 0 => "\"0\"".into(), 1 => "\"-1\"".into(), 2 => "\"99999999999999\"".into(), 3 => "\"NaN\"".into(), _ => c[0].to_owned() }).into_owned();
                *text = changed;
            }
        }
        if rng.gen_bool(0.3) {
            let name = parts.keys().nth(rng.gen_range(0..parts.len())).unwrap().clone();
            parts.remove(&name);
        }
        let _ = deck(&parts, &media, ["", "yes", "end"], true, &cancel);
    }
    assert_eq!(number("romanUcPeriod", 14), "XIV.");
    assert_eq!(number("alphaLcParenR", 28), "bb)");
}
