//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::calculate::common::*;
use std::sync::atomic::AtomicBool;
mod panel;
pub use panel::Panel;
mod social;
#[cfg(test)]
mod tests;
mod writing;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    Length,
    Thread,
    Caption,
    Tags,
    Chapters,
    Search,
    Share,
    Schema,
    Headline,
    Subject,
    Density,
    Emoji,
    Typing,
    Cloud,
    Ascii,
    Translit,
    Emails,
}

pub type Plan = Input<Action>;
mod items;
pub use items::ITEMS;
pub const ENGINE: crate::form::Engine<Action> = crate::form::Engine { items: ITEMS, run, draw: preview::draw, save: Some(|p, en, c, d, _| save(p, en, c, d)) };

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
        Length | Thread | Caption | Tags | Chapters | Search | Share | Schema => {
            social::solve(plan.action, text, en, cancel)
        }
        Headline | Subject | Density | Emoji | Typing | Cloud | Ascii | Translit | Emails => {
            writing::solve(plan.action, text, en, cancel)
        }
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
fn save(plan: &Plan, en: bool, cancel: &AtomicBool, path: &std::path::Path) -> Result<String, String> {
    let out = run(plan, en, cancel)?;
    if plan.action == Action::Cloud {
        return preview::export(&plan.text, path, cancel);
    }
    publish(
        path,
        if plan.action == Action::Schema {
            "schema.json"
        } else {
            "text.txt"
        },
        out.as_bytes(),
        cancel,
    )
}
