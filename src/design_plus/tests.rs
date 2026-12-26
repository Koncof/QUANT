use super::*;
use crate::form::{examples, packed};
fn css(action: Action, values: &[&str]) -> Result<String, String> {
    apply(&Plan { action, text: packed(&values.iter().map(|v| vec![vec![v.to_string()]]).collect::<Vec<_>>()) }, true)
}

#[test]
fn filters_hit_the_colour() {
    for hex in ["#3366FF", "#E0533D", "#22AA55", "#FFD000", "#808080", "#FFFFFF", "#101010", "#7A1FA2"] {
        let c = crate::form::hex(hex).unwrap();
        let (_, off) = colour::solve([c.r(), c.g(), c.b()].map(|v| v as f64 / 255.));
        assert!(off < 2., "{hex} {off}");
    }
}
#[test]
fn gamuts() {
    let of = |s: &str| colour::gamut(colour::read(s).unwrap_or_else(|| panic!("{s}")));
    let red = of("color(display-p3 1 0 0)");
    // Its blue is a little under zero in Rec. 2020.
    assert!(!red.srgb && red.p3 && !red.rec);
    let plain = of("#3366ff");
    assert!(plain.srgb && plain.p3 && plain.rec && plain.hex == "#3366FF");
    let wild = of("oklch(0.7 0.4 145)");
    assert!(!wild.srgb && !wild.p3);
    for s in ["#FF0000", "rgb(255 0 0)", "hsl(0 100% 50%)", "color(srgb 1 0 0)", "oklch(0.62796 0.25768 29.234)"] {
        assert_eq!(of(s).hex, "#FF0000", "{s}");
    }
    for bad in ["", "red green", "color(display-p3 1 0)", "oklch(a b c)", "rgb(1 2 3"] {
        assert!(colour::read(bad).is_none(), "{bad}");
    }
    assert_eq!(colour::kelvin(6600.), [255, 255, 255]);
    assert_eq!(colour::kelvin(1000.), [255, 68, 0]);
}
#[test]
fn paths_move_and_scale() {
    let same = |d: &str| path::change(d, 1., 0., 0., 3).unwrap();
    assert_eq!(same("m10 10l5-5h3v-2z"), "M10 10 L15 5 H18 V3Z");
    assert_eq!(same("M0 0 10 10 20 0"), "M0 0 L10 10 L20 0");
    assert_eq!(same("M10,10a5 5 0 0110 0"), "M10 10 A5 5 0 0 1 20 10");
    assert_eq!(same("M.5.5-1-1e1"), "M0.5 0.5 L-1 -10");
    assert_eq!(path::change("M1 2C3 4 5 6 7 8", 2., 10., -1., 2).unwrap(), "M12 3 C16 7 20 11 24 15");
    assert_eq!(same("m1 1z l1 1"), "M1 1Z L2 2");
    for bad in ["", "L1 1", "M1", "M1 1 X", "M1 1 a1 1 0 2 0 1 1", "Z1"] {
        assert!(path::change(bad, 1., 0., 0., 2).is_none(), "{bad}");
    }
    // The new path keeps its shape: the boxes agree after the same change.
    let area = |d: &str| resvg::usvg::Tree::from_data(format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"9\" height=\"9\"><path d=\"{d}\"/></svg>").as_bytes(), &Default::default()).unwrap().root().abs_bounding_box();
    let d = "M20 80q40-70 80 0t80 0a10 20 30 1 0 5 9s3 4 5 6z";
    let (a, b) = (area(d), area(&path::change(d, 3., 7., -4., 6).unwrap()));
    assert!((a.left() * 3. + 7. - b.left()).abs() < 0.01 && (a.bottom() * 3. - 4. - b.bottom()).abs() < 0.01, "{a:?} {b:?}");
}
#[test]
fn sprites_and_pictures() {
    let icons = "<svg viewBox='0 0 24 24' stroke='red'><title>Můj dům</title><path d='M0 0h9'/></svg> <svg width='10px' height='20'><rect width='5' height='5'/></svg>";
    let out = css(Action::Sprite, &[icons]).unwrap();
    assert!(out.contains("<symbol id=\"muj-dum\" viewBox=\"0 0 24 24\" stroke=\"red\">") && out.contains("<symbol id=\"icon-2\" viewBox=\"0 0 10 20\">"), "{out}");
    assert!(css(Action::Sprite, &["<svg><broken"]).is_err());
    let dir = tempfile::tempdir().unwrap();
    for (kind, ext) in [("jpg", "jpg"), ("webp", "webp")] {
        let text = packed(&["<svg xmlns='http://www.w3.org/2000/svg' width='20' height='10'><rect width='10' height='10' fill='#f00'/></svg>", "200", kind, "#00FF00"].map(|v| vec![vec![v.to_owned()]]));
        let file = save(&Plan { action: Action::Raster, text }, true, &AtomicBool::new(false), dir.path(), "").unwrap();
        assert!(file.ends_with(ext));
        let img = image::open(file).unwrap().to_rgba8();
        assert_eq!(img.dimensions(), (200, 100));
        assert!(img[(50, 50)][0] > 240 && img[(50, 50)][1] < 20);
        assert_eq!(img[(150, 50)][3], if kind == "jpg" { 255 } else { 0 });
        assert!(kind != "jpg" || img[(150, 50)][1] > 240);
    }
}
#[test]
fn malformed_inputs() {
    // The filter search is slow on purpose, one round is enough for it.
    let list: Vec<_> = examples(ITEMS).into_iter().filter(|e| e.0 != Action::Filter).collect();
    robustness(&list, apply);
    assert!(css(Action::Filter, &["ž"]).is_err());
}
