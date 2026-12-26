use super::*;
use crate::form::{examples, packed};

fn code(action: Action, text: &str) -> Result<String, String> {
    apply(&Plan { action, text: text.into() }, true)
}
fn many(action: Action, values: &[&str]) -> Result<String, String> {
    code(action, &packed(&values.iter().map(|v| vec![vec![v.to_string()]]).collect::<Vec<_>>()))
}

#[test]
fn examples_give_results() {
    for (action, text) in examples(ITEMS) {
        let out = apply(&Plan { action, text }, true).unwrap_or_else(|e| panic!("{action:?} {e}"));
        let expected = match action {
            Action::Format => "return /x/.test(a)",
            Action::Minify => "console.log",
            Action::Strip => "console.log(jmeno, ",
            Action::Graphql => "\n    friends(first: 3) {\n      name\n    }",
            Action::Jsx => "<label htmlFor=\"a\" className=\"x\" style={{ color: \"red\", fontSize: \"12px\" }}>Text<br /></label>",
            Action::Check => "line 1  the image has no alt text",
            Action::Weight => "1  2  0  #menu .item:hover",
            Action::Explain => "group 1 named rok",
            Action::Redirect => "location = /stara { return 301 https://example.org/nova; }",
            Action::Readme => "- první věc",
            Action::Quote => "\"Řekl: \\\"Ahoj\\\"\\nKonec\"",
            Action::Clause => "id IN ('Eva', 'O''Neil')",
            _ => "",
        };
        assert!(out.contains(expected), "{action:?} {out}");
        assert!(!out.contains("interface") || action != Action::Strip);
    }
}

#[test]
fn selectors_have_the_right_weight() {
    for (selector, expected) in [
        ("*", (0, 0, 0)), ("li", (0, 0, 1)), ("ul ol+li", (0, 0, 3)), ("H1 + *[REL=up]", (0, 1, 1)), ("li.red.level", (0, 2, 1)), ("#s12:not(FOO)", (1, 0, 1)), (".foo :is(.bar, #baz)", (1, 1, 0)),
        (":where(#a .b)", (0, 0, 0)), ("a::before", (0, 0, 2)), ("p:first-line", (0, 0, 2)), ("a[title=\"x]#y\"]", (0, 1, 1)), (":nth-child(2n+1 of .a, #b)", (1, 1, 0)), (".a\\:b", (0, 1, 0)), ("li:nth-child(2)", (0, 1, 1)),
    ] {
        assert_eq!(weight(selector, 0), Some(expected), "{selector}");
    }
    for bad in ["", "a[", "#", "a:not(", "a%"] {
        assert_eq!(weight(bad, 0), None, "{bad}");
    }
}

#[test]
fn markup_keeps_the_content() {
    let jsx = markup::jsx;
    assert_eq!(jsx("<p>one<p>two {x}"), "<>\n<p>one</p><p>two {'{'}x{'}'}</p>\n</>");
    assert_eq!(jsx("<ul><li>a<li>b</ul>"), "<ul><li>a</li><li>b</li></ul>");
    assert_eq!(jsx("<DIV before=\"class=1\" onclick=\"go('a')\" data-X=1 disabled>&copy; for=</DIV>"), "<div before=\"class=1\" onClick={() => { go('a') }} data-x=\"1\" disabled>&copy; for=</div>");
    assert_eq!(jsx("<style>a{b:c}</style>"), "<style>{\"a{b:c}\"}</style>");
    assert_eq!(jsx("<i style=\"background:url(a;b);--x: 1\"></i>"), "<i style={{ background: \"url(a;b)\", \"--x\": \"1\" }}></i>");
    assert!(jsx("<!-- a */ --><b>").contains("{/* a * / */}<b></b>"));
    let check = |s: &str| markup::check(s, true);
    assert!(check("<div><span></div>").contains("<span> is not closed"));
    assert!(check("</b>").contains("no opening tag"));
    assert!(check("<p id=a><p id=a>").contains("already used"));
    assert!(check("<ul><li>a<li>b</ul><br><script>if (a<b) {}</script>").starts_with("Fine"));
}

#[test]
fn quotes_go_there_and_back() {
    let text = "Žlutý 'kůň' \"x\"\n\\t\t🙂 $HOME";
    for kind in ["json", "js", "sql", "csv", "shell"] {
        let there = quote(kind, false, text).unwrap();
        assert_eq!(quote(kind, true, &there).as_deref(), Some(text), "{kind} {there}");
    }
    assert_eq!(quote("js", true, "'\\ud83d\\ude42\\x41'").as_deref(), Some("🙂A"));
    assert_eq!(quote("json", true, "\"x"), None);
}

