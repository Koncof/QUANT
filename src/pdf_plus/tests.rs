use super::*;
use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use std::sync::atomic::AtomicBool;

fn make_text_pdf(pages_lines: &[Vec<(&str, f32, f32)>], with_metadata: bool) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let tree = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let mut kids = Vec::new();
    for (pidx, lines) in pages_lines.iter().enumerate() {
        let mut ops = String::from("BT /F1 12 Tf ");
        for (txt, x, y) in lines {
            let escaped = txt.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)");
            ops.push_str(&format!("1 0 0 1 {x:.1} {y:.1} Tm ({escaped}) Tj "));
        }
        ops.push_str("ET");
        let content_id = doc.add_object(Stream::new(Dictionary::new(), ops.into_bytes()));
        let mut page = dictionary! {
            "Type" => "Page",
            "Parent" => tree,
            "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
            "Contents" => content_id,
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => font_id } },
        };
        if with_metadata && pidx == 0 {
            let comment = doc.add_object(dictionary! {
                "Type" => "Annot",
                "Subtype" => "Text",
                "Rect" => vec![100.into(), 700.into(), 120.into(), 720.into()],
                "T" => Object::String(b"Jan Novak".to_vec(), lopdf::StringFormat::Literal),
                "Contents" => Object::String(b"TAJNYKOMENTAR".to_vec(), lopdf::StringFormat::Literal),
            });
            let link = doc.add_object(dictionary! {
                "Type" => "Annot",
                "Subtype" => "Link",
                "Rect" => vec![50.into(), 650.into(), 200.into(), 670.into()],
                "A" => dictionary! {
                    "S" => "URI",
                    "URI" => Object::String(b"https://example.invalid/secret".to_vec(), lopdf::StringFormat::Literal),
                },
            });
            page.set("Annots", vec![comment.into(), link.into()]);
        }
        kids.push(Object::Reference(doc.add_object(page)));
    }
    doc.objects.insert(tree, dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => pages_lines.len() as i64 }.into());
    let mut catalog = dictionary! { "Type" => "Catalog", "Pages" => tree };
    if with_metadata {
        let info_id = doc.add_object(dictionary! {
            "Title" => Object::String(b"Smlouva TAJNYTITUL".to_vec(), lopdf::StringFormat::Literal),
            "Author" => Object::String(b"TajnyAutor".to_vec(), lopdf::StringFormat::Literal),
        });
        doc.trailer.set("Info", info_id);
        let xmp = doc.add_object(Stream::new(
            dictionary! { "Type" => "Metadata", "Subtype" => "XML" },
            b"<x:xmpmeta>TAJNYXMP</x:xmpmeta>".to_vec(),
        ));
        catalog.set("Metadata", xmp);
        let ef_stream = doc.add_object(Stream::new(
            dictionary! { "Type" => "EmbeddedFile" },
            b"SECRET ATTACHMENT TAJNYPRILOHA".to_vec(),
        ));
        let fspec = doc.add_object(dictionary! {
            "Type" => "Filespec",
            "F" => Object::String(b"tajny.txt".to_vec(), lopdf::StringFormat::Literal),
            "EF" => dictionary! { "F" => ef_stream },
        });
        catalog.set("Names", dictionary! {
            "EmbeddedFiles" => dictionary! {
                "Names" => vec![Object::String(b"tajny.txt".to_vec(), lopdf::StringFormat::Literal), fspec.into()]
            }
        });
    }
    let root = doc.add_object(catalog);
    doc.trailer.set("Root", root);
    let mut buf = Vec::new();
    doc.save_to(&mut buf).unwrap();
    buf
}

