//! Text tools: find and replace, extracting, cleaning, lines, names and codes.
//! Parts of the rules and test cases come from Open Jellykit (MIT), see
//! THIRD_PARTY.md.
use rand::{SeedableRng, seq::SliceRandom};
use regex::{Regex, RegexBuilder};
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

pub(crate) mod html;
mod letters;
mod panel;
pub use letters::{Cipher, Style};
pub use panel::{Panel, actions};

/// More text than this would make typing slow.
pub const LIMIT: usize = 2_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    Replace,
    Extract,
    Compare,
    Stats,
    Repeats,
    Clean,
    Accents,
    Html,
    Quotes,
    Number,
    Unnumber,
    Reverse,
    Shuffle,
    Around,
    Join,
    Wrap,
    Names,
    Slug,
    Morse,
    FromMorse,
    Rot13,
    Lorem,
    Frequency,
    Mirror,
    Repeat,
    Cipher,
    Decipher,
    Braille,
    FromBraille,
    Spell,
    Style,
    Plain,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum What {
    #[default]
    Emails,
    Links,
    Phones,
    Numbers,
    Hashtags,
    Mentions,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Name {
    #[default]
    Camel,
    Pascal,
    Snake,
    Kebab,
    Constant,
    Dot,
    Path,
    Sentence,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub action: Action,
    pub text: String,
    /// The changed text when comparing.
    pub other: String,
    pub find: String,
    pub replace: String,
    pub case: bool,
    pub words: bool,
    pub regex: bool,
    pub what: What,
    pub name: Name,
    /// Text before and after each line. `before` also joins lines.
    pub before: String,
    pub after: String,
    pub width: usize,
    pub start: i64,
    pub count: usize,
    pub seed: u64,
    pub cipher: Cipher,
    pub key: String,
    pub shift: i64,
    pub style: Style,
}
impl Default for Plan {
    fn default() -> Self {
        Self {
            action: Action::default(),
            text: String::new(),
            other: String::new(),
            find: String::new(),
            replace: String::new(),
            case: false,
            words: false,
            regex: false,
            what: What::default(),
            name: Name::default(),
            before: String::new(),
            after: String::new(),
            width: 80,
            start: 1,
            count: 3,
            seed: 1,
            cipher: Cipher::default(),
            key: String::new(),
            shift: 3,
            style: Style::default(),
        }
    }
}

fn rule(text: &str) -> Regex {
    Regex::new(text).unwrap()
}
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n').map(|l| l.trim_end_matches('\r'))
}
fn each_line(text: &str, change: impl Fn(&str) -> String) -> String {
    lines(text).map(change).collect::<Vec<_>>().join("\n")
}
fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || is_combining_mark(c)
}
fn before(text: &str, at: usize) -> Option<char> {
    text[..at].chars().next_back()
}
fn after(text: &str, at: usize) -> Option<char> {
    text[at..].chars().next()
}

