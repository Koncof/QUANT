//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::calculate::common::*;
use std::sync::atomic::AtomicBool;
mod panel;
pub use panel::Panel;
mod plans;
#[cfg(test)]
mod tests;
mod zones;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    World,
    Convert,
    Meeting,
    Countdown,
    Calendar,
    Ics,
    Pomodoro,
    Gantt,
    Swot,
    Canvas,
    Flow,
    Worth,
    Cost,
}

pub type Plan = Input<Action>;
mod items;
pub use items::ITEMS;
pub const ENGINE: crate::form::Engine<Action> = crate::form::Engine { items: ITEMS, run, draw: plans::draw, save: Some(|p, en, c, d, _| save(p, en, c, d)) };

pub fn apply(plan: &Plan, en: bool) -> Result<String, String> {
    run(plan, en, &AtomicBool::new(false))
}

fn run(plan: &Plan, en: bool, cancel: &AtomicBool) -> Result<String, String> {
    use Action::*;
    // Empty cells of a board are part of it.
    let text = if matches!(plan.action, Swot | Canvas) { plan.text.as_str() } else { plan.text.trim() };
    if text.is_empty() || text.len() > 65536 || text.contains('\0') {
        return Err(tr(
            en,
            "Zadej 1 až 65 536 bajtů bez nulového znaku.",
            "Enter 1 to 65,536 bytes without NUL.",
        )
        .into());
    }
    let result = match plan.action {
        World | Convert | Meeting | Countdown | Calendar | Ics | Pomodoro => {
            zones::solve(plan.action, text, en, cancel)
        }
        Gantt | Swot | Canvas | Flow | Worth | Cost => plans::solve(plan.action, text, en, cancel),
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
fn save(plan: &Plan, en: bool, cancel: &AtomicBool, path: &std::path::Path) -> Result<String, String> {
    let s = run(plan, en, cancel)?;
    match plan.action {
        Action::Gantt | Action::Swot | Action::Canvas => plans::save(plan, en, cancel, path),
        Action::Calendar => publish(
            path,
            "Calendar.pdf",
            &crate::paperwork::pdf::plain(&s, en, cancel)?,
            cancel,
        ),
        Action::Ics => publish(path, "Event.ics", s.as_bytes(), cancel),
        _ => publish(path, "Plan.txt", s.as_bytes(), cancel),
    }
}