fn make_form_pdf() -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let tree = doc.new_object_id();
    let content_id = doc.add_object(Stream::new(Dictionary::new(), b"BT ET".to_vec()));
    let page_id = doc.new_object_id();
    let f_name = doc.add_object(dictionary! {
        "Type" => "Annot",
        "Subtype" => "Widget",
        "FT" => "Tx",
        "T" => Object::String(b"jmeno".to_vec(), lopdf::StringFormat::Literal),
        "V" => Object::String(b"".to_vec(), lopdf::StringFormat::Literal),
        "Rect" => vec![50.into(), 700.into(), 300.into(), 724.into()],
        "P" => page_id,
    });
    let f_agree = doc.add_object(dictionary! {
        "Type" => "Annot",
        "Subtype" => "Widget",
        "FT" => "Btn",
        "T" => Object::String(b"souhlas".to_vec(), lopdf::StringFormat::Literal),
        "V" => "Off",
        "AS" => "Off",
        "Rect" => vec![50.into(), 660.into(), 70.into(), 680.into()],
        "P" => page_id,
    });
    let f_city = doc.add_object(dictionary! {
        "Type" => "Annot",
        "Subtype" => "Widget",
        "FT" => "Ch",
        "Ff" => 131072,
        "T" => Object::String(b"mesto".to_vec(), lopdf::StringFormat::Literal),
        "Opt" => vec![
            Object::String(b"Praha".to_vec(), lopdf::StringFormat::Literal),
            Object::String(b"Brno".to_vec(), lopdf::StringFormat::Literal),
        ],
        "Rect" => vec![50.into(), 620.into(), 200.into(), 644.into()],
        "P" => page_id,
    });
    doc.objects.insert(page_id, dictionary! {
        "Type" => "Page",
        "Parent" => tree,
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        "Contents" => content_id,
        "Annots" => vec![f_name.into(), f_agree.into(), f_city.into()],
    }.into());
    doc.objects.insert(tree, dictionary! { "Type" => "Pages", "Kids" => vec![page_id.into()], "Count" => 1 }.into());
    let acro = doc.add_object(dictionary! {
        "Fields" => vec![f_name.into(), f_agree.into(), f_city.into()],
    });
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree, "AcroForm" => acro });
    doc.trailer.set("Root", root);
    let mut buf = Vec::new();
    doc.save_to(&mut buf).unwrap();
    buf
}

#[test]
fn true_redaction_removes_text_metadata_comments_and_attachments() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("secret.pdf");
    let raw = make_text_pdf(
        &[vec![
            ("Verejny text na strance", 60.0, 760.0),
            ("Rodne cislo TAJNYKOD99 konec", 60.0, 720.0),
        ]],
        true,
    );
    fs::write(&src, &raw).unwrap();

    // Sanity: before redaction, our checker MUST find every secret item.
    for word in ["TAJNYKOD99", "TAJNYKOMENTAR", "TAJNYTITUL", "TAJNYXMP", "TAJNYPRILOHA", "TajnyAutor"] {
        assert!(!redact::verify_absent(&raw, word).unwrap().is_empty(), "expected {word} in source");
    }

    let plan = Plan {
        action: Action::Redact,
        files: vec![src],
        redact_query: "TAJNYKOD99".into(),
        redact_all_pages: true,
        render_dpi: 120,
        ..Default::default()
    };
    let out = apply(&plan, dir.path(), false, &AtomicBool::new(false)).unwrap();
    assert_eq!(out.files.len(), 1);
    let redacted_bytes = fs::read(&out.files[0]).unwrap();

    // Independently decompress ALL objects & streams and verify NONE of the secrets exist.
    for word in [
        "TAJNYKOD99",
        "Verejny",
        "TAJNYKOMENTAR",
        "TAJNYTITUL",
        "TAJNYXMP",
        "TAJNYPRILOHA",
        "TajnyAutor",
        "example.invalid",
    ] {
        let leaks = redact::verify_absent(&redacted_bytes, word).unwrap();
        assert!(leaks.is_empty(), "leak found for {word}: {leaks:?}");
    }
    let out_doc = Document::load_mem(&redacted_bytes).unwrap();
    assert!(out_doc.trailer.get(b"Info").is_err());
    assert!(out_doc.catalog().unwrap().get(b"Metadata").is_err());
    assert!(out_doc.catalog().unwrap().get(b"Names").is_err());
}

