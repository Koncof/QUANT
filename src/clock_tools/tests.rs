use super::*;

#[test]
fn examples_and_limits() {
    for (action, example) in crate::form::examples(ITEMS) {
        let expected = match action {
            Action::World => "Asia/Tokyo",
            Action::Convert => "06:00",
            Action::Meeting => "13:00",
            Action::Countdown => ":",
            Action::Calendar => "24.12.",
            Action::Ics => "DTSTART:20260701T080000Z",
            Action::Pomodoro => "25:00",
            Action::Gantt => "Výroba",
            Action::Swot => "Export",
            Action::Canvas => "Kanály",
            Action::Flow => "900",
            Action::Worth => "6500",
            Action::Cost => "500",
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
fn dst_and_files() {
    let convert = |s: &str| {
        apply(
            &Plan {
                action: Action::Convert,
                text: s.into(),
            },
            true,
        )
    };
    assert!(convert("2026-03-29 02:30;Europe/Prague;UTC").is_err());
    assert!(convert("2026-10-25 02:30;Europe/Prague;UTC").is_err());
    assert!(convert("2026-01-01 10:00;Europe/Prague;UTC").unwrap().contains("09:00"));
    let run = |action, text: &str| apply(&Plan { action, text: text.into() }, false);
    assert!(run(Action::World, "2026-07-01 10:00;Europe/Prague;Asia/Tokyo").unwrap().contains("19:00"));
    assert_eq!(run(Action::Countdown, "2030-01-01 12:00;2030-01-01 11:00").unwrap(), "01:00:00");
    assert_eq!(run(Action::Countdown, "2030-01-04 12:00;2030-01-01 11:00").unwrap(), "3 dny 01:00:00");
    // Empty cells keep their place and a cell may hold more lines.
    let board = run(Action::Swot, "\nb\nc1\\nc2\n").unwrap();
    assert!(board.starts_with("Silné stránky\n\n") && board.contains("Slabé stránky\nb\n") && board.contains("Příležitosti\nc1\nc2\n"), "{board}");
    let dir = tempfile::tempdir().unwrap();
    for (action, s) in crate::form::examples(ITEMS) {
        let p = Plan { action, text: s.clone() };
        let paths = save(&p, false, &AtomicBool::new(false), dir.path()).unwrap();
        if plans::is_project(action) {
            let read = plans::read(std::path::Path::new(paths.lines().next().unwrap())).unwrap();
            assert_eq!(read.action, action);
            assert_eq!(read.text, s);
            assert_eq!(paths.lines().count(), 3)
        }
        if action == Action::Calendar {
            assert_eq!(lopdf::Document::load(paths).unwrap().get_pages().len(), 1)
        }
    }
}
