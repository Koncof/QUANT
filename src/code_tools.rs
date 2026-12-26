//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::calculate::common::*;
use std::sync::atomic::AtomicBool;
mod panel;
pub use panel::Panel;
mod codec;
mod format;
mod network;
mod patterns;
#[cfg(test)]
mod tests;
mod tokens;
mod tools;
mod web;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    Subnet,
    Range,
    Ip,
    Ports,
    Test,
    Extract,
    Separate,
    Escape,
    Patterns,
    B32,
    B58,
    B85,
    Hex,
    Binary,
    Octal,
    Unicode,
    Unescape,
    Ascii,
    Hidden,
    Jwt,
    Verify,
    Totp,
    ParseUrl,
    BuildUrl,
    Utm,
    Puny,
    Entities,
    Curl,
    Headers,
    Status,
    Mime,
    Agent,
    Robots,
    Sitemap,
    Meta,
    Docker,
    Html,
    Xml,
    Css,
    Sql,
    MinHtml,
    MinCss,
    MinSql,
    Cron,
    Chmod,
    Version,
    Ignore,
    Commit,
    Branch,
    Git,
}

pub type Plan = Input<Action>;
mod items;
pub use items::ITEMS;
pub const ENGINE: crate::form::Engine<Action> = crate::form::Engine { items: ITEMS, run, draw: |_, _, _| {}, save: Some(save) };

pub fn apply(plan: &Plan, en: bool) -> Result<String, String> {
    run(plan, en, &AtomicBool::new(false))
}

fn save(plan: &Plan, _: bool, cancel: &AtomicBool, dir: &std::path::Path, shown: &str) -> Result<String, String> {
    use Action::*;
    let name = match plan.action {
        Html | MinHtml | Meta => "page.html",
        Xml => "data.xml",
        Sitemap => "sitemap.xml",
        Robots => "robots.txt",
        Css | MinCss => "style.css",
        Sql | MinSql => "query.sql",
        Docker => "compose.yaml",
        Ignore => "gitignore.txt",
        _ => "text.txt",
    };
    publish(dir, name, shown.as_bytes(), cancel)
}

fn run(plan: &Plan, en: bool, cancel: &AtomicBool) -> Result<String, String> {
    use Action::*;
    let text = plan.text.as_str();
    if text.is_empty() || text.len() > 65536 || text.contains('\0') {
        return Err(tr(
            en,
            "Zadej 1 až 65 536 bajtů bez nulového znaku.",
            "Enter 1 to 65,536 bytes without NUL.",
        )
        .into());
    }
    let result = match plan.action {
        Subnet | Range | Ip | Ports => network::solve(plan.action, text, en, cancel),
        Test | Extract | Separate | Escape | Patterns => patterns::solve(plan.action, text, en, cancel),
        B32 | B58 | B85 | Hex | Binary | Octal | Unicode | Unescape | Ascii | Hidden => {
            codec::solve(plan.action, text, en, cancel)
        }
        Jwt | Verify | Totp => tokens::solve(plan.action, text, en, cancel),
        ParseUrl | BuildUrl | Utm | Puny | Entities | Curl | Headers | Status | Mime | Agent | Robots | Sitemap
        | Meta | Docker => web::solve(plan.action, text, en, cancel),
        Html | Xml | Css | Sql | MinHtml | MinCss | MinSql => format::solve(plan.action, text, en, cancel),
        Cron | Chmod | Version | Ignore | Commit | Branch | Git => tools::solve(plan.action, text, en, cancel),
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
