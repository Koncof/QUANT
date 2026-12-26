//! What each of these tools asks for.
use super::Action::{self, *};
use crate::form::{Item, Look::{self, *}, When::*, line, num, packed, pick, rows, text};

const CODE: &str = "JavaScript a TypeScript|JavaScript and TypeScript";
const WEB: &str = "HTML, CSS a dotazy|HTML, CSS and queries";
const MAKE: &str = "Vytvořit|Make";
const YES: &[(&str, &str)] = &[("yes", "ano|yes"), ("no", "ne|no")];

pub const ITEMS: &[Item<Action>] = &[
    Item::new(Format, "codefmt", CODE, "Naformátovat JavaScript|Format JavaScript", &[text("Kód|Code", 10, "function f(a,b){if(a){return b/2}return /x/.test(a)}")], Text).tags("js ts typescript pretty prettier odsadit"),
    Item::new(Minify, "codefmt", CODE, "Zmenšit JavaScript|Minify JavaScript", &[text("Kód|Code", 10, "function add(first, second) {\n  // sčítá\n  return first + second;\n}\nconsole.log(add(1, 2));")], Text).tags("js minifikace compress uglify"),
    Item::new(Strip, "codefmt", CODE, "TypeScript na JavaScript|TypeScript to JavaScript", &[text("TypeScript", 10, "enum Barva { Modra = 1, Bila }\nconst jmeno: string = 'Eva' as string;\ninterface Osoba { vek?: number }\nconsole.log(jmeno, Barva.Bila);")], Text).tags("ts js typy types tsc").note("Typy zmizí, ale nekontrolují se.|Types are removed, not checked."),
    Item::new(Graphql, "codefmt", WEB, "Naformátovat GraphQL|Format GraphQL", &[text("GraphQL", 9, "query Q($id:ID!){user(id:$id){name friends(first:3){name}}}")], Text).tags("graphql dotaz query pretty"),
    Item::new(Jsx, "codefmt", WEB, "HTML na JSX|HTML to JSX", &[text("HTML", 9, "<label for=\"a\" class=\"x\" style=\"color:red;font-size:12px\">Text<br></label>")], Text).tags("react jsx komponenta component"),
    Item::new(Check, "codefmt", WEB, "Zkontrolovat HTML|Check HTML", &[text("HTML", 9, "<div id=\"a\"><p>Text</p><img src=\"a.png\"></div>")], Text).tags("validátor chyby validator errors přístupnost"),
    Item::new(Weight, "codefmt", WEB, "Který selektor CSS vyhraje|Which CSS selector wins", &[text("Selektory, každý na řádek|Selectors, one per line", 6, "#menu .item:hover\nnav ul li a\n:is(#a, .b) > p")], Table).tags("specificita specificity css priorita").saves(""),
    Item::new(Explain, "regex", "Regulární výrazy|Regular expressions", "Vysvětlit výraz|Explain an expression", &[text("Výraz|Expression", 2, "^(?<rok>\\d{4})-[^a-z]+?$")], Text).tags("regex co znamená rozbor meaning"),
    Item::new(Action::Picture, "codefmt", MAKE, "Obrázek z kódu|Picture of code", &[
        text("Kód|Code", 10, "fn main() {\n    // Příliš žluťoučký kůň\n    let count = 42;\n    println!(\"Ahoj {count}\");\n}"), line("Nadpis|Title", "main.rs").maybe(),
        pick("Vzhled|Theme", &[("dark", "tmavý|dark"), ("light", "světlý|light")], "dark"), num("Písmo|Font size", "8–40", "16"), pick("Čísla řádků|Line numbers", YES, "yes"),
    ], Look::Picture).with(packed).saves("Uložit PNG|Save PNG").tags("screenshot carbon snímek kódu"),
    Item::new(Readme, "devops", MAKE, "Soubor README|README file", &[
        line("Název|Name", "Projekt"), text("K čemu je|What it is for", 2, "Krátký popis projektu."), text("Co umí, každá věc na řádek|Features, one per line", 3, "první věc\ndruhá věc").maybe(),
        text("Instalace, příkazy|Installation commands", 2, "npm install").maybe(), text("Použití, příkazy|Usage commands", 2, "npm start").maybe(), line("Licence|License", "MIT").maybe(),
    ], Text).with(packed).tags("readme dokumentace markdown github"),
    Item::new(Redirect, "webdev", "Pro web|For a site", "Přesměrování adres|Redirect rules", &[
        pick("Server", &[("nginx", "nginx"), ("apache", "Apache"), ("caddy", "Caddy"), ("netlify", "Netlify, Cloudflare")], "nginx"),
        pick("Druh|Kind", &[("301", "trvale, 301|permanent, 301"), ("302", "dočasně, 302|temporary, 302")], "301"), rows("Adresy|Addresses", &["Stará, třeba /a|Old, like /a", "Nová|New"], "/stara;https://example.org/nova"),
    ], Text).with(packed).tags("redirect 301 302 htaccess nginx apache"),
    Item::new(Quote, "encoding", "Kódování|Encoding", "Text do uvozovek pro kód|Quote text for code", &[
        pick("Pro|For", &[("json", "JSON"), ("js", "JavaScript"), ("sql", "SQL"), ("csv", "CSV"), ("shell", "Shell")], "json"), pick("Směr|Direction", &[("+", "Do uvozovek|Quote"), ("-", "Zpět na text|Back to text")], "+"), text("Text", 4, "Řekl: \"Ahoj\"\nKonec"),
    ], Text).with(packed).tags("escape string řetězec uvozovky"),
    Item::new(Nano, "devops", MAKE, "Krátké náhodné ID|Short random IDs", &[
        num("Délka|Length", "znaků|characters", "21"), num("Kolik|How many", "", "5"), line("Znaky|Characters", "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz_-"),
    ], Text).with(packed).when(Again("Vytvořit znovu|Make again")).tags("nanoid identifikátor uuid náhodný"),
    Item::new(Address, "network", "Adresy|Addresses", "Náhodné adresy IP a MAC|Random IP and MAC addresses", &[
        pick("Druh|Kind", &[("private", "IPv4 domácí sítě|private IPv4"), ("example", "IPv4 do příkladů|IPv4 for examples"), ("public", "IPv4 veřejné|public IPv4"), ("ipv6", "IPv6 domácí sítě|private IPv6"), ("mac", "MAC")], "example"), num("Kolik|How many", "", "5"),
    ], Text).with(packed).when(Again("Vytvořit znovu|Make again")).tags("ip mac generátor test"),
    Item::new(Clause, "devops", MAKE, "Podmínka SQL IN|SQL IN condition", &[
        line("Sloupec|Column", "id"), pick("Hodnoty jsou|Values are", &[("text", "text"), ("number", "čísla|numbers")], "text"), num("Nejvíc v jedné skupině|At most in one group", "", "").maybe(), text("Hodnoty|Values", 5, "Eva\nO'Neil\nEva"),
    ], Text).with(packed).tags("sql in where dotaz seznam"),
    Item::new(Tokens, "writing", "Slova a znaky|Words and characters", "Odhad tokenů pro AI|Token estimate for AI", &[
        text("Text", 7, "Příliš žluťoučký kůň úpěl ďábelské ódy."), pick("Pro|For", &[("modern", "nové modely|newer models"), ("classic", "starší modely|older models"), ("sentence", "SentencePiece"), ("code", "modely na programování|models for code")], "modern"),
        num("Velikost kontextu|Context size", "tokenů|tokens", "128000"), num("Délka odpovědi|Length of the answer", "tokenů|tokens", "800"),
        num("Cena vstupu|Input price", "$ za milion|$ per million", "1,25"), num("Cena odpovědi|Output price", "$ za milion|$ per million", "5"), num("Dotazů|Requests", "", "1"),
    ], Answer("Přibližně tokenů|Tokens, roughly", "")).with(packed).tags("ai token gpt claude llm cena").note("Je to jen odhad. Každý model dělí text jinak.|This is only an estimate. Every model divides text differently."),
];
