//! An estimate of tokens for language models: how a text is likely divided, how
//! much of the context it takes and what it costs.
//! The rules follow Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::calculate::common::{number, tr};

struct Kind {
    /// Longest word that stays whole and the pieces of longer ones.
    word: usize,
    piece: usize,
    digits: usize,
    indent: bool,
    operators: bool,
    /// Every which character of Chinese, Japanese and Korean needs one more token.
    asian: usize,
    marks: usize,
}
fn kind(name: &str) -> Option<Kind> {
    Some(match name {
        "modern" => Kind { word: 11, piece: 6, digits: 3, indent: true, operators: true, asian: 0, marks: 3 },
        "classic" => Kind { word: 9, piece: 5, digits: 3, indent: true, operators: false, asian: 2, marks: 2 },
        "sentence" => Kind { word: 8, piece: 4, digits: 1, indent: false, operators: false, asian: 4, marks: 1 },
        "code" => Kind { word: 12, piece: 6, digits: 3, indent: true, operators: true, asian: 3, marks: 4 },
        _ => return None,
    })
}
pub const NAMES: [(&str, &str, &str); 4] = [("modern", "nové modely, asi 200 000 slov", "newer models, about 200K words"), ("classic", "starší modely, asi 100 000 slov", "older models, about 100K words"), ("sentence", "SentencePiece", "SentencePiece"), ("code", "modely na programování", "models for code")];
const OPERATORS: &[&str] = &["===", "!==", ">>>", "<<=", ">>=", "...", "**=", "??=", "&&=", "||=", "=>", "==", "!=", "<=", ">=", "&&", "||", "??", "::", "->", "<-", "++", "--", "+=", "-=", "*=", "/=", "%=", "**", "?.", "/*", "*/", "//", "</", "/>"];
fn asian(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{20000}'..='\u{3ffff}')
}

/// Sizes of the tokens in bytes, one after another.
fn split(text: &str, kind: &Kind) -> Vec<usize> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut count_asian = 0;
    // A space before a word belongs to it.
    let mut space = 0;
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        let run = |f: &dyn Fn(char) -> bool| rest.char_indices().find(|(_, c)| !f(*c)).map_or(rest.len(), |(i, _)| i);
        if c == '\n' || c == '\r' {
            let n = run(&|c| c == '\n' || c == '\r');
            if space > 0 { out.push(std::mem::take(&mut space)); }
            out.push(n);
            at += n;
        } else if c.is_whitespace() {
            let n = run(&|c| c.is_whitespace() && c != '\n' && c != '\r');
            at += n;
            let before_word = text[..at].ends_with(' ') && text[at..].starts_with(|c: char| !c.is_whitespace());
            let whole = if before_word { n - 1 } else { n };
            let mut left = whole;
            while left > 0 {
                let mut take = if kind.indent { left.min(8) } else { 1 };
                while !text.is_char_boundary(at - n + whole - left + take) { take += 1; }
                out.push(take);
                left -= take;
            }
            space = n - whole;
        } else if asian(c) {
            count_asian += 1;
            out.push(c.len_utf8() + std::mem::take(&mut space));
            if kind.asian > 0 && count_asian % kind.asian == 0 { out.push(0); }
            at += c.len_utf8();
        } else if c.is_numeric() {
            let n = run(&char::is_numeric);
            let digits: Vec<usize> = rest[..n].chars().map(char::len_utf8).collect();
            for (i, part) in digits.chunks(kind.digits).enumerate() {
                out.push(part.iter().sum::<usize>() + if i == 0 { std::mem::take(&mut space) } else { 0 });
            }
            at += n;
        } else if c.is_alphabetic() {
            let n = run(&|c| c.is_alphabetic() && !asian(c));
            let word: Vec<char> = rest[..n].chars().collect();
            let mut i = 0;
            while i < word.len() {
                let start = i;
                // `fetchUserData` is three words, letters outside ASCII are on their own.
                let len = if word[i].is_ascii_uppercase() {
                    let upper = word[i..].iter().take_while(|c| c.is_ascii_uppercase()).count();
                    let lower = word[i + upper..].iter().take_while(|c| c.is_ascii_lowercase()).count();
                    if lower > 0 && upper > 1 { upper - 1 } else { upper + lower }
                } else if word[i].is_ascii_lowercase() {
                    word[i..].iter().take_while(|c| c.is_ascii_lowercase()).count()
                } else {
                    1
                };
                i += len;
                let part = &word[start..i];
                let loud = part.len() >= 4 && part.iter().all(char::is_ascii_uppercase);
                let most = if loud { (kind.word - 4).max(4) } else { kind.word };
                let mut from = 0;
                while from < part.len() {
                    let take = if part.len() <= most { part.len() } else if from == 0 { kind.piece + 1 } else { kind.piece }.min(part.len() - from);
                    let bytes: usize = part[from..from + take].iter().map(|c| c.len_utf8()).sum();
                    out.push(bytes + std::mem::take(&mut space));
                    from += take;
                }
            }
            at += n;
        } else {
            let operator = OPERATORS.iter().find(|o| kind.operators && rest.starts_with(**o)).map(|o| o.len());
            let ends = |s: &str| !rest[s.len()..].starts_with(char::is_alphanumeric);
            let short = ["'s", "'t", "'d", "'m", "'ll", "'ve", "'re"].into_iter().find(|s| rest.starts_with(*s) && ends(s)).map(str::len);
            let same = rest.chars().take(kind.marks).take_while(|x| *x == c).map(char::len_utf8).sum();
            let n = operator.or(short).unwrap_or(same).max(c.len_utf8());
            out.push(n + std::mem::take(&mut space));
            // Emoji are rarely a single token.
            if u32::from(c) >= 0x1f000 { out.push(0); }
            at += n;
        }
    }
    if space > 0 { out.push(space); }
    out
}

