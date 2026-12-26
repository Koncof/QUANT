use super::*;

fn run(action: Action, text: &str) -> String {
    apply(&Plan { action, text: text.into(), page: false }, true).unwrap()
}

#[test]
fn makes_safe_html() {
    assert_eq!(run(Action::Html, "# A & b\n\n*x* **y** ~~z~~ `<`"), "<h1>A &amp; b</h1>\n<p><em>x</em> <strong>y</strong> <del>z</del> <code>&lt;</code></p>\n");
    let out = run(Action::Html, "<script>x()</script>\n\n[a](javascript:x) [b](JAVA\tSCRIPT:x) [c](https://x.cz) ![d](data:text/html,x) [e](/a:b)");
    assert!(!out.contains("<script") && !out.to_lowercase().contains("href=\"java") && !out.contains("data:"), "{out}");
    assert!(out.contains("href=\"https://x.cz\"") && out.contains("href=\"/a:b\""), "{out}");
    let page = apply(&Plan { action: Action::Html, text: "# <Á>".into(), page: true }, false).unwrap();
    assert!(page.contains("<html lang=\"cs\">") && page.contains("<title>&lt;Á&gt;</title>"), "{page}");
}

#[test]
fn lists_contents() {
    let text = "# Úvod\n## Co a jak?\n```\n# ne\n```\n## `kód` [x]\n### Co a jak?\nPodnadpis\n===";
    assert_eq!(run(Action::Contents, text), "- [Úvod](#úvod)\n  - [Co a jak?](#co-a-jak)\n  - [kód \\[x\\]](#kód-x)\n    - [Co a jak?](#co-a-jak-1)\n- [Podnadpis](#podnadpis)");
    assert_eq!(run(Action::Contents, "text"), "");
    assert_eq!(run(Action::Links, "[a](x.cz) <https://b.cz> ![i](i.png) [a](x.cz) [r]\n\n[r]: /ref"), "x.cz\nhttps://b.cz\ni.png\n/ref");
}

#[test]
fn takes_marks_away() {
    let text = "# A\n\nb *c*\nd\n\n1. x\n2. y\n   - z\n\n> q\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n- [x] t";
    assert_eq!(run(Action::Plain, text), "A\n\nb c d\n\n1. x\n2. y\n  - z\n\nq\n\na\tb\n1\t2\n\n- [x] t");
}

#[test]
fn tidies() {
    let text = "Title\n=====\n## Sub ##\ntext  \nmore   \n* one\n* two\n\n\n\n```\n*  x  \n\n\n\ny\n```\n|a|b|\n|:-|--:|\n|long cell|1|\n* * *\n";
    let want = "# Title\n\n## Sub\n\ntext\\\nmore\n- one\n- two\n\n```\n*  x  \n\n\n\ny\n```\n| a         |   b |\n| :-------- | --: |\n| long cell |   1 |\n* * *\n";
    assert_eq!(run(Action::Tidy, text), want);
    assert_eq!(run(Action::Tidy, want), want);
    // The page looks the same afterwards.
    let strip = |s: String| s.split_whitespace().collect::<String>();
    assert_eq!(strip(run(Action::Html, text)), strip(run(Action::Html, want)));
    assert_eq!(run(Action::Tidy, "#!/bin/sh\n#tag\n# C#"), "#!/bin/sh\n#tag\n\n# C#\n");
}

#[test]
fn reads_html() {
    let go = |text: &str| run(Action::FromHtml, text);
    assert_eq!(go("<h2>A <b>b</b></h2><p>x <i>y</i>, <a href='https://x.cz/?a=1&amp;b=2'>z</a></p>"), "## A **b**\n\nx *y*, [z](https://x.cz/?a=1&b=2)\n");
    assert_eq!(go("<ul><li>a<ol start=3><li>b</li><li>c</li></ol></li><li>d</li></ul>"), "- a\n  3. b\n  4. c\n- d\n");
    assert_eq!(go("<pre><code>if (a &lt; b) {\n  *x*\n}</code></pre>"), "```\nif (a < b) {\n  *x*\n}\n```\n");
    assert_eq!(go("<table><tr><th>A</th><th>B|C</th></tr><tr><td>1</td><td><p>2</p></td></tr></table>"), "| A | B\\|C |\n| --- | --- |\n| 1 | 2 |\n");
    assert_eq!(go("a<blockquote><p>x</p><p>y</p></blockquote>b"), "a\n\n> x\n>\n> y\n\nb\n");
    assert_eq!(go("<ul><li><p>a</p></li><li></li><li><p>b</p><p>c</p></li></ul>d"), "- a\n-\n- b\n  c\n\nd\n");
    assert_eq!(go("<script>no()</script><style>x</style>2 * 3 _a_<br>b <img src=\"i.png\" alt=\"I\">"), "2 \\* 3 \\_a\\_\\\nb ![I](i.png)\n");
    assert_eq!(go("<a href=\"javascript:x\">t</a> <a href='x'></a><code>a`b</code>"), "t ``a`b``\n");
}

#[test]
fn html_and_back_keeps_the_page() {
    let text = "# Title\n\nSome *text* with `code` and [link](https://x.cz).\n\n- a\n- b\n  - c\n\n1. x\n2. y\n\n> quote\n\n```\nlet x = 1;\n```\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n";
    let page = run(Action::Html, text);
    assert_eq!(run(Action::Html, &run(Action::FromHtml, &page)), page);
}

#[test]
fn nothing_crashes() {
    for text in ["", "|", "||\n|-|", "|a\n|-|\n|b|c|", "`", "~~~", "#", "######## x", "* ", "[](", "<", "<a", "<!--", "</", "<table><td>x</table></td>", "<a href", "ě<b>š", "  \n\\"] {
        for action in [Action::Preview, Action::Html, Action::FromHtml, Action::Contents, Action::Tidy, Action::Links, Action::Plain] {
            run(action, text);
        }
    }
    let deep = "<ul><li>".repeat(3000);
    run(Action::FromHtml, &deep);
}
