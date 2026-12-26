//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::calculate::common::*;
use std::sync::atomic::AtomicBool;
mod panel;
pub use panel::Panel;
mod charts;
mod formats;
mod xpath;
mod statistics;
pub(crate) mod tables;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    Pivot,
    Join,
    Diff,
    Split,
    Sample,
    Freq,
    Regression,
    Percentile,
    Quartiles,
    Normal,
    Weighted,
    XmlJson,
    JsonXml,
    Toml,
    Ini,
    Env,
    Ndjson,
    Json5,
    Html,
    Xpath,
    Geo,
    Bars,
    Line,
    Pie,
    Scatter,
    Histogram,
}

pub type Plan = Input<Action>;
mod items;
pub use items::ITEMS;
pub const ENGINE: crate::form::Engine<Action> = crate::form::Engine { items: ITEMS, run, draw: preview::draw, save: Some(save_visible) };

pub fn apply(plan: &Plan, en: bool) -> Result<String, String> {
    run(plan, en, &AtomicBool::new(false))
}

fn run(plan: &Plan, en: bool, cancel: &AtomicBool) -> Result<String, String> {
    use Action::*;
    let text = plan.text.trim();
    if text.is_empty() || text.len() > 65536 || text.contains('\0') {
        return Err(tr(
            en,
            "Zadej 1 až 65 536 bajtů bez nulového znaku.",
            "Enter 1 to 65,536 bytes without NUL.",
        )
        .into());
    }
    let result = match plan.action {
        Pivot | Join | Diff | Split | Sample | Freq => tables::solve(plan.action, text, en, cancel),
        Regression | Percentile | Quartiles | Normal | Weighted => statistics::solve(plan.action, text, en, cancel),
        XmlJson | JsonXml | Toml | Ini | Env | Ndjson | Json5 | Html | Xpath | Geo => {
            formats::solve(plan.action, text, en, cancel)
        }
        Bars | Line | Pie | Scatter | Histogram => charts::solve(plan.action, text, en, cancel),
    };
    result.filter(|s| !s.is_empty() && s.len() <= 2_000_000).ok_or_else(|| {
        tr(
            en,
            "Z těchto hodnot nejde nic vytvořit. Zkontroluj, jestli dávají smysl.",
            "These values give no result. Check that they make sense.",
        )
        .into()
    })
}
pub(crate) mod preview;
fn save_visible(
    plan: &Plan,
    en: bool,
    cancel: &AtomicBool,
    path: &std::path::Path,
    visible: &str,
) -> Result<String, String> {
    if plan.action == Action::Sample {
        return publish(path, "sample.csv", visible.as_bytes(), cancel);
    }
    save(plan, en, cancel, path)
}
fn save(plan: &Plan, en: bool, cancel: &AtomicBool, path: &std::path::Path) -> Result<String, String> {
    let out = run(plan, en, cancel)?;
    if preview::chart(plan.action) {
        return preview::publish_pair(preview::svg(plan, en).ok_or("SVG")?, path, "chart", cancel);
    }
    if plan.action == Action::Split {
        let mut files = vec![];
        for (i, part) in out.split("\n---\n").enumerate() {
            files.push(publish(path, &format!("part-{}.csv", i + 1), part.as_bytes(), cancel)?);
        }
        return Ok(files.join("\n"));
    }
    use Action::*;
    let name = match plan.action {
        Pivot | Join | Diff | Freq | Sample | Html => "data.csv",
        Geo => "data.geojson",
        XmlJson | Json5 => "data.json",
        JsonXml => "data.xml",
        Toml if plan.text.trim_start().starts_with('{') => "data.toml",
        Toml => "data.json",
        Ini => "data.env",
        Env => "data.ini",
        Ndjson if plan.text.trim_start().starts_with('[') => "data.ndjson",
        Ndjson => "data.json",
        _ => "data.txt",
    };
    publish(path, name, out.as_bytes(), cancel)
}