/// The result, or a message for the user.
pub fn apply(plan: &Plan, en: bool) -> Result<String, String> {
    let t = |cs: &str, text: &str| if en { text.to_string() } else { cs.to_string() };
    if plan.text.len().max(plan.other.len()) > LIMIT {
        return Err(t("Text je moc dlouhý. Rozděl ho na části.", "The text is too long. Split it into parts."));
    }
    let text = plan.text.as_str();
    Ok(match plan.action {
        Action::Replace => return replace(plan).map_err(|e| format!("{} {e}", t("Chyba ve vzoru:", "Error in the pattern:"))),
        Action::Extract => extract(text, plan.what).join("\n"),
        Action::Compare => compare(text, &plan.other),
        Action::Stats => stats(text, en),
        Action::Repeats => repeats(text),
        Action::Clean => clean(text),
        Action::Accents => accents(text),
        Action::Html => html::text(text),
        Action::Quotes => quotes(text),
        Action::Number => {
            let start = i128::from(plan.start);
            let last = start + lines(text).count() as i128 - 1;
            let wide = plan.start.to_string().len().max(last.to_string().len());
            lines(text).zip(start..).map(|(l, n)| format!("{n:>wide$}  {l}")).collect::<Vec<_>>().join("\n")
        }
        // `1. a`, `12) a`, `[3] a`, `4: a` and `5  a`, but not `2026 was good`.
        Action::Unnumber => each_line(text, |l| {
            let start = l.trim_start();
            let inner = start.strip_prefix(['[', '(']).unwrap_or(start);
            let digits = inner.bytes().take_while(u8::is_ascii_digit).count();
            let rest = &inner[digits..];
            let marked = rest.strip_prefix(['.', ')', ']', ':', '-', '|']).filter(|r| r.is_empty() || r.starts_with([' ', '\t']));
            match marked.or_else(|| rest.strip_prefix("  ").or_else(|| rest.strip_prefix('\t'))) {
                Some(rest) if (1..=9).contains(&digits) => rest.trim_start().into(),
                _ => l.into(),
            }
        }),
        Action::Reverse => lines(text).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n"),
        Action::Shuffle => {
            let mut all: Vec<_> = lines(text).collect();
            all.shuffle(&mut rand::rngs::StdRng::seed_from_u64(plan.seed));
            all.join("\n")
        }
        Action::Around => each_line(text, |l| if l.trim().is_empty() { l.into() } else { format!("{}{l}{}", plan.before, plan.after) }),
        Action::Join => lines(text).map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(&plan.before),
        Action::Wrap => each_line(text, |l| wrap(l, plan.width.max(1))),
        Action::Names => each_line(text, |l| name(l, plan.name)),
        Action::Slug => each_line(text, slug),
        Action::Morse => each_line(text.trim(), morse),
        Action::FromMorse => each_line(text.trim(), from_morse),
        Action::Rot13 => text.chars().map(rot13).collect(),
        Action::Lorem => lorem(plan.count.clamp(1, 100)),
        Action::Frequency => frequency(text, en),
        Action::Mirror => each_line(text, mirror),
        Action::Repeat => {
            let count = plan.count.clamp(1, 1000);
            if text.len().saturating_mul(count) > LIMIT {
                return Err(t("Výsledek by byl moc dlouhý.", "The result would be too long."));
            }
            vec![text; count].join(&if plan.before.is_empty() { "\n".to_string() } else { plan.before.clone() })
        }
        Action::Cipher | Action::Decipher => {
            letters::cipher(text, plan.cipher, &plan.key, plan.shift, plan.action == Action::Decipher)
        }
        Action::Braille => letters::braille(text),
        Action::FromBraille => letters::from_braille(text),
        Action::Spell => each_line(text, letters::spell),
        Action::Style => letters::style(text, plan.style),
        Action::Plain => letters::plain(text),
    })
}

fn replace(plan: &Plan) -> Result<String, String> {
    if plan.find.is_empty() {
        return Ok(plan.text.clone());
    }
    let pattern = if plan.regex { plan.find.clone() } else { regex::escape(&plan.find) };
    let rule = RegexBuilder::new(&pattern)
        .case_insensitive(!plan.case)
        .multi_line(true)
        .build()
        .map_err(|e| e.to_string().lines().last().unwrap_or_default().trim_start_matches("error: ").to_string())?;
    let text = &plan.text;
    let (mut out, mut last) = (String::with_capacity(text.len()), 0);
    for found in rule.captures_iter(text) {
        let all = found.get(0).unwrap();
        let inside = |side: Option<char>, edge: Option<char>| side.is_some_and(is_word) && edge.is_some_and(is_word);
        if plan.words
            && (inside(before(text, all.start()), all.as_str().chars().next())
                || inside(after(text, all.end()), all.as_str().chars().next_back()))
        {
            continue;
        }
        out += &text[last..all.start()];
        if plan.regex {
            found.expand(&plan.replace, &mut out);
        } else {
            out += &plan.replace;
        }
        last = all.end();
    }
    Ok(out + &text[last..])
}

