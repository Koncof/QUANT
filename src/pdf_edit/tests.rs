use super::*;

/// A file whose pages draw `Page 1`, `Page 2` and so on. The size and the
/// resources are inherited from the page tree.
pub fn sample(path: &Path, count: i64) {
    let mut doc = Document::with_version("1.5");
    let tree = doc.new_object_id();
    let font = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });
    let kids: Vec<Object> = (1..=count)
        .map(|n| {
            let draw = format!("BT /F1 40 Tf 60 400 Td (Page {n}) Tj ET");
            let content = doc.add_object(Stream::new(Dictionary::new(), draw.into_bytes()));
            doc.add_object(dictionary! { "Type" => "Page", "Parent" => tree, "Contents" => content }).into()
        })
        .collect();
    // The first page links to the last one.
    let (first, last) = (kids[0].as_reference().unwrap(), kids[kids.len() - 1].clone());
    let link = dictionary! { "Type" => "Annot", "Subtype" => "Link", "Rect" => vec![0.into(), 0.into(), 9.into(), 9.into()], "Dest" => vec![last, "Fit".into()] };
    doc.get_dictionary_mut(first).unwrap().set("Annots", vec![link.into()]);
    doc.objects.insert(tree, dictionary! {
        "Type" => "Pages", "Kids" => kids, "Count" => count,
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
    }.into());
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    doc.trailer.set("Root", root);
    doc.save(path).unwrap();
}

/// The page numbers that a file shows, read from its drawing.
fn shown(path: &Path, password: &str) -> Vec<u32> {
    let doc = open(path, password).unwrap();
    doc.get_pages()
        .values()
        .map(|id| {
            assert!(inherited(&doc, *id, b"Resources").is_some());
            assert_eq!(frame(&doc, *id), [0., 0., 595., 842.]);
            let text = String::from_utf8_lossy(&doc.get_page_content(*id)).into_owned();
            text.split("(Page ").nth(1).unwrap().split(')').next().unwrap().parse().unwrap()
        })
        .collect()
}

struct Setup {
    dir: tempfile::TempDir,
    plan: Plan,
}
impl Setup {
    fn new(action: Action, count: i64) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("a.pdf");
        sample(&src, count);
        Self { plan: Plan { action, files: vec![src], ..Default::default() }, dir }
    }
    fn run(&self) -> Result<Vec<PathBuf>> {
        run(&self.plan, &self.dir.path().join("out"), true, &AtomicBool::new(false))
    }
}

#[test]
fn page_lists() {
    assert_eq!(pages("1-3, 5", 6).unwrap(), [1, 2, 3, 5]);
    assert_eq!(pages("4-", 6).unwrap(), [4, 5, 6]);
    assert_eq!(pages("-2; 6–5", 6).unwrap(), [1, 2, 6, 5]);
    assert_eq!(pages(" ", 3).unwrap(), [1, 2, 3]);
    for bad in ["0", "7", "1-9", "x", "-", "1-2-3", ","] {
        assert!(pages(bad, 6).is_err(), "{bad}");
    }
}

#[test]
fn picks_and_orders_pages() {
    for (action, text, want) in [
        (Action::Extract, "3, 1, 1", vec![3, 1, 1]),
        (Action::Delete, "2-3", vec![1, 4]),
        (Action::Order, "4, 2", vec![4, 2, 1, 3]),
    ] {
        let mut s = Setup::new(action, 4);
        s.plan.pages = text.into();
        assert_eq!(shown(&s.run().unwrap()[0], ""), want, "{action:?}");
    }
    let mut s = Setup::new(Action::Delete, 2);
    s.plan.pages = "1-2".into();
    assert_eq!(s.run().unwrap_err(), "pdf-empty");
}

#[test]
fn removed_pages_leave_nothing_behind() {
    let mut s = Setup::new(Action::Delete, 4);
    s.plan.pages = "4".into();
    let doc = open(&s.run().unwrap()[0], "").unwrap();
    for object in doc.objects.values() {
        if let Object::Stream(stream) = object {
            let data = stream.decompressed_content().unwrap_or_else(|_| stream.content.clone());
            assert!(!String::from_utf8_lossy(&data).contains("Page 4"));
        }
    }
}