#[test]
fn forms_inspect_fill_czech_and_flatten() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("form.pdf");
    fs::write(&src, make_form_pdf()).unwrap();
    let cancel = AtomicBool::new(false);

    let insp = apply(&Plan { action: Action::FormsInspect, files: vec![src.clone()], ..Default::default() }, dir.path(), false, &cancel).unwrap();
    assert!(insp.text.contains("jmeno="));
    assert!(insp.text.contains("souhlas="));
    assert!(insp.text.contains("Praha | Brno"));

    let fill_plan = Plan {
        action: Action::FormsFill,
        files: vec![src],
        form_values: "jmeno=Jiří Žlutý\nsouhlas=ano\nmesto=Brno".into(),
        form_flatten: false,
        ..Default::default()
    };
    let filled = apply(&fill_plan, dir.path(), false, &cancel).unwrap();
    let reinsp = apply(&Plan { action: Action::FormsInspect, files: filled.files.clone(), ..Default::default() }, dir.path(), false, &cancel).unwrap();
    assert!(reinsp.text.contains("Jiří Žlutý"), "got: {}", reinsp.text);
    assert!(reinsp.text.contains("souhlas=Yes"), "got: {}", reinsp.text);
    assert!(reinsp.text.contains("mesto=Brno"), "got: {}", reinsp.text);

    // Flatten removes AcroForm and Widget annotations.
    let flat = apply(
        &Plan {
            action: Action::FormsFill,
            files: filled.files,
            form_flatten: true,
            ..Default::default()
        },
        dir.path(),
        false,
        &cancel,
    )
    .unwrap();
    let fdoc = Document::load(&flat.files[0]).unwrap();
    assert!(fdoc.catalog().unwrap().get(b"AcroForm").is_err());
    let (_, pid) = fdoc.get_pages().into_iter().next().unwrap();
    assert!(fdoc.get_dictionary(pid).unwrap().get(b"Annots").is_err());
}

#[test]
fn outlines_split_by_bookmarks_split_by_size_and_links() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("book.pdf");
    let raw = make_text_pdf(
        &[
            vec![("Kapitola jedna", 50.0, 760.0)],
            vec![("Strana dva", 50.0, 760.0)],
            vec![("Kapitola dve", 50.0, 760.0)],
            vec![("Zaver", 50.0, 760.0)],
        ],
        true,
    );
    fs::write(&src, raw).unwrap();
    let cancel = AtomicBool::new(false);

    // Links & comments
    let lc = apply(&Plan { action: Action::LinksComments, files: vec![src.clone()], ..Default::default() }, dir.path(), false, &cancel).unwrap();
    assert!(lc.text.contains("https://example.invalid/secret"));
    assert!(lc.text.contains("TAJNYKOMENTAR"));

    // Edit & list bookmarks with Czech diacritics
    let edited = apply(
        &Plan {
            action: Action::BookmarksEdit,
            files: vec![src.clone()],
            bookmarks_text: "1|Úvodní kapitola|1\n2|Podkapitola|2\n1|Druhá část|3".into(),
            ..Default::default()
        },
        dir.path(),
        false,
        &cancel,
    )
    .unwrap();
    let listed = apply(&Plan { action: Action::BookmarksList, files: edited.files.clone(), ..Default::default() }, dir.path(), false, &cancel).unwrap();
    assert!(listed.text.contains("1|Úvodní kapitola|1"));
    assert!(listed.text.contains("2|Podkapitola|2"));
    assert!(listed.text.contains("1|Druhá část|3"));

    // Split by level 1 bookmarks -> 2 files
    let split = apply(&Plan { action: Action::SplitByBookmarks, files: edited.files, split_level: 1, ..Default::default() }, dir.path(), false, &cancel).unwrap();
    assert_eq!(split.files.len(), 2);

    // Split by size (tiny target -> oversize warning on single pages or multiple parts)
    let by_sz = apply(&Plan { action: Action::SplitBySize, files: vec![src], target_size_kb: 10, ..Default::default() }, dir.path(), false, &cancel).unwrap();
    assert!(!by_sz.files.is_empty());
}

