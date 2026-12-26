use super::*;

#[test]
fn examples_and_limits() {
    for (action, example) in crate::form::examples(ITEMS) {
        let expected = match action {
            Action::Sheets => "Data",
            Action::XlsxCsv => "Eva;42",
            Action::SheetPdf => "Eva",
            Action::SlidesPdf => "Slides 4",
            Action::XlsxJson => "\"Eva\"",
            Action::CreateXlsx => "Eva",
            Action::DocText => "Český text",
            Action::DocMd | Action::DocPdf => "# Český text",
            Action::CreateDoc => "Příběh",
            Action::Notebook => "# A",
            Action::Pdf => "kůň",
            Action::PdfMd => "Nadpis",
            Action::PdfHtml => "Ahoj",
            Action::Merge => "Dobrý den, Eva",
            Action::Email => "Test message",
            Action::Attachment => "file.txt",
        };
        let dir = tempfile::tempdir().unwrap();
        let mut plan = Plan {
            action,
            text: fixture(&example, dir.path()),
        };
        let value = apply(&plan, true).unwrap_or_else(|e| panic!("{action:?}: {e}"));
        assert!(value.contains(expected), "{action:?}: {value:?}, expected {expected:?}");
        assert!(apply(&plan, false).is_ok(), "{action:?}");
        for bad in [String::new(), "ž".repeat(if matches!(action, Action::PdfHtml | Action::PdfMd) { 10_000_001 } else { 32769 }), "a\0b".into()] {
            plan.text = bad;
            assert!(apply(&plan, false).is_err(), "{action:?}");
        }
    }
}

#[test]
fn seeded_malformed_inputs() {
    robustness(&crate::form::examples(ITEMS), apply);
}
fn fixture(example: &str, dir: &std::path::Path) -> String {
    if example.starts_with("/example.pptx") {
        let path = dir.join("example.pptx");
        std::fs::write(&path, include_bytes!("samples/ukazka.pptx")).unwrap();
        return example.replacen("/example.pptx", &path.display().to_string(), 1);
    }
    let name = example.lines().next().unwrap();
    if !name.starts_with("/example.") {
        return example.into();
    }
    let data=match name{
        "/example.xlsx"=>sheets::create("name;value\nEva;42").unwrap(),
        "/example.docx"=>documents::docx("# Český text").unwrap(),
        "/example.eml"=>b"Subject: Test message\r\nContent-Type: multipart/mixed; boundary=X\r\n\r\n--X\r\nContent-Type: text/plain\r\n\r\nHello\r\n--X\r\nContent-Disposition: attachment; filename=\"file.txt\"\r\n\r\nABC\r\n--X--\r\n".to_vec(),
        _=>panic!("Missing fixture"),
    };
    let path = dir.join(&name[1..]);
    std::fs::write(&path, data).unwrap();
    example.replacen(name, &path.to_string_lossy(), 1)
}

