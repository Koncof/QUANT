use super::*;
use crate::form::{examples, packed};
fn get(action: Action, values: &[&str]) -> Result<String, String> {
    apply(&Plan { action, text: packed(&values.iter().map(|v| vec![vec![v.to_string()]]).collect::<Vec<_>>()) }, true)
}

#[test]
fn known_answers() {
    use Action::*;
    for (action, values, start) in [
        (Clean, &["https://a.cz/x?id=5&utm_source=n&fbclid=q#top"][..], "https://a.cz/x?id=5#top"),
        (Clean, &["https://a.cz/x?utm_source=n"], "https://a.cz/x"),
        (Clean, &["https://a.cz/?q=a%20b+c&si=keep&gclid=1"], "https://a.cz/?q=a%20b+c&si=keep"),
        (Clean, &["https://youtu.be/abc?si=xyz&t=5"], "https://youtu.be/abc?t=5"),
        (Clean, &["https://www.google.com/url?q=https://b.cz/a?gclid=1&sa=D"], "https://b.cz/a"),
        (Github, &["https://github.com/noqter/QUANT/blob/main/src/lib.rs#L10-L20"], "Owner  noqter\nRepository  QUANT\nBranch or revision  main\nPath  src/lib.rs\nLines  10-20\nRaw  https://raw.githubusercontent.com/noqter/QUANT/main/src/lib.rs"),
        (Github, &["git@github.com:a/b.git"], "Owner  a\nRepository  b\nHTTPS  https://github.com/a/b.git"),
        (Github, &["github.com/a/b/pull/66"], "Owner  a\nRepository  b\nPull request  66"),
        (Curl, &["POST", "https://a.cz/", "Content-Type;application/json", "{\"a\":\"it's\"}", "yes", "no"], "curl \\\n  -H 'Content-Type: application/json' \\\n  --data-raw \"{\\\"a\\\":\\\"it's\\\"}\" -L \\\n  https://a.cz/"),
        (Subnets, &["192.168.1.77/24", "3", "nets"], "network;first;last;broadcast;hosts\n192.168.1.0/26;192.168.1.1;192.168.1.62;192.168.1.63;62\n192.168.1.64/26"),
        (Subnets, &["10.0.0.0/24", "50", "hosts"], "network;first;last;broadcast;hosts\n10.0.0.0/26"),
        (Subnets, &["fd00::/48", "4", "nets"], "network;first;last\nfd00::/50;fd00::;fd00::3fff:ffff:ffff:ffff:ffff"),
        (Hourly, &["40000", "8000", "25", "25", "46"], "640.00"),
        (Revenue, &["100", "250", "150", "5000"], "25000.00\nProfit 5000.00\nProfit of revenue 20 %"),
        (Change, &["80", "100"], "+25 %\nDifference 20\nMultiple 1.25×"),
        (Change, &["-10", "-5"], "+50 %"),
        (Ratio, &["1920;1080"], "16 : 9\nAgainst the smallest  1.7778 : 1\n1920  64 %\n1080  36 %"),
        (Ratio, &["0.5;1.25;2"], "2 : 5 : 8"),
        (Matrix, &["solve", "2 1 0\n1 3 1\n0 1 2", ""], "Rank  3\nDeterminant  8\nTrace  7\nInverse matrix\n 5/8  -1/4   1/8\n-1/4   1/2  -1/4\n 1/8  -1/4   5/8"),
        (Matrix, &["solve", "1 2\n2 4", ""], "Rank  1\nDeterminant  0\nTrace  5\nThere is no inverse matrix."),
        (Matrix, &["solve", "0 1\n1 0", ""], "Rank  2\nDeterminant  -1"),
        (Matrix, &["eigen", "2 0\n0 3", ""], "Characteristic polynomial  λ^2 - 5λ + 6\nλ = 3  vectors (0; 1)\nλ = 2  vectors (1; 0)"),
        (Matrix, &["eigen", "2 1 0\n0 2 0\n0 0 1/3", ""], "Characteristic polynomial  λ^3 - 13/3λ^2 + 16/3λ - 4/3\nλ = 2  2×  vectors (1; 0; 0)\nλ = 1/3  vectors (0; 0; 1)"),
        (Matrix, &["eigen", "1 1\n1 0", ""], "Characteristic polynomial  λ^2 - λ - 1\nλ = 1.6180339887  vectors (1; 0.618034)\nλ = -0.6180339888  vectors (-0.618034; 1)"),
        (Matrix, &["eigen", "0 -1\n1 0", ""], "Characteristic polynomial  λ^2 + 1\nλ = 0 + 1i\nλ = 0 - 1i"),
        (Matrix, &["eigen", "5 0 0\n0 5 0\n0 0 5", ""], "Characteristic polynomial  λ^3 - 15λ^2 + 75λ - 125\nλ = 5  3×  vectors (1; 0; 0), (0; 1; 0), (0; 0; 1)"),
        (Matrix, &["mul", "1 2 3\n4 5 6", "1\n0,5\n1/3"], "   3\n17/2"),
        (Matrix, &["power", "1 1\n1 0", "10"], "89  55\n55  34"),
        (Matrix, &["turn", "1 2 3", ""], "1\n2\n3"),
        (Matrix, &["sub", "1 2", "3 -4"], "-2  6"),
        (Triangle, &["3", "4", "", "", "", "90"], "a, b, c  3; 4; 5\nα, β, γ  36.869898°; 53.130102°; 90°\nArea  6\nPerimeter  12\nHeights  4; 3; 2.4"),
        (Triangle, &["", "", "10", "30", "60", ""], "a, b, c  5; 8.660254; 10"),
        (Triangle, &["6", "8", "", "40", "", ""], "Two triangles fit the values.\n\na, b, c  6; 8; 9.2"),
        (Energy, &["80", "180", "30", "M", "1.55", "-500"], "At rest  1780 kcal\nWith your activity  2759 kcal\nFor your goal  2259 kcal"),
        (WriteOff, &["1200", "200", "5", "even"], "Year;Depreciation;Total;Book value\n1;200.00;200.00;1000.00"),
        (WriteOff, &["1200", "200", "5", "fast"], "Year;Depreciation;Total;Book value\n1;480.00;480.00;720.00\n2;288.00;768.00;432.00\n3;172.80;940.80;259.20\n4;59.20;1000.00;200.00\n5;0.00;1000.00;200.00"),
        (WriteOff, &["1200", "200", "4", "digits"], "Year;Depreciation;Total;Book value\n1;400.00;400.00;800.00\n2;300.00"),
        (Phrases, &["Dobrý den. Dobrý den, den dobrý", "2"], "2× dobrý den"),
        (Codes, &["+", "Hiž"], "72 105 382"),
        (Codes, &["-", "72, 105;382"], "Hiž"),
        (Snap, &["8", "13;22;45"], "value;nearest;down;up;steps\n13;16;8;16;2\n22;24;16;24;3\n45;48;40;48;6"),
        (Viewport, &["48", "1440", "900", "16"], "3.3333 vw\n5.3333 vh\n5.3333 vmin\n3.3333 vmax\n3 rem"),
    ] {
        let out = get(action, values).unwrap_or_else(|e| panic!("{action:?} {values:?} {e}"));
        assert!(out.starts_with(start), "{action:?} {values:?}\n{out}\n---\n{start}");
    }
    for (amount, words) in [("1", "Jedna koruna česká"), ("2", "Dvě koruny české"), ("5", "Pět korun českých"), ("1234,50", "Tisíc dvě stě třicet čtyři korun českých padesát haléřů"), ("0", "Nula korun českých")] {
        let out = get(Spelled, &[amount]).unwrap();
        assert_eq!(crate::text_edit::accents(out.lines().next().unwrap()).to_lowercase().replace("jeden tisic", "tisic").replace(' ', ""), crate::text_edit::accents(words).to_lowercase().replace(' ', ""), "{out}");
    }
    for (action, values) in [(Clean, &["javascript:alert(1)"][..]), (Github, &["https://gitlab.com/a/b"]), (Curl, &["GET", "ftp://a", "", "", "no", "no"]), (Curl, &["GET", "https://a", "X;a\nb", "", "no", "no"]), (Subnets, &["10.0.0.0/30", "50", "hosts"]), (Subnets, &["10.0.0.0/8", "100000", "nets"]), (Spelled, &["1000000"]), (Change, &["0", "5"])] {
        assert!(get(action, values).is_err(), "{action:?} {values:?}");
    }
}

