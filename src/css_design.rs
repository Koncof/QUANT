//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::calculate::common::*;
use std::sync::atomic::AtomicBool;
mod panel;
pub use panel::Panel;
mod colors;
mod style;
mod svg;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    Color,
    Mix,
    Palette,
    Dark,
    Blind,
    Shadow,
    Radius,
    Glass,
    Neo,
    Button,
    Clip,
    Wave,
    Blob,
    Curve,
    Clamp,
    Fluid,
    Scale,
    Spacing,
    Rem,
    Grid,
    Pattern,
    Inspect,
    MinSvg,
    React,
}

pub type Plan = Input<Action>;
mod items;
pub use items::ITEMS;
pub const ENGINE: crate::form::Engine<Action> = crate::form::Engine { items: ITEMS, run, draw: preview::draw, save: Some(save) };

pub fn apply(plan: &Plan, en: bool) -> Result<String, String> {
    run(plan, en, &AtomicBool::new(false))
}

fn save(plan: &Plan, _: bool, cancel: &AtomicBool, dir: &std::path::Path, shown: &str) -> Result<String, String> {
    use Action::*;
    let name = match plan.action {
        Wave | Blob | MinSvg => "picture.svg",
        React => "Picture.jsx",
        Inspect | Palette | Color | Mix | Dark | Blind => "colours.txt",
        _ => "style.css",
    };
    publish(dir, name, shown.as_bytes(), cancel)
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
        Color | Mix | Palette | Dark | Blind => colors::solve(plan.action, text, en, cancel),
        Shadow | Radius | Glass | Neo | Button | Clip | Wave | Blob | Curve | Clamp | Fluid | Scale
        | Spacing | Rem | Grid | Pattern => style::solve(plan.action, text, en, cancel),
        Inspect | MinSvg | React => svg::solve(plan.action, text, en, cancel),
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
mod preview;
