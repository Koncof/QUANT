//! What each calculation asks for and how its result is described.
use super::Action::{self, *};
use crate::form::{Item, Look::*, When::*, date, line, list, num, one, pick, time};

const KC: &str = "Kč|";
const LOANS: &str = "Půjčky a spoření|Loans and savings";
const TRADE: &str = "Daně a obchod|Tax and trade";
const INVEST: &str = "Investice|Investments";
const DAILY: &str = "Mzda a výdaje|Pay and expenses";
const ADS: &str = "Reklama|Advertising";
const UNITS: &str = "Převody|Conversions";
const DAYS: &str = "Dny a data|Days and dates";
const HOURS: &str = "Hodiny|Hours";
const NUMBERS: &str = "Čísla|Numbers";
const EQUATIONS: &str = "Rovnice|Equations";
const SHAPES: &str = "Tvary|Shapes";
const WAYS: &str = "Zápis čísel|Writing numbers";
const ELECTRIC: &str = "Elektřina|Electricity";

const LENGTHS: &[(&str, &str)] = &[
    ("mm", "milimetr|millimetre"), ("cm", "centimetr|centimetre"), ("m", "metr|metre"), ("km", "kilometr|kilometre"),
    ("in", "palec|inch"), ("ft", "stopa|foot"), ("yd", "yard"), ("mi", "míle|mile"),
];
const MASSES: &[(&str, &str)] = &[("mg", "miligram|milligram"), ("g", "gram"), ("kg", "kilogram"), ("t", "tuna|tonne"), ("oz", "unce|ounce"), ("lb", "libra|pound")];
const AREAS: &[(&str, &str)] = &[
    ("mm2", "mm²"), ("cm2", "cm²"), ("m2", "m²"), ("ha", "hektar|hectare"), ("km2", "km²"), ("ft2", "čtvereční stopa|square foot"), ("acre", "akr|acre"),
];
const VOLUMES: &[(&str, &str)] = &[
    ("ml", "mililitr|millilitre"), ("cl", "centilitr|centilitre"), ("dl", "decilitr|decilitre"), ("l", "litr|litre"), ("cm3", "cm³"), ("m3", "m³"),
    ("gal", "galon (USA)|US gallon"),
];
const SPEEDS: &[(&str, &str)] = &[("m/s", "m/s"), ("km/h", "km/h"), ("mph", "míle za hodinu|mph"), ("kn", "uzel|knot")];
const HEATS: &[(&str, &str)] = &[("C", "°C"), ("F", "°F"), ("K", "K")];
const SPOONS: &[(&str, &str)] = &[
    ("ml", "mililitr|millilitre"), ("l", "litr|litre"), ("tsp", "čajová lžička|teaspoon"), ("tbsp", "polévková lžíce|tablespoon"), ("cup", "hrnek (USA)|US cup"),
];
const SHOES: &[(&str, &str)] = &[
    ("cm", "délka chodidla v cm|foot length in cm"), ("EU", "EU"), ("UK", "UK"), ("US-M", "USA pánské|US men"), ("US-W", "USA dámské|US women"),
];
const RATES: &[(&str, &str)] = &[("21", "21 %"), ("12", "12 %"), ("0", "0 %")];
const SIGNS: &[(&str, &str)] = &[("+", "+"), ("-", "−"), ("*", "×"), ("/", "÷")];

/// The own rate wins over the chosen one.
fn vat(v: &[crate::form::Value]) -> String {
    let own = one(&v[2]).trim();
    format!("{};{}", one(&v[0]), if own.is_empty() { one(&v[1]) } else { own })
}
fn fraction(v: &[crate::form::Value]) -> String {
    let v: Vec<&str> = v.iter().map(one).collect();
    if v[3].trim().is_empty() && v[4].trim().is_empty() {
        format!("{};{}", v[0], v[1])
    } else {
        v.join(";")
    }
}