fn message() -> Vec<u8> {
    use std::io::{Cursor, Write};
    let mut file = cfb::CompoundFile::create(Cursor::new(vec![])).unwrap();
    let data: Vec<_> = "Příloha".encode_utf16().flat_map(u16::to_le_bytes).collect();
    file.create_stream("/__substg1.0_0037001F")
        .unwrap()
        .write_all(&data)
        .unwrap();
    file.create_storage("/__attach_version1.0_#00000000").unwrap();
    file.create_stream("/__attach_version1.0_#00000000/__substg1.0_37010102")
        .unwrap()
        .write_all(b"123")
        .unwrap();
    file.into_inner().into_inner()
}
#[test]
fn office_exports_and_formats() {
    let cancel = AtomicBool::new(false);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("input.msg");
    std::fs::write(&path, message()).unwrap();
    let eml = path.display().to_string();
    assert!(
        mail::solve(Action::Email, &eml, false, &cancel)
            .unwrap()
            .contains("Příloha")
    );
    let att = Plan {
        action: Action::Attachment,
        text: format!("{eml}\n1"),
    };
    assert_eq!(
        std::fs::read(save(&att, false, &cancel, dir.path()).unwrap()).unwrap(),
        b"123"
    );
    for (name, xml) in [
        ("content.xml", "<doc><body><text><p>Zkouška</p></text></body></doc>"),
        ("ppt/slides/slide1.xml", "<slide><sp><p><r><t>Zkouška</t></r></p></sp></slide>"),
    ] {
        let bytes = container::make(&[(name, xml)]).unwrap();
        assert_eq!(
            documents::extract(&container::read(&bytes, &cancel).unwrap(), false, &cancel).unwrap(),
            "Zkouška"
        )
    }
    let epub = container::make(&[
        ("META-INF/container.xml", "<rootfile full-path=\"book.opf\"/>"),
        (
            "book.opf",
            "<package><item id=\"a\" href=\"a.xhtml\"/><itemref idref=\"a\"/></package>",
        ),
        ("a.xhtml", "<html><p>Čtení</p></html>"),
    ])
    .unwrap();
    assert_eq!(
        documents::extract(&container::read(&epub, &cancel).unwrap(), true, &cancel).unwrap(),
        "Čtení"
    );
    assert!(container::xml("<!DOCTYPE x><x/>").is_none());
    for (action, s) in crate::form::examples(ITEMS) {
        let plan = Plan {
            action,
            text: fixture(&s, dir.path()),
        };
        let files = save(&plan, true, &cancel, dir.path()).unwrap();
        for path in files.lines() {
            assert!(Path::new(path).is_file())
        }
    }
}

#[test]
fn binary_readers_random_inputs() {
    use rand::{Rng, SeedableRng};
    let mut rng = rand::rngs::StdRng::seed_from_u64(20261226);
    let cancel = AtomicBool::new(false);
    let original = sheets::create("a;b\n1;2").unwrap();
    let msg = message();
    for i in 0..2000 {
        let mutate = |rng: &mut rand::rngs::StdRng, bytes: &[u8]| {
            let mut data = bytes.to_vec();
            if i % 2 == 0 {
                data.truncate(rng.gen_range(0..data.len()))
            }
            if !data.is_empty() {
                let k = rng.gen_range(0..data.len());
                data[k] = rng.r#gen();
            }
            data
        };
        if let Some(parts) = container::read(&mutate(&mut rng, &original), &cancel) {
            let _ = sheets::read(&parts, "", Action::XlsxCsv);
            let _ = documents::extract(&parts, true, &cancel);
        }
        let _ = mail::parse(&mutate(&mut rng, &msg), true);
        let _ = mail::parse(&mutate(&mut rng, b"Subject: abc\r\n\r\nExample"), true);
    }
}

#[test]
fn sheet_positions_and_roundtrips() {
    use rand::{Rng, SeedableRng};
    let mut rng = rand::rngs::StdRng::seed_from_u64(20261227);
    for _ in 0..100 {
        let csv = format!("a;b\n{};{}", rng.gen_range(1..100000), rng.gen_range(1..100000));
        let mut parts = container::read(&sheets::create(&csv).unwrap(), &AtomicBool::new(false)).unwrap();
        assert_eq!(
            sheets::read(&parts, "", Action::XlsxCsv)
                .unwrap()
                .trim()
                .replace("\r\n", "\n"),
            csv
        );
        let sheet = parts.get_mut("xl/worksheets/sheet1.xml").unwrap();
        *sheet = sheet.replace("\"B2\"", "\"A2\"");
        assert!(sheets::read(&parts, "", Action::XlsxCsv).is_none());
    }
}

#[test]
fn nalez_attachment_keeps_its_name() {
    for (name, saved) in [
        ("Smlouva o dílo.pdf", "Smlouva o dílo.pdf"),
        ("../../etc/passwd", "passwd.bin"),
        ("..\\..\\run.exe", "run.exe.bin"),
        ("CON.txt", "_CON.txt"),
        ("a:b*?.csv", "a_b__.csv"),
        ("  .. ", "attachment.bin"),
        ("fotka.JPG", "fotka.JPG"),
        ("faktura.pdf\u{202e}exe", "faktura.pdfexe.bin"),
    ] {
        assert_eq!(mail::safe_name(name), saved, "{name:?}");
    }
    assert!(mail::safe_name(&("ž".repeat(400) + ".pdf")).len() <= 160);
}

const W: &str = "xmlns:w=\"w\" xmlns:r=\"r\"";

