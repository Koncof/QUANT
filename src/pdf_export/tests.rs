use super::*;
use lopdf::{Document, Object, Stream, dictionary};
use std::{fs, io::Read};
use zip::ZipArchive;

fn cancel() -> AtomicBool {
    AtomicBool::new(false)
}

fn sample_structured_pdf(path: &Path) {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let f_id = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });

    // Embed a tiny 4x4 RGB Flate image.
    let raw_px = vec![220u8, 60, 40].repeat(16);
    let mut img_stream = Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => 4,
            "Height" => 4,
            "ColorSpace" => "DeviceRGB",
            "BitsPerComponent" => 8,
        },
        raw_px,
    );
    let _ = img_stream.compress();
    let img_id = doc.add_object(img_stream);

    let p1_content = b"BT /F1 22 Tf 50 760 Td (Main Heading) Tj /F1 11 Tf 0 -30 Td (First body paragraph text here.) Tj 0 -24 Td (- Bullet item one) Tj 0 -16 Td (- Bullet item two) Tj ET q 80 0 0 80 50 560 cm /Im1 Do Q".to_vec();
    let c1 = doc.add_object(Stream::new(dictionary! {}, p1_content));
    let p1 = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => f_id }, "XObject" => dictionary! { "Im1" => img_id } },
        "Contents" => c1,
    });
    // Wide spread page (page 2)
    let p2_content = b"BT /F1 11 Tf 50 400 Td (Left spread page) Tj 450 0 Td (Right spread page) Tj ET".to_vec();
    let c2 = doc.add_object(Stream::new(dictionary! {}, p2_content));
    let p2 = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), 1000.into(), 500.into()],
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => f_id } },
        "Contents" => c2,
    });
    let p3_content = b"BT /F1 11 Tf 50 700 Td (Third page text) Tj ET".to_vec();
    let c3 = doc.add_object(Stream::new(dictionary! {}, p3_content));
    let p3 = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => f_id } },
        "Contents" => c3,
    });

    doc.objects.insert(pages_id, dictionary! { "Type" => "Pages", "Kids" => vec![p1.into(), p2.into(), p3.into()], "Count" => 3 }.into());
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id, "Lang" => Object::String(b"en".to_vec(), lopdf::StringFormat::Literal) });
    doc.trailer.set("Root", cat);
    let info = doc.add_object(dictionary! { "Title" => Object::String(b"Demo Report".to_vec(), lopdf::StringFormat::Literal), "Author" => Object::String(b"Alice".to_vec(), lopdf::StringFormat::Literal) });
    doc.trailer.set("Info", info);
    doc.save(path).unwrap();
}

#[test]
fn convert_docx_html_md_epub_pptx_keep_structure() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("demo.pdf");
    let out = dir.path().join("out");
    sample_structured_pdf(&pdf);

    // DOCX
    let r = apply(&Plan { action: Action::PdfToDocx, files: vec![pdf.clone()], ..Default::default() }, &out, true, &cancel()).unwrap();
    assert!(r.warning.is_some());
    let mut za = ZipArchive::new(fs::File::open(&r.files[0]).unwrap()).unwrap();
    let mut doc_xml = String::new();
    za.by_name("word/document.xml").unwrap().read_to_string(&mut doc_xml).unwrap();
    assert!(doc_xml.contains("Heading1") && doc_xml.contains("Main Heading") && doc_xml.contains("Bullet item one") && doc_xml.contains("r:embed="));
    assert!(za.by_name("word/media/img_1.png").is_ok());

    // HTML
    let r = apply(&Plan { action: Action::PdfToHtml, files: vec![pdf.clone()], ..Default::default() }, &out, true, &cancel()).unwrap();
    assert!(r.text.contains("<h1>Main Heading</h1>") && r.text.contains("<ul>") && r.text.contains("<li>Bullet item one</li>") && r.text.contains("data:image/png;base64,"));

    // Markdown
    let r = apply(&Plan { action: Action::PdfToMarkdown, files: vec![pdf.clone()], ..Default::default() }, &out, true, &cancel()).unwrap();
    assert!(r.text.contains("# Main Heading") && r.text.contains("- Bullet item one") && r.text.contains("![Page 1]("));
    assert!(r.files.len() >= 2);

    // EPUB 3 (mimetype first & Stored!)
    let r = apply(&Plan { action: Action::PdfToEpub, files: vec![pdf.clone()], epub_lang: "cs".into(), ..Default::default() }, &out, false, &cancel()).unwrap();
    let mut ez = ZipArchive::new(fs::File::open(&r.files[0]).unwrap()).unwrap();
    let first = ez.by_index(0).unwrap();
    assert_eq!(first.name(), "mimetype");
    assert_eq!(first.compression(), zip::CompressionMethod::Stored);
    drop(first);
    let mut opf = String::new();
    ez.by_name("OEBPS/content.opf").unwrap().read_to_string(&mut opf).unwrap();
    assert!(opf.contains("Demo Report") && opf.contains("Alice"));

    // PPTX
    let r = apply(&Plan { action: Action::PdfToPptx, files: vec![pdf], pptx_dpi: 72, ..Default::default() }, &out, true, &cancel()).unwrap();
    let mut pz = ZipArchive::new(fs::File::open(&r.files[0]).unwrap()).unwrap();
    assert!(pz.by_name("ppt/slides/slide1.xml").is_ok() && pz.by_name("ppt/media/page1.jpg").is_ok());
    let mut notes = String::new();
    pz.by_name("ppt/notesSlides/notesSlide1.xml").unwrap().read_to_string(&mut notes).unwrap();
    assert!(notes.contains("Main Heading"));
}

