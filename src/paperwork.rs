//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::calculate::common::*;
use std::sync::atomic::AtomicBool;
mod panel;
pub use panel::Panel;
mod bank;
mod vat;
pub mod invoice;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    Ico,
    Dic,
    Iban,
    Account,
    #[default]
    Invoice,
    Proforma,
    Credit,
    Quote,
    Order,
    Delivery,
    Receipt,
    Expense,
    Timesheet,
    Cv,
    Letter,
    Card,
    Labels,
}

pub type Plan = Input<Action>;
mod items;
pub use items::ITEMS;
pub const ENGINE: crate::form::Engine<Action> = crate::form::Engine { items: ITEMS, run, draw: |_, _, _| {}, save: Some(|p, en, c, d, _| pdf::save(p, en, c, d)) };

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
        Ico | Dic | Iban | Account => bank::solve(plan.action, text, en, cancel),
        Cv | Letter | Card | Labels => Some(text.to_owned()),
        // These have their own form.
        Invoice | Proforma | Credit | Quote | Order | Delivery | Receipt | Expense | Timesheet => None,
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
pub(crate) mod pdf;
