//! Other alphabets and ways of writing: ciphers, Braille, spelling words and
//! letters that look decorated.
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Cipher {
    #[default]
    Caesar,
    Vigenere,
    Atbash,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Style {
    #[default]
    Bold,
    Italic,
    Script,
    Mono,
    Double,
    Circles,
    Capitals,
    Wide,
    Struck,
    Flipped,
}

fn turn(c: char, by: i64) -> char {
    let first = if c.is_ascii_uppercase() { b'A' } else { b'a' };
    ((i64::from(c as u8 - first) + by).rem_euclid(26) as u8 + first) as char
}

/// Only the letters A to Z change, everything else stays.
pub fn cipher(text: &str, kind: Cipher, key: &str, shift: i64, back: bool) -> String {
    let sign = if back { -1 } else { 1 };
    let key: Vec<i64> = super::accents(key)
        .chars()
        .filter(char::is_ascii_alphabetic)
        .map(|c| i64::from(c.to_ascii_lowercase() as u8 - b'a'))
        .collect();
    let mut at = 0;
    text.chars()
        .map(|c| {
            if !c.is_ascii_alphabetic() {
                return c;
            }
            match kind {
                Cipher::Caesar => turn(c, shift % 26 * sign),
                Cipher::Atbash => {
                    let first = if c.is_ascii_uppercase() { b'A' } else { b'a' };
                    (first + 25 - (c as u8 - first)) as char
                }
                Cipher::Vigenere if key.is_empty() => c,
                Cipher::Vigenere => {
                    at += 1;
                    turn(c, key[(at - 1) % key.len()] * sign)
                }
            }
        })
        .collect()
}

/// Czech Braille. Its letters without accents match the international ones,
/// only `w` differs.
const BRAILLE: [(char, char); 48] = [
    ('a', '⠁'), ('b', '⠃'), ('c', '⠉'), ('d', '⠙'), ('e', '⠑'), ('f', '⠋'), ('g', '⠛'), ('h', '⠓'), ('i', '⠊'), ('j', '⠚'),
    ('k', '⠅'), ('l', '⠇'), ('m', '⠍'), ('n', '⠝'), ('o', '⠕'), ('p', '⠏'), ('q', '⠟'), ('r', '⠗'), ('s', '⠎'), ('t', '⠞'),
    ('u', '⠥'), ('v', '⠧'), ('w', '⠷'), ('x', '⠭'), ('y', '⠽'), ('z', '⠵'), ('á', '⠡'), ('č', '⠩'), ('ď', '⠹'), ('é', '⠜'),
    ('ě', '⠣'), ('í', '⠌'), ('ň', '⠫'), ('ó', '⠪'), ('ř', '⠺'), ('š', '⠱'), ('ť', '⠳'), ('ú', '⠬'), ('ů', '⠾'), ('ý', '⠯'),
    ('ž', '⠮'), ('.', '⠄'), (',', '⠂'), ('?', '⠢'), ('!', '⠖'), (';', '⠆'), (':', '⠒'), ('-', '⠤'),
];
const CAPITAL: char = '⠠';
const DIGITS: char = '⠼';
const LETTER: char = '⠐';

pub fn braille(text: &str) -> String {
    let mut out = String::new();
    let mut number = false;
    for c in text.nfc() {
        if let Some(d) = c.to_digit(10) {
            if !number {
                out.push(DIGITS);
            }
            out.push(BRAILLE[(d as usize + 9) % 10].1);
            number = true;
            continue;
        }
        let low = c.to_lowercase().next().unwrap_or(c);
        // `1a` needs a sign, or the letter would read as another digit.
        if number && ('a'..='j').contains(&low) && !c.is_uppercase() {
            out.push(LETTER);
        }
        number = false;
        if c.is_uppercase() {
            out.push(CAPITAL);
        }
        out.push(BRAILLE.iter().find(|b| b.0 == low).map_or(c, |b| b.1));
    }
    out
}
pub fn from_braille(text: &str) -> String {
    let (mut out, mut number, mut capital) = (String::new(), false, false);
    for c in text.chars() {
        match c {
            DIGITS => number = true,
            LETTER => number = false,
            CAPITAL => (capital, number) = (true, false),
            _ => {
                let place = BRAILLE.iter().position(|b| b.1 == c);
                match place {
                    Some(i) if number && i < 10 => out.push(char::from(b'0' + ((i + 1) % 10) as u8)),
                    Some(i) if capital => out.extend(BRAILLE[i].0.to_uppercase()),
                    Some(i) => out.push(BRAILLE[i].0),
                    None => out.push(c),
                }
                if !matches!(place, Some(0..10)) {
                    number = false;
                }
                capital = false;
            }
        }
    }
    out
}

/// The words that pilots use to spell letters.
pub fn spell(line: &str) -> String {
    const WORDS: [&str; 26] = [
        "Alfa", "Bravo", "Charlie", "Delta", "Echo", "Foxtrot", "Golf", "Hotel", "India", "Juliett", "Kilo", "Lima", "Mike",
        "November", "Oscar", "Papa", "Quebec", "Romeo", "Sierra", "Tango", "Uniform", "Victor", "Whiskey", "X-ray", "Yankee", "Zulu",
    ];
    super::accents(line)
        .split_whitespace()
        .map(|word| {
            let letters = word.chars().map(|c| match c.to_ascii_lowercase() {
                c @ 'a'..='z' => WORDS[(c as u8 - b'a') as usize].to_string(),
                c => c.to_string(),
            });
            letters.collect::<Vec<_>>().join(" ")
        })
        .collect::<Vec<_>>()
        .join(" / ")
}

fn at(first: u32, by: u32) -> Option<char> {
    char::from_u32(first + by)
}
fn styled(c: char, style: Style) -> Option<char> {
    let letter = c.is_ascii_alphabetic().then(|| (c.is_ascii_lowercase(), u32::from(c.to_ascii_lowercase()) - 97));
    let digit = c.to_digit(10);
    let math = |capital: u32, zero: u32| match (letter, digit) {
        (Some((low, n)), _) => at(capital + if low { 26 } else { 0 }, n),
        (_, Some(d)) if zero > 0 => at(zero, d),
        _ => None,
    };
    match style {
        Style::Bold => math(0x1d400, 0x1d7ce),
        // Unicode has this one letter elsewhere.
        Style::Italic if c == 'h' => Some('ℎ'),
        Style::Italic => math(0x1d434, 0),
        Style::Script => math(0x1d4d0, 0),
        Style::Mono => math(0x1d670, 0x1d7f6),
        Style::Double => match c {
            'C' => Some('ℂ'),
            'H' => Some('ℍ'),
            'N' => Some('ℕ'),
            'P' => Some('ℙ'),
            'Q' => Some('ℚ'),
            'R' => Some('ℝ'),
            'Z' => Some('ℤ'),
            _ => math(0x1d538, 0x1d7d8),
        },
        Style::Circles => match (letter, digit) {
            (Some((low, n)), _) => at(if low { 0x24d0 } else { 0x24b6 }, n),
            (_, Some(0)) => Some('⓪'),
            (_, Some(d)) => at(0x2460, d - 1),
            _ => None,
        },
        Style::Capitals => "ᴀʙᴄᴅᴇꜰɢʜɪᴊᴋʟᴍɴᴏᴘǫʀꜱᴛᴜᴠᴡxʏᴢ".chars().nth(letter.filter(|l| l.0)?.1 as usize),
        Style::Wide => ('!'..='~').contains(&c).then(|| at(0xff01, c as u32 - 33)).flatten(),
        Style::Struck | Style::Flipped => None,
    }
}
const FLIPPED: (&str, &str) = (
    "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ123456790.,?!'\"()[]{}<>_&",
    "ɐqɔpǝɟƃɥᴉɾʞlɯuodbɹsʇnʌʍxʎz∀qƆpƎℲפHIſʞ˥WNOԀQɹS┴∩ΛMX⅄ZƖᄅƐㄣϛ9ㄥ60˙'¿¡,„)(][}{><‾⅋",
);

/// Accents stay as marks above the changed letter.
pub fn style(text: &str, style: Style) -> String {
    match style {
        Style::Struck => text.chars().flat_map(|c| [Some(c), (!c.is_control()).then_some('\u{336}')]).flatten().collect(),
        Style::Flipped => super::each_line(text, |line| {
            let plain: Vec<char> = super::accents(line).chars().collect();
            let flip = |c: &char| FLIPPED.0.chars().position(|x| x == *c).and_then(|i| FLIPPED.1.chars().nth(i)).unwrap_or(*c);
            plain.iter().rev().map(flip).collect()
        }),
        _ => text.nfd().map(|c| styled(c, style).unwrap_or(c)).nfc().collect(),
    }
}
/// Any of the styles back to common letters.
pub fn plain(text: &str) -> String {
    let small = "ᴀʙᴄᴅᴇꜰɢʜɪᴊᴋʟᴍɴᴏᴘǫʀꜱᴛᴜᴠᴡxʏᴢ";
    let text = text.chars().filter(|c| !matches!(c, '\u{336}' | '\u{335}' | '\u{332}'));
    text.map(|c| small.chars().position(|s| s == c).map_or(c, |i| (b'a' + i as u8) as char)).nfkc().collect()
}