fn extract(text: &str, what: What) -> Vec<String> {
    static EMAIL: LazyLock<Regex> = LazyLock::new(|| {
        rule(r"[\p{L}\p{N}_%+-](?:[\p{L}\p{N}._%+'-]*[\p{L}\p{N}_%+-])?@(?:[\p{L}\p{N}](?:[\p{L}\p{N}-]*[\p{L}\p{N}])?\.)+\p{L}{2,}")
    });
    static LINK: LazyLock<Regex> = LazyLock::new(|| rule(r#"(?i)(?:https?://|www\.)[^\s<>"`{}|\\^]+"#));
    static PHONE: LazyLock<Regex> = LazyLock::new(|| rule(r"(?:\+|\()?\d[\d \u{a0}()./-]{5,}\d"));
    static DATE: LazyLock<Regex> = LazyLock::new(|| rule(r"^(?:\d{4}[-./]\d{1,2}[-./]\d{1,2}|\d{1,2}[-./] ?\d{1,2}[-./] ?\d{4})"));
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
        rule(r"[-−]?(?:\d{1,3}(?:[ \u{a0}\u{202f}]\d{3})+(?:[.,]\d+)?|\d+(?:[.,]\d+)*)")
    });
    static TAG: LazyLock<Regex> = LazyLock::new(|| rule(r"#[\p{L}\p{N}_]+"));
    static MENTION: LazyLock<Regex> = LazyLock::new(|| rule(r"@[\p{L}\p{N}_](?:[\p{L}\p{N}_.]*[\p{L}\p{N}_])?"));
    let find = |rule: &Regex| rule.find_iter(text).map(|m| (m.start(), m.end())).collect::<Vec<_>>();
    // Not a part of a longer word, for example `C#sharp` or `a@b.cz`.
    let alone = |at: usize| !before(text, at).is_some_and(|c| is_word(c) || "@#&/.".contains(c));
    let found: Vec<String> = match what {
        What::Emails => find(&EMAIL).into_iter().map(|(a, b)| text[a..b].into()).collect(),
        What::Links => find(&LINK)
            .into_iter()
            .filter(|(a, _)| !before(text, *a).is_some_and(is_word))
            .map(|(a, b)| {
                let mut link = &text[a..b];
                while let Some(c) = link.chars().next_back() {
                    let open = |o: char, c: char| link.matches(o).count() < link.matches(c).count();
                    let extra = ".,;:!?'“”‘’»…".contains(c) || c == ')' && open('(', ')') || c == ']' && open('[', ']');
                    if !extra {
                        break;
                    }
                    link = &link[..link.len() - c.len_utf8()];
                }
                link.into()
            })
            .filter(|l: &String| l.contains('.') || l.contains("//"))
            .collect(),
        What::Phones => find(&PHONE)
            .into_iter()
            .filter(|(a, b)| {
                let phone = &text[*a..*b];
                let digits = phone.chars().filter(char::is_ascii_digit).count();
                (7..=15).contains(&digits) && alone(*a) && !after(text, *b).is_some_and(is_word) && !DATE.is_match(phone)
            })
            .map(|(a, b)| text[a..b].into())
            .collect(),
        What::Numbers => find(&NUMBER)
            .into_iter()
            .map(|(a, b)| {
                // `10-20` is a range and `COVID-19` a name, not a minus.
                let minus = !text[a..].starts_with(|c: char| c.is_ascii_digit()) && before(text, a).is_some_and(is_word);
                let number = &text[a..b];
                if minus { number.trim_start_matches(['-', '−']).into() } else { number.into() }
            })
            .collect(),
        What::Hashtags | What::Mentions => find(if what == What::Hashtags { &TAG } else { &MENTION })
            .into_iter()
            .filter(|(a, b)| alone(*a) && (what == What::Mentions || text[a + 1..*b].contains(|c: char| !c.is_numeric())))
            .map(|(a, b)| text[a..b].into())
            .collect(),
    };
    // Numbers can repeat on purpose. The rest is a list of different things;
    // only links care about the case.
    let mut seen = HashSet::new();
    let key = |s: &String| if what == What::Links { s.clone() } else { s.to_lowercase() };
    found.into_iter().filter(|s| what == What::Numbers || seen.insert(key(s))).collect()
}