#[test]
fn merges_files_and_pictures() {
    let mut s = Setup::new(Action::Merge, 2);
    assert_eq!(s.run().unwrap_err(), "pdf-two");
    let (second, wide) = (s.dir.path().join("b.pdf"), s.dir.path().join("wide.png"));
    sample(&second, 3);
    s.plan.files.push(second);
    assert_eq!(shown(&s.run().unwrap()[0], ""), [1, 2, 1, 2, 3]);
    image::RgbaImage::from_pixel(40, 20, image::Rgba([0, 0, 0, 0])).save(&wide).unwrap();
    s.plan.files = vec![wide];
    for (paper, size) in [(Paper::Picture, [30., 15.]), (Paper::A4, [842., 595.]), (Paper::Letter, [792., 612.])] {
        s.plan.paper = paper;
        let doc = open(&s.run().unwrap()[0], "").unwrap();
        let page = doc.get_pages()[&1];
        assert_eq!(frame(&doc, page)[2..], size);
        // Transparent pixels are white.
        let image = doc.objects.values().find_map(|o| o.as_stream().ok().filter(|s| s.dict.has(b"Width"))).unwrap();
        assert!(image.decompressed_content().unwrap().iter().all(|b| *b == 255));
    }
}

#[test]
fn splits_into_a_folder() {
    let mut s = Setup::new(Action::Split, 5);
    s.plan.every = 2;
    let files = s.run().unwrap();
    let names: Vec<_> = files.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["a - 1-2.pdf", "a - 3-4.pdf", "a - 5.pdf"]);
    assert_eq!(files.iter().map(|p| shown(p, "")).collect::<Vec<_>>(), [vec![1, 2], vec![3, 4], vec![5]]);
    // A second run never mixes with the first one.
    assert_ne!(s.run().unwrap()[0].parent(), files[0].parent());
}

#[test]
fn rotates_only_chosen_pages() {
    let mut s = Setup::new(Action::Rotate, 3);
    (s.plan.pages, s.plan.angle) = ("2".into(), 270);
    let first = s.run().unwrap().remove(0);
    let angles = |p: &Path| {
        let doc = open(p, "").unwrap();
        doc.get_pages().values().map(|id| turn(&doc, *id)).collect::<Vec<_>>()
    };
    assert_eq!(angles(&first), [0, 270, 0]);
    // Turning again continues from the current angle.
    (s.plan.files, s.plan.angle) = (vec![first], 180);
    assert_eq!(angles(&s.run().unwrap()[0]), [0, 90, 0]);
}

#[test]
fn stamps_keep_the_page() {
    for action in [Action::Number, Action::Mark] {
        let mut s = Setup::new(action, 2);
        assert_eq!(s.plan.text, "");
        if action == Action::Mark {
            assert_eq!(s.run().unwrap_err(), "pdf-text");
        }
        s.plan.text = "Důvěrné".into();
        let file = s.run().unwrap().remove(0);
        assert_eq!(shown(&file, ""), [1, 2]);
        let doc = open(&file, "").unwrap();
        for id in doc.get_pages().values() {
            let text = String::from_utf8_lossy(&doc.get_page_content(*id)).into_owned();
            assert!(text.contains("/Quant1 gs") && text.trim_end().ends_with('Q'));
            let count = |c: &str| text.split_whitespace().filter(|w| *w == c).count();
            assert_eq!(count("q"), count("Q"));
        }
    }
    // Letters with accents have their own shapes.
    let font = font().unwrap();
    assert_ne!(shapes(&font, "ě").0, shapes(&font, "e").0);
}

#[test]
fn locks_and_unlocks() {
    let mut s = Setup::new(Action::Lock, 2);
    assert_eq!(s.run().unwrap_err(), "pdf-password");
    s.plan.new_password = "příliš žluťoučký".into();
    let locked = s.run().unwrap().remove(0);
    assert!(!String::from_utf8_lossy(&fs::read(&locked).unwrap()).contains("Page 1"));
    assert_eq!(open(&locked, "").unwrap_err(), "pdf-locked");
    assert_eq!(open(&locked, "wrong").unwrap_err(), "pdf-locked");
    assert_eq!(shown(&locked, "příliš žluťoučký"), [1, 2]);
    s.plan = Plan { action: Action::Unlock, files: vec![locked], password: "příliš žluťoučký".into(), ..Default::default() };
    let free = s.run().unwrap().remove(0);
    assert_eq!(shown(&free, ""), [1, 2]);
    (s.plan.files, s.plan.password) = (vec![free], String::new());
    assert_eq!(s.run().unwrap_err(), "pdf-unlocked");
}