#[test]
fn odd_even_spreads_compress_csv_permissions_and_inspect() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("demo.pdf");
    let out = dir.path().join("out");
    sample_structured_pdf(&pdf);

    // Odd / Even
    let odd = apply(&Plan { action: Action::ExtractOddEven, files: vec![pdf.clone()], odd_even: OddEvenMode::Odd, ..Default::default() }, &out, false, &cancel()).unwrap();
    assert_eq!(Document::load(&odd.files[0]).unwrap().get_pages().len(), 2);
    let even = apply(&Plan { action: Action::ExtractOddEven, files: vec![pdf.clone()], odd_even: OddEvenMode::Even, ..Default::default() }, &out, false, &cancel()).unwrap();
    assert_eq!(Document::load(&even.files[0]).unwrap().get_pages().len(), 1);

    // Split spreads (only page 2 is wide: 3 pages -> 4 pages!)
    let sp = apply(&Plan { action: Action::SplitSpreads, files: vec![pdf.clone()], spread_which: SpreadWhich::WideOnly, spread_cut_pct: 50, ..Default::default() }, &out, true, &cancel()).unwrap();
    let sp_doc = Document::load(&sp.files[0]).unwrap();
    assert_eq!(sp_doc.get_pages().len(), 4);
    let p2_id = *sp_doc.get_pages().get(&2).unwrap();
    let p3_id = *sp_doc.get_pages().get(&3).unwrap();
    let cb2 = sp_doc.get_dictionary(p2_id).unwrap().get(b"CropBox").unwrap().as_array().unwrap();
    let cb3 = sp_doc.get_dictionary(p3_id).unwrap().get(b"CropBox").unwrap().as_array().unwrap();
    assert_eq!(cb2[2].as_f32().unwrap(), 500.0);
    assert_eq!(cb3[0].as_f32().unwrap(), 500.0);

    // Rotation math check for 90°
    let (l, r) = ops::spread_half_boxes([0., 0., 500., 1000.], 90, 50.0);
    assert_eq!(l, [0., 0., 500., 500.]);
    assert_eq!(r, [0., 500., 500., 1000.]);

    // Compress to size: never writes larger than original!
    let orig_len = fs::metadata(&pdf).unwrap().len() as usize;
    let cmp = apply(&Plan { action: Action::CompressToSize, files: vec![pdf.clone()], target_kb: 10, ..Default::default() }, &out, true, &cancel()).unwrap();
    for f in &cmp.files {
        assert!((fs::metadata(f).unwrap().len() as usize) < orig_len);
    }

    // CSV to PDF with Czech diacritics
    let csv = apply(
        &Plan {
            action: Action::CsvToPdf,
            csv_text: "Jméno;Město;Poznámka\nPříliš žluťoučký kůň;Ústí nad Labem;1 250 Kč\nEva Malá;Brno;OK".into(),
            csv_delimiter: ';',
            csv_title: "Přehled klientů".into(),
            ..Default::default()
        },
        &out,
        false,
        &cancel(),
    )
    .unwrap();
    assert_eq!(Document::load(&csv.files[0]).unwrap().get_pages().len(), 1);

    // Restrict permissions: real /Encrypt dictionary + explicit warning
    let perm = apply(
        &Plan {
            action: Action::RestrictPermissions,
            files: vec![pdf.clone()],
            perm_allow_print: true,
            perm_allow_copy: false,
            perm_allow_modify: false,
            perm_allow_annotate: false,
            ..Default::default()
        },
        &out,
        false,
        &cancel(),
    )
    .unwrap();
    assert!(perm.warning.as_deref().unwrap_or("").contains("prosba") || perm.warning.as_deref().unwrap_or("").contains("PROSBA"));
    let perm_raw = fs::read(&perm.files[0]).unwrap();
    assert!(perm_raw.windows(b"/Encrypt".len()).any(|w| w == b"/Encrypt"));

    // Structure inspector
    let st = apply(&Plan { action: Action::StructureInspect, files: vec![pdf.clone()], ..Default::default() }, &out, true, &cancel()).unwrap();
    assert!(st.text.contains("PDF 1.5") && st.text.contains("Helvetica") && st.text.contains("NOT embedded") && st.text.contains("DeviceRGB"));

    // Accessibility check
    let acc = apply(&Plan { action: Action::AccessibilityCheck, files: vec![pdf], ..Default::default() }, &out, true, &cancel()).unwrap();
    assert!(acc.text.contains("[FAIL]") && acc.text.contains("[PASS]") && acc.warning.is_some());
}

#[test]
fn pages_become_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let pdf = dir.path().join("a.pdf");
    sample_structured_pdf(&pdf);
    let total = lopdf::Document::load(&pdf).unwrap().get_pages().len();
    for picture_format in ["jpg", "png", "webp"] {
        let plan = Plan { action: Action::PdfToPictures, files: vec![pdf.clone()], picture_format, pptx_dpi: 72, ..Default::default() };
        let out = apply(&plan, dir.path(), true, &cancel()).unwrap();
        assert_eq!(out.files.len(), total);
        let picture = image::open(&out.files[0]).unwrap().into_luma8();
        assert!(picture.width() > 500 && picture.pixels().any(|p| p[0] < 90) && picture.pixels().any(|p| p[0] > 240), "{picture_format}");
        let one = apply(&Plan { pages: "1".into(), ..plan }, dir.path(), true, &cancel()).unwrap();
        assert!(one.files.len() == 1 && one.files[0].extension().unwrap() == picture_format);
    }
}
