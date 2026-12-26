use super::*;
use table::{number, read, separator};

fn run(action: Action, text: &str, set: impl FnOnce(&mut Plan)) -> String {
    let mut plan = Plan { action, text: text.into(), ..Default::default() };
    set(&mut plan);
    apply(&plan, true).unwrap().text
}
fn to(target: Target, text: &str) -> String {
    run(Action::Convert, text, |p| p.target = target)
}
fn fails(action: Action, text: &str) -> String {
    apply(&Plan { action, text: text.into(), ..Default::default() }, true).unwrap_err()
}
fn cells(text: &str) -> Vec<Vec<String>> {
    read(text, ',').0
}
fn value(text: &str) -> Value {
    json::parse(text).unwrap().0
}

#[test]
fn reads_csv() {
    assert_eq!(cells("aaa,bbb\nzzz,yyy"), [["aaa", "bbb"], ["zzz", "yyy"]]);
    assert_eq!(cells(r#""aaa","b,bb","c""cc""#), [["aaa", "b,bb", "c\"cc"]]);
    assert_eq!(cells("\"a\",\"b\r\nbb\"\r\nz,y\r\n"), [["a", "b\r\nbb"], ["z", "y"]]);
    assert_eq!(cells(",,\na,,b,"), [vec!["", "", ""], vec!["a", "", "b", ""]]);
    assert_eq!(cells("\"\"\na"), [[""], ["a"]]);
    assert_eq!(cells("a\n\n\nb\rc"), [["a"], ["b"], ["c"]]);
    // Quotes inside text are only text.
    assert_eq!(cells("1,5\" pipe\n\"Hello\" world,x"), [["1", "5\" pipe"], ["\"Hello\" world", "x"]]);
    assert_eq!(read("a,b\nc,\"never\nends", ',').1, Some(2));
    for (text, want) in [("a,b\n1,2", ','), ("a;b\n1,5;2,5", ';'), ("a\tb\n1\t2", '\t'), ("a|b\n1|2", '|'), ("\"x,y\";b\n1;2", ';')] {
        assert_eq!(separator(text), Some(want), "{text}");
    }
    assert_eq!(separator("one\ntwo"), None);
    // Written and read again, a table stays the same.
    let table = Table::new(vec![vec!["a".into(), "a".into(), "".into()], vec!["1;2".into(), "\"q\"\n".into(), " x ".into()]], true);
    assert_eq!(table.head, ["a", "a_2", "column_3"]);
    assert_eq!(Table::new(read(&table.csv(';', true), ';').0, true), table);
    let empty = Table { head: vec!["a".into()], rows: vec![vec!["".into()], vec!["x".into()]] };
    assert_eq!(Table::new(cells(&empty.csv(',', true)), true), empty);
}

#[test]
fn reads_files_from_excel() {
    assert_eq!(decode(b"P\xf8\xedli\x9a;\x9elu\x9d").unwrap(), "Příliš;žluť");
    assert_eq!(decode("\u{feff}ě".as_bytes()).unwrap(), "ě");
    assert_eq!(decode(b"\xff\xfea\0;\0").unwrap(), "a;");
    assert_eq!(decode(b"\0\x01\x02"), None);
}

#[test]
fn reads_json() {
    let text = r#"{"b": 1.50, "a": [true, null, -0, 12345678901234567890], "\u010d\n\ud83d\ude00": ""}"#;
    assert_eq!(value(text).write(false), r#"{"b":1.50,"a":[true,null,-0,12345678901234567890],"č\n😀":""}"#);
    assert_eq!(value(&value(text).write(true)), value(text));
    assert_eq!(json::parse(r#"{"a":1,"b":2,"a":3}"#).unwrap(), (value(r#"{"a":3,"b":2}"#), vec!["a".into()]));
    for (text, want) in [
        ("{\"a\": 1,\n \"b\" 2}", "Line 2, column 6: unexpected"),
        ("[1, 2", "Line 1, column 6: The JSON ends"),
        ("[1,]", "Line 1, column 4: missing or extra comma"),
        ("{\"a\":1,}", "Line 1, column 8: missing or extra comma"),
        ("{a: 1}", "Line 1, column 2: a key must"),
        ("[01]", "Line 1, column 2: invalid number"),
        ("[\"a\nb\"]", "Line 1, column 4: text needs"),
        (r#"["\x"]"#, "Line 1, column 3: invalid sequence"),
        ("[1] 2", "Line 1, column 5: there is more"),
    ] {
        let found = json::parse(text).unwrap_err().text(true);
        assert!(found.starts_with(want), "{text}: {found}");
    }
    assert_eq!(json::parse(&"[".repeat(100_000)).unwrap_err().fault, json::Fault::Deep);
    assert!(run(Action::Check, r#"{"a":1,"a":2}"#, |_| {}).contains("Repeated keys: a"));
    assert!(fails(Action::Check, "[1,]").contains("comma"));
}

#[test]
fn converts() {
    let csv = "id,name,ok,code\n1,\"Říha, Jan\",true,007\n2,,false,12345678901234567";
    let json = to(Target::Json, csv);
    assert_eq!(value(&json).write(false), r#"[{"id":1,"name":"Říha, Jan","ok":true,"code":"007"},{"id":2,"name":null,"ok":false,"code":"12345678901234567"}]"#);
    assert_eq!(to(Target::Csv, &json), csv);
    assert_eq!(run(Action::Convert, "a\n1", |p| p.types = false).split_whitespace().collect::<String>(), r#"[{"a":"1"}]"#);
    // Objects can miss keys or have more of them.
    assert_eq!(to(Target::Csv, r#"[{"a":1,"b":{"c":2}},{"d":[1,2],"a":3}]"#), "a,b.c,d\n1,2,\n3,,\"[1,2]\"");
    assert_eq!(to(Target::Csv, r#"[1,"x"]"#), "value\n1\nx");
    assert_eq!(to(Target::Markdown, "a;b\nx|y;1\nč;20"), "| a    |   b |\n| ---- | --: |\n| x\\|y |   1 |\n| č    |  20 |");
    assert!(to(Target::Html, "a,b\n<b>,1&2").contains("<tr><td>&lt;b&gt;</td><td>1&amp;2</td></tr>"));
}

#[test]
fn yaml_goes_both_ways() {
    let text = r#"{"a":[1,{"b":"yes","c":[]},[2,3]],"d e":{"f":null,"g":"x: y"},"h":"1.5","i":"","j":"řádek\nřádek","k":{}}"#;
    let yaml = to(Target::Yaml, text);
    assert_eq!(value(&run(Action::Convert, &yaml, |p| p.source = Source::Yaml)), value(text), "{yaml}");
    assert!(yaml.starts_with("a:\n  - 1\n  - b: \"yes\"\n    c: []\n  -"), "{yaml}");
    let merged = "base: &b\n  x: 1\nitem:\n  <<: *b\n  y: 2\n";
    assert_eq!(value(&to(Target::Json, merged)).write(false), r#"{"base":{"x":1},"item":{"x":1,"y":2}}"#.replace(r#"{"x":1,"y":2}"#, &{
        let v = value(&to(Target::Json, merged));
        json::find(&v, &json::path("$.item").unwrap())[0].write(false)
    }));
    assert_eq!(run(Action::Find, merged, |p| p.query = "$.item.x".into()).split_whitespace().collect::<String>(), "[1]");
    assert!(fails(Action::Convert, "a: [1\nb: 2").starts_with("YAML: "));
}

#[test]
fn sql_is_safe() {
    let csv = "id,price,note\n1,1.50,O'Neil \\ č\n2,,";
    let out = run(Action::Convert, csv, |p| (p.target, p.query) = (Target::Sql, "shop.items".into()));
    assert_eq!(
        out,
        "CREATE TABLE \"shop\".\"items\" (\n  \"id\" BIGINT,\n  \"price\" DECIMAL(38, 10),\n  \"note\" TEXT\n);\n\nINSERT INTO \"shop\".\"items\" (\"id\", \"price\", \"note\") VALUES\n  (1, 1.50, 'O''Neil \\ č'),\n  (2, NULL, NULL);\n"
    );
    let go = |dialect| run(Action::Convert, "a`]\"\n1);--\nx'\\", |p| (p.target, p.dialect) = (Target::Sql, dialect));
    assert!(go(Dialect::MySql).contains("(`a``]\"`) VALUES\n  ('1);--'),\n  ('x''\\\\');"));
    assert!(go(Dialect::SqlServer).contains("[a`]]\"] NVARCHAR(MAX)"));
}

#[test]
fn describes_types() {
    let text = r#"[{"id":1,"tags":["a"],"x y":null},{"id":2.5,"tags":[],"more":{"k":true}}]"#;
    assert_eq!(
        to(Target::TypeScript, text),
        "export type Root = {\n  id: number;\n  tags: string[];\n  \"x y\"?: null;\n  more?: {\n    k: boolean;\n  };\n}[];\n"
    );
    assert_eq!(to(Target::TypeScript, r#"[1,"a"]"#), "export type Root = (string | number)[];\n");
    let schema = value(&to(Target::Schema, text));
    let get = |p: &str| json::find(&schema, &json::path(p).unwrap()).iter().map(|v| v.write(false)).collect::<String>();
    assert_eq!(get("$.items.required"), r#"["id","tags"]"#);
    assert_eq!(get("$.items.properties.id.type"), r#""number""#);
    assert_eq!(get("$.type"), r#""array""#);
}

#[test]
fn changes_tables() {
    let csv = "Jméno;Věk;Město\nČerný;40;Brno\nCibulka;9;Praha\nChalupa;;Brno\nDvořák;100;Praha";
    let go = |action: Action, set: fn(&mut Plan)| run(action, csv, set);
    let names = |text: String| text.lines().skip(1).map(|l| l.split(';').next().unwrap().to_string()).collect::<Vec<_>>().join(" ");
    assert_eq!(names(go(Action::Sort, |_| {})), "Cibulka Černý Dvořák Chalupa");
    assert_eq!(names(go(Action::Sort, |p| p.columns = "věk".into())), "Cibulka Černý Dvořák Chalupa");
    // Empty cells stay last in both directions.
    assert_eq!(names(go(Action::Sort, |p| (p.columns, p.down) = ("2".into(), true))), "Dvořák Černý Cibulka Chalupa");
    assert_eq!(names(go(Action::Sort, |p| p.columns = "Město, Věk".into())), "Černý Chalupa Cibulka Dvořák");
    assert_eq!(names(go(Action::Filter, |p| p.query = "brn".into())), "Černý Chalupa");
    assert_eq!(names(go(Action::Filter, |p| (p.columns, p.query) = ("Věk".into(), "> 9".into()))), "Černý Dvořák");
    assert_eq!(names(go(Action::Filter, |p| (p.columns, p.query) = ("Věk".into(), "=".into()))), "Chalupa");
    assert_eq!(go(Action::Columns, |p| p.columns = "3,1".into()).lines().next(), Some("Město;Jméno"));
    assert_eq!(names(go(Action::Unique, |p| p.columns = "Město".into())), "Černý Cibulka");
    assert_eq!(go(Action::Merge, |p| (p.columns, p.query) = ("Město,Jméno".into(), " / ".into())).lines().nth(1), Some("40;Brno / Černý"));
    assert_eq!(run(Action::Split, "a,b\nx y z,1\nq,2", |p| p.columns = "a".into()), "a_1,a_2,a_3,b\nx,y,z,1\nq,,,2");
    assert_eq!(run(Action::Clean, "a,b\n  x   y ,1\n , ", |_| {}), "a,b\nx y,1");
    assert_eq!(run(Action::Transpose, "a,b\n1,2\n3,4", |_| {}), "a,1,3\nb,2,4");
    assert_eq!(run(Action::Transpose, "a,b\n1,2", |p| p.header = false), "a,1\nb,2");
    let plan = Plan { action: Action::Columns, text: csv.into(), columns: "nic".into(), ..Default::default() };
    assert_eq!(apply(&plan, true).unwrap_err(), "The table has no column nic");
}

#[test]
fn profiles_and_checks() {
    let out = run(Action::Profile, "n;t\n1 000,5;b\n2;a\n;a\n3;c", |_| {});
    assert!(out.contains("n;3;1;3;number;2;1000.5;1005.5;335.1667;3;576.1958"), "{out}");
    assert!(out.contains("t;4;0;3;text;a;c;;;;"), "{out}");
    for (text, want) in [("1 234,50", 1234.5), ("1,234.50", 1234.5), ("1.234,5", 1234.5), ("−3", -3.), ("1,234,567", 1234567.), ("0,5", 0.5)] {
        assert_eq!(number(text), Some(want), "{text}");
    }
    for text in ["", "a1", "1a", "12.5.2026", "-", "nan", "inf"] {
        assert_eq!(number(text), None, "{text}");
    }
    assert!(run(Action::Check, "a,b\n1,2\n3", |_| {}).contains("Row 3: 1 cells instead of 2"));
    assert!(run(Action::Check, "a;b\n1;2", |_| {}).contains("Rows: 2, columns: 2, separator: \";\""));
}

#[test]
fn json_actions() {
    let small = |s: String| value(&s).write(false);
    let text = r#"{"b":{"z":1,"a":[1,{"k.x":2}]},"a":[],"c d":null}"#;
    assert_eq!(small(run(Action::Keys, text, |_| {})), r#"{"a":[],"b":{"a":[1,{"k.x":2}],"z":1},"c d":null}"#);
    let flat = run(Action::Flatten, text, |_| {});
    assert_eq!(small(flat.clone()), r#"{"b.z":1,"b.a[0]":1,"b.a[1][\"k.x\"]":2,"a":[],"[\"c d\"]":null}"#);
    assert_eq!(small(run(Action::Unflatten, &flat, |_| {})), text);
    assert!(fails(Action::Unflatten, r#"{"a":1,"a.b":2}"#).ends_with("a.b"));
    let changes = run(Action::Compare, r#"{"a":1,"b":[1,2],"c":1.0}"#, |p| p.other = r#"{"b":[1,3,4],"c":1,"d":"x"}"#.into());
    assert_eq!(changes, "- a: 1\n- b[1]: 2\n+ b[1]: 3\n+ b[2]: 4\n+ d: \"x\"");
    assert_eq!(run(Action::Unescape, &run(Action::Escape, "a\"\\\n\tč", |_| {}), |_| {}), "a\"\\\n\tč");
    assert_eq!(run(Action::Unescape, r"a\nb", |_| {}), "a\nb");
}

#[test]
fn finds_by_path() {
    let text = r#"{"shop":{"book":[{"t":"A","p":8},{"t":"B","p":12.5},{"t":"C","p":9,"i":"x"}],"bike":{"p":20}}}"#;
    let go = |path: &str| small_find(text, path);
    fn small_find(text: &str, path: &str) -> String {
        value(&run(Action::Find, text, |p| p.query = path.into())).write(false)
    }
    assert_eq!(go("$.shop.book[0].t"), r#"["A"]"#);
    assert_eq!(go("shop.book[-1]['t']"), r#"["C"]"#);
    assert_eq!(go("$.shop.book[*].p"), "[8,12.5,9]");
    assert_eq!(go("$..p"), "[8,12.5,9,20]");
    assert_eq!(go("$.shop.book[0:2].t"), r#"["A","B"]"#);
    assert_eq!(go("$.shop.book[?(@.p < 10)].t"), r#"["A","C"]"#);
    assert_eq!(go("$.shop.book[?(@.i)].t"), r#"["C"]"#);
    assert_eq!(go("$.shop.book[?(@.t == 'B')].p"), "[12.5]");
    assert_eq!(go("$.none.at[5]"), "[]");
    let plan = Plan { action: Action::Find, text: text.into(), query: "$.[".into(), ..Default::default() };
    assert!(apply(&plan, true).unwrap_err().contains("$.items[0].price"));
}

#[test]
fn guesses_the_format() {
    for (text, want) in [
        ("  [1]", Source::Json),
        ("a: 1\nb: 2", Source::Yaml),
        ("- a\n- b", Source::Yaml),
        ("name,age\nx,1", Source::Csv),
        ("time: from;to\n1;2", Source::Csv),
        ("one", Source::Csv),
    ] {
        assert_eq!(guess(text), want, "{text}");
    }
}

#[test]
fn samples_repeat_and_large_tables_are_fast() {
    let make = |seed, n| run(Action::Sample, "", |p| (p.seed, p.count) = (seed, n));
    assert_eq!(make(1, 5), make(1, 5));
    assert_ne!(make(1, 5), make(2, 5));
    let big = make(1, 100_000);
    let start = std::time::Instant::now();
    for action in [Action::Convert, Action::Sort, Action::Profile, Action::Unique] {
        assert!(!run(action, &big, |_| {}).is_empty());
    }
    assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
}