#[test]
fn templates_and_pictures() {
    for (action, text) in examples(ITEMS) {
        if matches!(action, Action::Nda | Action::Privacy | Action::Poster | Action::Placeholder | Action::Letter) {
            for en in [false, true] {
                let plan = Plan { action, text: text.clone() };
                let shown = apply(&plan, en).unwrap();
                let dir = tempfile::tempdir().unwrap();
                let saved = save(&plan, en, &AtomicBool::new(false), dir.path(), &shown).unwrap();
                assert!(saved.lines().all(|f| Path::new(f).metadata().unwrap().len() > 1000));
            }
        }
    }
    let png = |size: &str, title: &str| art::poster(&[size, title, "malý text", "#000000", "#ffffff"]);
    assert!(png("512x512", "Q").is_some() && png("1500x500", &"dlouhý titulek ".repeat(12)).is_some() && png("1200x630", "").is_none());
}

#[test]
fn gzip_there_and_back() {
    let dir = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);
    let file = dir.path().join("žluťoučký.txt");
    let content: Vec<u8> = (0..300_000u32).flat_map(|n| n.to_le_bytes()).collect();
    std::fs::write(&file, &content).unwrap();
    let path = file.to_str().unwrap();
    let (name, packed) = gzip(path, true, true, &cancel).unwrap();
    assert_eq!(name, "žluťoučký.txt.gz");
    let gz = dir.path().join(&name);
    std::fs::write(&gz, &packed).unwrap();
    // Another program reads it too.
    let other = std::process::Command::new("gzip").arg("-dc").arg(&gz).output().unwrap();
    assert_eq!(other.stdout, content);
    assert_eq!(gzip(gz.to_str().unwrap(), false, true, &cancel).unwrap(), ("žluťoučký.txt".into(), content));
    std::fs::write(&gz, &packed[..packed.len() / 2]).unwrap();
    assert!(gzip(gz.to_str().unwrap(), false, true, &cancel).is_err());
    assert!(gzip(path, false, true, &cancel).is_err());
}