#[test]
fn stops_when_cancelled() {
    let mut s = Setup::new(Action::Split, 3);
    s.plan.every = 1;
    let out = s.dir.path().join("out");
    assert!(run(&s.plan, &out, true, &AtomicBool::new(true)).is_err());
    assert_eq!(fs::read_dir(out).unwrap().count(), 0);
}

fn sizes(path: &Path) -> Vec<[i32; 2]> {
    let doc = open(path, "").unwrap();
    doc.get_pages().values().map(|id| { let f = frame(&doc, *id); [f[2].round() as i32, f[3].round() as i32] }).collect()
}
/// The page numbers drawn on each sheet, in order.
fn sheet(path: &Path) -> Vec<Vec<u32>> {
    let doc = open(path, "").unwrap();
    let read = |id: &ObjectId| {
        let resources = inherited(&doc, *id, b"Resources").unwrap();
        let forms = resources.as_dict().unwrap().get(b"XObject").unwrap().as_dict().unwrap();
        forms.iter().map(|(_, f)| {
            let data = doc.get_object(f.as_reference().unwrap()).unwrap().as_stream().unwrap().decompressed_content().unwrap();
            let text = String::from_utf8_lossy(&data).into_owned();
            text.split("(Page ").nth(1).unwrap().split(')').next().unwrap().parse().unwrap()
        }).collect()
    };
    doc.get_pages().values().map(read).collect()
}

#[test]
fn mixes_two_scans() {
    let mut s = Setup::new(Action::Merge, 3);
    let second = s.dir.path().join("b.pdf");
    sample(&second, 2);
    s.plan.files.push(second);
    s.plan.mixed = true;
    assert_eq!(shown(&s.run().unwrap()[0], ""), [1, 1, 2, 2, 3]);
    s.plan.backwards = true;
    assert_eq!(shown(&s.run().unwrap()[0], ""), [1, 2, 2, 1, 3]);
}

#[test]
fn puts_pages_on_sheets() {
    let mut s = Setup::new(Action::Sheets, 5);
    let file = s.run().unwrap().remove(0);
    assert_eq!((sheet(&file), sizes(&file)), (vec![vec![1, 2], vec![3, 4], vec![5]], vec![[1190, 842]; 3]));
    (s.plan.every, s.plan.paper) = (4, Paper::A4);
    let file = s.run().unwrap().remove(0);
    assert_eq!((sheet(&file), sizes(&file)), (vec![vec![1, 2, 3, 4], vec![5]], vec![[595, 842]; 2]));
    // Folded in half, the pages follow each other.
    s.plan.action = Action::Booklet;
    let file = s.run().unwrap().remove(0);
    assert_eq!((sheet(&file), sizes(&file)), (vec![vec![1], vec![2], vec![3], vec![4, 5]], vec![[842, 595]; 4]));
    (s.plan.action, s.plan.paper) = (Action::Resize, Paper::Letter);
    assert_eq!(sizes(&s.run().unwrap()[0]), vec![[612, 792]; 5]);
}

#[test]
fn changes_margins_and_adds_pages() {
    let mut s = Setup::new(Action::Crop, 2);
    (s.plan.pages, s.plan.edges) = ("2".into(), [25.4, 0., 0., -25.4]);
    assert_eq!(sizes(&s.run().unwrap()[0]), [[595, 842], [523, 914]]);
    s.plan.edges = [200., 0., 200., 0.];
    assert_eq!(s.run().unwrap_err(), "pdf-crop");
    // The left side stays left on a turned page.
    (s.plan.action, s.plan.angle, s.plan.pages) = (Action::Rotate, 90, String::new());
    let turned = s.run().unwrap().remove(0);
    s.plan = Plan { action: Action::Crop, files: vec![turned], edges: [25.4, 0., 0., 0.], ..Default::default() };
    let doc = open(&s.run().unwrap()[0], "").unwrap();
    assert_eq!(frame(&doc, doc.get_pages()[&1]).map(f32::round), [0., 72., 595., 770.]);
    let mut s = Setup::new(Action::Blank, 3);
    s.plan.pages = "1, 3".into();
    let doc = open(&s.run().unwrap()[0], "").unwrap();
    let empty: Vec<bool> = doc.get_pages().values().map(|id| doc.get_page_content(*id).is_empty()).collect();
    assert_eq!(empty, [false, true, false, false, true]);
}

