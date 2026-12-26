//! Tables and JSON: converting between formats and changing the data.
//! The rules for quotes in CSV follow Open Jellykit (MIT), see THIRD_PARTY.md.
use json::Value;
use rand::{Rng, SeedableRng};
use std::{collections::HashSet, sync::Arc};
use table::Table;

pub mod json;
mod panel;
pub mod table;
mod write;
pub use panel::{Panel, actions};

/// Larger files need more memory than most computers have free.
pub const LIMIT: usize = 50_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    Convert,
    Sort,
    Filter,
    Columns,
    Split,
    Merge,
    Unique,
    Clean,
    Transpose,
    Profile,
    Check,
    Keys,
    Flatten,
    Unflatten,
    Find,
    Compare,
    Escape,
    Unescape,
    Sample,
}
impl Action {
    /// Works with rows and columns.
    pub fn table(self) -> bool {
        use Action::*;
        matches!(self, Sort | Filter | Columns | Split | Merge | Unique | Clean | Transpose | Profile)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Source {
    #[default]
    Auto,
    Csv,
    Json,
    Yaml,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Target {
    #[default]
    Json,
    Csv,
    Yaml,
    Sql,
    Markdown,
    Html,
    TypeScript,
    Schema,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Dialect {
    #[default]
    Standard,
    MySql,
    SqlServer,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub action: Action,
    pub text: Arc<str>,
    pub other: Arc<str>,
    pub source: Source,
    pub target: Target,
    pub dialect: Dialect,
    /// `None` finds the separator on its own.
    pub separator: Option<char>,
    pub header: bool,
    pub types: bool,
    pub columns: String,
    /// Searched text, path, separator inside a cell or the name of a table.
    pub query: String,
    pub down: bool,
    pub count: usize,
    pub seed: u64,
}
impl Default for Plan {
    fn default() -> Self {
        Self {
            action: Action::default(),
            text: "".into(),
            other: "".into(),
            source: Source::default(),
            target: Target::default(),
            dialect: Dialect::default(),
            separator: None,
            header: true,
            types: true,
            columns: String::new(),
            query: String::new(),
            down: false,
            count: 20,
            seed: 1,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Out {
    pub text: String,
    /// The same data for drawing as a table.
    pub table: Option<Table>,
    pub note: String,
    pub extension: &'static str,
}

enum Data {
    Tree(Value),
    Table(Table, char),
}

/// Excel saves CSV in the Windows encoding of the country.
pub fn decode(data: &[u8]) -> Option<String> {
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(data) {
        return Some(encoding.decode(data).0.into_owned());
    }
    if data.contains(&0) {
        return None;
    }
    Some(match std::str::from_utf8(data) {
        Ok(text) => text.into(),
        Err(_) => encoding_rs::WINDOWS_1250.decode(data).0.into_owned(),
    })
}

fn guess(text: &str) -> Source {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if text.starts_with(['{', '[']) {
        return Source::Json;
    }
    let first = text.lines().next().unwrap_or_default();
    let yaml = first.starts_with("---") || first.starts_with("- ") || first.ends_with(':') || first.contains(": ");
    if yaml && !table::separator(first).is_some_and(|s| s != ',') { Source::Yaml } else { Source::Csv }
}

fn load(text: &str, plan: &Plan, en: bool) -> Result<Data, String> {
    let source = if plan.source == Source::Auto { guess(text) } else { plan.source };
    Ok(match source {
        Source::Json => Data::Tree(json::parse(text).map_err(|e| e.text(en))?.0),
        Source::Yaml => Data::Tree(write::from_yaml(text).map_err(|e| format!("YAML: {e}"))?),
        _ => {
            let separator = plan.separator.or_else(|| table::separator(text)).unwrap_or(',');
            let (rows, open) = table::read(text, separator);
            if let Some(line) = open {
                return Err(if en {
                    format!("The quote on line {line} never closes.")
                } else {
                    format!("Uvozovka na řádku {line} není ukončená.")
                });
            }
            if !table::fits(rows.len(), rows.iter().map(Vec::len).max().unwrap_or(0)) {
                return Err(large(en));
            }
            Data::Table(Table::new(rows, plan.header), separator)
        }
    })
}

pub(crate) fn markdown_table(table: &Table) -> String {
    write::markdown(table)
}
fn large(en: bool) -> String {
    let (cs, text) = ("Tabulka by měla moc buněk. Jeden řádek je mnohem delší než ostatní.", "The table would have too many cells. One row is much longer than the others.");
    if en { text } else { cs }.into()
}

/// The result, or a message for the user.
pub fn apply(plan: &Plan, en: bool) -> Result<Out, String> {
    let t = |cs: &str, text: &str| if en { text.to_string() } else { cs.to_string() };
    if plan.text.len().max(plan.other.len()) > LIMIT {
        return Err(t("Data jsou moc velká. Vejde se 50 MB.", "The data is too large. The limit is 50 MB."));
    }
    if plan.action == Action::Sample {
        let table = sample(plan.count.clamp(1, 100_000), plan.seed, en);
        return Ok(Out { text: table.csv(',', true), table: Some(table), extension: "csv", ..Default::default() });
    }
    if plan.text.trim().is_empty() {
        return Ok(Out::default());
    }
    let tree = |text: String| Out { text, extension: "json", ..Default::default() };
    let parse = |text: &str| -> Result<Value, String> {
        match load(text, plan, en)? {
            Data::Tree(v) => Ok(v),
            Data::Table(table, _) => Ok(table.json(plan.types)),
        }
    };
    match plan.action {
        Action::Check => {
            let source = if plan.source == Source::Auto { guess(&plan.text) } else { plan.source };
            if source == Source::Json {
                let (_, twice) = json::parse(&plan.text).map_err(|e| e.text(en))?;
                let mut note = t("JSON je v pořádku.", "The JSON is valid.");
                if !twice.is_empty() {
                    note += &format!(" {} {}", t("Opakované klíče:", "Repeated keys:"), twice.join(", "));
                }
                return Ok(Out { text: note, extension: "txt", ..Default::default() });
            }
            if source == Source::Yaml {
                write::from_yaml(&plan.text).map_err(|e| format!("YAML: {e}"))?;
                return Ok(Out { text: t("YAML je v pořádku.", "The YAML is valid."), extension: "txt", ..Default::default() });
            }
            return check(plan, en);
        }
        Action::Keys => return Ok(tree(parse(&plan.text)?.sorted().write(true))),
        Action::Flatten => return Ok(tree(json::flatten(&parse(&plan.text)?).write(true))),
        Action::Unflatten => {
            let value = json::unflatten(&parse(&plan.text)?);
            return value.map(|v| tree(v.write(true))).map_err(|k| format!("{} {k}", t("Tenhle klíč nejde složit s ostatními:", "This key doesn't fit with the others:")));
        }
        Action::Find => {
            let value = parse(&plan.text)?;
            let steps = json::path(&plan.query).ok_or_else(|| t("Cestu napiš třeba jako $.polozky[0].cena", "Enter a path like $.items[0].price"))?;
            let found: Vec<Value> = json::find(&value, &steps).into_iter().cloned().collect();
            let note = format!("{} {}", t("Nalezeno:", "Found:"), found.len());
            return Ok(Out { note, ..tree(Value::List(found).write(true)) });
        }
        Action::Compare => {
            if plan.other.trim().is_empty() {
                return Ok(Out::default());
            }
            let changes = json::differences(&parse(&plan.text)?, &parse(&plan.other)?);
            let text = if changes.is_empty() { t("Data jsou stejná.", "The data is the same.") } else { changes.join("\n") };
            return Ok(Out { text, note: format!("{} {}", t("Rozdílů:", "Differences:"), changes.len()), extension: "txt", ..Default::default() });
        }
        Action::Escape => return Ok(Out { text: json::quote(&plan.text), extension: "txt", ..Default::default() }),
        Action::Unescape => {
            let text = plan.text.trim();
            let text = if text.starts_with('"') { text.into() } else { format!("\"{text}\"") };
            return match json::parse(&text).map_err(|e| e.text(en))?.0 {
                Value::Text(text) => Ok(Out { text, extension: "txt", ..Default::default() }),
                v => Ok(tree(v.write(true))),
            };
        }
        _ => {}
    }
    let data = load(&plan.text, plan, en)?;
    if plan.action == Action::Convert {
        return convert(data, plan, en);
    }
    let (table, separator) = match data {
        Data::Table(table, separator) => (table, separator),
        Data::Tree(v) => (Table::from_json(&v).ok_or_else(|| large(en))?, plan.separator.unwrap_or(',')),
    };
    let before = table.rows.len();
    let table = change(table, plan, en)?;
    let after = table.rows.len();
    let mut note = format!("{} {after}", t("Řádků:", "Rows:"));
    if before != after && !matches!(plan.action, Action::Profile | Action::Transpose) {
        note += &format!(" {} {before}", t("z", "of"));
    }
    let header = plan.header || plan.action == Action::Profile;
    Ok(Out { text: table.csv(separator, header), table: Some(table), note, extension: "csv" })
}

fn convert(data: Data, plan: &Plan, en: bool) -> Result<Out, String> {
    let value = |data: Data| match data {
        Data::Tree(v) => v,
        Data::Table(table, _) => table.json(plan.types),
    };
    let table = |data: Data| match data {
        Data::Tree(v) => Table::from_json(&v).ok_or_else(|| large(en)),
        Data::Table(table, _) => Ok(table),
    };
    let (text, extension) = match plan.target {
        Target::Json => (value(data).write(true), "json"),
        Target::Yaml => (write::yaml(&value(data)), "yaml"),
        Target::TypeScript => (write::typescript(&value(data)), "ts"),
        Target::Schema => (write::schema(&value(data)).write(true), "json"),
        Target::Csv => {
            let table = table(data)?;
            let text = table.csv(plan.separator.unwrap_or(','), true);
            return Ok(Out { text, note: String::new(), extension: "csv", table: Some(table) });
        }
        Target::Sql => {
            let name = plan.query.trim();
            let name = if !name.is_empty() { name } else if en { "data" } else { "tabulka" };
            (write::sql(&table(data)?, name, plan.dialect), "sql")
        }
        Target::Markdown => (write::markdown(&table(data)?), "md"),
        Target::Html => (write::html(&table(data)?), "html"),
    };
    Ok(Out { text, extension, ..Default::default() })
}

fn change(mut table: Table, plan: &Plan, en: bool) -> Result<Table, String> {
    let t = |cs: &str, text: &str| if en { text.to_string() } else { cs.to_string() };
    let unknown = |name: String| format!("{} {name}", t("Tabulka nemá sloupec", "The table has no column"));
    let columns = table.columns(&plan.columns).map_err(unknown)?;
    // Without a choice an action takes every column.
    let all = || if columns.is_empty() { (0..table.head.len()).collect() } else { columns.clone() };
    match plan.action {
        Action::Sort => {
            let by = if columns.is_empty() { vec![0] } else { columns };
            let rows = std::mem::take(&mut table.rows);
            let mut rows: Vec<_> = rows.into_iter().map(|r| (by.iter().map(|i| table::key(&r[*i])).collect::<Vec<_>>(), r)).collect();
            rows.sort_by(|(a, _), (b, _)| {
                let mut orders = a.iter().zip(b).map(|(a, b)| table::compare(a, b, plan.down));
                orders.find(|o| o.is_ne()).unwrap_or(std::cmp::Ordering::Equal)
            });
            table.rows = rows.into_iter().map(|(_, r)| r).collect();
        }
        Action::Filter => {
            let (within, query) = (all(), plan.query.trim());
            let sign = ["<=", ">=", "!=", "=", "<", ">"].into_iter().find(|s| query.starts_with(s));
            let want = sign.map_or(query, |s| query[s.len()..].trim()).to_lowercase();
            table.rows.retain(|row| {
                within.iter().any(|i| {
                    let cell = row[*i].trim().to_lowercase();
                    let order = table::order(&cell, &want);
                    let same = order.map_or(cell == want, |o| o.is_eq());
                    match sign {
                        None => cell.contains(&want),
                        Some("=") => same,
                        Some("!=") => !same,
                        Some("<") => order.is_some_and(|o| o.is_lt()),
                        Some(">") => order.is_some_and(|o| o.is_gt()),
                        Some("<=") => order.is_some_and(|o| o.is_le()),
                        _ => order.is_some_and(|o| o.is_ge()),
                    }
                })
            });
        }
        Action::Columns => return Ok(table.pick(&all())),
        Action::Split => {
            let Some(&at) = columns.first() else {
                return Err(t("Napiš, který sloupec rozdělit.", "Enter the column to split."));
            };
            let by = if plan.query.is_empty() { " " } else { &plan.query };
            let parts: Vec<Vec<String>> = table.rows.iter().map(|r| r[at].split(by).map(|s| s.trim().into()).collect()).collect();
            let wide = parts.iter().map(Vec::len).max().unwrap_or(1);
            if !table::fits(table.rows.len(), table.head.len() + wide) {
                return Err(large(en));
            }
            let name = table.head[at].clone();
            table.head.splice(at..=at, (1..=wide).map(|n| format!("{name}_{n}")));
            for (row, mut part) in table.rows.iter_mut().zip(parts) {
                part.resize(wide, String::new());
                row.splice(at..=at, part);
            }
        }
        Action::Merge => {
            if columns.len() < 2 {
                return Err(t("Napiš aspoň dva sloupce, třeba 1, 2.", "Enter at least two columns, for example 1, 2."));
            }
            let glue = if plan.query.is_empty() { " " } else { &plan.query };
            let join = |r: &Vec<String>, glue: &str| {
                let parts = columns.iter().map(|i| r[*i].as_str()).filter(|s| !s.is_empty());
                let text = parts.collect::<Vec<_>>().join(glue);
                let mut out = Vec::new();
                for (i, cell) in r.iter().enumerate() {
                    if i == columns[0] {
                        out.push(text.clone());
                    } else if !columns.contains(&i) {
                        out.push(cell.clone());
                    }
                }
                out
            };
            return Ok(Table { head: join(&table.head, "_"), rows: table.rows.iter().map(|r| join(r, glue)).collect() });
        }
        Action::Unique => {
            let by = all();
            let mut seen = HashSet::new();
            table.rows.retain(|r| seen.insert(by.iter().map(|i| r[*i].clone()).collect::<Vec<_>>()));
        }
        Action::Clean => {
            for cell in table.rows.iter_mut().flatten() {
                *cell = cell.split_whitespace().collect::<Vec<_>>().join(" ");
            }
            table.rows.retain(|r| r.iter().any(|c| !c.is_empty()));
        }
        Action::Transpose => {
            let head = std::mem::take(&mut table.head);
            let mut rows: Vec<Vec<String>> = head.into_iter().map(|h| if plan.header { vec![h] } else { vec![] }).collect();
            for row in table.rows {
                for (to, cell) in rows.iter_mut().zip(row) {
                    to.push(cell);
                }
            }
            return Ok(Table::new(rows, plan.header));
        }
        Action::Profile => return Ok(profile(&table, en)),
        _ => {}
    }
    Ok(table)
}

/// One row for each column: what is in it and how much is missing.
fn profile(table: &Table, en: bool) -> Table {
    let head = if en {
        ["Column", "Filled", "Empty", "Different", "Kind", "Lowest", "Highest", "Sum", "Mean", "Median", "Deviation"]
    } else {
        ["Sloupec", "Vyplněno", "Prázdné", "Různé", "Druh", "Nejmenší", "Největší", "Součet", "Průměr", "Medián", "Odchylka"]
    };
    let show = |n: f64| {
        let text = format!("{n:.4}");
        let text = text.trim_end_matches('0').trim_end_matches('.');
        let text = if text == "-0" { "0" } else { text };
        if en { text.to_string() } else { text.replace('.', ",") }
    };
    let rows = (0..table.head.len()).map(|i| {
        let cells: Vec<&str> = table.rows.iter().map(|r| r[i].trim()).filter(|c| !c.is_empty()).collect();
        let mut numbers: Vec<f64> = cells.iter().filter_map(|c| table::number(c)).collect();
        numbers.sort_by(f64::total_cmp);
        let numeric = !cells.is_empty() && numbers.len() == cells.len();
        let kind = match (cells.is_empty(), numeric, en) {
            (true, ..) => "–",
            (_, true, true) => "number",
            (_, true, false) => "číslo",
            _ => "text",
        };
        let mut row = vec![
            table.head[i].clone(),
            cells.len().to_string(),
            (table.rows.len() - cells.len()).to_string(),
            cells.iter().collect::<HashSet<_>>().len().to_string(),
            kind.into(),
        ];
        if numeric {
            let n = numbers.len() as f64;
            let sum: f64 = numbers.iter().sum();
            let mean = sum / n;
            let middle = (numbers[(numbers.len() - 1) / 2] + numbers[numbers.len() / 2]) / 2.;
            // Of a sample, as STDEV in Excel.
            let spread = (numbers.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.).max(1.)).sqrt();
            row.extend([numbers[0], numbers[numbers.len() - 1], sum, mean, middle, spread].map(show));
        } else {
            let keys: Vec<_> = cells.iter().map(|c| (table::key(c), *c)).collect();
            let order = |a: &&(table::Key, &str), b: &&(table::Key, &str)| table::compare(&a.0, &b.0, false);
            row.extend([keys.iter().min_by(order), keys.iter().max_by(order)].map(|c| c.map_or("", |c| c.1).to_string()));
            row.extend(std::iter::repeat_n(String::new(), 4));
        }
        row
    });
    Table { head: head.map(String::from).to_vec(), rows: rows.collect() }
}

/// Finds rows with a different number of cells than the first one.
fn check(plan: &Plan, en: bool) -> Result<Out, String> {
    let separator = plan.separator.or_else(|| table::separator(&plan.text)).unwrap_or(',');
    let (rows, open) = table::read(&plan.text, separator);
    let wide = rows.first().map_or(0, Vec::len);
    let mut text = Vec::new();
    if let Some(line) = open {
        text.push(if en { format!("The quote on line {line} never closes.") } else { format!("Uvozovka na řádku {line} není ukončená.") });
    }
    for (i, row) in rows.iter().enumerate().filter(|(_, r)| r.len() != wide).take(200) {
        text.push(if en {
            format!("Row {}: {} cells instead of {wide}.", i + 1, row.len())
        } else {
            format!("Řádek tabulky {}: buněk {} místo {wide}.", i + 1, row.len())
        });
    }
    if text.is_empty() {
        let name = match separator {
            '\t' => "Tab".into(),
            c => format!("„{c}“"),
        };
        text.push(if en {
            format!("The table is fine. Rows: {}, columns: {wide}, separator: {}.", rows.len(), name.replace(['„', '“'], "\""))
        } else {
            format!("Tabulka je v pořádku. Řádků: {}, sloupců: {wide}, oddělovač: {name}.", rows.len())
        });
    }
    Ok(Out { text: text.join("\n"), extension: "txt", ..Default::default() })
}

/// Made-up people for trying things out. Addresses use a domain that can't exist.
fn sample(count: usize, seed: u64, en: bool) -> Table {
    let mut r = rand::rngs::StdRng::seed_from_u64(seed);
    let (first, last, city): ([&str; 10], [&str; 10], [&str; 8]) = if en {
        (
            ["Anna", "Ben", "Clara", "David", "Emma", "Frank", "Grace", "Henry", "Ivy", "Jack"],
            ["Adams", "Baker", "Clark", "Davis", "Evans", "Fisher", "Green", "Hill", "Irwin", "Jones"],
            ["London", "Dublin", "Boston", "Sydney", "Toronto", "Leeds", "Austin", "Perth"],
        )
    } else {
        (
            ["Anna", "Petr", "Eliška", "Jakub", "Tereza", "Ondřej", "Lucie", "Matěj", "Klára", "Tomáš"],
            ["Beran", "Čech", "Dušek", "Fiala", "Havel", "Janda", "Kříž", "Malý", "Říha", "Zeman"],
            ["Praha", "Brno", "Ostrava", "Plzeň", "Olomouc", "Liberec", "Zlín", "Jihlava"],
        )
    };
    let head = if en { ["id", "name", "email", "city", "age", "amount", "date", "active"] } else { ["id", "jmeno", "email", "mesto", "vek", "castka", "datum", "aktivni"] };
    let plain = |s: &str| crate::text_edit::accents(s).to_lowercase();
    let rows = (1..=count).map(|id| {
        let (a, b) = (first[r.gen_range(0..10)], last[r.gen_range(0..10)]);
        vec![
            id.to_string(),
            format!("{a} {b}"),
            format!("{}.{}{id}@example.com", plain(a), plain(b)),
            city[r.gen_range(0..8)].into(),
            r.gen_range(18..80).to_string(),
            format!("{}.{:02}", r.gen_range(10..9000), r.gen_range(0..100)),
            format!("{}-{:02}-{:02}", r.gen_range(2020..2027), r.gen_range(1..13), r.gen_range(1..29)),
            r.gen_bool(0.7).to_string(),
        ]
    });
    Table { rows: rows.collect(), head: head.map(String::from).to_vec() }
}

#[cfg(test)]
mod tests;
