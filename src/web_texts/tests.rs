use super::*;

#[test]
fn examples_and_limits() {
    for (action, example) in crate::form::examples(ITEMS) {
        let expected = match action {
            Action::Length => "27 / 280",
            Action::Thread => "Dobrý den",
            Action::Caption => "A\n\nB",
            Action::Tags => "#káva #praha",
            Action::Chapters => "1:30 Závěr",
            Action::Search => "Název",
            Action::Share => "QUANT",
            Action::Schema => "\"headline\": \"QUANT\"",
            Action::Headline => "4",
            Action::Subject => "2",
            Action::Density => "50%",
            Action::Emoji => "❤️",
            Action::Typing => "100%",
            Action::Cloud => "stroj",
            Action::Ascii => "#",
            Action::Translit => "Moskva Athina",
            Action::Emails => "Eva@example.org\njan@example.cz",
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
fn links_graphemes_and_cloud() {
    let run = |action, text: &str| {
        apply(
            &Plan {
                action,
                text: text.into(),
            },
            true,
        )
        .unwrap()
    };
    let text = run(Action::Length, "👨‍👩‍👧‍👦 https://example.org/a-long-path");
    assert!(text.contains("26 / 280"));
    assert!(run(Action::Length, "🇨🇿").contains("1 / 300"));
    assert_eq!(
        writing::speed(&"a".repeat(300), &"a".repeat(300), 60., true).unwrap(),
        "60 WPM   Accuracy 100%"
    );
    let text = run(Action::Thread, &"😀".repeat(500));
    for part in text.split("\n\n") {
        let len = run(Action::Length, part)
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<usize>()
            .unwrap();
        assert!(len <= 280)
    }
    let dir = tempfile::tempdir().unwrap();
    let out = save(
        &Plan {
            action: Action::Cloud,
            text: "město řeka svět město".into(),
        },
        false,
        &AtomicBool::new(false),
        dir.path(),
    )
    .unwrap();
    assert_eq!(out.lines().count(), 2);
    assert_eq!(
        image::image_dimensions(dir.path().join("words.png")).unwrap(),
        (960, 600)
    )
}
