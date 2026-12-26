//! Checks of the first four modules: tables, texts, Markdown and PDF pages.
//! Each one started as a suspicion while reading their code.
use crate::{
    data_edit::{self, Action as D, Source, Target},
    markdown::{self, Action as M},
    text_edit::{self, Action as T, What},
};
use rand::{Rng, SeedableRng, rngs::StdRng};
use std::time::{Duration, Instant};

fn data(action: D, text: &str, set: impl Fn(&mut data_edit::Plan)) -> Result<String, String> {
    let mut plan = data_edit::Plan { action, text: text.into(), ..Default::default() };
    set(&mut plan);
    data_edit::apply(&plan, true).map(|o| o.text)
}
fn text(action: T, text: &str, set: impl Fn(&mut text_edit::Plan)) -> String {
    let mut plan = text_edit::Plan { action, text: text.into(), ..Default::default() };
    set(&mut plan);
    text_edit::apply(&plan, true).unwrap_or_else(|e| e)
}
fn mark(action: M, text: &str) -> String {
    markdown::apply(&markdown::Plan { action, text: text.into(), page: false }, true).unwrap()
}
fn quick<R>(name: &str, work: impl FnOnce() -> R) -> R {
    let start = Instant::now();
    let out = work();
    assert!(start.elapsed() < Duration::from_secs(8), "{name}: {:?}", start.elapsed());
    out
}

#[test]
fn dates_sort_by_time() {
    let sort = |down| data(D::Sort, "d\n3. 1. 2025\n12.2.2024\n1.12.2024\n2. 2. 2024", |p| (p.columns, p.down) = ("d".into(), down)).unwrap();
    assert_eq!(sort(false), "d\n2. 2. 2024\n12.2.2024\n1.12.2024\n3. 1. 2025");
    let late = data(D::Filter, "d\n3. 1. 2025\n12.2.2024", |p| p.query = "> 1. 6. 2024".into()).unwrap();
    assert_eq!(late, "d\n3. 1. 2025");
}

#[test]
fn long_numbers_stay_different() {
    let table = "id\n12345678901234567\n12345678901234568\n12345678901234566";
    assert_eq!(data(D::Filter, table, |p| p.query = "=12345678901234568".into()).unwrap(), "id\n12345678901234568");
    assert_eq!(data(D::Sort, table, |_| ()).unwrap(), "id\n12345678901234566\n12345678901234567\n12345678901234568");
    let yaml = data(D::Convert, "a: 123456789012345678901234567890\nb: 0.25\n", |p| p.source = Source::Yaml).unwrap();
    assert!(yaml.contains("123456789012345678901234567890") && yaml.contains("0.25"), "{yaml}");
    let sql = data(D::Convert, "a,b\n0.123456789012,1.5", |p| p.target = Target::Sql).unwrap();
    assert!(!sql.contains("\"a\" DECIMAL(38, 10)") && sql.contains("\"b\" DECIMAL(38, 10)"), "{sql}");
}