/// A document as Czech Word writes it.
fn word() -> Vec<u8> {
    let p = |props: &str, runs: &str| format!("<w:p><w:pPr>{props}</w:pPr>{runs}</w:p>");
    let r = |props: &str, text: &str| format!("<w:r><w:rPr>{props}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>");
    let item = |id: u8, level: u8, text: &str| p(&format!("<w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{id}\"/></w:numPr>"), &r("", text));
    let cell = |text: &str| format!("<w:tc>{}</w:tc>", p("", &r("", text)));
    let body = [
        p("<w:pStyle w:val=\"Nadpis1\"/>", &r("<w:b/>", "Žluťoučký kůň")),
        p("", &(r("", "Text ") + &r("<w:b/>", "tučný ") + &r("<w:i/>", "šikmý") + &r("<w:b w:val=\"0\"/>", " a * hvězda, ") + "<w:hyperlink r:id=\"l1\">" + &r("", "odkaz") + "</w:hyperlink>")),
        item(1, 0, "první"),
        item(1, 1, "vnořený"),
        item(2, 0, "číslo"),
        format!("<w:tbl><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl>", cell("A"), cell("B|C"), cell("1"), cell("2")),
        p("", &r("", "1. ledna")),
    ].concat();
    container::make(&[
        ("word/document.xml", &format!("<w:document {W}><w:body>{body}</w:body></w:document>")),
        ("word/styles.xml", &format!("<w:styles {W}><w:style w:styleId=\"Nadpis1\"><w:name w:val=\"heading 1\"/></w:style></w:styles>")),
        ("word/numbering.xml", &format!("<w:numbering {W}><w:abstractNum w:abstractNumId=\"5\"><w:lvl w:ilvl=\"0\"><w:numFmt w:val=\"bullet\"/></w:lvl></w:abstractNum><w:abstractNum w:abstractNumId=\"6\"><w:lvl w:ilvl=\"0\"><w:numFmt w:val=\"decimal\"/></w:lvl></w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"5\"/></w:num><w:num w:numId=\"2\"><w:abstractNumId w:val=\"6\"/></w:num></w:numbering>")),
        ("word/_rels/document.xml.rels", "<Relationships><Relationship Id=\"l1\" Target=\"https://example.org/a_b\" TargetMode=\"External\"/></Relationships>"),
    ]).unwrap()
}

#[test]
fn documents_keep_their_structure() {
    let cancel = AtomicBool::new(false);
    let read = |data: &[u8], md| documents::extract(&container::read(data, &cancel).unwrap(), md, &cancel).unwrap();
    assert_eq!(read(&word(), true), "# Žluťoučký kůň\n\nText **tučný** *šikmý* a \\* hvězda, [odkaz](<https://example.org/a_b>)\n\n- první\n   - vnořený\n1. číslo\n\n| A | B\\|C |\n| --- | --- |\n| 1 | 2 |\n\n1\\. ledna");
    assert_eq!(read(&word(), false), "Žluťoučký kůň\n\nText tučný šikmý a * hvězda, odkaz\n\n- první\n  - vnořený\n\n1. číslo\n\nA\tB|C\n1\t2\n\n1. ledna");
    let odt = "<o xmlns:s=\"s\" xmlns:t=\"t\"><styles><s:style s:name=\"T1\"><s:text-properties font-weight=\"bold\"/></s:style><t:list-style s:name=\"L1\"><t:list-level-style-number/></t:list-style></styles><body><text><t:h t:outline-level=\"2\">Nadpis</t:h><t:p>a<t:span t:style-name=\"T1\">b</t:span><t:s t:c=\"2\"/>c</t:p><t:list t:style-name=\"L1\"><t:list-item><t:p>x</t:p><t:list><t:list-item><t:p>y</t:p></t:list-item></t:list></t:list-item></t:list></text></body></o>";
    assert_eq!(read(&container::make(&[("content.xml", odt)]).unwrap(), true), "## Nadpis\n\na**b**  c\n\n1. x\n   1. y");
    let slide = |title: &str| format!("<s><sp><nvPr><ph type=\"title\"/></nvPr><p><r><t>{title}</t></r></p></sp><sp><nvPr><ph idx=\"1\"/></nvPr><p><r><t>bod</t></r></p><p><pPr lvl=\"1\"/><r><rPr b=\"1\"/><t>níž</t></r></p></sp><sp><nvPr><ph type=\"sldNum\"/></nvPr><p><r><t>7</t></r></p></sp></s>");
    let deck = container::make(&[("ppt/slides/slide10.xml", &slide("Druhý")), ("ppt/slides/slide2.xml", &slide("První"))]).unwrap();
    assert_eq!(read(&deck, true), format!("# První\n\n- bod\n   - **níž**\n\n{}\n\n# Druhý\n\n- bod\n   - **níž**", word::NEXT));
}

