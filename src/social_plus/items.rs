//! What each of these tools asks for.
use super::Action::{self, *};
use crate::form::{Item, Look::{self, *}, color, file, line, num, packed, pick, rows, text};

const POSTS: &str = "Příspěvky|Posts";
const PAGES: &str = "Stránky a e-maily|Pages and emails";
const WORDS: &str = "Slova a znaky|Words and characters";
const PICTURES: &[&str] = &["png", "jpg", "jpeg", "webp"];

pub const ITEMS: &[Item<Action>] = &[
    Item::new(Suggest, "social", POSTS, "Navrhnout hashtagy z textu|Suggest hashtags from a text", &[
        text("Text příspěvku|Text of the post", 6, "Pečeme domácí chleba. Domácí chleba s kváskem voní po celém domě a pečení baví i děti v Brně."), num("Nejvíc|At most", "", "10"), pick("Háčky a čárky|Accents", &[("keep", "nechat|keep"), ("plain", "odstranit|remove")], "keep"),
    ], Text).with(packed).tags("hashtag instagram tiktok klíčová slova").note("Vychází jen z tvého textu, oblíbenost na sítích nezná.|Works only from your text, it does not know what is popular."),
    Item::new(Blank, "social", POSTS, "Prázdný znak|Blank character", &[
        pick("Druh|Kind", &[("2800", "Braille, na sítě|Braille, for networks"), ("3164", "Hangul, do jmen|Hangul, for names"), ("200B", "nulová šířka|zero width"), ("00A0", "pevná mezera|non-breaking space")], "2800"), num("Kolik|How many", "", "1"),
    ], Text).with(packed).saves("").tags("neviditelný mezera prázdné jméno invisible blank").note("Výsledek není vidět, zkopíruj ho tlačítkem.|The result cannot be seen, copy it by the button."),
    Item::new(Links, "social", PAGES, "Stránka s odkazy do profilu|Page of links for a profile", &[
        line("Jméno|Name", "Jan Novák"), line("Popis|About", "Truhlář z Brna").maybe(), rows("Odkazy|Links", &["Název|Title", "Adresa|Address"], "Web;example.org\nE-mail;jan@example.org\nTelefon;+420 123 456 789"), color("Tlačítka|Buttons", "#2F62CC"), color("Pozadí|Background", "#F3F5F9"),
    ], Text).with(packed).saves("Uložit stránku|Save the page").tags("link in bio linktree rozcestník html"),
    Item::new(Signature, "social", PAGES, "Podpis do e-mailu|Email signature", &[
        line("Jméno|Name", "Jan Novák"), line("Pozice|Position", "Technik").maybe(), line("Firma|Company", "Dílny Brno").maybe(), line("E-mail|Email", "jan@example.org").maybe(), line("Telefon|Phone", "+420 123 456 789").maybe(), line("Web", "example.org").maybe(), color("Barva|Colour", "#2F62CC"),
    ], Text).with(packed).tags("podpis email signature html vizitka").note("Kód HTML vlož v poštovním programu do nastavení podpisu.|Paste the HTML in the signature settings of your mail program."),
    Item::new(Feed, "seo", "Web a vyhledávače|Web and search", "Přečíst RSS|Read an RSS feed", &[text("Obsah souboru RSS nebo Atom|Content of an RSS or Atom file", 6, "<rss><channel><title>Zprávy</title><item><title>První &amp; druhá</title><link>https://example.org/1</link><pubDate>Sat, 26 Dec 2026 10:00:00 +0100</pubDate><description>&lt;b&gt;Text&lt;/b&gt; zprávy</description></item></channel></rss>")], Text).tags("rss atom kanál novinky feed"),
    Item::new(Rich, "writing", WORDS, "Formátovaný text na Markdown|Formatted text to Markdown", &[text("HTML textu|HTML of the text", 6, "<h2>Nadpis</h2><p>Text <b>tučně</b> a <a href=\"https://example.org\">odkaz</a></p>")], Text).tags("word web schránka vložit rich text paste"),
    Item::new(Action::Table, "writing", WORDS, "Tabulka do Markdownu|Markdown table", &[
        pick("Zarovnání|Alignment", &[("left", "vlevo|left"), ("center", "na střed|centre"), ("right", "vpravo|right")], "left"), rows("Tabulka, první řádek je hlavička|Table, the first row is a header", &["1", "2", "3", "4", "5"], "Název;Cena;Ks;;\nŠroub;2 Kč;100;;"),
    ], Text).with(packed).tags("markdown table github"),
    Item::new(Palindrome, "writing", WORDS, "Je to palindrom|Is it a palindrome", &[line("Věta|Sentence", "Jelenovi pivo nelej")], Answer("", "")).tags("pozpátku palindrom backwards"),
    Item::new(Forms, "encoding", "Znaky|Characters", "Sjednotit zápis znaků Unicode|Normalize Unicode", &[
        pick("Podoba|Form", &[("nfc", "NFC, složené|NFC, composed"), ("nfd", "NFD, rozložené|NFD, decomposed"), ("nfkc", "NFKC, zjednodušené|NFKC, simplified"), ("nfkd", "NFKD")], "nfc"), text("Text", 4, "Pr\u{30c}i\u{301}lis\u{30c} ①"),
    ], Text).with(packed).tags("nfc nfd diakritika normalizace háčky mac"),
    Item::new(Sizes, "sizes", "Sociální sítě|Social networks", "Rozměry obrázků pro sítě|Picture sizes for networks", &[pick("Síť|Network", &[
        ("all", "všechny|all"), ("Instagram", "Instagram"), ("Facebook", "Facebook"), ("YouTube", "YouTube"), ("TikTok", "TikTok"), ("X", "X"), ("LinkedIn", "LinkedIn"), ("Pinterest", "Pinterest"), ("Threads", "Threads"), ("Twitch", "Twitch"), ("Discord", "Discord"), ("Open Graph", "Open Graph"),
    ], "all")], Look::Table).saves("").tags("instagram facebook youtube tiktok banner velikost profilovka"),
    Item::new(Zones, "sizes", "Sociální sítě|Social networks", "Co z videa zakryje aplikace|What apps cover on a video", &[
        file("Snímek z videa|Frame of the video", PICTURES, ""), pick("Aplikace|App", &[("all", "všechny|all"), ("tiktok", "TikTok"), ("reels", "Instagram Reels"), ("shorts", "YouTube Shorts")], "all"),
    ], Answer("Volné místo|Free area", "")).with(packed).tags("safe zone reels shorts tiktok titulky").note("Červená místa zakryjí tlačítka a popisek, text patří do zeleného rámu.|Buttons and captions cover the red parts, text belongs in the green frame."),
    Item::new(Map, "formats", "Web a mapy|Web and maps", "Nakreslit GeoJSON|Draw GeoJSON", &[text("GeoJSON", 6, "{\"type\":\"FeatureCollection\",\"features\":[{\"type\":\"Feature\",\"geometry\":{\"type\":\"Polygon\",\"coordinates\":[[[14.3,50],[14.6,50],[14.5,50.2],[14.3,50]]]}},{\"type\":\"Feature\",\"geometry\":{\"type\":\"Point\",\"coordinates\":[14.42,50.08]}}]}")], Answer("Tvary|Shapes", "")).saves("Uložit obrázek|Save the picture").tags("mapa gps body plochy map viewer").note("Kreslí jen tvary, bez mapového podkladu.|Draws only the shapes, without a map under them."),
];