#[test]
fn compare_search_tables_and_visual_transforms() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.pdf");
    let b = dir.path().join("b.pdf");
    fs::write(
        &a,
        make_text_pdf(
            &[
                vec![
                    ("Polozka", 50.0, 760.0), ("Mnozstvi", 200.0, 760.0), ("Cena", 350.0, 760.0),
                    ("Jablka", 50.0, 740.0), ("3", 200.0, 740.0), ("90", 350.0, 740.0),
                    ("Hrusky", 50.0, 720.0), ("2", 200.0, 720.0), ("70", 350.0, 720.0),
                ],
                vec![], // blank page
            ],
            false,
        ),
    )
    .unwrap();
    fs::write(&b, make_text_pdf(&[vec![("Jablka", 50.0, 740.0), ("99", 200.0, 740.0)]], false)).unwrap();
    let cancel = AtomicBool::new(false);

    // Compare
    let cmp = apply(&Plan { action: Action::Compare, files: vec![a.clone()], other_file: Some(b.clone()), render_dpi: 72, ..Default::default() }, dir.path(), false, &cancel).unwrap();
    assert!(cmp.text.contains("Strana 1"));
    assert!(!cmp.files.is_empty());

    // Multi search
    let srch = apply(&Plan { action: Action::SearchMulti, files: vec![a.clone(), b.clone()], search_query: "Jablka".into(), ..Default::default() }, dir.path(), false, &cancel).unwrap();
    assert!(srch.text.contains("a.pdf | s. 1"));
    assert!(srch.text.contains("b.pdf | s. 1"));

    // Tables to CSV
    let tbl = apply(&Plan { action: Action::TablesToCsv, files: vec![a.clone()], pages: "1".into(), ..Default::default() }, dir.path(), false, &cancel).unwrap();
    assert!(tbl.text.contains("Polozka,Mnozstvi,Cena"));
    assert!(tbl.text.contains("Jablka,3,90"));

    // Remove blank page
    let nb = apply(&Plan { action: Action::RemoveBlank, files: vec![a.clone()], ..Default::default() }, dir.path(), false, &cancel).unwrap();
    assert_eq!(Document::load(&nb.files[0]).unwrap().get_pages().len(), 1);

    // Visual transforms
    for act in [Action::Grayscale, Action::Invert, Action::ScanEffect, Action::Rasterize, Action::LongImage] {
        let out = apply(&Plan { action: act, files: vec![a.clone()], pages: "1".into(), render_dpi: 72, ..Default::default() }, dir.path(), false, &cancel).unwrap();
        assert_eq!(out.files.len(), 1);
    }

    // Letterhead underneath page
    let lh_png = dir.path().join("lh.png");
    image::RgbaImage::from_pixel(100, 140, image::Rgba([240, 248, 255, 255])).save(&lh_png).unwrap();
    let lh = apply(&Plan { action: Action::Letterhead, files: vec![a], other_file: Some(lh_png), pages: "1".into(), ..Default::default() }, dir.path(), false, &cancel).unwrap();
    assert_eq!(lh.files.len(), 1);
}

#[test]
fn weird_inputs_never_panic() {
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("bad.pdf");
    fs::write(&bad, b"%PDF-1.4\nGARBAGE\x00\xff").unwrap();
    let cancel = AtomicBool::new(false);
    for act in [Action::Redact, Action::FormsInspect, Action::BookmarksList, Action::LinksComments, Action::TablesToCsv, Action::RemoveBlank, Action::Grayscale] {
        let _ = apply(&Plan { action: act, files: vec![bad.clone()], ..Default::default() }, dir.path(), false, &cancel);
    }
    assert!(redact::verify_absent(b"not a pdf", "x").is_err());
    assert!(outline::parse_bookmarks("|||\n999||0\n1|ok|999999", 5).len() == 1);
}