#[test]
fn key_stretching_matches_the_standard() {
    let hex = |b: [u8; 32]| b.map(|b| format!("{b:02x}")).concat();
    assert_eq!(hex(stretch(b"password", b"salt", 1)), "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b");
    assert_eq!(hex(stretch(b"password", b"salt", 4096)), "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a");
}
#[test]
fn locked_page_hides_the_text() {
    let page = get(Action::Locked, &["<b>", "tajný </script> vzkaz", "dlouhé heslo"]).unwrap();
    assert!(!page.contains("tajný") && page.contains("<title>&lt;b></title>") && page.matches("</script>").count() == 1);
    assert!(get(Action::Locked, &["", "x", "krátké"]).is_err() && get(Action::Locked, &["", " ", "dlouhé heslo"]).is_err());
}
/// The page itself decrypts in a JavaScript engine. Needs `node`.
#[test]
#[ignore = "needs node"]
fn real_node_opens_the_locked_page() {
    let text = "Kód od brány: 1234 – žluťoučký 🙂\n</script>";
    let page = get(Action::Locked, &["", text, "dlouhé heslo ž"]).unwrap();
    let script = page.split("<script>").nth(1).unwrap().split("</script>").next().unwrap();
    for (password, expected) in [("dlouhé heslo ž", text), ("jiné heslo", "Wrong password.")] {
        let test = format!(
            "const out = {{ state: {{ remove() {{}} }}, text: {{}} }}; const form = {{ remove() {{}} }};\nconst document = {{ forms: [form], getElementById: id => out[id], querySelector: () => ({{ value: {} }}) }};\n{script}\nform.onsubmit({{ preventDefault() {{}} }}).then(() => console.log(JSON.stringify(out.text.textContent ?? out.state.textContent)));",
            serde_json::to_string(password).unwrap()
        );
        let done = std::process::Command::new("node").args(["-e", &test]).output().unwrap();
        assert_eq!(serde_json::from_slice::<String>(&done.stdout).unwrap_or_else(|_| String::from_utf8_lossy(&done.stderr).into()), expected);
    }
}
#[test]
fn malformed_inputs() {
    let list: Vec<_> = examples(ITEMS).into_iter().filter(|e| e.0 != Action::Locked).collect();
    robustness(&list, apply);
}

#[test]
fn data_sizes_in_both_kinds_of_units() {
    assert_eq!(data_sizes(1., "GiB", true).unwrap().lines().nth(1).unwrap(), "1073741824 B");
    assert_eq!(data_sizes(1., "TB", false).unwrap().lines().last().unwrap(), "0,9094947 TiB");
    assert_eq!(data_sizes(100., "bit", true).unwrap().lines().take(3).collect::<Vec<_>>(), ["100 bits", "12.5 B", "0.0125 KB"]);
    assert!(data_sizes(-1., "B", true).is_none() && data_sizes(1., "x", true).is_none() && data_sizes(f64::NAN, "B", true).is_none());
}

#[test]
fn impossible_sums_are_refused() {
    use Action::*;
    for (action, values) in [
        (Matrix, &["mul", "1 2", "1 2"][..]), (Matrix, &["add", "1 2", "1"]), (Matrix, &["solve", "1 2\n3", ""]), (Matrix, &["power", "1 2", "2"]), (Matrix, &["solve", "1/0", ""]),
        (Triangle, &["1", "1", "3", "", "", ""]), (Triangle, &["", "", "", "60", "60", "60"]), (Triangle, &["3", "4", "5", "90", "", ""]), (Triangle, &["1", "9", "", "80", "", ""]), (Triangle, &["1", "", "", "90", "90", ""]),
        (Energy, &["80", "180", "10", "M", "1.2", "0"]), (WriteOff, &["100", "200", "5", "even"]),
    ] {
        assert!(get(action, values).is_err(), "{action:?} {values:?}");
    }
}