#[test]
fn stamps_text_and_pictures() {
    let go = |text: &str, i| layout::fill(text, i, 12, "a", "1. 2. 2026");
    assert_eq!(go("{n}/{total} {date} {file} {x} {", 1), "2/12 1. 2. 2026 a {x} {");
    assert_eq!(go("CZ-{0098}", 3), "CZ-0101");
    let mut s = Setup::new(Action::Header, 2);
    assert_eq!(s.run().unwrap_err(), "pdf-text");
    s.plan.text = "Strana {n} – důvěrné".into();
    let first = s.run().unwrap().remove(0);
    assert_eq!(shown(&first, ""), [1, 2]);
    // A second stamp must not change the look of the first one.
    s.plan = Plan { action: Action::Mark, files: vec![first], text: "X".into(), ..Default::default() };
    let both = s.run().unwrap().remove(0);
    let doc = open(&both, "").unwrap();
    let states = inherited(&doc, doc.get_pages()[&1], b"Resources").unwrap();
    let states = states.as_dict().unwrap().get(b"ExtGState").unwrap().as_dict().unwrap().clone();
    let see = |n: &[u8]| states.get(n).unwrap().as_dict().unwrap().get(b"ca").unwrap().as_float().unwrap();
    assert_eq!((see(b"Quant1"), see(b"Quant2")), (1., 0.28));

    let logo = s.dir.path().join("logo.png");
    image::RgbaImage::from_fn(20, 10, |x, _| image::Rgba([200, 10, 10, if x < 10 { 0 } else { 255 }])).save(&logo).unwrap();
    s.plan = Plan { action: Action::Picture, files: vec![both], size: 20., place: (2, 2), ..Default::default() };
    assert_eq!(s.run().unwrap_err(), "pdf-picture");
    s.plan.picture = Some(logo);
    let signed = s.run().unwrap().remove(0);
    assert_eq!(shown(&signed, ""), [1, 2]);
    // Taken out again, the picture is the same with its transparency.
    s.plan = Plan { action: Action::Images, files: vec![signed], ..Default::default() };
    let found = s.run().unwrap();
    assert_eq!(found.len(), 1);
    let img = image::open(&found[0]).unwrap().into_rgba8();
    assert_eq!((img.dimensions(), img[(0, 0)].0[3], img[(15, 5)].0), ((20, 10), 0, [200, 10, 10, 255]));
}

#[test]
fn reads_and_changes_details() {
    let mut s = Setup::new(Action::About, 2);
    s.plan.about = ["Žlutý kůň".into(), "Eva".into(), String::new(), " ".into()];
    let file = s.run().unwrap().remove(0);
    let doc = open(&file, "").unwrap();
    assert_eq!(parts::about(&doc), ["Žlutý kůň", "Eva", "", ""]);
    let text = parts::describe(&doc, 1_500_000, false);
    for want in ["Stránek: 2", "Velikost: 1,5 MB", "Název: Žlutý kůň", "210 × 297 mm (2×)", "Písma: Helvetica", "Příloh: 0"] {
        assert!(text.contains(want), "{want}\n{text}");
    }
    s.plan = Plan { action: Action::About, files: vec![file], ..Default::default() };
    let clean = s.run().unwrap().remove(0);
    assert!(!String::from_utf8_lossy(&fs::read(&clean).unwrap()).contains("Eva"));
}

#[test]
fn takes_text_and_attachments_out() {
    let mut s = Setup::new(Action::Text, 3);
    s.plan.pages = "2-3".into();
    assert_eq!(fs::read_to_string(&s.run().unwrap()[0]).unwrap(), "Page 2\n\nPage 3");
    s.plan.action = Action::Attached;
    assert_eq!(s.run().unwrap_err(), "pdf-none");
    let mut doc = open(&s.plan.files[0], "").unwrap();
    parts::attach(&mut doc, "../../.bashrc", b"x");
    let bad = s.dir.path().join("bad.pdf");
    doc.save(&bad).unwrap();
    s.plan.files = vec![bad];
    let files = s.run().unwrap();
    assert_eq!(files[0].parent().unwrap(), s.dir.path().join("out"));
    assert_eq!(files[0].file_name().unwrap(), "01 bashrc.bin");
}