#[test]
fn part_a_redact_refuses_partial_or_missing_phrase_and_scan() {
    let dir = tempfile::tempdir().unwrap();
    let out_dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("doc.pdf");
    fs::write(&src, make_text_pdf(&[vec![("Tajne HESLO1 konec", 60.0, 720.0)]], false)).unwrap();
    let cancel = AtomicBool::new(false);

    // One phrase exists, second does not -> must REFUSE and write zero files.
    let res = apply(
        &Plan {
            action: Action::Redact,
            files: vec![src],
            redact_query: "HESLO1\nNEEXISTUJICI".into(),
            ..Default::default()
        },
        out_dir.path(),
        false,
        &cancel,
    );
    let err = res.expect_err("must fail when any search phrase has 0 matches");
    assert!(err.contains("NEEXISTUJICI"), "err={err}");
    assert_eq!(fs::read_dir(out_dir.path()).unwrap().count(), 0, "must not save PDF on partial match");

    // Image-only (scan) PDF searched by text -> must refuse.
    let img = image::RgbaImage::from_pixel(100, 100, image::Rgba([255, 255, 255, 255]));
    let mut scan_doc = redact::build_image_pdf(&[(img, [0.0, 0.0, 595.0, 842.0])], false, 85).unwrap();
    let scan_path = dir.path().join("scan.pdf");
    fs::write(&scan_path, save_doc_bytes(&mut scan_doc).unwrap()).unwrap();
    let sres = apply(
        &Plan {
            action: Action::Redact,
            files: vec![scan_path],
            redact_query: "HESLO1".into(),
            ..Default::default()
        },
        out_dir.path(),
        false,
        &cancel,
    );
    assert!(sres.is_err(), "scan PDF must not claim text redaction succeeded");
    assert_eq!(fs::read_dir(out_dir.path()).unwrap().count(), 0);
}

#[test]
fn part_a_redact_rotated_crop_shifted_and_cross_run_matches() {
    let dir = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);

    // Build PDF with split runs, hyphen line break, ligature, and NFD diacritic.
    let mut doc = Document::with_version("1.7");
    let tree = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding"
    });
    let ops = "BT /F1 12 Tf \
        1 0 0 1 60 720 Tm (SEC) Tj 1 0 0 1 85 720 Tm (RET99) Tj \
        1 0 0 1 60 690 Tm (taj-) Tj 1 0 0 1 60 676 Tm (nykod) Tj \
        ET";
    let content_id = doc.add_object(Stream::new(Dictionary::new(), ops.as_bytes().to_vec()));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => tree,
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        "Contents" => content_id,
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => font_id } },
    });
    doc.objects.insert(tree, dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }.into());
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    doc.trailer.set("Root", root);
    let src = dir.path().join("split.pdf");
    fs::write(&src, save_doc_bytes(&mut doc).unwrap()).unwrap();

    let out = apply(
        &Plan {
            action: Action::Redact,
            files: vec![src],
            redact_query: "SECRET99\ntajnykod".into(),
            render_dpi: 120,
            ..Default::default()
        },
        dir.path(),
        false,
        &cancel,
    )
    .expect("must match across split runs and hyphen line break");
    let rb = fs::read(&out.files[0]).unwrap();
    assert!(redact::verify_absent(&rb, "SECRET99").unwrap().is_empty());
    assert!(redact::verify_absent(&rb, "tajnykod").unwrap().is_empty());

    // Rotations 0, 90, 180, 270 + CropBox + shifted MediaBox origin [100, 200, 500, 700]
    for (rot, crop) in [(0, false), (90, false), (180, false), (270, false), (0, true)] {
        let mut d = Document::with_version("1.7");
        let tr_id = d.new_object_id();
        let fid = d.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica"
        });
        let (x0, y0, x1, y1) = if crop { (100, 200, 500, 700) } else { (0, 0, 400, 600) };
        let tx = x0 + 50;
        let ty = y0 + 120;
        let stream_txt = format!("BT /F1 18 Tf 1 0 0 1 {tx} {ty} Tm (BLACKME) Tj ET");
        let cid = d.add_object(Stream::new(Dictionary::new(), stream_txt.into_bytes()));
        let mut pg = dictionary! {
            "Type" => "Page", "Parent" => tr_id,
            "MediaBox" => vec![x0.into(), y0.into(), x1.into(), y1.into()],
            "Rotate" => rot,
            "Contents" => cid,
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => fid } },
        };
        if crop {
            pg.set("CropBox", vec![(x0 + 20).into(), (y0 + 30).into(), (x1 - 20).into(), (y1 - 30).into()]);
        }
        let pid = d.add_object(pg);
        d.objects.insert(tr_id, dictionary! { "Type" => "Pages", "Kids" => vec![pid.into()], "Count" => 1 }.into());
        let rt = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => tr_id });
        d.trailer.set("Root", rt);
        let p = dir.path().join(format!("rot-{rot}-crop-{crop}.pdf"));
        fs::write(&p, save_doc_bytes(&mut d).unwrap()).unwrap();

        let res = apply(
            &Plan {
                action: Action::Redact,
                files: vec![p],
                redact_query: "BLACKME".into(),
                render_dpi: 120,
                ..Default::default()
            },
            dir.path(),
            false,
            &cancel,
        )
        .unwrap();
        let out_doc = Document::load(&res.files[0]).unwrap();
        let (pn, _) = page_ids(&out_doc)[0];
        let rendered = render::render_page(&res.files[0], &out_doc, pn, 120, &cancel).unwrap();
        let black_pixels = rendered.pixels().filter(|px| px[0] < 10 && px[1] < 10 && px[2] < 10).count();
        assert!(black_pixels > 500, "rot={rot} crop={crop}: expected black redaction rectangle, got {black_pixels} black px");
        // Check approximate center of the transformed BLACKME box is actually black!
        let [left, bottom, pw, ph] = crate::pdf_edit::frame(&d, pid);
        let u = (tx as f32 + 30.0 - left) / pw;
        let v = (ty as f32 + 6.0 - bottom) / ph;
        let (nx, ny) = match rot {
            90 => (v, u),
            180 => (1.0 - u, v),
            270 => (1.0 - v, 1.0 - u),
            _ => (u, 1.0 - v),
        };
        let cx = ((nx * rendered.width() as f32) as u32).min(rendered.width() - 1);
        let cy = ((ny * rendered.height() as f32) as u32).min(rendered.height() - 1);
        let px = rendered.get_pixel(cx, cy).0;
        assert!(px[0] < 10 && px[1] < 10 && px[2] < 10, "rot={rot} crop={crop}: pixel at ({cx},{cy}) is {px:?}, not black!");
    }
}