pub const ITEMS: &[Item<Action>] = &[
    Item::new(Loan, "finance", LOANS, "Splátky půjčky|Loan payments", &[
        num("Půjčená částka|Loan amount", KC, "200000"), num("Roční úrok|Annual rate", "%", "6"), num("Doba splácení|Term", "měsíců|months", "360"),
    ], Answer("", "")).tags("úvěr splátkový kalendář credit instalment amortization"),
    Item::new(Mortgage, "finance", LOANS, "Hypotéka|Mortgage", &[
        num("Cena nemovitosti|Property price", KC, "5000000"), num("Vlastní zdroje|Down payment", KC, "1000000"), num("Roční úrok|Annual rate", "%", "5"), num("Doba splácení|Term", "let|years", "30"),
    ], Answer("", "")).tags("byt dům úvěr house home loan"),
    Item::new(Savings, "finance", LOANS, "Spoření|Savings", &[
        num("Už našetřeno|Already saved", KC, "10000"), num("Měsíční vklad|Monthly deposit", KC, "2000"), num("Roční úrok|Annual rate", "%", "3"), num("Doba|Duration", "měsíců|months", "60"),
    ], Answer("Na konci budeš mít|You will have", KC)).tags("úspory vklad deposit"),
    Item::new(Goal, "finance", LOANS, "Kolik měsíčně odkládat|Monthly saving for a goal", &[
        num("Už našetřeno|Already saved", KC, "0"), num("Cílová částka|Goal", KC, "100000"), num("Roční úrok|Annual rate", "%", "3"), num("Doba|Duration", "měsíců|months", "36"),
    ], Answer("Odkládej každý měsíc|Save each month", KC)).tags("cíl spoření savings goal"),
    Item::new(Simple, "finance", LOANS, "Jednoduchý úrok|Simple interest", &[
        num("Vklad|Deposit", KC, "1000"), num("Roční úrok|Annual rate", "%", "5"), num("Doba|Duration", "let|years", "2"),
    ], Answer("Částka na konci|Final amount", KC)).tags("úrok interest"),
    Item::new(Compound, "finance", LOANS, "Složený úrok|Compound interest", &[
        num("Vklad|Deposit", KC, "10000"), num("Roční úrok|Annual rate", "%", "5"), num("Doba|Duration", "let|years", "10"),
        pick("Připisování úroku|Interest added", &[("1", "ročně|yearly"), ("2", "pololetně|half-yearly"), ("4", "čtvrtletně|quarterly"), ("12", "měsíčně|monthly"), ("365", "denně|daily")], "1"),
    ], Answer("Částka na konci|Final amount", KC)).tags("úrok úročení interest"),
    Item::new(Vat, "finance", TRADE, "Přičíst DPH|Add VAT", &[
        num("Cena bez DPH|Price without VAT", KC, "100"), pick("Sazba|Rate", RATES, "21"), num("Jiná sazba|Another rate", "%", "").maybe(),
    ], Answer("", "")).with(vat).tags("dph vat daň tax základ"),
    Item::new(Net, "finance", TRADE, "Odečíst DPH|Remove VAT", &[
        num("Cena s DPH|Price with VAT", KC, "100"), pick("Sazba|Rate", RATES, "21"), num("Jiná sazba|Another rate", "%", "").maybe(),
    ], Answer("", "")).with(vat).tags("dph vat daň tax základ"),
    Item::new(Margin, "finance", TRADE, "Marže a přirážka|Margin and markup", &[
        num("Nákupní cena|Cost", KC, "80"), num("Prodejní cena|Selling price", KC, "100"),
    ], Answer("", "")).tags("zisk profit rabat"),
    Item::new(BreakEven, "finance", TRADE, "Bod zvratu|Break-even point", &[
        num("Stálé náklady|Fixed costs", KC, "1000"), num("Prodejní cena kusu|Price per item", KC, "30"), num("Náklady na kus|Cost per item", KC, "20"),
    ], Answer("Od tolika kusů vyděláváš|Items to sell", "ks|pcs")).tags("zisk ztráta profit"),
    Item::new(Unit, "finance", TRADE, "Cena za jednotku|Unit price", &[
        num("Cena|Price", KC, "90"), num("Množství|Quantity", "", "3"),
    ], Answer("Jedna jednotka stojí|One unit costs", KC)).tags("porovnání cen kilo litr compare"),
    Item::new(Roi, "finance", INVEST, "Návratnost ROI|Return on investment", &[
        num("Vloženo|Invested", KC, "100"), num("Získáno zpět včetně vkladu|Returned, with the deposit", KC, "125"),
    ], Answer("Zhodnocení|Return", "")).tags("roi výnos yield"),
    Item::new(Cagr, "finance", INVEST, "Průměrný roční růst CAGR|Annual growth CAGR", &[
        num("Hodnota na začátku|Initial value", KC, "100"), num("Hodnota na konci|Final value", KC, "121"), num("Doba|Duration", "let|years", "2"),
    ], Answer("Růst za rok|Growth per year", "")).tags("cagr zhodnocení"),
    Item::new(Npv, "finance", INVEST, "Čistá současná hodnota NPV|Net present value", &[
        num("Diskontní sazba|Discount rate", "%", "10"), list("Peněžní toky od roku 0|Cash flows from year 0", KC, "-100;121"),
    ], Answer("Čistá současná hodnota|Net present value", KC)).tags("npv investice investment"),
    Item::new(Irr, "finance", INVEST, "Vnitřní výnosové procento IRR|Internal rate of return", &[
        list("Peněžní toky od roku 0|Cash flows from year 0", KC, "-100;110"),
    ], Answer("Výnos za rok|Return per year", "")).tags("irr investice investment").note("První částka je vklad se znaménkem minus, další jsou příjmy.|The first amount is the investment with a minus, the others are income."),
    Item::new(Wage, "finance", DAILY, "Hodinová mzda na roční|Hourly pay to yearly", &[
        num("Mzda za hodinu|Pay per hour", KC, "200"), num("Hodin týdně|Hours per week", "", "40"), num("Týdnů v roce|Weeks per year", "", "52"),
    ], Answer("Za rok|Per year", KC)).tags("plat výdělek salary"),
    Item::new(Hourly, "finance", DAILY, "Roční mzda na hodinovou|Yearly pay to hourly", &[
        num("Mzda za rok|Pay per year", KC, "416000"), num("Hodin týdně|Hours per week", "", "40"), num("Týdnů v roce|Weeks per year", "", "52"),
    ], Answer("Za hodinu|Per hour", KC)).tags("plat výdělek salary"),
    Item::new(Split, "finance", DAILY, "Rozdělit účet a spropitné|Split a bill with a tip", &[
        num("Účet|Bill", KC, "100"), num("Spropitné|Tip", "%", "10"), num("Počet lidí|People", "", "2"),
    ], Answer("", "")).tags("restaurace dýško restaurant"),
    Item::new(Power, "finance", DAILY, "Cena elektřiny spotřebiče|Cost of electricity", &[
        num("Příkon|Power", "W", "500"), num("Doba provozu|Running time", "hodin|hours", "4"), num("Cena za kWh|Price per kWh", KC, "6"),
    ], Answer("Stojí to|It costs", KC)).tags("spotřeba proud kwh energie energy"),
    Item::new(Fuel, "finance", DAILY, "Cena paliva na cestu|Fuel cost of a trip", &[
        num("Vzdálenost|Distance", "km", "200"), num("Spotřeba|Consumption", "l/100 km", "6"), num("Cena za litr|Price per litre", KC, "40"),
    ], Answer("Cesta vyjde na|The trip costs", KC)).tags("benzín nafta auto car petrol gas"),
    Item::new(Cpc, "finance", ADS, "Cena za klik CPC|Cost per click", &[num("Náklady|Spend", KC, "300"), num("Kliknutí|Clicks", "", "100")], Answer("Jeden klik stojí|One click costs", KC)).tags("cpc marketing"),
    Item::new(Cpm, "finance", ADS, "Cena za 1 000 zobrazení CPM|Cost per 1,000 views", &[num("Náklady|Spend", KC, "200"), num("Zobrazení|Impressions", "", "10000")], Answer("Tisíc zobrazení stojí|A thousand views cost", KC)).tags("cpm marketing"),
    Item::new(Ctr, "finance", ADS, "Míra prokliku CTR|Click-through rate", &[num("Kliknutí|Clicks", "", "40"), num("Zobrazení|Impressions", "", "2000")], Answer("Kliklo|Clicked", "")).tags("ctr marketing"),
    Item::new(Roas, "finance", ADS, "Návratnost reklamy ROAS|Return on ad spend", &[num("Tržby z reklamy|Sales from ads", KC, "400"), num("Náklady|Spend", KC, "100")], Answer("Koruna v reklamě přinese|One unit of spend returns", KC)).tags("roas marketing"),
    Item::new(Length, "convertunits", UNITS, "Délka|Length", &[num("Hodnota|Value", "", "1"), pick("Z|From", LENGTHS, "in"), pick("Na|To", LENGTHS, "mm")], Answer("", "")).tags("vzdálenost metr palec stopa míle distance"),
    Item::new(Mass, "convertunits", UNITS, "Hmotnost|Weight", &[num("Hodnota|Value", "", "1"), pick("Z|From", MASSES, "kg"), pick("Na|To", MASSES, "g")], Answer("", "")).tags("váha kilogram libra unce mass"),
    Item::new(Area, "convertunits", UNITS, "Plocha|Area", &[num("Hodnota|Value", "", "1"), pick("Z|From", AREAS, "ha"), pick("Na|To", AREAS, "m2")], Answer("", "")).tags("hektar akr metr čtvereční"),
    Item::new(Volume, "convertunits", UNITS, "Objem|Volume", &[num("Hodnota|Value", "", "1"), pick("Z|From", VOLUMES, "m3"), pick("Na|To", VOLUMES, "l")], Answer("", "")).tags("litr galon kubík"),
    Item::new(Speed, "convertunits", UNITS, "Rychlost|Speed", &[num("Hodnota|Value", "", "36"), pick("Z|From", SPEEDS, "km/h"), pick("Na|To", SPEEDS, "m/s")], Answer("", "")).tags("km/h mph uzly"),
    Item::new(Temp, "convertunits", UNITS, "Teplota|Temperature", &[num("Hodnota|Value", "", "32"), pick("Z|From", HEATS, "F"), pick("Na|To", HEATS, "C")], Answer("", "")).tags("celsius fahrenheit kelvin"),
    Item::new(Kitchen, "convertunits", UNITS, "Kuchyňské míry|Kitchen measures", &[num("Hodnota|Value", "", "1"), pick("Z|From", SPOONS, "cup"), pick("Na|To", SPOONS, "tbsp")], Answer("", "")).tags("vaření lžíce hrnek recept cooking"),
    Item::new(Action::Shoes, "convertunits", UNITS, "Velikost bot|Shoe size", &[num("Velikost|Size", "", "27"), pick("Z|From", SHOES, "cm"), pick("Na|To", SHOES, "EU")], Answer("", "")).tags("obuv boty").note("Orientačně pro dospělé. Každá značka měří trochu jinak.|A guide for adults. Every brand measures a little differently."),
    Item::new(Base, "convertunits", WAYS, "Číselné soustavy|Number bases", &[
        line("Číslo|Number", "FF"), num("Ze soustavy|From base", "2–36", "16"), num("Do soustavy|To base", "2–36", "2"),
    ], Answer("", "")).tags("binární hexadecimální dvojková šestnáctková hex binary octal"),
    Item::new(Roman, "convertunits", WAYS, "Římské číslice|Roman numerals", &[line("Číslo, nebo římsky|Number or numeral", "1994")], Answer("", "")).tags("MCM římská"),
    Item::new(Words, "convertunits", WAYS, "Číslo slovy|Number in words", &[num("Číslo do 999 999|Number up to 999,999", "", "42")], Answer("", "")).tags("slovem šek cheque"),
    Item::new(Diff, "dates", DAYS, "Kolik dní mezi daty|Days between dates", &[date("Od|From", 0, "2024-02-28"), date("Do|To", 30, "2024-03-01")], Answer("Počet dní|Days", "")).tags("rozdíl difference"),
    Item::new(Add, "dates", DAYS, "Datum za několik dní|Date in some days", &[date("Datum|Date", 0, "2024-03-01"), num("Přidat dnů|Days to add", "minus ubere|minus goes back", "-1")], Answer("Vyjde na|It falls on", "")).tags("přičíst odečíst lhůta deadline"),
    Item::new(Age, "dates", DAYS, "Věk|Age", &[date("Datum narození|Date of birth", -9000, "2000-06-01"), date("Ke dni|On", 0, "2026-05-31")], Answer("Věk|Age", "let|years")).tags("narozeniny birthday"),
    Item::new(Work, "dates", DAYS, "Pracovní dny v Česku|Working days in Czechia", &[date("Od|From", 0, "2026-04-02"), date("Do, včetně|To, included", 30, "2026-04-07")], Answer("Pracovních dnů|Working days", "")).tags("svátky víkend holidays business").note("Počítá české státní svátky od roku 2001 a Velký pátek od roku 2016.|Counts Czech public holidays since 2001 and Good Friday since 2016."),
    Item::new(Week, "dates", DAYS, "Číslo týdne|Week number", &[date("Datum|Date", 0, "2021-01-03")], Answer("Týden podle ISO|ISO week", "")).tags("kalendářní týden iso"),
    Item::new(Day, "dates", DAYS, "Den v týdnu|Day of the week", &[date("Datum|Date", 0, "2024-01-01")], Answer("Je to|It is", "")).tags("pondělí neděle weekday"),
    Item::new(SumTime, "dates", HOURS, "Sečíst časy|Add up times", &[list("Časy|Times", "h:mm", "2:30;0:45")], Answer("Dohromady|Together", "h")).tags("součet hodin minut durations"),
    Item::new(Shift, "dates", HOURS, "Odpracovaná doba|Hours worked", &[time("Příchod|Start", "22:00"), time("Odchod|End", "06:00"), num("Přestávka|Break", "minut|minutes", "30")], Answer("Odpracováno|Worked", "h")).tags("docházka směna timesheet"),
    Item::new(Expr, "maths", NUMBERS, "Spočítat výraz|Calculate an expression", &[line("Výraz|Expression", "2+3*sqrt(16)")], Answer("", "")).tags("kalkulačka calculator sin cos tan log vědecká").note("Umí + − * / ^ a závorky, sqrt, abs, ln, sin, cos a tan v radiánech.|Knows + − * / ^ and brackets, sqrt, abs, ln, sin, cos and tan in radians."),
    Item::new(Rule, "maths", NUMBERS, "Trojčlenka|Rule of three", &[num("Když|If", "", "2"), num("odpovídá|equals", "", "5"), num("pak|then", "", "4")], Answer("odpovídá|equals", "")).tags("poměr úměra proportion"),
    Item::new(Fraction, "maths", NUMBERS, "Zlomky|Fractions", &[
        num("Čitatel|Numerator", "", "18"), num("Jmenovatel|Denominator", "", "24"), pick("Početní úkon|Operation", SIGNS, "+"),
        num("Druhý čitatel|Second numerator", "", "").maybe(), num("Druhý jmenovatel|Second denominator", "", "").maybe(),
    ], Answer("V základním tvaru|In lowest terms", "")).with(fraction).tags("zkrátit krátit sčítání simplify"),
    Item::new(Exp, "maths", NUMBERS, "Mocnina|Power", &[num("Základ|Base", "", "2"), num("Exponent", "", "10")], Answer("", "")).tags("umocnit exponent"),
    Item::new(Root, "maths", NUMBERS, "Odmocnina|Root", &[num("Číslo|Number", "", "-27"), num("Kolikátá|Degree", "", "3")], Answer("", "")).tags("druhá třetí square cube"),
    Item::new(Log, "maths", NUMBERS, "Logaritmus|Logarithm", &[num("Číslo|Number", "", "100"), num("Základ|Base", "", "10")], Answer("", "")).tags("log ln"),
    Item::new(Mod, "maths", NUMBERS, "Zbytek po dělení|Remainder", &[num("Číslo|Number", "", "13"), num("Dělitel|Divisor", "", "5")], Answer("Zbytek|Remainder", "")).tags("modulo"),
    Item::new(Gcd, "maths", NUMBERS, "Společný dělitel a násobek|Common divisor and multiple", &[num("První číslo|First number", "", "12"), num("Druhé číslo|Second number", "", "18")], Answer("Největší dělitel / nejmenší násobek|Greatest divisor / least multiple", "")).tags("NSD NSN gcd lcm"),
    Item::new(Factors, "maths", NUMBERS, "Rozklad na prvočísla|Prime factors", &[num("Číslo do 10¹²|Number up to 10¹²", "", "84")], Answer("", "")).tags("prvočíslo prime"),
    Item::new(Fact, "maths", NUMBERS, "Faktoriál|Factorial", &[num("Číslo do 34|Number up to 34", "", "5")], Answer("", "")).tags("n!"),
    Item::new(Choose, "maths", NUMBERS, "Kombinace a variace|Combinations and permutations", &[num("Z kolika|Out of", "", "5"), num("Vybírám|Choosing", "", "2")], Answer("Bez pořadí / s pořadím|Without order / with order", "")).tags("kombinatorika pravděpodobnost"),
    Item::new(Bits, "maths", NUMBERS, "Bitové operace|Bitwise operations", &[num("První číslo|First number", "", "5"), num("Druhé číslo|Second number", "", "3")], Text).tags("and or xor not"),
    Item::new(Stats, "maths", NUMBERS, "Průměr, medián, odchylka|Mean, median, deviation", &[list("Hodnoty|Values", "", "1;2;3;4")], Answer("", "")).tags("statistika statistics average"),
    Item::new(Linear, "maths", EQUATIONS, "Lineární rovnice|Linear equation", &[num("a", "· x", "2"), num("b", "= 0", "-6")], Answer("x", "")).tags("ax+b"),
    Item::new(Quad, "maths", EQUATIONS, "Kvadratická rovnice|Quadratic equation", &[num("a", "· x²", "1"), num("b", "· x", "-5"), num("c", "= 0", "6")], Answer("Kořeny|Roots", "")).tags("diskriminant"),
    Item::new(Rect, "maths", SHAPES, "Obdélník|Rectangle", &[num("Délka|Length", "", "3"), num("Šířka|Width", "", "4")], Answer("", "")).tags("obsah obvod čtverec area square"),
    Item::new(Circle, "maths", SHAPES, "Kruh|Circle", &[num("Poloměr|Radius", "", "2")], Answer("", "")).tags("obsah obvod pí area"),
    Item::new(Box3, "maths", SHAPES, "Kvádr|Box", &[num("Délka|Length", "", "2"), num("Šířka|Width", "", "3"), num("Výška|Height", "", "4")], Answer("", "")).tags("objem povrch krychle cube volume"),
    Item::new(Cylinder, "maths", SHAPES, "Válec|Cylinder", &[num("Poloměr|Radius", "", "2"), num("Výška|Height", "", "3")], Answer("", "")).tags("objem povrch volume"),
    Item::new(Ball, "maths", SHAPES, "Koule|Sphere", &[num("Poloměr|Radius", "", "3")], Answer("", "")).tags("objem povrch volume"),
    Item::new(Ohm, "maths", ELECTRIC, "Ohmův zákon|Ohm’s law", &[num("Napětí|Voltage", "V", "12").maybe(), num("Proud|Current", "A", "").maybe(), num("Odpor|Resistance", "Ω", "6").maybe()], Answer("Chybějící hodnota|The missing value", ""))
        .with(|v| v.iter().map(|x| if one(x).trim().is_empty() { "?" } else { one(x) }).collect::<Vec<_>>().join(";")).tags("napětí proud odpor voltage").note("Vyplň dvě hodnoty, třetí se dopočítá.|Fill in two values and the third one follows."),
    Item::new(Bands, "maths", ELECTRIC, "Barvy rezistoru|Resistor colours", &[num("Odpor|Resistance", "Ω", "4700")], Answer("Tři proužky|Three bands", "")).tags("odpor proužky"),
    Item::new(Bmi, "body", "Zdraví|Health", "BMI", &[num("Hmotnost|Weight", "kg", "81"), num("Výška|Height", "cm", "180")], Answer("BMI", "")).tags("váha hmotnost weight").note("Dospělí: do 18,5 podváha, 18,5–25 běžná hmotnost, 25–30 nadváha, nad 30 obezita.|Adults: under 18.5 underweight, 18.5–25 normal, 25–30 overweight, over 30 obese."),
    Item::new(Sleep, "body", "Zdraví|Health", "Kdy jít spát|When to go to bed", &[time("Vstávám v|I get up at", "07:00"), num("Počet cyklů po 90 minutách|Cycles of 90 minutes", "", "5"), num("Usínání|Falling asleep", "minut|minutes", "15")], Answer("Jdi spát v|Go to bed at", "")).tags("spánek budík sleep"),
    Item::new(Pace, "body", "Pohyb|Exercise", "Tempo běhu|Running pace", &[num("Vzdálenost|Distance", "km", "5"), num("Čas|Time", "minut|minutes", "27,5")], Answer("Tempo|Pace", "")).tags("běh maraton run"),
    Item::new(Dice, "chance", "Losování|Drawing", "Hod kostkou|Roll dice", &[num("Počet kostek|Dice", "", "2"), num("Počet stran|Sides", "", "6")], Answer("", "")).when(Again("Hodit znovu|Roll again")).tags("kostka náhoda random d20"),
    Item::new(Coin, "chance", "Losování|Drawing", "Hod mincí|Flip coins", &[num("Počet hodů|Flips", "", "5")], Answer("", "")).when(Again("Hodit znovu|Flip again")).tags("mince hlava orel heads tails"),
    Item::new(Draw, "chance", "Losování|Drawing", "Vylosovat čísla bez opakování|Draw numbers without repeats", &[num("Od|From", "", "1"), num("Do|To", "", "49"), num("Kolik čísel|How many", "", "6")], Answer("", "")).when(Again("Losovat znovu|Draw again")).tags("los loterie sportka lottery random"),
    Item::new(Teams, "chance", "Losování|Drawing", "Rozdělit do týmů|Split into teams", &[num("Počet týmů|Teams", "", "2"), list("Jména|Names", "", "Eva;Jan;Adam;Petr")], Answer("", "")).when(Again("Rozlosovat znovu|Shuffle again")).tags("skupiny losování groups"),
];
