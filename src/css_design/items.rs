//! What each colour and CSS tool asks for.
use super::Action::{self, *};
use crate::form::{Field, Item, Look::*, color, line, list, num, pick, text};

const COLOURS: &str = "Barvy|Colours";
const LOOKS: &str = "Vzhled|Look";
const FORMS: &str = "Tvary|Shapes";
const SIZES: &str = "Rozměry a písmo|Sizes and type";
const SVG: &str = "Soubory SVG|SVG files";
const X1: Field = num("První bod x|First point x", "0–1", "0.25");
const X2: Field = num("Druhý bod x|Second point x", "0–1", "0.25");

pub const ITEMS: &[Item<Action>] = &[
    Item::new(Color, "colours", COLOURS, "Převést barvu|Convert a colour", &[line("HEX, RGB, HSL, HWB, nebo OKLCH|HEX, RGB, HSL, HWB or OKLCH", "hsl(120 100% 50%)")], Text).tags("barva hex rgb hsl oklch cmyk color"),
    Item::new(Mix, "colours", COLOURS, "Smíchat dvě barvy|Mix two colours", &[color("První barva|First colour", "#000000"), color("Druhá barva|Second colour", "#FFFFFF"), num("Podíl druhé|Share of the second", "%", "50")], Answer("", "")).tags("míchání blend"),
    Item::new(Palette, "colours", COLOURS, "Paleta z jedné barvy|Palette from one colour", &[color("Barva|Colour", "#FF0000")], Text).tags("odstíny doplňková shades harmony"),
    Item::new(Dark, "colours", COLOURS, "Barvy pro tmavý režim|Colours for dark mode", &[list("Barvy|Colours", "", "#ffffff;#000000")], Text).tags("dark mode tmavý"),
    Item::new(Blind, "colours", COLOURS, "Jak ji vidí barvoslepí|How colour-blind people see it", &[color("Barva|Colour", "#000000"), pick("Porucha|Type", &[("protan", "červená|red"), ("deutan", "zelená|green"), ("tritan", "modrá|blue")], "protan")], Answer("", "")).tags("barvoslepost daltonismus"),
    Item::new(Shadow, "css", LOOKS, "Stín|Shadow", &[num("Vodorovně|Horizontal", "px", "4"), num("Svisle|Vertical", "px", "8"), num("Rozostření|Blur", "px", "12"), color("Barva|Colour", "#333333")], Text).tags("box-shadow"),
    Item::new(Radius, "css", LOOKS, "Zaoblené rohy|Rounded corners", &[num("Poloměr|Radius", "px", "16")], Text).tags("border-radius"),
    Item::new(Glass, "css", LOOKS, "Mléčné sklo|Frosted glass", &[num("Rozostření|Blur", "px", "12"), num("Krytí|Opacity", "%", "25")], Text).tags("glassmorphism backdrop"),
    Item::new(Neo, "css", LOOKS, "Vystouplý povrch|Raised surface", &[num("Vzdálenost stínu|Shadow distance", "px", "6"), num("Rozostření|Blur", "px", "12")], Text).tags("neumorphism neumorfismus"),
    Item::new(Button, "css", LOOKS, "Tlačítko|Button", &[color("Pozadí|Background", "#315BDD"), color("Text", "#FFFFFF"), num("Zaoblení|Radius", "px", "12")], Text).tags("button"),
    Item::new(Pattern, "css", LOOKS, "Tečkované pozadí|Dotted background", &[num("Rozteč|Spacing", "px", "20"), num("Poloměr tečky|Dot radius", "px", "3"), color("Barva|Colour", "#5566AA")], Text).tags("vzor pattern"),
    Item::new(Clip, "css", FORMS, "Mnohoúhelník|Polygon", &[num("Počet vrcholů|Corners", "3–32", "4")], Text).tags("clip-path"),
    Item::new(Wave, "css", FORMS, "Vlna v SVG|Wave in SVG", &[num("Výška vlny|Wave height", "0–50", "40")], Text).tags("wave oddělovač"),
    Item::new(Blob, "css", FORMS, "Nepravidelný tvar v SVG|Blob in SVG", &[num("Odchylka|Distortion", "0–40", "20")], Text).tags("blob"),
    Item::new(Curve, "css", FORMS, "Křivka animace|Animation curve", &[X1, num("První bod y|First point y", "", "0.1"), X2, num("Druhý bod y|Second point y", "", "1")], Text).tags("cubic-bezier easing"),
    Item::new(Fluid, "css", SIZES, "Písmo podle šířky okna|Type that follows the window", &[num("Nejmenší písmo|Smallest type", "px", "16"), num("Největší písmo|Largest type", "px", "32"), num("Od šířky okna|From window width", "px", "400"), num("Do šířky okna|To window width", "px", "1200")], Text).tags("clamp fluid responsive"),
    Item::new(Clamp, "css", SIZES, "Rozměr podle šířky okna|Size that follows the window", &[num("Nejmenší|Smallest", "px", "16"), num("Největší|Largest", "px", "32"), num("Od šířky okna|From window width", "px", "400"), num("Do šířky okna|To window width", "px", "1200")], Text).tags("clamp"),
    Item::new(Scale, "css", SIZES, "Velikosti nadpisů|Heading sizes", &[num("Základní písmo|Base size", "px", "16"), num("Poměr|Ratio", "", "1.25"), num("Počet velikostí|Sizes", "1–32", "4")], Text).tags("type scale"),
    Item::new(Spacing, "css", SIZES, "Řada mezer|Spacing scale", &[num("Základ|Unit", "px", "4"), num("Počet|Count", "1–32", "5")], Text).tags("spacing margin"),
    Item::new(Rem, "css", SIZES, "px na rem|px to rem", &[num("Velikost|Size", "px", "24"), num("Základní písmo|Root size", "px", "16")], Answer("", "")).tags("rem em"),
    Item::new(Grid, "css", SIZES, "Mřížka|Grid", &[num("Sloupce|Columns", "1–32", "4"), num("Mezera|Gap", "px", "8")], Text).tags("css grid layout"),
    Item::new(Inspect, "css", SVG, "Informace o SVG|About an SVG", &[text("Kód SVG|SVG code", 6, "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"><circle cx=\"5\" cy=\"5\" r=\"4\" fill=\"#357AFF\"/></svg>")], Text).tags("svg info"),
    Item::new(MinSvg, "css", SVG, "Zmenšit SVG|Shrink an SVG", &[text("Kód SVG|SVG code", 6, "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\">\n  <!-- test -->\n  <path fill=\"#357AFF\" d=\"M 1.000001 1.0 L 9.12345678 9 L 1 9 z\"/>\n</svg>")], Text).tags("svg optimalizace minify"),
    Item::new(React, "css", SVG, "SVG na komponentu React|SVG to a React component", &[text("Kód SVG|SVG code", 6, "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"><path d=\"M1 5h8\" stroke=\"#357AFF\" stroke-width=\"2\"/></svg>")], Text).tags("jsx react"),
];