/// Changes between two texts, line by line, like `diff`.
fn compare(old: &str, new: &str) -> String {
    let (a, b): (Vec<_>, Vec<_>) = (lines(old).collect(), lines(new).collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (x, y) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let mut out: Vec<String> = a[..head].iter().map(|l| format!("  {l}")).collect();
    // The table grows with both texts. Very different long texts are shown
    // as removed and added as a whole.
    if x.len().saturating_mul(y.len()) <= 16_000_000 {
        let wide = y.len() + 1;
        let mut same = vec![0_u32; (x.len() + 1) * wide];
        for i in (0..x.len()).rev() {
            for j in (0..y.len()).rev() {
                same[i * wide + j] = if x[i] == y[j] {
                    same[(i + 1) * wide + j + 1] + 1
                } else {
                    same[(i + 1) * wide + j].max(same[i * wide + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < x.len() || j < y.len() {
            if i < x.len() && j < y.len() && x[i] == y[j] {
                out.push(format!("  {}", x[i]));
                (i, j) = (i + 1, j + 1);
            } else if j == y.len() || i < x.len() && same[(i + 1) * wide + j] >= same[i * wide + j + 1] {
                out.push(format!("- {}", x[i]));
                i += 1;
            } else {
                out.push(format!("+ {}", y[j]));
                j += 1;
            }
        }
    } else {
        out.extend(x.iter().map(|l| format!("- {l}")));
        out.extend(y.iter().map(|l| format!("+ {l}")));
    }
    out.extend(a[a.len() - tail..].iter().map(|l| format!("  {l}")));
    out.join("\n")
}

fn words(text: &str) -> Vec<&str> {
    static WORD: LazyLock<Regex> = LazyLock::new(|| rule(r"[\p{L}\p{N}][\p{L}\p{M}\p{N}]*(?:['’-][\p{L}\p{N}][\p{L}\p{M}\p{N}]*)*"));
    WORD.find_iter(text).map(|m| m.as_str()).collect()
}

fn stats(text: &str, en: bool) -> String {
    if text.trim().is_empty() {
        return String::new();
    }
    static END: LazyLock<Regex> = LazyLock::new(|| rule(r#"[.!?…]+["'“”»)]*(?:\s|$)"#));
    let all = words(text);
    let different: HashSet<_> = all.iter().map(|w| w.to_lowercase()).collect();
    let last = END.find_iter(text).last().map_or(0, |m| m.end());
    let sentences = END.find_iter(text).count() + usize::from(!text[last..].trim().is_empty());
    let mut paragraphs = 0;
    let mut open = false;
    for line in lines(text) {
        let filled = !line.trim().is_empty();
        paragraphs += usize::from(filled && !open);
        open = filled;
    }
    let long = all.iter().max_by_key(|w| w.chars().count()).copied().unwrap_or_default();
    let letters: usize = all.iter().map(|w| w.chars().count()).sum();
    let mean = letters as f64 / all.len().max(1) as f64;
    let time = |speed: usize| {
        let s = (all.len() * 60).div_ceil(speed);
        format!("{}:{:02} min", s / 60, s % 60)
    };
    let rows = [
        ("Slova", "Words", all.len().to_string()),
        ("Různá slova", "Different words", different.len().to_string()),
        ("Věty", "Sentences", sentences.to_string()),
        ("Odstavce", "Paragraphs", paragraphs.to_string()),
        ("Znaky", "Characters", text.chars().count().to_string()),
        ("Znaky bez mezer", "Characters without spaces", text.chars().filter(|c| !c.is_whitespace()).count().to_string()),
        ("Průměrná délka slova", "Average word length", if en { format!("{mean:.1}") } else { format!("{mean:.1}").replace('.', ",") }),
        ("Nejdelší slovo", "Longest word", long.to_string()),
        ("Čtení", "Reading time", time(200)),
        ("Mluvení", "Speaking time", time(130)),
    ];
    rows.iter().map(|(cs, text, v)| format!("{}: {v}", if en { text } else { cs })).collect::<Vec<_>>().join("\n")
}

/// Words used more than once, the most frequent first.
fn repeats(text: &str) -> String {
    let mut count: HashMap<String, (usize, usize)> = HashMap::new();
    for (i, word) in words(text).into_iter().enumerate() {
        count.entry(word.to_lowercase()).or_insert((0, i)).0 += 1;
    }
    let mut all: Vec<_> = count.into_iter().filter(|(_, (n, _))| *n > 1).collect();
    all.sort_by_key(|(_, (n, first))| (std::cmp::Reverse(*n), *first));
    all.iter().map(|(word, (n, _))| format!("{n}× {word}")).collect::<Vec<_>>().join("\n")
}

fn clean(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for line in lines(text) {
        let line: String = line.chars().filter(|c| !matches!(c, '\u{200b}' | '\u{feff}' | '\u{ad}')).collect();
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        // One empty line still separates paragraphs.
        if !line.is_empty() || out.last().is_some_and(|l| !l.is_empty()) {
            out.push(line);
        }
    }
    out.join("\n").trim().into()
}

/// Latin letters that stay after their accent is removed.
fn plain(c: char) -> Option<&'static str> {
    Some(match c {
        'ø' => "o", 'Ø' => "O", 'ł' => "l", 'Ł' => "L", 'đ' | 'ð' => "d", 'Đ' | 'Ð' => "D",
        'ħ' => "h", 'Ħ' => "H", 'ı' => "i", 'ŧ' => "t", 'Ŧ' => "T", 'ß' => "ss", 'ẞ' => "SS",
        'æ' => "ae", 'Æ' => "AE", 'œ' => "oe", 'Œ' => "OE", 'þ' => "th", 'Þ' => "TH",
        'ŋ' => "ng", 'Ŋ' => "NG",
        _ => return None,
    })
}
pub(crate) use html::{decode as decode_html, tag_end, text as plain_html};
pub(crate) fn accents(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(letters) = plain(c) {
            // `Þór` is `Thor`, `ÞÓR` is `THOR`.
            if letters.len() > 1 && c.is_uppercase() && chars.peek().is_some_and(|n| n.is_lowercase()) {
                out.push_str(&letters[..1]);
                out.push_str(&letters[1..].to_lowercase());
            } else {
                out.push_str(letters);
            }
        } else {
            out.extend(std::iter::once(c).nfd().filter(|c| !('\u{300}'..='\u{36f}').contains(c)));
        }
    }
    out.nfc().collect()
}

fn quotes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '“' | '”' | '„' | '‟' | '«' | '»' | '″' => out.push('"'),
            '‘' | '’' | '‚' | '‛' | '′' => out.push('\''),
            '–' | '—' | '−' | '‑' => out.push('-'),
            '…' => out.push_str("..."),
            '\u{a0}' | '\u{202f}' => out.push(' '),
            _ => out.push(c),
        }
    }
    out
}

fn wrap(line: &str, width: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    // A hard space keeps a number with its unit.
    for word in line.split([' ', '\t']).filter(|w| !w.is_empty()) {
        let long = word.chars().count();
        if used > 0 && used + 1 + long > width {
            out.push('\n');
            used = 0;
        } else if used > 0 {
            out.push(' ');
            used += 1;
        }
        out += word;
        used += long;
    }
    out
}

/// Splits `parseHTMLText_v2 now` into parse, HTML, Text, v2 and now.
fn parts(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().filter(|c| !matches!(c, '\'' | '’')).collect();
    let mut out: Vec<String> = Vec::new();
    let mut fresh = true;
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() && !is_combining_mark(c) {
            fresh = true;
            continue;
        }
        let last = i.checked_sub(1).map(|i| chars[i]);
        let next = chars.get(i + 1);
        let hump = c.is_uppercase()
            && last.is_some_and(|l| l.is_lowercase() || l.is_numeric() || l.is_uppercase() && next.is_some_and(|n| n.is_lowercase()));
        if fresh || hump {
            out.push(String::new());
        }
        fresh = false;
        out.last_mut().unwrap().push(c);
    }
    out
}
fn capital(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars.flat_map(char::to_lowercase)).collect())
}
fn name(line: &str, style: Name) -> String {
    if style == Name::Sentence {
        let mut start = true;
        return line
            .to_lowercase()
            .chars()
            .map(|c| {
                let shown = if start { c.to_uppercase().collect() } else { c.to_string() };
                start = matches!(c, '.' | '!' | '?') || start && !c.is_alphanumeric();
                shown
            })
            .collect();
    }
    let all = parts(line);
    let low = |sep: &str| all.iter().map(|w| w.to_lowercase()).collect::<Vec<_>>().join(sep);
    match style {
        Name::Snake => low("_"),
        Name::Kebab => low("-"),
        Name::Dot => low("."),
        Name::Path => low("/"),
        Name::Constant => low("_").to_uppercase(),
        Name::Pascal => all.iter().map(|w| capital(w)).collect(),
        _ => all.iter().enumerate().map(|(i, w)| if i == 0 { w.to_lowercase() } else { capital(w) }).collect(),
    }
}

