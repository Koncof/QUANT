//! What each of these calculations asks for.
use super::Action::{self, *};
use crate::form::{Item, Look::*, When::*, date, line, num, packed, pick, rows, text};

const KC: &str = "Kč|";
const NUMBERS: &str = "Čísla|Numbers";
const DAYS: &str = "Dny a data|Days and dates";
const HOURS: &str = "Hodiny|Hours";
const SCHOOL: &str = "Škola|School";
const INVEST: &str = "Investice|Investments";
const TRADE: &str = "Daně a obchod|Tax and trade";
const DAILY: &str = "Mzda a výdaje|Pay and expenses";
const WAYS: &str = "Zápis čísel|Writing numbers";

pub const ITEMS: &[Item<Action>] = &[
    Item::new(Big, "maths", NUMBERS, "Velmi velká čísla|Very large numbers", &[
        text("První číslo|First number", 2, "123456789012345678901234567890"), pick("Početní úkon|Operation", &[("+", "+"), ("-", "−"), ("*", "×"), ("/", "÷"), ("^", "mocnina|power")], "*"), text("Druhé číslo|Second number", 2, "987654321"),
    ], Text).with(packed).saves("").tags("přesně velká čísla mocnina big number"),
    Item::new(Round, "maths", NUMBERS, "Zaokrouhlit|Round", &[
        num("Číslo|Number", "", "1,005"), num("Desetinných míst|Decimal places", "0–12", "2"),
        pick("Jak|How", &[("near", "běžně|usual"), ("up", "nahoru|up"), ("down", "dolů|down"), ("even", "k sudé|half to even"), ("step", "na násobek|to a multiple")], "near"), num("Násobek, třeba 0,05|Multiple, like 0.05", "", "").maybe(),
    ], Answer("Zaokrouhleno|Rounded", "")).with(packed).tags("zaokrouhlování rounding"),
    Item::new(Figures, "maths", NUMBERS, "Platné číslice|Significant figures", &[num("Číslo|Number", "", "0,0045678"), num("Platných číslic|Significant figures", "1–15", "3")], Answer("", "")).with(packed).tags("zaokrouhlit přesnost significant"),
    Item::new(Science, "convertunits", WAYS, "Vědecký zápis čísla|Scientific notation", &[line("Číslo, nebo třeba 1,5e6|A number, or like 1.5e6", "299792458")], Answer("", "")).with(packed).tags("exponent e-notace scientific"),
    Item::new(Chance, "chance", "Pravděpodobnost|Probability", "Jaká je šance|What are the odds", &[num("Příznivých možností|Good outcomes", "", "1"), num("Všech možností|All outcomes", "", "6"), num("Počet pokusů|Tries", "", "4")], Answer("V jednom pokusu|In one try", "")).with(packed).tags("pravděpodobnost probability odds"),
    Item::new(Journey, "body", "Pohyb|Exercise", "Rychlost, dráha, čas|Speed, distance, time", &[num("Vzdálenost|Distance", "km", "120").maybe(), line("Čas, hodiny nebo h:mm|Time, hours or h:mm", "1:30").maybe(), num("Rychlost|Speed", "km/h", "").maybe()], Answer("Chybějící hodnota|The missing value", "")).with(packed).tags("rychlost cesta jízda speed distance time").note("Vyplň dvě hodnoty, třetí se dopočítá.|Fill in two values and the third one follows."),
    Item::new(Formats, "dates", DAYS, "Datum v různých zápisech|A date in different forms", &[date("Datum|Date", 0, "2026-12-26")], Answer("", "")).with(packed).tags("formát iso unix americké převod format"),
    Item::new(Relative, "dates", DAYS, "Za jak dlouho, před jak dlouhou dobou|How long until or since", &[date("Datum|Date", 100, "2027-12-24"), date("Počítáno ode dne|Counted from", 0, "2026-12-26")], Answer("", "")).with(packed).tags("zbývá uplynulo relativní relative"),
    Item::new(Weeks, "dates", DAYS, "Kolik týdnů má rok|Weeks in a year", &[num("Rok|Year", "", "2026")], Answer("Týdnů|Weeks", "")).with(packed).tags("53 týden iso přestupný weeks"),
    Item::new(Birth, "dates", DAYS, "Termín porodu|Pregnancy due date", &[date("První den poslední menstruace|First day of the last period", -30, "2026-01-01"), num("Délka cyklu|Cycle length", "dnů|days", "28")], Answer("Termín vychází na|The due date is", "")).with(packed).tags("těhotenství miminko porod due pregnancy").note("Orientačně. Přesný termín určí lékař podle ultrazvuku.|A guide only. A doctor sets the date by ultrasound."),
    Item::new(Hours, "dates", HOURS, "Výkaz práce s výdělkem|Time card with pay", &[
        rows("Směny|Shifts", &["Den|Day", "Příchod|Start", "Odchod|End", "#Pauza min|Break min"], "po;8:00;16:30;30\nút;22:00;6:00;30"), num("Hodinová sazba|Pay per hour", KC, "200").maybe(),
    ], Answer("Odpracováno celkem|Worked in total", "")).with(packed).tags("docházka směna hodiny výplata timesheet"),
    Item::new(Fat, "body", "Zdraví|Health", "Odhad tělesného tuku|Body fat estimate", &[
        pick("Pohlaví|Sex", &[("M", "muž|male"), ("F", "žena|female")], "M"), num("Výška|Height", "cm", "180"), num("Obvod krku|Neck", "cm", "38"), num("Obvod pasu|Waist", "cm", "85"), num("Obvod boků, jen ženy|Hips, women only", "cm", "").maybe(),
    ], Answer("Podíl tuku|Body fat", "")).with(packed).tags("tuk navy fat").note("Vzorec amerického námořnictva, chyba bývá 3 až 4 procenta.|The US Navy formula, usually 3 to 4 percent off."),
    Item::new(Grades, "maths", SCHOOL, "Průměr známek s váhami|Average of grades with weights", &[rows("Známky|Grades", &["Předmět|Subject", "#Známka|Grade", "#Váha|Weight"], "Test;1;5\nÚkol;3;1\nZkoušení;2;3")], Answer("Průměr|Average", "")).with(packed).tags("vysvědčení gpa bakaláři známka"),
    Item::new(Exam, "maths", SCHOOL, "Jakou známku potřebuju|What grade do I need", &[
        num("Teď mám|I have now", "", "2,4"), num("Chci|I want", "", "2"), num("Váha zkoušky|Weight of the exam", "%", "40"), pick("Hodnocení|Scale", &[("cz", "známky 1–5|grades 1–5, 1 is best"), ("pct", "procenta|percent")], "cz"),
    ], Answer("Ze zkoušky potřebuješ|You need from the exam", "")).with(packed).tags("zkouška závěrečná final grade"),
    Item::new(Screen, "sizes", "Rozměry|Sizes", "Poměr stran a megapixely|Aspect ratio and megapixels", &[num("Šířka|Width", "px", "1920"), num("Výška|Height", "px", "1080"), num("Úhlopříčka displeje|Screen diagonal", "palců|inches", "").maybe()], Answer("Poměr stran|Aspect ratio", "")).with(packed).tags("rozlišení ppi dpi hustota resolution"),
    Item::new(Print, "sizes", "Rozměry|Sizes", "Jak velký obrázek vytisknu|How large can I print", &[num("Šířka|Width", "px", "3508"), num("Výška|Height", "px", "2480"), num("Kvalita|Quality", "DPI", "300")], Answer("Velikost výtisku|Size of the print", "")).with(packed).tags("tisk dpi centimetry fotka print").note("Na fotky 300 DPI, na plakát stačí 150.|Photos need 300 DPI, 150 is enough for a poster."),
    Item::new(Inflation, "finance", INVEST, "Inflace|Inflation", &[num("Částka|Amount", KC, "10000"), num("Roční inflace|Yearly inflation", "%", "3"), num("Počet let|Years", "", "10")], Answer("Stejný nákup pak bude stát|The same purchase will cost", KC)).with(packed).tags("zdražení hodnota peněz inflation"),
    Item::new(Payback, "finance", INVEST, "Kdy se investice zaplatí|Payback period", &[num("Cena|Cost", KC, "120000"), num("Ušetří nebo vydělá za rok|Saves or earns per year", KC, "30000")], Answer("Zaplatí se za|Pays back in", "")).with(packed).tags("návratnost solár payback"),
    Item::new(Double, "finance", INVEST, "Za jak dlouho se peníze zdvojnásobí|How long until money doubles", &[num("Roční výnos|Yearly return", "%", "6")], Answer("Pravidlo 72|Rule of 72", "")).with(packed).tags("pravidlo 72 zdvojnásobení rule"),
    Item::new(Order, "finance", TRADE, "Kolik zboží objednat naráz|How much to order at once", &[num("Potřeba za rok|Needed per year", "ks|pcs", "1000"), num("Cena jedné objednávky|Cost of one order", KC, "200"), num("Skladování kusu na rok|Storing one item for a year", KC, "10")], Answer("Nejvýhodnější objednávka|The best order", "")).with(packed).tags("eoq sklad zásoby stock"),
    Item::new(Commission, "finance", DAILY, "Provize z prodeje|Sales commission", &[num("Prodej|Sales", KC, "50000"), num("Provize|Commission", "%", "5"), num("Pevná částka k tomu|Fixed part", KC, "").maybe()], Answer("Provize|Commission", KC)).with(packed).tags("provize obchodník commission"),
    Item::new(Conversion, "finance", "Reklama|Advertising", "Kolik návštěv nakoupí|Conversion rate", &[num("Návštěvy|Visits", "", "2000"), num("Objednávky|Orders", "", "50")], Answer("Nakoupí|They buy", "")).with(packed).tags("konverze konverzní poměr conversion"),
    Item::new(Subscription, "finance", TRADE, "Předplatné: tržby a zákazníci|Subscriptions: revenue and customers", &[
        num("Platících zákazníků|Paying customers", "", "200"), num("Platí za měsíc|Pays per month", KC, "300"), num("Odejde za měsíc|Leave per month", "%", "4"), num("Získání zákazníka stojí|Cost to win a customer", KC, "1500").maybe(),
    ], Answer("Tržby za měsíc|Revenue per month", KC)).with(packed).tags("mrr arr ltv cac churn saas"),
    Item::new(Currency, "convertunits", WAYS, "Zápis peněžní částky|Writing an amount of money", &[num("Částka|Amount", "", "1234567,5"), pick("Měna|Currency", &[("CZK", "Kč"), ("EUR", "€"), ("USD", "$"), ("GBP", "£"), ("PLN", "zł")], "CZK")], Answer("Česky|Czech", "")).with(packed).tags("měna formát eur usd currency"),
    Item::new(Names, "chance", "Losování|Drawing", "Vymyslet jména|Make up names", &[
        pick("Jazyk|Language", &[("cs", "česká|Czech"), ("en", "anglická|English")], "cs"), pick("Pro|For", &[("any", "všechny|everyone"), ("f", "ženy|women"), ("m", "muže|men")], "any"), num("Kolik|How many", "", "6"),
    ], Text).with(packed).when(Again("Vymyslet další|Make more")).saves("").tags("generátor jmen náhodná jména names"),
];