/// The text of a new PDF is all there and stays on the paper.
#[test]
fn pages_hold_everything() {
    let cancel = AtomicBool::new(false);
    let read = |data: &[u8]| {
        let doc = lopdf::Document::load_mem(data).unwrap();
        let pages: Vec<_> = doc.get_pages().into_values().collect();
        for page in &pages {
            let [_, _, w, h] = crate::pdf_edit::frame(&doc, *page);
            for g in crate::pdf_text::glyphs(&doc, *page) {
                let (x, y) = crate::pdf_text::place(&g);
                assert!(x > 20. && x + crate::pdf_text::length(&g) < w - 20. && y > 20. && y < h - 20., "{:?} {x} {y}", g.text);
            }
        }
        let text: String = pages.iter().map(|p| crate::pdf_text::text(&doc, *p) + "\n").collect();
        (pages.len(), text, doc)
    };
    let long = "Nejneobhospodařovávatelnějšími ".repeat(30) + &"x".repeat(300);
    let md = format!("# Nadpis 😀 漢\n\nText **tučný *obojí*** `kód` ~~pryč~~ [odkaz](https://example.org).\\\nDalší řádek\n\n{long}\n\n1. a\n2. b\n   - c\n\n     odstavec\n\n> citát\n>\n> > druhý\n\n```\nfn main() {{\n    x\n}}\n```\n\n---\n\n| A | B |\n| :-- | --: |\n{}", (0..200).map(|i| format!("| řádek {i} | {long} |\n")).collect::<String>());
    let start = std::time::Instant::now();
    let (pages, text, doc) = read(&typeset::pdf(&md, false, &Default::default(), false, &cancel).unwrap());
    assert!(start.elapsed().as_secs() < 20 && pages > 100 && pages < 400, "{pages}");
    let flat: String = text.split_whitespace().collect();
    for word in ["Nadpis😀□", "tučnýobojíkódprycodkaz.".replace("pryc", "pryč").as_str(), "Dalšířádek", "1.a", "2.b", "•c", "odstavec", "citát", "druhý", "fnmain(){"] {
        assert!(flat.contains(word), "{word}: {}", flat.chars().take(200).collect::<String>());
    }
    assert!((0..200).all(|i| flat.contains(&format!("řádek{i}"))));
    let words = |s: &str| s.matches("Nejneobhospodařovávatelnějšími").count();
    assert!(words(&flat) >= 201 * 25, "{}", words(&flat));
    // The head of the table is on each of its pages.
    assert!(flat.matches("AB").count() > 50);
    assert!(doc.objects.values().any(|o| o.as_dict().is_ok_and(|d| d.has(b"URI"))) || doc.get_pages().values().any(|p| doc.get_dictionary(*p).unwrap().has(b"Annots")));
    // Many columns still fit.
    let wide = format!("|{}\n|{}\n|{}", " sloupec |".repeat(40), " --- |".repeat(40), " hodnota |".repeat(40));
    let (_, text, _) = read(&typeset::pdf(&wide, true, &Default::default(), true, &cancel).unwrap());
    assert_eq!(text.split_whitespace().collect::<String>().matches("hodnota").count(), 40 + text.split_whitespace().collect::<String>().matches("sloupec").count() - 40);
    assert!(text.matches("sloupec").count() < 50);
}

