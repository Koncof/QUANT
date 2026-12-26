use super::*;

fn run(action: Action, text: &str, set: impl FnOnce(&mut Plan)) -> String {
    let mut plan = Plan { action, text: text.into(), ..Default::default() };
    set(&mut plan);
    apply(&plan, true).unwrap()
}
fn simple(action: Action, text: &str) -> String {
    run(action, text, |_| {})
}

#[test]
fn replaces() {
    let go = |text: &str, find: &str, to: &str, set: fn(&mut Plan)| {
        run(Action::Replace, text, |p| {
            (p.find, p.replace) = (find.into(), to.into());
            set(p);
        })
    };
    assert_eq!(go("Cat cat CAT", "cat", "dog", |_| {}), "dog dog dog");
    assert_eq!(go("Cat cat CAT", "cat", "dog", |p| p.case = true), "Cat dog CAT");
    // Signs with a meaning in patterns are plain text here.
    assert_eq!(go("a.b a+b (x) $1", ".", "$&", |_| {}), "a$&b a+b (x) $1");
    assert_eq!(go("cat concat cats cat.", "cat", "X", |p| p.words = true), "X concat cats X.");
    assert_eq!(go("été étés été", "été", "X", |p| p.words = true), "X étés X");
    assert_eq!(go("a-b-c", "-", "", |_| {}), "abc");
    assert_eq!(go("abc", "", "x", |_| {}), "abc");
    assert_eq!(go("2026-04-15", r"(\d+)-(\d+)-(\d+)", "$3/$2/$1", |p| p.regex = true), "15/04/2026");
    let plan = Plan { text: "a".into(), find: "(".into(), regex: true, ..Default::default() };
    assert!(apply(&plan, true).unwrap_err().starts_with("Error in the pattern: "));
}

#[test]
fn extracts() {
    let go = |text: &str, what: What| run(Action::Extract, text, |p| p.what = what);
    assert_eq!(go("Ann@X.io ann@x.io, bob@mail.example.com.", What::Emails), "Ann@X.io\nbob@mail.example.com");
    assert_eq!(go("Пишите: иван@почта.рф", What::Emails), "иван@почта.рф");
    assert_eq!(go("no addresses @here", What::Emails), "");
    assert_eq!(
        go("See https://x.io/A, (https://x.io/a_(b)). www.seznam.cz! example.com https://x.io/A", What::Links),
        "https://x.io/A\nhttps://x.io/a_(b)\nwww.seznam.cz"
    );
    assert_eq!(
        go("Volej +420 777 123 456 nebo (02) 1234-5678. Dne 25.12.2026 a 2026-12-25, č. 12.", What::Phones),
        "+420 777 123 456\n(02) 1234-5678"
    );
    assert_eq!(go("−5 °C, 1 234,50 Kč, 10-20, COVID-19, 5 5", What::Numbers), "−5\n1 234,50\n10\n20\n19\n5\n5");
    assert_eq!(go("#Léto #léto #1 C#x &#39; a#b #a_1", What::Hashtags), "#Léto\n#a_1");
    assert_eq!(go("@jan.novak. me@x.cz @jan.novak (@eva)", What::Mentions), "@jan.novak\n@eva");
}

#[test]
fn compares() {
    let go = |a: &str, b: &str| run(Action::Compare, a, |p| p.other = b.into());
    assert_eq!(go("a\nb\nc", "a\nx\nc\nd"), "  a\n- b\n+ x\n  c\n+ d");
    assert_eq!(go("same\r\ntext", "same\ntext"), "  same\n  text");
    // Both sides can always be put together again.
    let (a, b) = ("1\n2\n3\n4\n5\n6", "0\n1\n3\n4\n4\n6\n7");
    let diff = go(a, b);
    let side = |skip: char| diff.lines().filter(|l| !l.starts_with(skip)).map(|l| &l[2..]).collect::<Vec<_>>().join("\n");
    assert_eq!((side('+').as_str(), side('-').as_str()), (a, b));
}

#[test]
fn counts() {
    let text = "Ahoj světe! Jak se máš?\nDobře, díky.\n\nDruhý odstavec bez tečky";
    let out = simple(Action::Stats, text);
    for want in ["Words: 11", "Sentences: 4", "Paragraphs: 2", "Longest word: odstavec", "Reading time: 0:04 min"] {
        assert!(out.contains(want), "{want}\n{out}");
    }
    assert_eq!(simple(Action::Stats, "  "), "");
    assert_eq!(simple(Action::Repeats, "To je to, co je. A don't, don’t."), "2× to\n2× je");
}

#[test]
fn cleans() {
    assert_eq!(simple(Action::Clean, "  a \t b \n\n\n c\u{200b}d\u{a0}\n"), "a b\n\ncd");
    assert_eq!(simple(Action::Accents, "Příliš žluťoučký kůň, Łódź, Straße, Þór ÞÓR"), "Prilis zlutoucky kun, Lodz, Strasse, Thor THOR");
    assert_eq!(simple(Action::Accents, "e\u{301} 東京 й"), "e 東京 и");
    assert_eq!(simple(Action::Quotes, "„Ahoj“ – it’s…"), "\"Ahoj\" - it's...");
}

