//! What each developer tool asks for.
use super::Action::{self, *};
use crate::form::{Field, Item, Look::*, Value, When::*, line, one, pick, rows, secret, text};

const ADDRESSES: &str = "Adresy|Addresses";
const HTTP: &str = "HTTP";
const PATTERNS: &str = "Regulární výrazy|Regular expressions";
const CODES: &str = "Kódování|Encoding";
const CHARS: &str = "Znaky|Characters";
const LOGIN: &str = "Přihlašování|Sign-in";
const LINKS: &str = "Odkazy|Links";
const SITE: &str = "Pro web|For a site";
const TIDY: &str = "Naformátovat|Format";
const SMALL: &str = "Zmenšit|Minify";
const RUN: &str = "Provoz|Operations";
const GIT: &str = "Git";

const WAY: Field = pick("Směr|Direction", &[("+", "Zakódovat|Encode"), ("-", "Dekódovat|Decode")], "+");
const KINDS: &[(&str, &str)] = &[
    ("feat", "feat · novinka|feat · feature"), ("fix", "fix · oprava|fix · bug fix"), ("docs", "docs · dokumentace|docs · documentation"),
    ("test", "test · testy|test · tests"), ("chore", "chore · údržba|chore · maintenance"), ("refactor", "refactor · přepis|refactor"),
    ("perf", "perf · zrychlení|perf · performance"), ("build", "build · sestavení|build"), ("ci", "ci"), ("style", "style · formátování|style · formatting"),
    ("revert", "revert · vrácení|revert"),
];
const TOKEN: &str = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIiwibmFtZSI6IkpvaG4gRG9lIiwiaWF0IjoxNTE2MjM5MDIyfQ.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c";

fn coded(v: &[Value]) -> String {
    format!("{}{}", one(&v[0]), one(&v[1]))
}
fn query(v: &[Value]) -> String {
    let pairs = v[1].iter().filter(|r| !r[0].trim().is_empty()).map(|r| format!("{}={}", r[0].trim(), r[1].trim()));
    std::iter::once(one(&v[0]).to_owned()).chain(pairs).collect::<Vec<_>>().join("\n")
}