/// Builds a file from raw objects, the way damaged programs write them.
fn raw(path: &Path, make: impl FnOnce(&mut Document, ObjectId)) {
    let mut doc = Document::with_version("1.5");
    let tree = doc.new_object_id();
    make(&mut doc, tree);
    let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
    doc.trailer.set("Root", root);
    doc.save(path).unwrap();
}
fn drawing(doc: &mut Document, text: &str) -> ObjectId {
    doc.add_object(Stream::new(Dictionary::new(), text.as_bytes().to_vec()))
}

/// Some programs forget the kind of a page or put pages right into the list.
#[test]
fn pages_without_a_kind_are_not_lost() {
    let mut s = Setup::new(Action::Order, 1);
    raw(&s.plan.files[0], |doc, tree| {
        let area: Object = vec![0.into(), 0.into(), 595.into(), 842.into()].into();
        let c: Vec<_> = (1..=4).map(|n| drawing(doc, &format!("(Page {n}) Tj"))).collect();
        let one = doc.add_object(dictionary! { "Type" => "Page", "Parent" => tree, "Contents" => c[0] });
        let two = doc.add_object(dictionary! { "Parent" => tree, "Contents" => c[1] });
        let inner = doc.new_object_id();
        let four = doc.add_object(dictionary! { "Type" => "page", "Parent" => inner, "Contents" => c[3] });
        doc.objects.insert(inner, dictionary! { "Parent" => tree, "Kids" => vec![four.into()], "Count" => 1 }.into());
        let three = dictionary! { "Type" => "Page", "Parent" => tree, "Contents" => c[2] };
        doc.objects.insert(tree, dictionary! { "Type" => "Pages", "Kids" => vec![one.into(), two.into(), three.into(), inner.into()], "Count" => 4, "MediaBox" => area, "Resources" => Dictionary::new() }.into());
    });
    s.plan.pages = "4".into();
    assert_eq!(shown(&s.run().unwrap()[0], ""), [4, 1, 2, 3]);
}

/// Pages often share one list of pictures.
#[test]
fn pictures_of_removed_pages_are_gone() {
    for keep in [false, true] {
        let mut s = Setup::new(Action::Delete, 1);
        raw(&s.plan.files[0], |doc, tree| {
            let names = dictionary! {};
            let mut names = names;
            for n in ["A", "B"] {
                let dict = dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => 1, "Height" => 1, "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8 };
                let id = doc.add_object(Stream::new(dict, format!("picture {n}").into_bytes()).with_compression(false));
                names.set(n, id);
            }
            // A drawing without its own resources takes those of the page.
            let form = doc.add_object(Stream::new(dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 9.into(), 9.into()] }, b"/B Do".to_vec()));
            names.set("F", form);
            let shared = doc.add_object(dictionary! { "XObject" => names });
            let kids: Vec<Object> = [if keep { "(Page 1) Tj /A Do /F Do" } else { "(Page 1) Tj /A Do" }, "(Page 2) Tj /B Do"].map(|text| {
                let c = drawing(doc, text);
                doc.add_object(dictionary! { "Type" => "Page", "Parent" => tree, "Contents" => c }).into()
            }).to_vec();
            doc.objects.insert(tree, dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => 2, "Resources" => shared, "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()] }.into());
        });
        s.plan.pages = "2".into();
        let doc = open(&s.run().unwrap()[0], "").unwrap();
        let has = |what: &str| doc.objects.values().any(|o| o.as_stream().is_ok_and(|s| s.content == what.as_bytes()));
        assert!(has("picture A"));
        assert_eq!(has("picture B"), keep);
    }
}

/// Changing a page of a locked file must leave a file that opens.
#[test]
fn locked_files_stay_readable_after_changes() {
    let mut s = Setup::new(Action::Lock, 2);
    s.plan.new_password = "tajné heslo".into();
    let locked = s.run().unwrap().remove(0);
    for action in [Action::Rotate, Action::Number, Action::Mark, Action::Crop, Action::About, Action::Extract, Action::Sheets, Action::Blank, Action::Lock] {
        s.plan = Plan { action, files: vec![locked.clone()], password: "tajné heslo".into(), new_password: "jiné".into(), text: "x".into(), angle: 90, ..Default::default() };
        let out = s.run().unwrap().remove(0);
        let password = if action == Action::Lock { "jiné" } else { "" };
        let doc = open(&out, password).unwrap_or_else(|e| panic!("{action:?}: {e}"));
        let all: String = doc.objects.values().filter_map(|o| o.as_stream().ok()).map(|s| String::from_utf8_lossy(&s.decompressed_content().unwrap_or_else(|_| s.content.clone())).into_owned()).collect();
        assert!(all.contains("(Page 1)"), "{action:?}");
    }
}