#[test]
fn reads_html() {
    let go = |text: &str| simple(Action::Html, text);
    assert_eq!(go("<b>Fish</b> &amp; <i>chips</i> &lt;3 &eacute;t&eacute; &#x10d;&#269; &nic;"), "Fish & chips <3 été čč &nic;");
    assert_eq!(go("<h1>Title</h1><p>One</p><p>Two<br>three</p><div>a</div><div>b</div>"), "Title\n\nOne\n\nTwo\nthree\n\na\nb");
    assert_eq!(go("<p>\n   lots   of\n\tspace  </p>\n\n<p> here </p>"), "lots of space\n\nhere");
    assert_eq!(go("a<span> b </span>c"), "a b c");
    assert_eq!(go("<p>Code:</p><pre>  if (x) {\n    y();\n  }</pre>"), "Code:\n\n  if (x) {\n    y();\n  }");
    assert_eq!(go("<ul><li>apple</li><li>pear</li></ul><ol start=\"3\"><li>c</li><li>d</li></ol>"), "- apple\n- pear\n\n3. c\n4. d");
    assert_eq!(go("<ul><li>a<ul><li>b</li></ul></li><li>c</li></ul>"), "- a\n  - b\n- c");
    assert_eq!(go("<table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table>"), "A\tB\n1\t2");
    assert_eq!(go("<head><title>No</title></head><!-- <p>no</p> --><SCRIPT>if (a<b) no()</script>Shown<style>no</style>"), "Shown");
    assert_eq!(go("1 < 2 <a title=\"x > y\">ok</a> <"), "1 < 2 ok <");
    assert_eq!(go("<script>never closed"), "");
}

#[test]
fn changes_lines() {
    assert_eq!(run(Action::Number, "a\nb", |p| p.start = 9), " 9  a\n10  b");
    assert_eq!(simple(Action::Reverse, "a\r\nb\nc"), "c\nb\na");
    let mut mixed: Vec<_> = simple(Action::Shuffle, "a\nb\nc\nd").lines().map(String::from).collect();
    mixed.sort();
    assert_eq!(mixed, ["a", "b", "c", "d"]);
    let around = |p: &mut Plan| (p.before, p.after) = ("- ".into(), ";".into());
    assert_eq!(run(Action::Around, "a\n\nb", around), "- a;\n\n- b;");
    assert_eq!(run(Action::Join, " a\n\nb \n", |p| p.before = ", ".into()), "a, b");
    assert_eq!(run(Action::Wrap, "one two three\nžluťoučký", |p| p.width = 7), "one two\nthree\nžluťoučký");
}

#[test]
fn names() {
    let go = |text: &str, name: Name| run(Action::Names, text, |p| p.name = name);
    for (style, want) in [
        (Name::Camel, "parseHtmlTextV2Now"),
        (Name::Pascal, "ParseHtmlTextV2Now"),
        (Name::Snake, "parse_html_text_v2_now"),
        (Name::Kebab, "parse-html-text-v2-now"),
        (Name::Constant, "PARSE_HTML_TEXT_V2_NOW"),
        (Name::Dot, "parse.html.text.v2.now"),
    ] {
        assert_eq!(go("parseHTMLText_v2 now", style), want);
    }
    assert_eq!(go("AHOJ SVĚTE. jak je? „DOBŘE“", Name::Sentence), "Ahoj světe. Jak je? „Dobře“");
}

#[test]
fn slugs() {
    for (text, want) in [
        ("  Hello,   World!  ", "hello-world"),
        ("Příliš žluťoučký kůň", "prilis-zlutoucky-kun"),
        ("Ångström São Paulo Łódź Kraków", "angstrom-sao-paulo-lodz-krakow"),
        ("Þórður Œuvre Đorđe", "thordur-oeuvre-dorde"),
        ("İstanbul ılık", "istanbul-ilik"),
        ("ﬁnal ｗｅｂ ²", "final-web-2"),
        ("Don’t Stop Believin'", "dont-stop-believin"),
        ("Привет мир 2026 🎉", "2026"),
    ] {
        assert_eq!(simple(Action::Slug, text), want);
    }
}

#[test]
fn codes() {
    assert_eq!(simple(Action::Morse, "SOS"), "... --- ...");
    assert_eq!(simple(Action::Morse, "Café naïve"), "-.-. .- ..-. . / -. .- .. ...- .");
    assert_eq!(simple(Action::FromMorse, "···· . .-.. .-.. --- / .–– --- .-. .-.. -.. ........"), "HELLO WORLD?");
    let all: String = MORSE.iter().map(|m| m.0).collect();
    assert_eq!(simple(Action::FromMorse, &simple(Action::Morse, &all)), all);
    assert_eq!(simple(Action::Rot13, &simple(Action::Rot13, "Ahoj, Světe!")), "Ahoj, Světe!");
    assert_eq!(simple(Action::Rot13, "Hello"), "Uryyb");
    assert_eq!(run(Action::Lorem, "", |p| p.count = 2).split("\n\n").count(), 2);
}