pub const ITEMS: &[Item<Action>] = &[
    Item::new(Subnet, "network", ADDRESSES, "Výpočet podsítě|Subnet calculator", &[line("Adresa a prefix|Address and prefix", "192.168.1.23/24")], Answer("Síť, rozsah a maska|Network, range and mask", "")).tags("ip cidr maska ipv4 ipv6 netmask"),
    Item::new(Range, "network", ADDRESSES, "Rozsah adres na CIDR|Address range to CIDR", &[line("První adresa|First address", "192.168.1.10"), line("Poslední adresa|Last address", "192.168.1.99")], Text).tags("ip prefix"),
    Item::new(Ip, "network", ADDRESSES, "IP adresa jako číslo|IP address as a number", &[
        line("IP adresa, nebo číslo|IP address or a number", "127.0.0.1"), pick("Číslo je pro|The number is for", &[("4", "IPv4"), ("6", "IPv6")], "4"),
    ], Text).with(|v| {
        let s = one(&v[0]).trim();
        if one(&v[1]) == "6" && !s.contains([':', '.']) { format!("6;{s}") } else { s.into() }
    }).tags("integer hex binárně"),
    Item::new(Ports, "network", ADDRESSES, "Známé porty|Known ports", &[line("Číslo, nebo služba|Number or service", "443")], Text).tags("tcp udp ssh http"),
    Item::new(Status, "network", HTTP, "Co znamená stavový kód|Status code meaning", &[line("Kód, nebo * pro všechny|Code, or * for all", "404")], Text).tags("http 404 500 chyba error"),
    Item::new(Headers, "network", HTTP, "Vysvětlit hlavičky HTTP|Explain HTTP headers", &[text("Hlavičky|Headers", 5, "Content-Type: text/html")], Text).tags("content-type cache header"),
    Item::new(Mime, "network", HTTP, "Typ MIME podle přípony|MIME type of a file", &[line("Přípona, nebo název souboru|Extension or file name", "test.pdf")], Answer("", "")).tags("content type přípona"),
    Item::new(Agent, "network", HTTP, "Rozpoznat prohlížeč z User-Agent|Read a User-Agent", &[text("User-Agent", 2, "Mozilla/5.0 (X11; Linux) Firefox/132.0")], Answer("Prohlížeč a systém|Browser and system", "")).tags("browser prohlížeč"),
    Item::new(Test, "regex", PATTERNS, "Vyzkoušet výraz|Test an expression", &[line("Výraz|Expression", "[0-9]+"), text("Text", 5, "abc123")], Text).lines().tags("regex regulární match shoda"),
    Item::new(Extract, "regex", PATTERNS, "Vytáhnout shody|Extract matches", &[line("Výraz|Expression", "[0-9]+"), text("Text", 5, "abc123 xyz45")], Text).lines().tags("regex regulární"),
    Item::new(Separate, "regex", PATTERNS, "Rozdělit text podle výrazu|Split text by an expression", &[line("Výraz|Expression", "[,;]"), text("Text", 5, "a,b;c")], Text).lines().tags("regex split"),
    Item::new(Escape, "regex", PATTERNS, "Ošetřit zvláštní znaky|Escape special characters", &[text("Text", 3, "a.b")], Text).tags("regex escape"),
    Item::new(Patterns, "regex", PATTERNS, "Hotové výrazy|Ready-made expressions", &[pick("Co má výraz najít|What to match", &[
        ("email", "e-mail|email"), ("url", "webová adresa|web address"), ("date", "datum RRRR-MM-DD|date YYYY-MM-DD"), ("czdate", "české datum 1. 3. 2026|Czech date 1. 3. 2026"), ("time", "čas HH:MM|time HH:MM"), ("hex", "barva HEX|HEX colour"), ("uuid", "UUID"), ("ip", "adresa IPv4|IPv4 address"), ("mac", "adresa MAC|MAC address"), ("phone", "český telefon|Czech phone number"), ("zip", "české PSČ|Czech post code"), ("ico", "IČO, 8 číslic|Czech company ID, 8 digits"), ("dic", "DIČ|Czech VAT number"), ("iban", "IBAN"), ("number", "číslo i se znaménkem a desetinami|number with a sign and decimals"), ("money", "částka v korunách|amount in Czech crowns"), ("tag", "značka HTML|HTML tag"), ("hashtag", "hashtag"), ("space", "mezery na konci řádku|spaces at the end of a line"), ("empty", "prázdné řádky|empty lines"), ("quoted", "text v uvozovkách|text in quotes"), ("semver", "verze SemVer|SemVer version"), ("slug", "text v adrese|text in an address"), ("password", "heslo aspoň 8 znaků|password of at least 8 characters"),
    ], "hex")], Text).tags("regex vzor knihovna library"),
    Item::new(B32, "encoding", CODES, "Base32", &[WAY, text("Text", 4, "foo")], Text).with(coded).tags("kódování encode decode"),
    Item::new(B58, "encoding", CODES, "Base58", &[WAY, text("Text", 4, "Hello World!")], Text).with(coded).tags("kódování bitcoin encode decode"),
    Item::new(B85, "encoding", CODES, "ASCII85", &[WAY, text("Text", 4, "Hello")], Text).with(coded).tags("base85 kódování encode decode"),
    Item::new(Hex, "encoding", CODES, "HEX", &[WAY, text("Text", 4, "A")], Text).with(coded).tags("šestnáctkově hexadecimal encode decode"),
    Item::new(Binary, "encoding", CODES, "Text dvojkově|Text in binary", &[WAY, text("Text", 4, "A")], Text).with(coded).tags("binární nuly jedničky"),
    Item::new(Octal, "encoding", CODES, "Text osmičkově|Text in octal", &[WAY, text("Text", 4, "A")], Text).with(coded).tags("octal"),
    Item::new(Entities, "encoding", CODES, "HTML entity|HTML entities", &[WAY, text("Text", 4, "<a>")], Text).with(coded).tags("&amp; escape unescape html"),
    Item::new(Puny, "encoding", CODES, "Doména s diakritikou|Domain with accents", &[line("Doména|Domain", "bücher.de")], Answer("", "")).tags("punycode xn-- idn háčky"),
    Item::new(Unicode, "encoding", CHARS, "Kódy znaků Unicode|Unicode code points", &[text("Text", 2, "🙂")], Text).tags("u+ codepoint znak"),
    Item::new(Unescape, "encoding", CHARS, "Zápis \\u0041 na text|Escapes like \\u0041 to text", &[text("Text", 3, "\\u0041")], Text).tags("unicode escape"),
    Item::new(Ascii, "encoding", CHARS, "Tabulka ASCII|ASCII table", &[line("Číslo, nebo * pro celou tabulku|Number, or * for the whole table", "65")], Text).tags("znaky kódy"),
    Item::new(Hidden, "encoding", CHARS, "Najít skryté znaky|Find hidden characters", &[text("Text", 4, "a\u{200b}b")], Text).tags("neviditelné mezera zero width invisible"),
    Item::new(Jwt, "encoding", LOGIN, "Přečíst token JWT|Read a JWT token", &[text("Token", 4, TOKEN)], Text).tags("jwt bearer"),
    Item::new(Verify, "encoding", LOGIN, "Ověřit podpis JWT|Verify a JWT signature", &[text("Token", 4, TOKEN), secret("Tajný klíč|Secret key", "your-256-bit-secret")], Text)
        .with(|v| format!("{}\n{}", one(&v[0]).trim(), one(&v[1]))).tags("jwt hs256 hmac podpis"),
    Item::new(Totp, "encoding", LOGIN, "Jednorázový kód TOTP|One-time code TOTP", &[
        secret("Tajný klíč v Base32|Secret key in Base32", "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"), pick("Počet číslic|Digits", &[("6", "6"), ("8", "8")], "8"), line("Čas, now je teď|Time, now is current", "now"),
    ], Answer("Kód platí nejdéle 30 sekund|The code lasts up to 30 seconds", "")).with(|v| format!("{};{};{}", one(&v[0]), one(&v[2]), one(&v[1]))).when(Second).tags("2fa dvoufázové ověření authenticator"),
    Item::new(ParseUrl, "webdev", LINKS, "Rozebrat adresu|Take a URL apart", &[line("Adresa|Address", "https://example.org/a?x=2")], Text).tags("url parametry query"),
    Item::new(BuildUrl, "webdev", LINKS, "Přidat do adresy parametry|Add parameters to a URL", &[line("Adresa|Address", "https://example.org"), rows("Parametry|Parameters", &["Název|Name", "Hodnota|Value"], "q;a b")], Text).with(query).tags("url query"),
    Item::new(Utm, "webdev", LINKS, "Odkaz pro kampaň UTM|Campaign link UTM", &[line("Adresa|Address", "https://example.org"), line("Zdroj|Source", "news"), line("Médium|Medium", "email"), line("Kampaň|Campaign", "spring")], Text).tags("utm marketing analytics"),
    Item::new(Curl, "webdev", LINKS, "Převést příkaz cURL|Convert a cURL command", &[text("Příkaz cURL|cURL command", 4, "curl -H 'Accept: text/plain' https://example.org")], Text).tags("curl fetch axios httpie"),
    Item::new(Meta, "webdev", SITE, "Titulek a popis stránky|Page title and description", &[line("Titulek|Title", "Test"), line("Popis|Description", "Example")], Text).lines().tags("meta seo html"),
    Item::new(Robots, "webdev", SITE, "Soubor robots.txt|robots.txt file", &[text("Zakázané cesty, každá na řádek|Blocked paths, one per line", 4, "/private/")], Text).tags("robots vyhledávač"),
    Item::new(Sitemap, "webdev", SITE, "Mapa webu|Sitemap", &[text("Adresy stránek, každá na řádek|Page addresses, one per line", 5, "https://example.org/a")], Text).tags("sitemap xml seo"),
    Item::new(Html, "codefmt", TIDY, "HTML", &[text("HTML", 8, "<div><b>X</b></div>")], Text).tags("formátovat odsadit pretty format"),
    Item::new(Xml, "codefmt", TIDY, "XML", &[text("XML", 8, "<a><b/></a>")], Text).tags("formátovat odsadit pretty format"),
    Item::new(Css, "codefmt", TIDY, "CSS", &[text("CSS", 8, "a{color:red;}")], Text).tags("formátovat odsadit pretty format"),
    Item::new(Sql, "codefmt", TIDY, "SQL", &[text("SQL", 8, "SELECT id FROM users WHERE id=1")], Text).tags("formátovat databáze pretty format"),
    Item::new(MinHtml, "codefmt", SMALL, "Zmenšit HTML|Minify HTML", &[text("HTML", 8, "<div>\n  <b>X</b>\n</div>")], Text).tags("minifikace compress"),
    Item::new(MinCss, "codefmt", SMALL, "Zmenšit CSS|Minify CSS", &[text("CSS", 8, "a { color: red; }")], Text).tags("minifikace compress"),
    Item::new(MinSql, "codefmt", SMALL, "Zmenšit SQL|Minify SQL", &[text("SQL", 8, "SELECT    id   FROM users")], Text).tags("minifikace compress"),
    Item::new(Cron, "devops", RUN, "Vysvětlit plán cron|Explain a cron schedule", &[
        line("Minuta|Minute", "0"), line("Hodina|Hour", "8"), line("Den v měsíci|Day of month", "*"), line("Měsíc|Month", "*"), line("Den v týdnu, 0 je neděle|Weekday, 0 is Sunday", "1"),
    ], Text).with(|v| v.iter().map(one).collect::<Vec<_>>().join(" ")).tags("cron plánovač schedule").note("Hvězdička znamená každý, */15 po patnácti, 1-5 rozsah a 1,3 výčet. Časy jsou v UTC.|An asterisk means every, */15 every fifteen, 1-5 a range and 1,3 a list. Times are in UTC."),
    Item::new(Chmod, "devops", RUN, "Práva souboru chmod|File permissions chmod", &[line("Číslo, nebo rwxr-xr-x|Number or rwxr-xr-x", "755")], Answer("", "")).tags("chmod oprávnění linux"),
    Item::new(Docker, "devops", RUN, "docker run na Compose|docker run to Compose", &[text("Příkaz docker run|docker run command", 4, "docker run -d --name web -p 8080:80 nginx")], Text).tags("docker compose yaml kontejner"),
    Item::new(Version, "devops", RUN, "Číslo verze SemVer|SemVer version", &[line("Verze|Version", "1.2.3"), line("Porovnat s|Compare with", "").maybe()], Text).tags("semver verze release"),
    Item::new(Commit, "devops", GIT, "Zpráva commitu|Commit message", &[pick("Druh změny|Kind of change", KINDS, "fix"), line("Část projektu|Part of the project", "ui").maybe(), line("Popis|Description", "align text")], Text).tags("git conventional commit"),
    Item::new(Branch, "devops", GIT, "Název větve|Branch name", &[pick("Druh změny|Kind of change", KINDS, "feat"), line("Popis|Description", "New View")], Text).tags("git branch"),
    Item::new(Ignore, "devops", GIT, "Soubor .gitignore|.gitignore file", &[pick("Projekt|Project", &[("rust", "Rust"), ("node", "Node.js"), ("python", "Python"), ("java", "Java"), ("go", "Go"), ("dotnet", "C#, .NET"), ("cpp", "C, C++"), ("unity", "Unity"), ("system", "soubory systému a editorů|system and editor files")], "rust")], Text).tags("gitignore"),
    Item::new(Git, "devops", GIT, "Příkazy Gitu|Git commands", &[line("Hledat, * ukáže všechny|Find, * shows all", "*")], Text).tags("git tahák cheat sheet"),
];