fn slug(line: &str) -> String {
    let text: String = accents(&line.nfkc().collect::<String>()).chars().filter(|c| !matches!(c, '\'' | '’' | 'ʼ')).collect();
    text.to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

const MORSE: [(char, &str); 54] = [
    ('A', ".-"), ('B', "-..."), ('C', "-.-."), ('D', "-.."), ('E', "."), ('F', "..-."), ('G', "--."),
    ('H', "...."), ('I', ".."), ('J', ".---"), ('K', "-.-"), ('L', ".-.."), ('M', "--"), ('N', "-."),
    ('O', "---"), ('P', ".--."), ('Q', "--.-"), ('R', ".-."), ('S', "..."), ('T', "-"), ('U', "..-"),
    ('V', "...-"), ('W', ".--"), ('X', "-..-"), ('Y', "-.--"), ('Z', "--.."), ('0', "-----"),
    ('1', ".----"), ('2', "..---"), ('3', "...--"), ('4', "....-"), ('5', "....."), ('6', "-...."),
    ('7', "--..."), ('8', "---.."), ('9', "----."), ('.', ".-.-.-"), (',', "--..--"), ('?', "..--.."),
    ('\'', ".----."), ('!', "-.-.--"), ('/', "-..-."), ('(', "-.--."), (')', "-.--.-"), ('&', ".-..."),
    (':', "---..."), (';', "-.-.-."), ('=', "-...-"), ('+', ".-.-."), ('-', "-....-"), ('_', "..--.-"),
    ('"', ".-..-."), ('$', "...-..-"), ('@', ".--.-."),
];
fn morse(line: &str) -> String {
    let text = accents(line).to_uppercase();
    text.split_whitespace()
        .map(|word| {
            word.chars().filter_map(|c| MORSE.iter().find(|m| m.0 == c).map(|m| m.1)).collect::<Vec<_>>().join(" ")
        })
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" / ")
}
fn from_morse(line: &str) -> String {
    let line: String = line
        .chars()
        .map(|c| match c {
            '·' | '•' | '∙' => '.',
            '−' | '–' | '—' | '_' => '-',
            '|' => '/',
            _ => c,
        })
        .collect();
    line.split('/')
        .map(|word| {
            word.split_whitespace().map(|code| MORSE.iter().find(|m| m.1 == code).map_or('?', |m| m.0)).collect::<String>()
        })
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn rot13(c: char) -> char {
    match c {
        'a'..='z' => ((c as u8 - b'a' + 13) % 26 + b'a') as char,
        'A'..='Z' => ((c as u8 - b'A' + 13) % 26 + b'A') as char,
        _ => c,
    }
}

/// How often each letter is used, with its share.
fn frequency(text: &str, en: bool) -> String {
    let mut count: HashMap<char, usize> = HashMap::new();
    for c in text.nfc().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase) {
        *count.entry(c).or_default() += 1;
    }
    let all: usize = count.values().sum();
    let mut list: Vec<_> = count.into_iter().collect();
    list.sort_by_key(|(c, n)| (std::cmp::Reverse(*n), *c));
    let line = |(c, n): &(char, usize)| {
        let share = format!("{:.1}", *n as f64 * 100. / all as f64);
        format!("{c}  {n}×  {} %", if en { share } else { share.replace('.', ",") })
    };
    list.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// Marks and joined emoji stay with the character before them.
fn mirror(line: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut joined = false;
    for c in line.nfc() {
        let extra = is_combining_mark(c) || matches!(c, '\u{200d}' | '\u{fe0f}' | '\u{1f3fb}'..='\u{1f3ff}');
        match parts.last_mut() {
            Some(last) if extra || joined => last.push(c),
            _ => parts.push(c.into()),
        }
        joined = c == '\u{200d}';
    }
    parts.into_iter().rev().collect()
}

/// Paragraphs of the usual placeholder text. Later ones start elsewhere in it.
fn lorem(count: usize) -> String {
    const TEXT: [&str; 6] = [
        "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.",
        "Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat.",
        "Duis aute irure dolor in reprehenderit in voluptate velit esse cillum dolore eu fugiat nulla pariatur.",
        "Excepteur sint occaecat cupidatat non proident, sunt in culpa qui officia deserunt mollit anim id est laborum.",
        "Sed ut perspiciatis unde omnis iste natus error sit voluptatem accusantium doloremque laudantium.",
        "Nemo enim ipsam voluptatem quia voluptas sit aspernatur aut odit aut fugit, sed quia consequuntur magni dolores.",
    ];
    (0..count).map(|p| (0..4).map(|i| TEXT[(p * 5 + i) % 6]).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n\n")
}

#[cfg(test)]
mod tests;