#[test]
fn long_text_is_refused_and_large_text_is_fast() {
    let plan = Plan { text: "a".repeat(LIMIT + 1), ..Default::default() };
    assert!(apply(&plan, true).is_err());
    let text = "Ahoj @jan, <b>piš</b> na a@b.cz nebo +420 777 123 456. https://x.io/a\n".repeat(20_000);
    for action in [Action::Extract, Action::Stats, Action::Repeats, Action::Html, Action::Accents, Action::Slug, Action::Compare] {
        let start = std::time::Instant::now();
        assert!(!simple(action, &text).is_empty());
        assert!(start.elapsed().as_secs() < 10, "{action:?}");
    }
}

#[test]
fn ciphers() {
    let go = |action, cipher, text: &str| run(action, text, |p| (p.cipher, p.key) = (cipher, "Lemon".into()));
    assert_eq!(go(Action::Cipher, Cipher::Caesar, "Xyz, ahoj!"), "Abc, dkrm!");
    // The example from the usual description of this cipher.
    assert_eq!(go(Action::Cipher, Cipher::Vigenere, "ATTACK AT DAWN"), "LXFOPV EF RNHR");
    assert_eq!(go(Action::Cipher, Cipher::Atbash, "Abc xyz"), "Zyx cba");
    for cipher in [Cipher::Caesar, Cipher::Vigenere, Cipher::Atbash] {
        let secret = go(Action::Cipher, cipher, "Žluťoučký Kůň 1!");
        assert_eq!(go(Action::Decipher, cipher, &secret), "Žluťoučký Kůň 1!");
    }
    assert_eq!(run(Action::Cipher, "abc", |p| p.cipher = Cipher::Vigenere), "abc");
    assert_eq!(run(Action::Cipher, "abc", |p| p.shift = i64::MIN), run(Action::Cipher, "abc", |p| p.shift = i64::MIN % 26));
}

#[test]
fn writes_braille() {
    assert_eq!(simple(Action::Braille, "Ahoj 2026"), "⠠⠁⠓⠕⠚ ⠼⠃⠚⠃⠋");
    assert_eq!(simple(Action::Braille, "řeč"), "⠺⠑⠩");
    let text = "Příliš žluťoučký kůň, 12b a 3x: Wow? 10";
    assert_eq!(simple(Action::FromBraille, &simple(Action::Braille, text)), text);
    let places: HashSet<_> = "abcdefghijklmnopqrstuvwxyzáčďéěíňóřšťúůýž.,?!;:-".chars().map(|c| simple(Action::Braille, &c.to_string())).collect();
    assert_eq!(places.len(), 48);
}

#[test]
fn decorates_and_spells() {
    let go = |style, text: &str| run(Action::Style, text, |p| p.style = style);
    assert_eq!(go(Style::Bold, "Ab1!"), "𝐀𝐛𝟏!");
    assert_eq!(go(Style::Italic, "Ah"), "𝐴ℎ");
    assert_eq!(go(Style::Double, "aRZ"), "𝕒ℝℤ");
    assert_eq!(go(Style::Circles, "aZ01"), "ⓐⓏ⓪①");
    assert_eq!(go(Style::Flipped, "ahoj!"), "¡ɾoɥɐ");
    for style in [Style::Bold, Style::Italic, Style::Script, Style::Mono, Style::Double, Style::Wide, Style::Struck, Style::Circles] {
        assert_eq!(simple(Action::Plain, &go(style, "Ahoj Zizkov 12")).replace('⓪', "0"), "Ahoj Zizkov 12", "{style:?}");
    }
    assert_eq!(simple(Action::Plain, &go(Style::Bold, "Žluť")), "Žluť");
    assert_eq!(simple(Action::Plain, &go(Style::Capitals, "abcxyz")), "abcxyz");
    assert_eq!(simple(Action::Spell, "Ok 7 č"), "Oscar Kilo / 7 / Charlie");
    assert_eq!(simple(Action::Mirror, "ab\nče\u{301}👨‍👩‍👧x"), "ba\nx👨‍👩‍👧éč");
    assert_eq!(simple(Action::Frequency, "Aab č"), "a  2×  50.0 %\nb  1×  25.0 %\nč  1×  25.0 %");
    assert_eq!(run(Action::Repeat, "ab", |p| (p.count, p.before) = (3, "-".into())), "ab-ab-ab");
}

#[test]
fn numbers_go_there_and_back() {
    let text = "první\n\ndruhý 2";
    assert_eq!(run(Action::Unnumber, &run(Action::Number, text, |_| ()), |_| ()), text);
    assert_eq!(run(Action::Unnumber, "1. a\n  12) b\n[3] c\n4: d\n2026 byl rok\n3.5 kg\n10-20", |_| ()), "a\nb\nc\nd\n2026 byl rok\n3.5 kg\n10-20");
    assert_eq!(run(Action::Names, "můj Nový soubor", |p| p.name = Name::Path), "můj/nový/soubor");
}