/// The visible area never reaches over the paper, and drawings that forget to
/// put back their settings don't move the stamp.
#[test]
fn stamps_know_the_real_page() {
    let s = Setup::new(Action::Number, 1);
    raw(&s.plan.files[0], |doc, tree| {
        let c = drawing(doc, "q q 3 0 0 3 50 50 cm (Page 1) Tj");
        let d = drawing(doc, "Q Q Q Q 5 0 0 5 9 9 cm (Page 2) Tj");
        let kids: Vec<Object> = [c, d].map(|c| doc.add_object(dictionary! { "Type" => "Page", "Parent" => tree, "Contents" => c }).into()).to_vec();
        doc.objects.insert(tree, dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => 2, "Resources" => Dictionary::new(), "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()], "CropBox" => vec![(-500).into(), (-500).into(), 5000.into(), 5000.into()] }.into());
    });
    let doc = open(&s.run().unwrap()[0], "").unwrap();
    for id in doc.get_pages().values() {
        assert_eq!(frame(&doc, *id), [0., 0., 595., 842.]);
        let content = lopdf::content::Content::decode(&doc.get_page_content(*id)).unwrap();
        let (mut now, mut kept) = ([1_f32, 0., 0., 1., 0., 0.], Vec::new());
        for op in &content.operations {
            match op.operator.as_str() {
                "q" => kept.push(now),
                "Q" => now = kept.pop().expect("more Q than q"),
                "cm" => {
                    let m: Vec<f32> = op.operands.iter().map(|o| o.as_float().unwrap()).collect();
                    let n = now;
                    now = [m[0] * n[0] + m[1] * n[2], m[0] * n[1] + m[1] * n[3], m[2] * n[0] + m[3] * n[2], m[2] * n[1] + m[3] * n[3], m[4] * n[0] + m[5] * n[2] + n[4], m[4] * n[1] + m[5] * n[3] + n[5]];
                }
                "f" => assert!(now[4] > 0. && now[4] < 595. && now[5] > 0. && now[5] < 60. && now[0] < 41., "{now:?}"),
                _ => {}
            }
        }
        assert!(kept.is_empty());
    }
}

/// Answers in a form are drawn by its fields, not by the page.
#[test]
fn filled_forms_stay_filled_on_sheets() {
    let mut s = Setup::new(Action::Sheets, 1);
    raw(&s.plan.files[0], |doc, tree| {
        let c = drawing(doc, "(Page 1) Tj");
        let look = doc.add_object(Stream::new(dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 100.into(), 20.into()] }, b"(Answer) Tj".to_vec()));
        let hidden = doc.add_object(Stream::new(dictionary! { "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 100.into(), 20.into()] }, b"(Hidden) Tj".to_vec()));
        let rect: Object = vec![50.into(), 60.into(), 250.into(), 80.into()].into();
        let field = |f: i64, look: ObjectId| dictionary! { "Type" => "Annot", "Subtype" => "Widget", "Rect" => rect.clone(), "F" => f, "AP" => dictionary! { "N" => look } };
        let (a, b) = (field(4, look), field(2, hidden));
        let list: Vec<Object> = vec![doc.add_object(a).into(), b.into()];
        let page = doc.add_object(dictionary! { "Type" => "Page", "Parent" => tree, "Contents" => c, "Annots" => list });
        doc.objects.insert(tree, dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1, "Resources" => Dictionary::new(), "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()] }.into());
    });
    for action in [Action::Sheets, Action::Resize, Action::Booklet] {
        s.plan.action = action;
        let doc = open(&s.run().unwrap()[0], "").unwrap();
        let all: String = doc.objects.values().filter_map(|o| o.as_stream().ok()).map(|s| String::from_utf8_lossy(&s.decompressed_content().unwrap_or_else(|_| s.content.clone())).into_owned()).collect();
        assert!(all.contains("(Answer)") && !all.contains("(Hidden)"), "{action:?} {all}");
        assert!(all.contains("2.00000 0 0 1.00000") || all.contains("2 0 0 1 50 60 cm"), "{all}");
    }
}

#[test]
fn unknown_letters_are_named() {
    let mut s = Setup::new(Action::Mark, 1);
    s.plan.text = "漢字".into();
    assert_eq!(s.run().unwrap_err(), "pdf-letters");
    s.plan.text = "Příliš žluťoučký kůň €".into();
    assert!(s.run().is_ok());
}

/// 5 000 damaged files: each is read or refused, never a crash.
#[test]
fn damaged_files_never_crash() {
    use rand::{Rng, SeedableRng};
    let source = tempfile::tempdir().unwrap();
    let good = source.path().join("good.pdf");
    sample(&good, 3);
    let good = fs::read(good).unwrap();
    std::thread::scope(|scope| {
        for part in 0..5_u64 {
            let good = &good;
            scope.spawn(move || {
                let mut rng = rand::rngs::StdRng::seed_from_u64(1000 + part);
                let dir = tempfile::tempdir().unwrap();
                for i in 0..1000 {
                    let mut data = good.clone();
                    for _ in 0..rng.gen_range(1..8) {
                        let at = rng.gen_range(0..data.len());
                        match rng.gen_range(0..4) {
                            0 => data[at] = rng.r#gen(),
                            1 => data[at] = b"0123456789<>[]/() "[rng.gen_range(0..18)],
                            2 => _ = data.drain(at..(at + rng.gen_range(1..30)).min(data.len())),
                            _ => data.truncate(at.max(20)),
                        }
                        if data.len() < 20 {
                            break;
                        }
                    }
                    let path = dir.path().join("a.pdf");
                    fs::write(&path, data).unwrap();
                    let action = [Action::Extract, Action::Delete, Action::Rotate, Action::Number, Action::Sheets, Action::Crop, Action::Blank, Action::Text, Action::Images, Action::Unlock, Action::About, Action::Split][i % 12];
                    let plan = Plan { action, files: vec![path.clone()], pages: "1".into(), every: 1, ..Default::default() };
                    let out = dir.path().join("out");
                    if let Ok(made) = run(&plan, &out, true, &AtomicBool::new(false)) {
                        for file in made.iter().filter(|f| extension(f) == "pdf") {
                            open(file, "").unwrap_or_else(|e| panic!("{action:?} made a file that does not open: {e}"));
                        }
                    }
                    let _ = fs::remove_dir_all(&out);
                }
            });
        }
    });
}

/// Scans use one bit for a point and small pictures a table of colours.
#[test]
fn takes_all_kinds_of_pictures() {
    let s = Setup::new(Action::Images, 1);
    raw(&s.plan.files[0], |doc, tree| {
        let mut add = |space: Object, bits: i64, data: &[u8]| {
            let dict = dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => 3, "Height" => 1, "ColorSpace" => space, "BitsPerComponent" => bits };
            doc.add_object(Stream::new(dict, data.to_vec()));
        };
        add("DeviceGray".into(), 1, &[0b1010_0000]);
        add(vec!["Indexed".into(), "DeviceRGB".into(), 2.into(), Object::string_literal(vec![255, 0, 0, 0, 255, 0, 0, 0, 255])].into(), 2, &[0b0001_1000]);
        add("DeviceCMYK".into(), 8, &[0, 0, 0, 0, 255, 0, 0, 0, 0, 0, 0, 255]);
        add("DeviceRGB".into(), 7, &[0; 9]);
        let page = doc.add_object(dictionary! { "Type" => "Page", "Parent" => tree });
        doc.objects.insert(tree, dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }.into());
    });
    let made = s.run().unwrap();
    let mut colors: Vec<Vec<[u8; 3]>> = made.iter().filter(|p| extension(p) == "png").map(|p| image::open(p).unwrap().into_rgb8().pixels().map(|p| p.0).collect()).collect();
    colors.sort();
    assert_eq!(colors, [
        vec![[255, 0, 0], [0, 255, 0], [0, 0, 255]],
        vec![[255; 3], [0; 3], [255; 3]],
        vec![[255; 3], [0, 255, 255], [0; 3]],
    ]);
    // The one it could not read is named.
    assert!(made.iter().any(|p| fs::read_to_string(p).is_ok_and(|t| t.contains("3 × 1"))));
}