/// Needs Poppler: `QUANT_REAL_PDF=1 cargo test --lib real_redaction -- --ignored`.
/// Poppler alone says where the secret words are and whether they are covered.
#[test]
#[ignore = "needs poppler-utils"]
fn real_redaction_covers_the_words() {
    use std::process::Command;
    let dir = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);
    let secrets = ["850101/0012", "Novákem", "tajemství"];
    let make = |name: &str, bold: bool| {
        let mut p = crate::paperwork::pdf::Paper::new(595., 842., false).unwrap();
        for (i, line) in ["Smlouva s panem Janem Novákem, rodné číslo 850101/0012, bydliště Žďár", "WWWWWWWWWW iiiiiiiiii 850101/0012 WWWWWWWWWW iiiiiiiiii konec", "Malé písmo a tajemství uprostřed řádku", "Poslední řádek zůstává čitelný"].iter().enumerate() {
            p.text(60., 120. + i as f32 * 60., [12., 11., 7., 16.][i], [0.; 3], bold, line).unwrap();
        }
        let path = dir.path().join(name);
        fs::write(&path, p.finish().unwrap()).unwrap();
        path
    };
    let own = make("own.pdf", false);
    let mut files = vec![own.clone(), make("bold.pdf", true)];
    // The same page written by another program with its own fonts and encoding.
    let cairo = dir.path().join("cairo.pdf");
    assert!(Command::new("pdftocairo").arg("-pdf").args([&own, &cairo]).status().unwrap().success());
    files.push(cairo);
    for file in files.clone() {
        for turn in [90, 180, 270] {
            let mut doc = Document::load(&file).unwrap();
            let page = *doc.get_pages().values().next().unwrap();
            doc.get_object_mut(page).unwrap().as_dict_mut().unwrap().set("Rotate", turn);
            let path = file.with_extension(format!("{turn}.pdf"));
            doc.save(&path).unwrap();
            files.push(path);
        }
        for turn in [0, 90] {
            let mut doc = Document::load(&file).unwrap();
            let page = *doc.get_pages().values().next().unwrap();
            let page = doc.get_object_mut(page).unwrap().as_dict_mut().unwrap();
            page.set("MediaBox", vec![(-40).into(), (-70).into(), 700.into(), 900.into()]);
            page.set("CropBox", vec![30.into(), 350.into(), 560.into(), 800.into()]);
            page.set("Rotate", turn);
            let path = file.with_extension(format!("crop{turn}.pdf"));
            doc.save(&path).unwrap();
            files.push(path);
        }
    }
    let lock = crate::pdf_edit::Plan { action: crate::pdf_edit::Action::Lock, files: vec![own.clone()], new_password: "heslo".into(), ..Default::default() };
    let locked = crate::pdf_edit::run(&lock, dir.path(), false, &cancel).unwrap().remove(0);
    files.push(locked.clone());

    let check = |n: usize, file: &std::path::PathBuf| {
        let password = if *file == locked { "heslo" } else { "" };
        let words = Command::new("pdftotext").args(["-bbox", "-cropbox", "-upw", password]).arg(file).arg("-").output().unwrap();
        let words = String::from_utf8(words.stdout).unwrap();
        let find = regex::Regex::new(r#"<word xMin="([-\d.]+)" yMin="([-\d.]+)" xMax="([-\d.]+)" yMax="([-\d.]+)">([^<]*)</word>"#).unwrap();
        let places: Vec<([f32; 4], String)> = find.captures_iter(&words).map(|c| ([1, 2, 3, 4].map(|i| c[i].parse().unwrap()), c[5].to_owned())).collect();
        assert!(places.len() > 15, "{file:?} {words}");
        let out = dir.path().join(format!("out{n}"));
        let plan = Plan { action: Action::Redact, files: vec![file.clone()], password: password.into(), redact_query: secrets.join("\n"), redact_all_pages: true, render_dpi: 150, ..Default::default() };
        let done = apply(&plan, &out, false, &cancel).unwrap_or_else(|e| panic!("{file:?}: {e}"));
        let left = Command::new("pdftotext").arg(&done.files[0]).arg("-").output().unwrap();
        assert!(String::from_utf8_lossy(&left.stdout).trim().is_empty(), "text stayed in {file:?}");
        let shot = |file: &std::path::Path, name: &str| {
            let to = dir.path().join(format!("{name}{n}"));
            assert!(Command::new("pdftoppm").args(["-png", "-cropbox", "-r", "144", "-singlefile", "-upw", password]).arg(file).arg(&to).status().unwrap().success());
            image::open(to.with_extension("png")).unwrap().to_luma8()
        };
        let (before, after) = (shot(file, "a"), shot(&done.files[0], "b"));
        assert!(before.width().abs_diff(after.width()) <= 1 && before.height().abs_diff(after.height()) <= 1, "{file:?} {:?} {:?}", before.dimensions(), after.dimensions());
        // The renderer for computers without Poppler shows the same page.
        if password.is_empty() {
            let own = super::render::render_page_own(fs::read(file).unwrap(), 1, 2.).unwrap();
            let own = image::DynamicImage::ImageRgba8(own).to_luma8();
            assert!(before.width().abs_diff(own.width()) <= 1 && before.height().abs_diff(own.height()) <= 1, "{file:?} {:?} {:?}", before.dimensions(), own.dimensions());
            // Blocks of eight points forgive the edges of letters.
            let block = |img: &image::GrayImage, x: u32, y: u32| (0..64).map(|i| f32::from(img[(x + i % 8, y + i / 8)][0])).sum::<f32>() / 64.;
            let mut worst = 0_f32;
            for y in (0..before.height().min(own.height()) - 8).step_by(8) {
                for x in (0..before.width().min(own.width()) - 8).step_by(8) {
                    worst = worst.max((block(&before, x, y) - block(&own, x, y)).abs());
                }
            }
            assert!(worst < 70., "{file:?} {worst}");
        }
        let black = |b: &[f32; 4]| {
            let (mut dark, mut all) = (0, 0);
            for y in (b[1] * 2.) as u32..((b[3] * 2.) as u32).min(after.height()) {
                for x in (b[0] * 2.) as u32..((b[2] * 2.) as u32).min(after.width()) {
                    all += 1;
                    dark += (after[(x, y)][0] < 40) as u32;
                }
            }
            dark as f32 / all.max(1) as f32
        };
        let mut covered = 0;
        for (place, word) in &places {
            let share = black(place);
            if let Some(secret) = secrets.iter().find(|s| word.contains(**s)) {
                covered += 1;
                // Poppler counts the comma after the word in, and that is not secret.
                let least = if word == secret { 0.995 } else { 0.94 };
                assert!(share > least, "{file:?}: {word} is covered only from {share}");
            } else if ["Smlouva", "konec", "bydliště", "Poslední", "WWWWWWWWWW"].contains(&word.as_str()) {
                assert!(share < 0.6, "{file:?}: {word} was covered too ({share})");
            }
        }
        assert_eq!(covered, 4, "{file:?}");
    };
    // Each file is on its own, so they can be checked side by side.
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                while let Some((n, file)) = files.iter().enumerate().nth(next.fetch_add(1, std::sync::atomic::Ordering::SeqCst)) {
                    check(n, file);
                }
            });
        }
    });
    eprintln!("checked {} files", files.len());
}

