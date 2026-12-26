//! What a web browser says about itself. Only the browser knows it, so QUANT
//! writes a page that reads it there and sends nothing anywhere.
use super::*;
use crate::form::{MUTED, board, button};
use eframe::egui::{Color32, Grid, RichText, Ui};

pub fn page(print: bool, en: bool) -> String {
    include_str!("browser.html").replacen("LANG", if en { "en" } else { "cs" }, 1).replacen("PRINT", if print { "true" } else { "false" }, 1)
}
#[derive(Default)]
pub struct Screen {
    facts: Vec<(&'static str, String)>,
    told: Option<Result<String, String>>,
}
impl Screen {
    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path) {
        let t = |cs: &'static str, text: &'static str| tr(en, cs, text);
        if self.facts.is_empty() {
            self.facts = facts(ui);
        }
        ui.label(t("QUANT vytvoří stránku a otevře ji ve tvém prohlížeči. Ta ukáže, co o něm a o počítači pozná každý web.", "QUANT makes a page and opens it in your browser. It shows what every site learns about it and the computer."));
        ui.add_space(8.);
        ui.horizontal_wrapped(|ui| {
            for (print, label) in [(false, t("Údaje o prohlížeči", "About my browser")), (true, t("Otisk prohlížeče", "Browser fingerprint"))] {
                if button(ui, label, accent, true) {
                    self.told = Some(publish(output, "browser.html", page(print, en).as_bytes(), &AtomicBool::new(false)).and_then(|path| match crate::system::explore(Path::new(&path), false) {
                        Ok(()) => Ok(path),
                        Err(_) => Err(tr(en, "Prohlížeč se neotevřel. Stránka browser.html je uložená, otevři ji ručně.", "The browser did not open. The page browser.html is saved, open it by hand.").into()),
                    }));
                }
            }
        });
        match &self.told {
            Some(Ok(_)) => _ = ui.colored_label(accent, t("Otevřeno v prohlížeči.", "Opened in the browser.")),
            Some(Err(why)) => _ = ui.colored_label(Color32::from_rgb(255, 130, 130), why),
            None => {}
        }
        ui.add_space(12.);
        ui.label(t("Tenhle počítač", "This computer"));
        board(ui, |ui| {
            Grid::new("browser-facts").num_columns(2).spacing([28., 8.]).show(ui, |ui| {
                for (name, value) in &self.facts {
                    ui.label(RichText::new(crate::form::say(en, name)).color(MUTED));
                    ui.add(eframe::egui::Label::new(value).wrap());
                    ui.end_row();
                }
            });
        });
        ui.colored_label(MUTED, t("Stránka nemá přístup k internetu a nic neposílá. Tyhle údaje taky zůstávají jen tady.", "The page has no access to the internet and sends nothing. These facts stay only here too."));
    }
}
fn facts(ui: &Ui) -> Vec<(&'static str, String)> {
    let (monitor, scale) = ui.ctx().input(|i| (i.viewport().monitor_size, i.viewport().native_pixels_per_point.unwrap_or(1.)));
    let mut out = Vec::new();
    #[cfg(target_os = "linux")]
    {
        let read = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
        let name = read("/etc/os-release").lines().find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_owned()));
        out.push(("Systém|System", name.unwrap_or_else(|| "Linux".into())));
        out.push(("Jádro|Kernel", read("/proc/sys/kernel/osrelease").trim().to_owned()));
        if let Some(cpu) = read("/proc/cpuinfo").lines().find_map(|l| l.strip_prefix("model name")?.split_once(':').map(|v| v.1.trim().to_owned())) {
            out.push(("Procesor|Processor", cpu));
        }
        if let Some(kb) = read("/proc/meminfo").lines().find_map(|l| l.strip_prefix("MemTotal:")?.trim().strip_suffix(" kB")?.trim().parse::<f64>().ok()) {
            out.push(("Paměť|Memory", format!("{:.0} GB", (kb / 1_048_576.).ceil())));
        }
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        if !desktop.is_empty() {
            out.push(("Plocha|Desktop", format!("{desktop} {}", std::env::var("XDG_SESSION_TYPE").unwrap_or_default())));
        }
    }
    #[cfg(not(target_os = "linux"))]
    out.push(("Systém|System", format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)));
    out.push(("Vlákna procesoru|Logical processors", std::thread::available_parallelism().map_or(0, usize::from).to_string()));
    if let Some(m) = monitor.filter(|m| m.x > 1.) {
        let k = scale.max(0.1);
        out.push(("Obrazovka|Screen", format!("{:.0} × {:.0}", m.x * ui.ctx().pixels_per_point(), m.y * ui.ctx().pixels_per_point())));
        out.push(("Zvětšení|Scale", format!("{:.0} %", k * 100.)));
    }
    let lang = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()));
    out.push(("Jazyk|Language", lang.unwrap_or_else(|| "—".into())));
    out.push(("Posun od UTC|Offset from UTC", chrono::Local::now().format("UTC%:z").to_string()));
    out
}

#[test]
fn page_stays_closed() {
    for (print, en) in [(false, false), (true, true)] {
        let page = page(print, en);
        assert!(page.contains(if en { "<html lang=\"en\">" } else { "<html lang=\"cs\">" }) && page.contains(&format!("let print = {print};")));
        assert!(page.contains("default-src 'none'") && !page.contains("http://") && !page.contains("https://") && !page.contains("fetch("));
    }
}
