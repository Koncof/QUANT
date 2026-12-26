use super::*;

#[test]
fn examples_and_limits() {
    for (action, example) in crate::form::examples(ITEMS) {
        let expected = match action {
            Action::Color => "#00FF00",
            Action::Mix => "#808080",
            Action::Palette => "#00FFFF",
            Action::Dark => "#000000",
            Action::Blind => "#000000",
            Action::Shadow => "4px 8px 12px",
            Action::Radius => "16px",
            Action::Glass => "blur(12px)",
            Action::Neo => "-6px",
            Action::Button => "border-radius: 12px",
            Action::Clip => "polygon(",
            Action::Wave => "C 80 10",
            Action::Blob => "M 50 10",
            Action::Curve => "cubic-bezier(0.25",
            Action::Clamp => "8px + 2vw",
            Action::Fluid => "font-size: clamp(",
            Action::Scale => "20px",
            Action::Spacing => "16px",
            Action::Rem => "1.5rem",
            Action::Grid => "repeat(4",
            Action::Pattern => "20px 20px",
            Action::Inspect => "0 0 10 10",
            Action::MinSvg => "d=\"M1 1 L9.123 9 L1 9",
            Action::React => "strokeWidth=",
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
fn seeded_malformed_inputs() {
    robustness(&crate::form::examples(ITEMS), apply);
}

#[test]
fn oklch_round_trip() {
    for n in 0..256 {
        let x = format!("#{n:02X}31AA");
        let s = apply(
            &Plan {
                action: Action::Color,
                text: x.clone(),
            },
            true,
        )
        .unwrap();
        assert_eq!(colors::hex(colors::parse(s.lines().last().unwrap()).unwrap()), x);
    }
}
/// The smaller file has to draw the same picture.
#[test]
fn shrunk_svg_looks_the_same() {
    let source = r##"<?xml version="1.0"?>
<svg xmlns="http://www.w3.org/2000/svg" xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape" xmlns:xlink="http://www.w3.org/1999/xlink" width="200" height="120" inkscape:version="1.2">
  <!-- comment --><metadata>x</metadata><inkscape:grid/>
  <defs><linearGradient id="a"><stop offset="0" stop-color="red"/><stop offset="1" stop-color="#00f"/></linearGradient></defs>
  <g> </g>
  <g transform="translate(5 5)" inkscape:label="vrstva"><path fill="url(#a)" d="m 10.00000001,10.0000000 l 50.123456789 0 a 20,20 0 0 1 20 20 v 30.5 h -70.1 z"/><use xlink:href="#b" x="40"/></g>
  <circle id="b" cx="40" cy="80" r="14" style="fill: green"/>
</svg>"##;
    let out = apply(&Plan { action: Action::MinSvg, text: source.into() }, true).unwrap();
    assert!(out.len() < source.len() * 7 / 10 && !out.contains("inkscape") && !out.contains("comment") && !out.contains("metadata"), "{out}");
    let draw = |s: &str| {
        let tree = resvg::usvg::Tree::from_data(s.as_bytes(), &Default::default()).unwrap();
        let mut map = resvg::tiny_skia::Pixmap::new(200, 120).unwrap();
        resvg::render(&tree, Default::default(), &mut map.as_mut());
        map.data().to_vec()
    };
    let (a, b) = (draw(source), draw(&out));
    assert!(a.iter().any(|p| *p > 0));
    assert!(a.iter().zip(&b).all(|(a, b)| a.abs_diff(*b) <= 2), "{out}");
}