/// Everything lands where the reader sees it, also on a turned and cut page.
#[test]
fn drawings_land_where_they_were_put() {
    use super::draw::{Mark, PENS, Pen};
    let dir = tempfile::tempdir().unwrap();
    for angle in [0, 90, 180, 270] {
        let path = dir.path().join(format!("a{angle}.pdf"));
        let mut p = crate::paperwork::pdf::Paper::new(595., 842., false).unwrap();
        p.text(100., 100., 12., [0., 0., 0.], false, "Původní").unwrap();
        let mut doc = Document::load_mem(&p.finish().unwrap()).unwrap();
        let id = doc.get_pages()[&1];
        let page = doc.get_dictionary_mut(id).unwrap();
        page.set("Rotate", angle);
        page.set("CropBox", vec![20.into(), 30.into(), 520.into(), 730.into()]);
        doc.save(&path).unwrap();
        let mut plan = Plan { action: Action::Draw, files: vec![path], ..Default::default() };
        assert!(apply(&plan, dir.path(), true, &AtomicBool::new(false)).is_err());
        plan.marks = PENS.iter().map(|(pen, _, _)| Mark { page: 1, pen: *pen, points: vec![(0.25, 0.25), (0.5, 0.5)], text: "Žluť\nřádek".into(), color: [255, 0, 0], size: 12. }).collect();
        plan.marks.push(Mark { page: 1, pen: Pen::Free, points: vec![(0.9, 0.9)], size: 3., ..Default::default() });
        plan.marks.push(Mark { page: 9, pen: Pen::Line, points: vec![(0., 0.), (1., 1.)], size: 3., ..Default::default() });
        let out = apply(&plan, dir.path(), true, &AtomicBool::new(false)).unwrap();
        let doc = Document::load(&out.files[0]).unwrap();
        let id = doc.get_pages()[&1];
        assert!(crate::pdf_text::text(&doc, id).contains("Původní"));
        // The frame of the shapes in the coordinates of the paper.
        let content = String::from_utf8_lossy(&doc.get_page_content(id)).into_owned();
        let (w, h) = if angle % 180 == 90 { (700., 500.) } else { (500., 700.) };
        assert!(content.contains(&format!("{:.2} {:.2} {:.2} {:.2} re S", w * 0.25, h * 0.5, w * 0.25, h * 0.25)), "{content}");
        assert_eq!(content.matches(" gs ").count(), 9);
    }
    let plan = Plan { action: Action::Draw, files: vec![dir.path().join("a0.pdf")], marks: vec![Mark { page: 1, points: vec![(0., 0.)], text: "漢".into(), size: 9., ..Default::default() }], ..Default::default() };
    assert!(apply(&plan, dir.path(), true, &AtomicBool::new(false)).unwrap_err().contains('漢'));
}
