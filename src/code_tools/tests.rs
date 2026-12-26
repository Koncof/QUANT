use super::*;

#[test]
fn examples_and_limits() {
    for (action, example) in crate::form::examples(ITEMS) {
        let expected = match action {
            Action::Subnet => "192.168.1.255",
            Action::Range => "192.168.1.64/27",
            Action::Ip => "2130706433",
            Action::Ports => "HTTPS",
            Action::Test => "123",
            Action::Extract => "123\n45",
            Action::Separate => "a\nb\nc",
            Action::Escape => "a\\.b",
            Action::Patterns => "[0-9a-f]",
            Action::B32 => "MZXW6===",
            Action::B58 => "2NEpo7TZRRrLZSi2U",
            Action::B85 => "87cURDZ",
            Action::Hex => "41",
            Action::Binary => "01000001",
            Action::Octal => "101",
            Action::Unicode => "U+1F642",
            Action::Unescape => "A",
            Action::Ascii => "A",
            Action::Hidden => "U+200B",
            Action::Jwt => "John Doe",
            Action::Verify => "Signature verified",
            Action::Totp => "",
            Action::ParseUrl => "x = 2",
            Action::BuildUrl => "q=a+b",
            Action::Utm => "utm_source=news",
            Action::Puny => "xn--bcher-kva.de",
            Action::Entities => "&lt;a&gt;",
            Action::Curl => "fetch(",
            Action::Headers => "text/html",
            Action::Status => "Not Found",
            Action::Mime => "application/pdf",
            Action::Agent => "Firefox",
            Action::Robots => "Disallow: /private/",
            Action::Sitemap => "<loc>https://example.org/a</loc>",
            Action::Meta => "<title>Test</title>",
            Action::Docker => "nginx",
            Action::Html => "\n  <b>X</b>",
            Action::Xml => "\n  <b/>",
            Action::Css => "\n  color:red;",
            Action::Sql => "\nFROM users",
            Action::MinHtml => "<div><b>X</b></div>",
            Action::MinCss => "a{color:red;}",
            Action::MinSql => "SELECT id FROM users",
            Action::Cron => " 08:00",
            Action::Chmod => "rwxr-xr-x",
            Action::Version => "1.2.4",
            Action::Ignore => "/target/",
            Action::Commit => "fix(ui): align text",
            Action::Branch => "feat/new-view",
            Action::Git => "git status",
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
fn codecs_round_trip() {
    use Action::*;
    use rand::{Rng, SeedableRng};
    let mut rng = rand::rngs::StdRng::seed_from_u64(58);
    for action in [B32, B58, B85, Hex, Binary, Octal, Entities] {
        for _ in 0..150 {
            let text: String = (0..rng.gen_range(1..80)).map(|_| rng.gen_range('!'..='~')).collect();
            let encoded = apply(
                &Plan {
                    action,
                    text: format!("+{text}"),
                },
                true,
            )
            .unwrap();
            assert_eq!(
                apply(
                    &Plan {
                        action,
                        text: format!("-{encoded}")
                    },
                    true
                )
                .unwrap(),
                text
            );
        }
    }
    let run = |action, text: &str| {
        apply(
            &Plan {
                action,
                text: text.into(),
            },
            true,
        )
    };
    assert_eq!(
        run(Range, "::;ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff").unwrap(),
        "::/0"
    );
    assert_eq!(run(Range, "192.168.1.10;192.168.1.99").unwrap().lines().count(), 6);
    assert!(run(Subnet, "10.0.0.1/33").is_err());
    let token = &crate::form::examples(ITEMS).into_iter().find(|i| i.0 == Verify).unwrap().1;
    assert!(run(Verify, &format!("{token}x")).is_err());
}

fn code(action: Action, text: &str) -> Result<String, String> {
    apply(&Plan { action, text: text.into() }, true)
}
#[test]
fn nalez_jwt_key_from_windows_clipboard() {
    let sample = crate::form::examples(ITEMS).into_iter().find(|a| a.0 == Action::Verify).unwrap().1;
    let (token, key) = sample.split_once('\n').unwrap();
    for text in [format!("{token}\r\n{key}\r\n"), format!("{token}\n{key}\n"), format!("{token}\r\n{key}")] {
        assert!(code(Action::Verify, &text).unwrap().contains("Signature verified"));
    }
    assert!(code(Action::Verify, &format!("{token}\n{key} ")).is_err(), "spaces belong to the key");
    assert!(code(Action::Verify, &format!("{token}\r\n\r\n")).is_err());
}
#[test]
fn nalez_markup_keeps_comments() {
    let out = code(Action::Html, "<div><!-- a > b --><p>ok</p></div>").unwrap();
    assert!(out.contains("<!-- a > b -->") && out.contains("<p>ok</p>") && out.ends_with("</div>"), "{out}");
    assert!(code(Action::Xml, "<!DOCTYPE a><a><!-- x --><b/></a>").unwrap().contains("<!-- x -->"));
    assert!(code(Action::Html, "<div><!-- open").is_err());
}
#[test]
fn nalez_entities_leave_plain_ampersands() {
    for (from, to) in [
        ("-Tom & Jerry", "Tom & Jerry"),
        ("-&#X41;&#x42;&#67;", "ABC"),
        ("-a &unknown; b; c&", "a &unknown; b; c&"),
        ("-&amp;lt;", "&lt;"),
        ("-&#xD800; &#99999999999;", "&#xD800; &#99999999999;"),
    ] {
        assert_eq!(code(Action::Entities, from).unwrap(), to);
    }
}
#[test]
fn fixed_times() {
    // RFC 6238, appendix B.
    for (time, answer) in [("59", "94287082"), ("1111111109", "07081804"), ("20000000000", "65353130")] {
        assert_eq!(code(Action::Totp, &format!("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ;{time};8")).unwrap(), answer);
    }
    assert!(code(Action::Cron, "0 8 * * 1;2026-01-01 00:00").unwrap().contains("\n2026-01-05 08:00\n2026-01-12 08:00"));
}
