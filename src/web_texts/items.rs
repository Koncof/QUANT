//! What each tool for posts and articles asks for.
use super::Action::{self, *};
use crate::form::{Item, Look::*, When::*, line, text};

const POSTS: &str = "Příspěvky|Posts";
const SEARCH: &str = "Web a vyhledávače|Web and search";
const WORDS: &str = "Slova a znaky|Words and characters";

pub const ITEMS: &[Item<Action>] = &[
    Item::new(Length, "social", POSTS, "Vejde se text na sociální sítě|Does the text fit social networks", &[text("Text", 5, "A🙂 https://example.com")], Table).tags("délka znaky x twitter instagram tiktok linkedin limit"),
    Item::new(Thread, "social", POSTS, "Rozdělit text do vlákna|Split text into a thread", &[text("Text", 7, "Dobrý den")], Text).tags("vlákno x twitter 280"),
    Item::new(Caption, "social", POSTS, "Uklidit prázdné řádky|Tidy blank lines", &[text("Text", 7, "A\n\n\nB")], Text).tags("popisek instagram caption"),
    Item::new(Tags, "social", POSTS, "Hashtagy ze slov|Hashtags from words", &[text("Text", 4, "Káva káva Praha")], Text).tags("hashtag"),
    Item::new(Chapters, "social", POSTS, "Kapitoly pro YouTube|YouTube chapters", &[text("Čas a název, každá na řádek|Time and title, one per line", 6, "0:00 Úvod\n0:15 Výroba\n1:30 Závěr")], Text).tags("youtube kapitoly timestamps"),
    Item::new(Share, "seo", SEARCH, "Náhled při sdílení|Preview when shared", &[line("Adresa|Address", "https://example.org"), line("Titulek|Title", "QUANT"), line("Popis|Description", "Nástroje pro počítač")], Picture).saves("").lines().tags("facebook open graph og sdílení"),
    Item::new(Search, "seo", SEARCH, "Náhled ve vyhledávači|Preview in search results", &[line("Adresa|Address", "https://example.org"), line("Titulek|Title", "Název"), line("Popis|Description", "Krátký popis")], Picture).saves("").lines().tags("google seznam serp seo"),
    Item::new(Schema, "seo", SEARCH, "Údaje o článku pro vyhledávače|Article data for search engines", &[line("Adresa|Address", "https://example.org"), line("Titulek|Title", "QUANT"), line("Popis|Description", "Nástroje pro počítač")], Text).lines().tags("schema.org json-ld seo"),
    Item::new(Headline, "seo", SEARCH, "Rozbor nadpisu|Headline check", &[line("Nadpis|Headline", "Nový nástroj pro dílnu")], Text).tags("titulek headline"),
    Item::new(Subject, "seo", SEARCH, "Rozbor předmětu e-mailu|Email subject check", &[line("Předmět|Subject", "Důležité upozornění")], Text).tags("newsletter předmět"),
    Item::new(Density, "seo", SEARCH, "Nejčastější slova v textu|Most used words", &[text("Text", 7, "pes pes kočka kočka")], Table).tags("hustota klíčová slova density keywords"),
    Item::new(Emoji, "writing", WORDS, "Najít emoji|Find an emoji", &[line("Co hledáš|What to find", "srdce")], Text).tags("smajlík emotikon").note("Některá emoji okno neukáže, zkopírují se ale správně.|The window cannot show some emoji, they still copy well."),
    Item::new(Cloud, "writing", WORDS, "Oblak slov|Word cloud", &[text("Text", 6, "dílna stroj nástroj stroj")], Picture).tags("wordcloud slova obrázek"),
    Item::new(Ascii, "writing", WORDS, "Velký nápis ze znaků|Big letters from characters", &[line("Nápis, do 48 znaků|Text up to 48 characters", "A")], Text).tags("ascii banner figlet"),
    Item::new(Translit, "writing", WORDS, "Azbuka a řečtina latinkou|Cyrillic and Greek in Latin letters", &[text("Text", 4, "Москва Αθήνα")], Text).tags("ruština ukrajinština přepis transliterace"),
    Item::new(Emails, "writing", WORDS, "Vyčistit seznam e-mailů|Clean a list of emails", &[text("E-maily|Emails", 6, "Eva@example.org, jan@example.cz; Eva@example.org")], Text).tags("duplicity seřadit email list"),
    Item::new(Typing, "writing", WORDS, "Rychlost psaní|Typing speed", &[], Picture)
        .with(|_| "60\nPříliš žluťoučký kůň\nPříliš žluťoučký kůň".into()).when(Own).tags("psaní wpm klávesnice typing test"),
];