/// Whole files from a disk, with the days and hours of Excel.
#[test]
fn files_become_pdf() {
    let cancel = AtomicBool::new(false);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dopis.docx");
    std::fs::write(&path, word()).unwrap();
    let out = save(&Plan { action: Action::DocPdf, text: path.display().to_string() }, false, &cancel, dir.path()).unwrap();
    assert!(out.ends_with("dopis.pdf"));
    let book = container::make(&[
        ("xl/workbook.xml", "<workbook xmlns:r=\"r\"><sheets><sheet name=\"Prvni\" r:id=\"a\"/><sheet name=\"Druhy\" r:id=\"b\"/></sheets></workbook>"),
        ("xl/_rels/workbook.xml.rels", "<Relationships><Relationship Id=\"a\" Target=\"worksheets/sheet1.xml\"/><Relationship Id=\"b\" Target=\"worksheets/sheet2.xml\"/></Relationships>"),
        ("xl/styles.xml", "<styleSheet><numFmts><numFmt numFmtId=\"164\" formatCode=\"d. m. yyyy\"/><numFmt numFmtId=\"165\" formatCode=\"#,##0 &quot;Kč s DPH&quot;\"/></numFmts><cellXfs><xf numFmtId=\"0\"/><xf numFmtId=\"164\"/><xf numFmtId=\"165\"/><xf numFmtId=\"20\"/></cellXfs></styleSheet>"),
        ("xl/worksheets/sheet1.xml", "<worksheet><sheetData><row r=\"1\"><c r=\"A1\" t=\"inlineStr\"><is><t>Den</t></is></c><c r=\"B1\" t=\"inlineStr\"><is><t>Cena</t></is></c></row><row r=\"2\"><c r=\"A2\" s=\"1\"><v>46082.604166666664</v></c><c r=\"B2\" s=\"2\"><v>0.30000000000000004</v></c><c r=\"C2\" s=\"3\"><v>0.5</v></c></row></sheetData></worksheet>"),
        ("xl/worksheets/sheet2.xml", "<worksheet><sheetData><row r=\"1\"><c r=\"A1\"><v>7</v></c></row><row r=\"2\"><c r=\"A2\"><v>8</v></c></row></sheetData></worksheet>"),
    ]).unwrap();
    let path = dir.path().join("sesit.xlsx");
    std::fs::write(&path, book).unwrap();
    let text = path.display().to_string();
    let csv = apply(&Plan { action: Action::XlsxCsv, text: text.clone() }, false).unwrap();
    assert!(csv.contains("2026-03-01 14:30") && csv.contains("0.3") && !csv.contains("0.3000") && csv.contains("12:00"), "{csv}");
    let all = apply(&Plan { action: Action::SheetPdf, text: text.clone() }, false).unwrap();
    assert!(all.contains("# Prvni") && all.contains("# Druhy"));
    assert!(!apply(&Plan { action: Action::SheetPdf, text: format!("{text}\nDruhy") }, false).unwrap().contains("Prvni"));
    assert!(save(&Plan { action: Action::SheetPdf, text }, false, &cancel, dir.path()).unwrap().ends_with("sesit.pdf"));
}

/// LibreOffice and old Excel files hold the same table.
#[test]
fn other_workbooks_open() {
    let cancel = AtomicBool::new(false);
    let dir = tempfile::tempdir().unwrap();
    for (name, data) in [("a.ods", &include_bytes!("samples/sesit.ods")[..]), ("a.xls", include_bytes!("samples/sesit.xls")), ("a.xlsx", include_bytes!("samples/sesit.xlsx"))] {
        let path = dir.path().join(name);
        std::fs::write(&path, data).unwrap();
        let read = |action| apply(&Plan { action, text: path.display().to_string() }, false).unwrap_or_else(|e| panic!("{name} {e}"));
        assert!(read(Action::Sheets).starts_with("List1"), "{name}");
        let csv = read(Action::XlsxCsv);
        assert!(csv.starts_with("Jméno;Den;Cena\nEva Nováková;2026-03-01;42.5"), "{name} {csv}");
        assert!(save(&Plan { action: Action::SheetPdf, text: path.display().to_string() }, false, &cancel, dir.path()).unwrap().ends_with(".pdf"));
    }
}

