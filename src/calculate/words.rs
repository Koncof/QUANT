fn small(n: usize, en: bool) -> String {
    let ones = if en {
        [
            "zero",
            "one",
            "two",
            "three",
            "four",
            "five",
            "six",
            "seven",
            "eight",
            "nine",
            "ten",
            "eleven",
            "twelve",
            "thirteen",
            "fourteen",
            "fifteen",
            "sixteen",
            "seventeen",
            "eighteen",
            "nineteen",
        ]
    } else {
        [
            "nula",
            "jedna",
            "dva",
            "tři",
            "čtyři",
            "pět",
            "šest",
            "sedm",
            "osm",
            "devět",
            "deset",
            "jedenáct",
            "dvanáct",
            "třináct",
            "čtrnáct",
            "patnáct",
            "šestnáct",
            "sedmnáct",
            "osmnáct",
            "devatenáct",
        ]
    };
    if n < 20 {
        return ones[n].into();
    }
    let tens = if en {
        [
            "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
        ]
    } else {
        [
            "",
            "",
            "dvacet",
            "třicet",
            "čtyřicet",
            "padesát",
            "šedesát",
            "sedmdesát",
            "osmdesát",
            "devadesát",
        ]
    };
    let (mut text, rem) = if n < 100 {
        (tens[n / 10].to_owned(), n % 10)
    } else if en {
        (format!("{} hundred", ones[n / 100]), n % 100)
    } else {
        (
            [
                "",
                "sto",
                "dvě stě",
                "tři sta",
                "čtyři sta",
                "pět set",
                "šest set",
                "sedm set",
                "osm set",
                "devět set",
            ][n / 100]
                .to_owned(),
            n % 100,
        )
    };
    if rem != 0 {
        text.push(if en && n < 100 { '-' } else { ' ' });
        text += &small(rem, en);
    }
    text
}
pub fn render(n: usize, en: bool) -> Option<String> {
    if n >= 1_000_000 {
        return None;
    }
    if n < 1000 {
        return Some(small(n, en));
    }
    let k = n / 1000;
    let mut s = if en {
        format!("{} thousand", small(k, en))
    } else if k == 1 {
        "tisíc".into()
    } else {
        format!("{} {}", small(k, en), if k <= 4 { "tisíce" } else { "tisíc" })
    };
    if n % 1000 != 0 {
        s.push(' ');
        s += &small(n % 1000, en);
    }
    Some(s)
}