/// Text, way of dividing, context, expected answer, prices for a million and requests.
pub fn estimate(v: &[&str], en: bool) -> Option<String> {
    let at = |i: usize| v.get(i).copied().unwrap_or_default().trim();
    let text = v.first()?;
    let parts = split(text, &kind(at(1))?);
    let amount = |i: usize| number(at(i)).filter(|x| (0. ..1e12).contains(x));
    let (context, answer, input, output, requests) = (amount(2).filter(|c| *c >= 1.)?, amount(3)?, amount(4)?, amount(5)?, amount(6)?);
    let tokens = parts.len() as f64;
    let show = |x: f64| crate::calculate::common::fmt(x, en);
    let thousand = |x: f64| crate::form::thousands(&format!("{x:.0}"), en);
    let used = tokens + answer;
    let cost = (tokens * input + answer * output) / 1e6;
    let (chars, words) = (text.chars().count(), text.split_whitespace().count());
    let mut out = vec![
        thousand(tokens),
        format!("{} {} · {} {} · {} {}", tr(en, "Znaků", "Characters"), thousand(chars as f64), tr(en, "slov", "words"), thousand(words as f64), tr(en, "znaků na token", "characters per token"), show((chars as f64 / tokens.max(1.) * 100.).round() / 100.)?),
        format!("{} {} %{}", tr(en, "S odpovědí zabere z kontextu", "With the answer it takes of the context"), show((used / context * 1000.).round() / 10.)?, if used > context { tr(en, ", nevejde se", ", it does not fit") } else { "" }),
        format!("{} {} $ · {} {} $", tr(en, "Jeden dotaz", "One request"), show((cost * 1e6).round() / 1e6)?, tr(en, "celkem", "in total"), show((cost * requests * 1e4).round() / 1e4)?),
    ];
    for (name, cs, text_en) in NAMES {
        out.push(format!("{}  {}", if en { text_en } else { cs }, thousand(split(text, &kind(name)?).len() as f64)));
    }
    let mut map = String::new();
    let mut from = 0;
    for size in parts.iter().take(600).filter(|s| **s > 0) {
        map += &text[from..from + size].replace(['\n', '\r'], "⏎");
        map.push('│');
        from += size;
    }
    out.push(format!("{}  {map}{}", tr(en, "Rozdělení", "Division"), if from < text.len() { "…" } else { "" }));
    Some(out.join("\n"))
}

#[test]
fn divides_the_whole_text() {
    use rand::{Rng, SeedableRng};
    let modern = kind("modern").unwrap();
    let show = |s: &str| { let mut at = 0; split(s, &modern).iter().map(|n| { at += n; s[at - n..at].to_owned() }).collect::<Vec<_>>() };
    assert_eq!(show("Hello world, fetchUserData(12345) === don't\n\n    x"), ["Hello", " world", ",", " fetch", "User", "Data", "(", "123", "45", ")", " ===", " don", "'t", "\n\n", "   ", " x"]);
    let mut rng = rand::rngs::StdRng::seed_from_u64(4);
    let pieces = ["a", "Word", " ", "  ", "\n", "\u{a0}", "ž", "漢", "🙂", "12", "===", "'s", ".", "\t", "É", "ABCdef", "'"];
    for _ in 0..5000 {
        let s: String = (0..rng.gen_range(0..20)).map(|_| pieces[rng.gen_range(0..pieces.len())]).collect();
        for (name, ..) in NAMES {
            assert_eq!(split(&s, &kind(name).unwrap()).iter().sum::<usize>(), s.len(), "{s:?}");
        }
    }
    let long = "a".repeat(2_000_000);
    let start = std::time::Instant::now();
    split(&long, &modern);
    split(&" ".repeat(2_000_000), &modern);
    assert!(start.elapsed().as_secs() < 5);
}