/// The same letter saved by LibreOffice in both formats.
#[test]
fn letters_of_libreoffice_open() {
    let cancel = AtomicBool::new(false);
    for data in [&include_bytes!("samples/dopis.odt")[..], include_bytes!("samples/dopis.docx")] {
        let md = documents::extract(&container::read(data, &cancel).unwrap(), true, &cancel).unwrap();
        assert_eq!(md, "# Žluťoučký kůň\n\nText **tučný** a *šikmý*, [odkaz](<https://example.org/a_b>).\n\n## Seznamy\n\n- první\n- druhý\n   - vnořený\n1. jedna\n1. dvě\n\n| A | B |\n| --- | --- |\n| 1 | dvě slova |\n\nKonec.");
    }
}

#[test]
fn letters_show_the_important_parts() {
    let cancel = AtomicBool::new(false);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.eml");
    let read = |data: &str, en| {
        std::fs::write(&path, data).unwrap();
        mail::solve(Action::Email, &path.display().to_string(), en, &cancel).unwrap()
    };
    let both = "From: Eva <e@x.cz>\r\nTo: jan@x.cz\r\nSubject: =?utf-8?B?xb1sdcWlb3XEjWvDvQ==?=\r\nMIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nAhoj\r\n--b\r\nContent-Type: text/html\r\n\r\n<p>Ahoj <b>HTML</b></p>\r\n--b--\r\n";
    let out = read(both, false);
    assert!(out.starts_with("Od: Eva <e@x.cz>\nKomu: jan@x.cz\nPředmět: Žluťoučký\n") && out.contains("Ahoj") && !out.contains("HTML"), "{out}");
    assert!(read(both, true).starts_with("From: Eva"));
    let page = read("Subject: a\r\nContent-Type: text/html\r\n\r\n<style>x</style><p>Dobr&yacute; den</p>", false);
    assert!(page.contains("\nDobrý den") && !page.contains('<'), "{page}");
}

/// Pictures stand in their place, chapters have bookmarks and pages numbers.
#[test]
fn pictures_go_to_the_pdf() {
    let cancel = AtomicBool::new(false);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("obrazky.docx");
    std::fs::write(&path, include_bytes!("samples/obrazky.docx")).unwrap();
    let out = save(&Plan { action: Action::DocPdf, text: path.display().to_string() }, false, &cancel, dir.path()).unwrap();
    let doc = lopdf::Document::load(&out).unwrap();
    let count = |doc: &lopdf::Document| doc.objects.values().filter(|o| o.as_stream().is_ok_and(|s| s.dict.get(b"Subtype").is_ok_and(|t| t.as_name().is_ok_and(|n| n == b"Image")))).count();
    assert_eq!(count(&doc), 2);
    let toc = crate::pdf_plus::outline::read_bookmarks(&doc);
    assert_eq!(toc.iter().map(|t| (t.level, t.title.as_str())).collect::<Vec<_>>(), [(1, "Zpráva s obrázky"), (2, "Kapitola druhá"), (1, "Závěr")]);
    let pages: Vec<_> = doc.get_pages().into_values().collect();
    assert!(pages.len() > 1 && crate::pdf_text::text(&doc, pages[1]).contains(&format!("2 / {}", pages.len())));
    if let Ok(path) = std::env::var("QUANT_LETTER") {
        std::fs::copy(&out, path).unwrap();
    }
    // A page with a picture inside of it and one next to it.
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(30, 20, image::Rgba([200, 0, 0, 255])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    std::fs::write(dir.path().join("vedle.png"), &png).unwrap();
    use base64::Engine as _;
    let html = format!("<h1>Stránka</h1><p>a <img src=\"data:image/png;base64,{}\"> b</p><img src='vedle.png'><img src='../x.png' alt='chybí'>", base64::engine::general_purpose::STANDARD.encode(&png));
    let page = dir.path().join("a.html");
    std::fs::write(&page, &html).unwrap();
    for (text, pictures) in [(crate::form::packed(&[vec![vec![html.clone()]], vec![vec![String::new()]]]), 1), (crate::form::packed(&[vec![vec![String::new()]], vec![vec![page.display().to_string()]]]), 2)] {
        let out = save(&Plan { action: Action::PdfHtml, text }, false, &cancel, dir.path()).unwrap();
        assert_eq!(count(&lopdf::Document::load(&out).unwrap()), pictures);
    }
}
