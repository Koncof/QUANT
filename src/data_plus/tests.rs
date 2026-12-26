use super::*;

#[test]
fn examples_and_limits() {
    for (action, example) in crate::form::examples(ITEMS) {
        let expected = match action {
            Action::Pivot => "A;40",
            Action::Join => "1;X;Z",
            Action::Diff => "1;Y",
            Action::Split => "---\nid;name",
            Action::Sample => "1;Eva",
            Action::Freq => "A;2",
            Action::Regression => "2x + 1",
            Action::Percentile => "10",
            Action::Quartiles => "2 / 3 / 4",
            Action::Normal => "0.5",
            Action::Weighted => "6",
            Action::XmlJson => "\"42\"",
            Action::JsonXml => "<v>A&amp;B</v>",
            Action::Toml => "\"Eva\"",
            Action::Ini => "app_port=80",
            Action::Env => "PORT=80",
            Action::Ndjson => "\"a\": 2",
            Action::Json5 => "\"name\": \"Jan\"",
            Action::Html => "A;B",
            Action::Xpath => "Jan",
            Action::Geo => "Point",
            Action::Bars => "Brno",
            Action::Line => "2026",
            Action::Pie => "75%",
            Action::Scatter => "6",
            Action::Histogram => "1–2  2\n2–3  1\n3–4  3",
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
fn export_charts_and_split() {
    let dir = tempfile::tempdir().unwrap();
    for (action, s) in crate::form::examples(ITEMS) {
        if action != Action::Split && !preview::chart(action) {
            continue;
        }
        let files = save(
            &Plan { action, text: s.into() },
            true,
            &AtomicBool::new(false),
            dir.path(),
        )
        .unwrap();
        assert_eq!(files.lines().count(), 2);
        for file in files.lines() {
            assert!(std::path::Path::new(file).exists());
            if file.ends_with(".png") {
                assert_eq!(image::image_dimensions(file).unwrap(), (960, 500))
            }
        }
    }
}
#[test]
fn aggregations_and_joins() {
    use Action::*;
    let run = |action, text: String| apply(&Plan { action, text }, true).unwrap();
    for (mode, answer) in [("sum", "6"), ("count", "2"), ("avg", "3"), ("min", "2"), ("max", "4")] {
        assert_eq!(
            run(Pivot, format!("{mode}\nkey;value\nA;2\nA;4"))
                .lines()
                .last()
                .unwrap(),
            format!("A;{answer}")
        );
    }
    for (mode, n) in [("inner", 1), ("left", 2), ("right", 2), ("full", 3)] {
        assert_eq!(
            run(Join, format!("{mode};id\nid;a\n1;x\n2;y\n---\nid;b\n1;z\n3;w"))
                .lines()
                .count(),
            n + 1
        )
    }
}

#[test]
fn nalez_right_join_keeps_left_columns_first() {
    let out = apply(&Plan { action: Action::Join, text: "right;id\nid;a\n1;X\n2;Y\n---\nid;b\n1;Z\n3;W".into() }, true).unwrap();
    assert_eq!(out.trim(), "id;a;b\n1;X;Z\n3;;W");
}
#[test]
fn nalez_separator_inside_a_quoted_cell() {
    let out = apply(&Plan { action: Action::Join, text: "inner;id\nid;a\n1;\"x\n---\ny\"\n---\nid;b\n1;Z".into() }, true).unwrap();
    assert!(out.contains("x\n---\ny") && out.contains('Z'), "{out}");
}
