//! What each data tool asks for.
use super::Action::{self, *};
use crate::form::{Field, Item, Look::*, When::*, line, list, num, one, pick, rows, text};

const TABLES: &str = "Tabulky CSV|CSV tables";
const STATS: &str = "Statistika|Statistics";
const FORMATS: &str = "Převody|Conversions";
const WEB: &str = "Web a mapy|Web and maps";
const CHARTS: &str = "Grafy|Charts";
const PAIR: &[&str] = &["Název|Name", "#Hodnota|Value"];
const DATA: &str = "Tabulka CSV s hlavičkou|CSV table with a header";
const VALUES: Field = list("Hodnoty|Values", "", "1;1;2;3;3;4");

/// The chart engine reads a table with a header.
fn chart(v: &[crate::form::Value]) -> String {
    format!("x;y\n{}", crate::form::filled(&v[0]).join("\n"))
}

pub const ITEMS: &[Item<Action>] = &[
    Item::new(Pivot, "tables", TABLES, "Souhrn tabulky, pivot|Pivot table", &[
        pick("Spočítat|Work out", &[("sum", "součet|sum"), ("count", "počet|count"), ("avg", "průměr|average"), ("min", "nejmenší|smallest"), ("max", "největší|largest")], "sum"),
        text(DATA, 7, "typ;rok;cena\nA;2025;10\nA;2025;30"),
    ], Table).lines().tags("kontingenční excel součet skupiny").note("První sloupec budou řádky, druhý sloupce a třetí hodnoty.|The first column makes rows, the second columns and the third values."),
    Item::new(Join, "tables", TABLES, "Spojit dvě tabulky|Join two tables", &[
        pick("Ponechat řádky|Keep rows", &[("inner", "jen společné|only matching"), ("left", "všechny z první|all from the first"), ("right", "všechny z druhé|all from the second"), ("full", "všechny|all")], "full"),
        line("Společný sloupec|Shared column", "id"), text("První tabulka|First table", 5, "id;a\n1;X\n2;Y"), text("Druhá tabulka|Second table", 5, "id;b\n1;Z\n3;W"),
    ], Table).with(|v| format!("{};{}\n{}\n---\n{}", one(&v[0]), one(&v[1]), one(&v[2]).trim_end(), one(&v[3]))).tags("join svyhledat vlookup merge csv"),
    Item::new(Diff, "tables", TABLES, "Porovnat dvě tabulky|Compare two tables", &[
        line("Sloupec, který řádek určuje|Column that identifies a row", "id"), text("Původní tabulka|Old table", 5, "id;a\n1;X"), text("Nová tabulka|New table", 5, "id;a\n1;Y"),
    ], Table).with(|v| format!("{}\n{}\n---\n{}", one(&v[0]), one(&v[1]).trim_end(), one(&v[2]))).tags("rozdíly změny diff csv"),
    Item::new(Freq, "tables", TABLES, "Kolikrát se co opakuje|Count values", &[line("Sloupec|Column", "typ"), text(DATA, 6, "typ;n\nA;1\nA;2")], Table).lines().tags("četnost frequency csv"),
    Item::new(Sample, "tables", TABLES, "Náhodný výběr řádků|Random rows", &[num("Kolik řádků|Rows", "", "1"), text(DATA, 6, "id;name\n1;Eva")], Table).lines().when(Again("Vybrat znovu|Pick again")).tags("vzorek sample csv los"),
    Item::new(Split, "tables", TABLES, "Rozdělit na více souborů|Split into more files", &[num("Řádků v souboru|Rows per file", "", "1"), text(DATA, 6, "id;name\n1;Jan\n2;Eva")], Text).lines().tags("split csv části"),
    Item::new(Regression, "statistics", STATS, "Lineární regrese|Linear regression", &[rows("Body|Points", &["#x", "#y"], "1;3\n2;5\n3;7")], Answer("Přímka|Line", "")).lines().tags("trend přímka"),
    Item::new(Percentile, "statistics", STATS, "Percentil|Percentile", &[num("Percentil|Percentile", "%", "25"), list("Hodnoty|Values", "", "0;10;20;30;40")], Answer("", "")).tags("kvantil"),
    Item::new(Quartiles, "statistics", STATS, "Kvartily|Quartiles", &[list("Hodnoty|Values", "", "1;2;3;4;5")], Answer("Dolní / medián / horní|Lower / median / upper", "")).tags("medián kvantil"),
    Item::new(Weighted, "statistics", STATS, "Vážený průměr|Weighted average", &[rows("Hodnoty a váhy|Values and weights", &["#Hodnota|Value", "#Váha|Weight"], "2;1\n8;2")], Answer("Průměr|Average", "")).lines().tags("známky váha grade mean"),
    Item::new(Normal, "statistics", STATS, "Normální rozdělení|Normal distribution", &[num("Hodnota x|Value x", "", "0"), num("Střed|Mean", "", "0"), num("Směrodatná odchylka|Standard deviation", "", "1")], Answer("", "")).tags("gauss pravděpodobnost"),
    Item::new(XmlJson, "formats", FORMATS, "XML na JSON|XML to JSON", &[text("XML", 7, "<r><v>42</v></r>")], Text).tags("převod convert"),
    Item::new(JsonXml, "formats", FORMATS, "JSON na XML|JSON to XML", &[text("JSON", 7, "{\"r\":{\"v\":\"A&B\"}}")], Text).tags("převod convert"),
    Item::new(Toml, "formats", FORMATS, "TOML na JSON a zpět|TOML to JSON and back", &[text("TOML, nebo JSON|TOML or JSON", 7, "name = \"Eva\"")], Text).tags("převod convert"),
    Item::new(Json5, "formats", FORMATS, "JSON5 na JSON|JSON5 to JSON", &[text("JSON5", 7, "{name:'Jan',}")], Text).tags("převod komentáře convert"),
    Item::new(Ndjson, "formats", FORMATS, "Řádky JSON na pole a zpět|JSON lines to an array and back", &[text("NDJSON, nebo pole JSON|NDJSON or a JSON array", 7, "{\"a\":1}\n{\"a\":2}")], Text).tags("ndjson jsonl"),
    Item::new(Ini, "formats", FORMATS, "INI na .env|INI to .env", &[text("INI", 7, "[app]\nport=80")], Text).tags("nastavení config env"),
    Item::new(Env, "formats", FORMATS, ".env na INI|.env to INI", &[text(".env", 7, "PORT=80")], Text).tags("nastavení config env"),
    Item::new(Html, "formats", WEB, "Tabulka z HTML do CSV|HTML table to CSV", &[text("HTML", 7, "<table><tr><td>A</td><td>B</td></tr></table>")], Table).tags("table web scraping"),
    Item::new(Xpath, "formats", WEB, "Najít v XML podle cesty|Find in XML by path", &[line("Cesta XPath|XPath", "//name"), text("XML", 7, "<r><name>Jan</name></r>")], Text).lines().tags("xpath hledat dotaz").note("Umí celý XPath 1.0, třeba //zbozi[@cena > 100]/@id nebo sum(//@cena). Prvky z výchozího jmenného prostoru mají předponu d.|Knows the whole XPath 1.0, for example //item[@price > 100]/@id or sum(//@price). Elements of the default namespace have the prefix d."),
    Item::new(Geo, "formats", WEB, "Trasa GPX nebo KML na GeoJSON|GPX or KML to GeoJSON", &[text("GPX, nebo KML|GPX or KML", 7, "<gpx><wpt lat=\"50\" lon=\"14\"/></gpx>")], Text).tags("mapa gps trasa track"),
    Item::new(Bars, "charts", CHARTS, "Sloupcový graf|Bar chart", &[rows("Údaje|Data", PAIR, "Brno;8\nPraha;12")], Picture).with(chart).tags("graf sloupce bar"),
    Item::new(Line, "charts", CHARTS, "Spojnicový graf|Line chart", &[rows("Údaje|Data", PAIR, "2025;10\n2026;14")], Picture).with(chart).tags("graf čára line trend"),
    Item::new(Pie, "charts", CHARTS, "Koláčový graf|Pie chart", &[rows("Údaje|Data", PAIR, "A;2\nB;6")], Picture).with(chart).tags("graf podíl výseč pie"),
    Item::new(Scatter, "charts", CHARTS, "Bodový graf|Scatter chart", &[rows("Body|Points", &["#x", "#y"], "1;3\n2;6")], Picture).with(chart).tags("graf body scatter"),
    Item::new(Histogram, "charts", CHARTS, "Histogram|Histogram", &[VALUES], Picture).tags("graf rozložení četnost"),
];