#[test]
fn random_values_have_their_form() {
    for ip in many(Action::Address, &["public", "300"]).unwrap().lines() {
        let ip: std::net::Ipv4Addr = ip.parse().unwrap();
        assert!(!ip.is_private() && !ip.is_loopback() && !ip.is_multicast());
    }
    assert!(many(Action::Address, &["ipv6", "3"]).unwrap().lines().all(|l| l.starts_with("fd") && l.parse::<std::net::Ipv6Addr>().is_ok()));
    assert!(many(Action::Address, &["mac", "50"]).unwrap().lines().all(|l| u8::from_str_radix(&l[..2], 16).unwrap() & 3 == 2));
    let ids = many(Action::Nano, &["21", "100", "abc"]).unwrap();
    assert!(ids.lines().count() == 100 && ids.lines().all(|l| l.len() == 21 && l.chars().all(|c| "abc".contains(c))));
    assert!(many(Action::Nano, &["21", "5", "aaa"]).is_err() && many(Action::Nano, &["0", "5", "ab"]).is_err());
    assert_eq!(many(Action::Clause, &["n", "number", "2", "1,2,2,3"]).unwrap(), "(n IN (1, 2)\n OR n IN (3))");
    assert!(many(Action::Clause, &["n", "number", "", "1; DROP TABLE"]).is_err());
}

#[test]
fn wrong_code_is_refused() {
    for action in [Action::Format, Action::Minify, Action::Strip] {
        assert!(code(action, "function ( {").is_err());
    }
    assert!(code(Action::Graphql, "{ a ").is_err());
    let text = code(Action::Graphql, "# {\n{ a(x: {b: \"}\"}) }").unwrap();
    assert_eq!(text, "# {\n{\n  a(x: {b: \"}\"})\n}");
    let text = code(Action::Graphql, "{ a b: c ... on User { id } ...F @skip(if: true) d }").unwrap();
    assert_eq!(text, "{\n  a\n  b: c\n  ... on User {\n    id\n  }\n  ...F @skip(if: true)\n  d\n}");
}

#[test]
fn malformed_inputs() {
    robustness(&examples(ITEMS), apply);
}

/// The changed code has to do the same as before. Needs `node`.
#[test]
#[ignore = "needs node"]
fn real_node_runs_the_same() {
    use std::process::Command;
    let samples = [
        "let a = 1\nlet b = a\n++b\nconsole.log(a, b)",
        "function f() {\n  return /* komentář */ 5\n}\nconsole.log(f())",
        "function g() {\n  return\n  5\n}\nconsole.log(g())",
        "const r = /[/]\\/{2}/g; console.log('a////b'.replace(r, 'x'), 8 / 2 / 2)",
        "const x = 3; console.log(`a ${x > 2 ? `b ${x} \\` c` : '}'} d`)",
        "[1, 2, 3].forEach(function (n) {\n  const m = n * 2\n  console.log(m)\n  if (m > 3) console.log('víc')\n})",
        "var i = 0\nlabel: for (;;) { for (;;) { if (i++ > 2) break label } }\nconsole.log(i)",
        "class A { #p = 1; static s = 'ž'; get v() { return this.#p } async *it() { yield 1; yield 2 } }\n;(async () => { for await (const q of new A().it()) console.log(q, A.s, new A().v) })()",
        "const o = { a: 1, 'b-c': 2, ['d' + 1]: 3 }; const { a, ...z } = o; console.log(a, JSON.stringify(z), o?.x?.y ?? 'nic')",
        "console.log(1 - -1, 1 + +1, - -2, typeof typeof 1, !(1 in {}), 0.1 + 0.2, 1e21, 0xff, 1_000, 10n ** 20n)",
        "function toto() { return [this === undefined, arguments.length, toto.name] }\nconsole.log(toto(1, 2)[1], toto()[2])",
        "try { throw new Error('chyba') } catch ({ message }) { console.log(message) } finally { console.log('konec') }",
        "const f2 = (a, b = a * 2, ...c) => ({ a, b, n: c.length }); console.log(JSON.stringify(f2(1)), JSON.stringify(f2(1, 2, 3, 4)))",
        "const s = 'řádek\\u2028\\n\\x41'; console.log(s.length, [...'🙂a'].length, '</script>')",
        "if (true) function deklarace() {}\nconsole.log(typeof deklarace)\nvar undefined2; console.log(undefined2 === void 0)",
    ];
    let run = |source: &str| {
        let out = Command::new("node").args(["-e", source]).output().unwrap();
        assert!(out.status.success(), "{source}\n{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    for source in samples {
        let before = run(source);
        for action in [Action::Format, Action::Minify, Action::Strip] {
            let changed = code(action, source).unwrap_or_else(|e| panic!("{source}\n{e}"));
            assert_eq!(run(&changed), before, "{action:?}\n{source}\n---\n{changed}");
        }
    }
    let types = "enum B { X = 1, Y }\nabstract class K<T extends object> { constructor(private readonly v: T, public n?: number) {} abstract m(): void }\nclass L extends K<{ a: number }> { m() { console.log(B.Y, B[1], this.n) } }\nnew L({ a: 1 }, 7).m()\nfunction p(this: unknown, x: string | null): x is string { return x! !== null }\nconsole.log(p('a') satisfies boolean, <number>5)\nnamespace N { export const q = 3 }\nconsole.log(N.q)";
    assert_eq!(run(&code(Action::Strip, types).unwrap()), "2 X 7\ntrue 5\n3\n");
}