#[test]
fn same_paths_do_not_overwrite() {
    let out = data(D::Convert, r#"[{"a.b":1,"a":{"b":2}}]"#, |p| p.target = Target::Csv).unwrap();
    assert!(out.contains('1') && out.contains('2'), "{out}");
}

#[test]
fn table_cells_keep_signs_in_markdown() {
    let out = data(D::Convert, "a\nList<int>", |p| p.target = Target::Markdown).unwrap();
    assert!(mark(M::Html, &out).contains("List&lt;int&gt;"), "{out}");
    assert!(mark(M::Preview, &out).contains("\\<int"), "{out}");
}

/// A small file must not need the memory of the whole computer.
#[test]
fn uneven_and_deep_data_are_refused() {
    let wide = format!("{}\n{}", ",".repeat(400_000), "a\n".repeat(400_000));
    assert!(quick("wide", || data(D::Clean, &wide, |_| ())).is_err());
    let keys = format!("[{}]", (0..40_000).map(|i| format!("{{\"k{i}\":1}}")).collect::<Vec<_>>().join(","));
    assert!(quick("keys", || data(D::Convert, &keys, |p| p.target = Target::Csv)).is_err());
    let deep = format!("{{\"{}\":1}}", vec!["a"; 100_000].join("."));
    let _ = quick("deep", || data(D::Unflatten, &deep, |_| ()));
    let holes = format!("{{{}}}", (0..300).map(|i| format!("\"k{i}[1000000]\":1")).collect::<Vec<_>>().join(","));
    assert!(quick("holes", || data(D::Unflatten, &holes, |_| ())).is_err());
    let bomb = (1..12).fold("a0: &a0 [x,x,x,x,x,x,x,x,x]\n".to_string(), |s, i| s + &format!("a{i}: &a{i} [{}]\n", vec![format!("*a{}", i - 1); 9].join(",")));
    assert!(quick("bomb", || data(D::Convert, &bomb, |p| p.source = Source::Yaml)).is_err());
    let nested = "[".repeat(100_000);
    assert!(data(D::Convert, &nested, |p| p.source = Source::Yaml).is_err());
    let path = "[?(@".repeat(50_000);
    assert!(quick("path", || data(D::Find, "{\"a\":1}", |p| p.query = path.clone())).is_err());
    let list = format!("{}1{}", "[".repeat(150), "]".repeat(150));
    let _ = quick("find", || data(D::Find, &list, |p| p.query = "$..*..*..*..*".into()));
}

/// What a table holds survives the way there and back.
#[test]
fn tables_survive_the_round_trip() {
    let mut rng = StdRng::seed_from_u64(845);
    let pieces = ["a", "1", "0", "-", ".", ",", ";", "\"", "'", "\n", "\r\n", "\t", " ", "|", "\\", "ž", "🙂", "\u{a0}", "true", "null", "~", ": ", "#", "<b>", "&", "%", "@", "`", "{", "}", "[", "]", "!", "*", "=", "e5", "2024-01-01", "\u{85}", "\u{2028}", "\u{feff}", "\u{7f}"];
    for round in 0..5000 {
        let mut cell = |most: usize| (0..rng.gen_range(0..most)).map(|_| pieces[rng.gen_range(0..pieces.len())]).collect::<String>();
        let rows: Vec<Vec<String>> = (0..3).map(|_| (0..3).map(|_| cell(5)).collect()).collect();
        let table = data_edit::table::Table { head: vec!["a".into(), format!("x{}", cell(3)), "z".into()], rows };
        // The name of a column loses the spaces around it on purpose.
        let mut table = table;
        table.head[1] = table.head[1].trim().into();
        for separator in [',', ';', '\t', '|'] {
            let csv = table.csv(separator, true);
            let (rows, open) = data_edit::table::read(&csv, separator);
            assert_eq!(open, None, "{csv:?}");
            assert_eq!(data_edit::table::Table::new(rows, true), table, "{round} {csv:?}");
        }
        let json = table.json(false).write(round % 2 == 0);
        assert_eq!(data_edit::table::Table::from_json(&data_edit::json::parse(&json).unwrap().0).unwrap(), table, "{json}");
        let yaml = data(D::Convert, &json, |p| p.target = Target::Yaml).unwrap();
        let back = data(D::Convert, &yaml, |p| p.source = Source::Yaml);
        assert_eq!(back.as_deref(), Ok(table.json(false).write(true).as_str()), "{yaml}");
    }
}

/// Values can't leave their quotes, whatever they contain.
#[test]
fn sql_values_stay_inside() {
    let mut rng = StdRng::seed_from_u64(91);
    let pieces = ["'", "\\", "''", "\\'", "--", "/*", "*/", ";", "\n", "\0", "x", "ž", "\"", "`", "]", "); DROP TABLE a;", "\u{1a}", "ʼ", "＇"];
    for _ in 0..5000 {
        let value: String = (0..rng.gen_range(1..8)).map(|_| pieces[rng.gen_range(0..pieces.len())]).collect();
        let table = data_edit::table::Table { head: vec!["a".into()], rows: vec![vec![value.clone()], vec!["END".into()]] };
        let json = table.json(false).write(false);
        for dialect in [data_edit::Dialect::Standard, data_edit::Dialect::MySql, data_edit::Dialect::SqlServer] {
            let out = data(D::Convert, &json, |p| (p.target, p.dialect) = (Target::Sql, dialect)).unwrap();
            let values = out.split_once("VALUES\n  (").unwrap().1;
            let mut chars = values.trim_start_matches('N').strip_prefix('\'').unwrap().chars().peekable();
            let mut read = String::new();
            while let Some(c) = chars.next() {
                match c {
                    '\'' if chars.next_if_eq(&'\'').is_none() => break,
                    '\\' if dialect == data_edit::Dialect::MySql => read.extend(chars.next()),
                    c => read.push(c),
                }
            }
            assert_eq!(read, value.replace('\0', ""), "{out}");
            assert_eq!(chars.collect::<String>(), "),\n  ('END');\n", "{out}");
        }
    }
}

#[test]
fn texts_take_extreme_values() {
    text(T::Number, "a\nb", |p| p.start = i64::MAX);
    text(T::Number, "a\nb", |p| p.start = i64::MIN);
    for shift in [i64::MIN, i64::MAX, -1] {
        assert_eq!(text(T::Decipher, &text(T::Cipher, "Abc xyz", |p| p.shift = shift), |p| p.shift = shift), "Abc xyz");
    }
    // A hard space keeps the number with its unit.
    assert_eq!(text(T::Wrap, "váží 10\u{a0}kg celkem", |p| p.width = 7), "váží\n10\u{a0}kg\ncelkem");
}

#[test]
fn long_strange_texts_are_fast() {
    std::thread::scope(|s| {
        for (name, input) in [
            ("nested", "<ul><li>".repeat(120_000)),
            ("mails", "a.".repeat(500_000)),
            ("signs", "@a@".repeat(300_000)),
            ("digits", "1 ".repeat(500_000)),
            ("links", (0..60_000).map(|i| format!("[a](b{i}) ")).collect()),
            ("open", "[".repeat(300_000)),
            ("stars", "*a _b ".repeat(150_000)),
            ("quotes", ">".repeat(300_000)),
            ("ticks", "`a``b".repeat(150_000)),
            ("tags", "<a href='".repeat(100_000)),
            ("scripts", "<script></".repeat(100_000)),
        ] {
            s.spawn(move || {
                for action in [M::Html, M::FromHtml, M::Contents, M::Tidy, M::Links, M::Plain] {
                    quick(&format!("{name} {action:?}"), || mark(action, &input));
                }
                quick(&format!("{name} html"), || text(T::Html, &input, |_| ()));
                for what in [What::Emails, What::Links, What::Phones, What::Numbers, What::Hashtags, What::Mentions] {
                    quick(&format!("{name} {what:?}"), || text(T::Extract, &input, |p| p.what = what));
                }
            });
        }
    });
}

/// Tidying changes only how the source looks, never the page.
#[test]
fn tidying_keeps_the_page() {
    let pieces = [
        "text", "text  ", "# A", "#A", "## B ##", "===", "---", "- a", "* b", "+ c", "  - d", "    * e", "1. f", "2) g", "   h", "    i", "```", "~~~", "> j", "> - k", "| a | b |", "|---|:-:|", "| `x|y` | z |",
        "* * *", "***", "**x**", "_y_", "`a`", "<div>", "</div>", "<!-- c", "-->", "[l](x.cz)", "[r]: /u", "\\", "- [ ] t", "\tq", "é\\", "| x", "a | b", "-|-", "",
        "", "",
    ];
    let mut rng = StdRng::seed_from_u64(2026);
    let shape = |s: String| s.split_whitespace().collect::<Vec<_>>().concat();
    let mut bad = Vec::new();
    for _ in 0..5000 {
        let text = (0..rng.gen_range(1..9)).map(|_| pieces[rng.gen_range(0..pieces.len())]).collect::<Vec<_>>().join("\n");
        let tidy = mark(M::Tidy, &text);
        if shape(mark(M::Html, &text)) != shape(mark(M::Html, &tidy)) {
            bad.push((text, tidy));
        } else {
            assert_eq!(mark(M::Tidy, &tidy), tidy, "{text:?}");
        }
    }
    bad.sort_by_key(|b| b.0.len());
    assert!(bad.is_empty(), "{} different, for example {:#?}", bad.len(), &bad[..bad.len().min(12)]);
}

#[test]
fn markdown_details() {
    // GitHub never uses the same address twice.
    assert_eq!(mark(M::Contents, "# a\n# a\n# a-1"), "- [a](#a)\n- [a](#a-1)\n- [a-1](#a-1-1)");
    let picture = mark(M::Html, "![x](data:image/png;base64,AAAA) ![y](data:image/svg+xml,<svg>) [z](data:image/png;base64,AAAA)");
    assert!(picture.contains("src=\"data:image/png;base64,AAAA\"") && !picture.contains("svg") && !picture.contains("href=\"data"), "{picture}");
    for link in ["javascript:x", "&#106;avascript:x", "java&Tab;script:x", "\u{1}javascript:x", "vbscript:x", "JaVaScRiPt&colon;x", "file:///etc/passwd"] {
        for out in [mark(M::Html, &format!("[a]({link}) <{link}>\n\n[b]\n\n[b]: {link}")), mark(M::Html, &mark(M::FromHtml, &format!("<a href=\"{link}\">t</a>")))] {
            let out = out.to_lowercase();
            assert!(!out.contains("href=\"j") && !out.contains("href=\"v") && !out.contains("href=\"f") && !out.contains("href=\"&") && !out.contains("href=\"%01"), "{link}: {out}");
        }
    }
}

/// Browsers allow lists and tables without closing tags.
#[test]
fn html_without_closing_tags() {
    let go = |text: &str| mark(M::FromHtml, text);
    assert_eq!(go("<ul><li>a<li>b</ul>c"), "- a\n- b\n\nc\n");
    assert_eq!(go("<ul><li>a<ul><li>b<li>c</ul><li>d</ul>"), "- a\n  - b\n  - c\n- d\n");
    assert_eq!(go("<table><tr><td>1<td>2<tr><td>3<td>4</table>x"), "| 1 | 2 |\n| --- | --- |\n| 3 | 4 |\n\nx\n");
    assert_eq!(go("<code>a``b</code>"), "```a``b```\n");
}

/// Every action takes anything without a crash.
#[test]
fn random_input_never_crashes() {
    std::thread::scope(|s| {
        for part in 0..4_u64 {
            s.spawn(move || {
                let mut rng = StdRng::seed_from_u64(7 + part);
                let seeds = ["{\"a\":[1,{\"b\":null}],\"c\":\"\\u00e9\"}", "a,b\n1,\"x\"\"y\"\n", "a: 1\nb:\n  - x\n", "<p>a &amp; <b>b</b></p>", "# A\n- [x](y)\n\n|a|\n|-|\n|b|", "e@x.cz +420 777 123 456 #tag", "$..a[?(@.b < 3)][0:2]['c']"];
                for _ in 0..1250 {
                    let mut bytes = seeds[rng.gen_range(0..seeds.len())].as_bytes().to_vec();
                    for _ in 0..rng.gen_range(1..6) {
                        let at = rng.gen_range(0..bytes.len());
                        match rng.gen_range(0..4) {
                            0 => bytes[at] = rng.r#gen(),
                            1 => _ = bytes.remove(at),
                            2 => bytes.insert(at, b"\"'\\<>[]{}|&#\n,;:$*"[rng.gen_range(0..18)]),
                            _ => bytes.extend_from_within(at..),
                        }
                        if bytes.is_empty() {
                            bytes.push(b'x');
                        }
                    }
                    let input = String::from_utf8_lossy(&bytes).into_owned();
                    for action in [D::Convert, D::Sort, D::Filter, D::Columns, D::Split, D::Merge, D::Unique, D::Clean, D::Transpose, D::Profile, D::Check, D::Keys, D::Flatten, D::Unflatten, D::Find, D::Compare, D::Escape, D::Unescape] {
                        let target = [Target::Json, Target::Csv, Target::Yaml, Target::Sql, Target::Markdown, Target::Html, Target::TypeScript, Target::Schema][rng.gen_range(0..8)];
                        let _ = data(action, &input, |p| {
                            (p.target, p.query, p.other) = (target, input.chars().take(40).collect(), "[1]".into());
                            p.columns = if input.len() % 2 == 0 { "1,2".into() } else { String::new() };
                        });
                    }
                    for action in [T::Replace, T::Extract, T::Compare, T::Stats, T::Repeats, T::Clean, T::Accents, T::Html, T::Quotes, T::Number, T::Reverse, T::Shuffle, T::Around, T::Join, T::Wrap, T::Names, T::Slug, T::Morse, T::FromMorse, T::Rot13, T::Frequency, T::Mirror, T::Repeat, T::Cipher, T::Braille, T::FromBraille, T::Spell, T::Style, T::Plain] {
                        text(action, &input, |p| (p.find, p.regex, p.other, p.width) = (input.chars().take(9).collect(), input.len() % 2 == 0, "a\nb".into(), 0));
                    }
                    for action in [M::Html, M::FromHtml, M::Contents, M::Tidy, M::Links, M::Plain] {
                        mark(action, &input);
                    }
                }
            });
        }
    });
}
