//! What each of these design tools asks for.
use super::Action::{self, *};
use crate::form::{Item, Look::*, When::*, color, num, packed, pick, text};

const LOOKS: &str = "Vzhled|Look";
const FORMS: &str = "Tvary|Shapes";
const MOVES: &str = "Pohyb|Motion";
const SIZES: &str = "Rozměry a písmo|Sizes and type";
const SVG: &str = "Soubory SVG|SVG files";
const COLOURS: &str = "Barvy|Colours";
const ICON: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"#3366ff\" stroke-width=\"2\"><title>Domek</title><path d=\"M3 11l9-8 9 8M5 10v10h14V10\"/></svg>";

pub const ITEMS: &[Item<Action>] = &[
    Item::new(Shadow, "css", LOOKS, "Stín textu|Text shadow", &[num("Vodorovně|Horizontal", "px", "2"), num("Svisle|Vertical", "px", "3"), num("Rozostření|Blur", "px", "6"), color("Barva|Colour", "#3366FF")], Text).with(packed).tags("text-shadow"),
    Item::new(Letters, "css", LOOKS, "Přechod v písmenech|Gradient in letters", &[num("Úhel|Angle", "°", "90"), color("Od barvy|From", "#357AFF"), color("Do barvy|To", "#EC79BC")], Text).with(packed).tags("gradient text background-clip"),
    Item::new(Dashed, "css", LOOKS, "Čárkovaný rámeček|Dashed border", &[num("Tloušťka|Width", "px", "3"), num("Délka čárky|Dash", "px", "14"), num("Mezera|Gap", "px", "8"), num("Zaoblení|Radius", "px", "16"), color("Barva|Colour", "#3366FF")], Text).with(packed).tags("dashed border okraj"),
    Item::new(Scrollbar, "css", LOOKS, "Posuvník|Scrollbar", &[num("Šířka|Width", "px", "12"), num("Zaoblení|Radius", "px", "6"), color("Jezdec|Thumb", "#6B7280"), color("Dráha|Track", "#E5E7EB")], Text).with(packed).tags("scrollbar posouvání"),
    Item::new(Triangle, "css", FORMS, "Trojúhelník v CSS|CSS triangle", &[pick("Směr|Direction", &[("up", "nahoru|up"), ("right", "doprava|right"), ("down", "dolů|down"), ("left", "doleva|left")], "up"), num("Šířka|Width", "px", "80"), num("Výška|Height", "px", "60"), color("Barva|Colour", "#3366FF")], Text).with(packed).tags("šipka triangle arrow border"),
    Item::new(Motion, "css", MOVES, "Animace prvku|Element animation", &[
        pick("Druh|Kind", &[("fade", "zjevení|fade in"), ("slide", "vyjetí|slide up"), ("zoom", "zvětšení|zoom in"), ("bounce", "poskok|bounce"), ("shake", "zatřesení|shake"), ("spin", "otočka|spin")], "slide"), num("Délka|Duration", "s", "0.8"), pick("Opakovat|Repeat", &[("no", "ne|no"), ("yes", "stále|always")], "no"),
    ], Text).with(packed).tags("keyframes animation pohyb"),
    Item::new(Loader, "css", MOVES, "Točící se kolečko|Loading indicator", &[pick("Druh|Kind", &[("ring", "kolečko|ring"), ("pulse", "pulz|pulse"), ("dots", "tečky|dots")], "ring"), num("Velikost|Size", "px", "48"), num("Rychlost|Speed", "s", "1"), color("Barva|Colour", "#3366FF")], Text).with(packed).tags("spinner loader načítání"),
    Item::new(Flex, "css", SIZES, "Rozložení flexbox|Flexbox layout", &[
        pick("Směr|Direction", &[("row", "do řady|row"), ("column", "pod sebe|column"), ("row-reverse", "řada pozpátku|row reversed"), ("column-reverse", "sloupec pozpátku|column reversed")], "row"),
        pick("Rozmístění|Along", &[("flex-start", "na začátek|start"), ("center", "doprostřed|centre"), ("flex-end", "na konec|end"), ("space-between", "roztáhnout|space between"), ("space-around", "mezery kolem|space around"), ("space-evenly", "stejné mezery|space evenly")], "space-between"),
        pick("Zarovnání|Across", &[("stretch", "natáhnout|stretch"), ("flex-start", "začátek|start"), ("center", "střed|centre"), ("flex-end", "konec|end")], "center"), pick("Zalamovat|Wrap", &[("nowrap", "ne|no"), ("wrap", "ano|yes")], "nowrap"), num("Mezera|Gap", "px", "12"),
    ], Text).with(packed).tags("flex layout zarovnání"),
    Item::new(Golden, "css", SIZES, "Zlatý řez|Golden ratio", &[num("Délka|Length", "", "1000"), pick("Je to|It is", &[("whole", "celek|the whole"), ("long", "delší část|the longer part"), ("short", "kratší část|the shorter part")], "whole")], Answer("Delší a kratší část|Longer and shorter part", "")).with(packed).tags("golden ratio fí phi poměr"),
    Item::new(Fonts, "css", SIZES, "Dvojice písem|Font pairs", &[pick("Písmo nadpisů|Heading font", &[
        ("Playfair Display", "Playfair Display + Source Sans 3"), ("Montserrat", "Montserrat + Merriweather"), ("Oswald", "Oswald + Lato"), ("Lora", "Lora + Inter"), ("Poppins", "Poppins + Open Sans"), ("Raleway", "Raleway + Roboto"), ("Bitter", "Bitter + Work Sans"), ("Space Grotesk", "Space Grotesk + IBM Plex Sans"),
    ], "Playfair Display")], Text).with(packed).tags("font pairing písmo google").note("Náhled nemá samotná písma, vložený kód je na webu stáhne z Google Fonts.|The preview lacks the fonts, the code loads them on the web from Google Fonts."),
    Item::new(Filter, "css", LOOKS, "Obarvit černou ikonu filtrem|Colour a black icon by a filter", &[color("Cílová barva|Target colour", "#3366FF")], Text).with(packed).tags("css filter invert sepia hue-rotate ikona"),
    Item::new(Warmth, "colours", COLOURS, "Barva světla v kelvinech|Colour of light in kelvins", &[num("Teplota|Temperature", "K", "2700")], Answer("", "")).with(packed).tags("kelvin žárovka teplota led warm"),
    Item::new(Gamut, "colours", COLOURS, "Zobrazí ji běžný displej|Can common screens show it", &[text("Barvy, každá na řádek|Colours, one per line", 5, "#3366ff\ncolor(display-p3 1 0 0)\noklch(0.7 0.3 145)")], Table).with(packed).tags("gamut srgb p3 rec2020 oklch"),
    Item::new(Random, "colours", COLOURS, "Náhodné barvy|Random colours", &[num("Kolik|How many", "", "6"), pick("Nálada|Mood", &[("bright", "syté|bright"), ("pastel", "pastelové|pastel"), ("dark", "tmavé|dark"), ("any", "jakékoli|any")], "bright")], Text).with(packed).when(Again("Zkusit jiné|Try others")).tags("generátor barev paleta random"),
    Item::new(Path, "css", SVG, "Zvětšit a posunout cestu SVG|Scale and move an SVG path", &[text("Cesta, obsah atributu d|Path, the d attribute", 4, "M20 80q40-70 80 0t80 0z"), num("Zvětšit|Scale", "×", "1.5"), num("Posun x|Move x", "", "0"), num("Posun y|Move y", "", "0"), num("Desetinných míst|Decimals", "0–6", "2")], Text).with(packed).tags("svg path editor d").note("Šedá je původní cesta, modrá nová.|Grey is the old path, blue the new one."),
    Item::new(Sprite, "css", SVG, "Ikony SVG do jednoho souboru|SVG icons in one file", &[text("Kódy ikon za sebou|Icon codes one after another", 8, ICON)], Text).with(packed).tags("sprite symbol use ikony"),
    Item::new(Raster, "css", SVG, "SVG na JPG nebo WebP|SVG to JPG or WebP", &[text("Kód SVG|SVG code", 6, ICON), num("Šířka|Width", "px", "1024"), pick("Formát|Format", &[("jpg", "JPG"), ("webp", "WebP")], "jpg"), color("Pozadí pro JPG|Background for JPG", "#FFFFFF")], Answer("Velikost obrázku|Picture size", "")).with(packed).saves("Uložit obrázek|Save the picture").tags("převod export rastr"),
];
