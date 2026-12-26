//! More tools for posts, emails, feeds and maps.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::calculate::common::*;
use crate::form::unpack;
use std::{collections::HashMap, path::Path, sync::atomic::AtomicBool};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

mod items;
mod map;
mod panel;
#[cfg(test)]
mod tests;
pub use items::ITEMS;
pub use panel::Panel;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    Blank,
    Suggest,
    Zones,
    Sizes,
    Signature,
    Links,
    Feed,
    Palindrome,
    Forms,
    Rich,
    Table,
    Map,
}
pub type Plan = Input<Action>;
pub const ENGINE: crate::form::Engine<Action> = crate::form::Engine { items: ITEMS, run, draw: map::draw, save: Some(save) };

pub fn apply(plan: &Plan, en: bool) -> Result<String, String> {
    run(plan, en, &AtomicBool::new(false))
}
fn run(plan: &Plan, en: bool, _: &AtomicBool) -> Result<String, String> {
    if plan.text.len() > 8_000_000 {
        return Err(tr(en, "Text je příliš dlouhý.", "The text is too long.").into());
    }
    solve(plan.action, &unpack(&plan.text), en).ok_or_else(|| {
        match plan.action {
            Action::Feed => tr(en, "Tohle není soubor RSS ani Atom.", "This is not an RSS or Atom file."),
            Action::Map => tr(en, "Tohle není GeoJSON s tvary.", "This is not GeoJSON with shapes."),
            Action::Zones => tr(en, "Vyber obrázek PNG, JPG nebo WebP.", "Choose a PNG, JPG or WebP picture."),
            _ => tr(en, "Z těchto hodnot nejde nic vytvořit. Zkontroluj, jestli dávají smysl.", "These values give no result. Check that they make sense."),
        }
        .into()
    })
}
fn safe(s: &str) -> String {
    s.trim().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}
/// Only addresses that open a page, an email or a call.
fn address(s: &str) -> Option<String> {
    let s = s.trim();
    let whole = if s.contains('@') && !s.contains([':', '/']) {
        format!("mailto:{s}")
    } else if s.starts_with('+') && s[1..].chars().all(|c| c.is_ascii_digit() || c == ' ') {
        format!("tel:{}", s.replace(' ', ""))
    } else if s.contains(':') {
        s.into()
    } else {
        format!("https://{s}")
    };
    let url = url::Url::parse(&whole).ok()?;
    matches!(url.scheme(), "http" | "https" | "mailto" | "tel").then(|| safe(url.as_str()))
}

const SMALL: &str = " a aby ale ani asi až bez bude budou by být byl byla bylo byly co což či do dnes ho i já jak jako je jeho jej její jejich jen ještě již jsem jsi jsme jsou jste k kde kdo kdy když ke která které který kteří ku ma má mají mezi mi mít můj na nad nám nás náš ne nebo než nic no nový nové o od ode on ona oni ono pak po pod podle pokud pro proč proto protože první před při s se si sice své svůj ta tak také takže tam tato te ten tedy tento teto tím to toho tohle tom tomu toto tu tuto ty už v vám vás váš ve více však vše všechny vy z za zde že the and for are but not you all any can had her was one our out his has him how its let may new now old see two way who did get she too use this that with have from they been were will your what when where which their there these those than then them some into just like more over such only also very about after before would could should because while ";

fn solve(a: Action, v: &[&str], en: bool) -> Option<String> {
    use Action::*;
    let at = |i: usize| v.get(i).copied().unwrap_or_default();
    let t = |cs: &'static str, text: &'static str| tr(en, cs, text);
    Some(match a {
        Blank => {
            let c = char::from_u32(u32::from_str_radix(at(0), 16).ok()?)?;
            let many = at(1).trim().parse::<usize>().ok().filter(|n| (1..=500).contains(n))?;
            std::iter::repeat_n(c, many).collect()
        }
        Suggest => {
            let most = at(1).trim().parse::<usize>().ok().filter(|n| (1..=60).contains(n))?;
            let plain = at(2) == "plain";
            let gone = regex::Regex::new(r"(?:https?://|www\.)\S+|\S+@\S+\.\S+|[#@][\p{L}\p{N}_]+").ok()?;
            let text = gone.replace_all(at(0), "\n").into_owned();
            // Score, first place, shown words.
            let mut found: HashMap<String, (f64, usize, Vec<String>)> = HashMap::new();
            let mut place = 0;
            for clause in text.split(['.', '!', '?', ';', ':', ',', '(', ')', '\n', '"', '„', '“', '–', '—', '/']) {
                let mut last: Option<String> = None;
                for (i, word) in clause.unicode_words().enumerate() {
                    place += 1;
                    let low = word.to_lowercase();
                    let letters = word.chars().filter(|c| c.is_alphabetic()).count();
                    if letters < 3 || SMALL.contains(&format!(" {low} ")) || word.chars().count() > 30 {
                        last = None;
                        continue;
                    }
                    let name = if i > 0 && word.starts_with(char::is_uppercase) { 0.5 } else { 0. };
                    let one = found.entry(low.clone()).or_insert((if letters >= 7 { 0.25 } else { 0. }, place, vec![word.into()]));
                    one.0 += 1. + name;
                    if let Some(before) = last.replace(word.into()) {
                        found.entry(format!("{} {low}", before.to_lowercase())).or_insert((-0.4, place, vec![before, word.into()])).0 += 1.5;
                    }
                }
            }
            // A pair of words is worth a tag only when it comes back.
            let mut list: Vec<_> = found.into_values().filter(|f| f.2.len() == 1 || f.0 > 2.).collect();
            list.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            let tags: Vec<String> = list
                .iter()
                .take(most)
                .map(|f| {
                    let tag: String = if f.2.len() == 1 { f.2[0].to_lowercase() } else { f.2.iter().map(|w| w.chars().take(1).flat_map(char::to_uppercase).chain(w.chars().skip(1).flat_map(char::to_lowercase)).collect::<String>()).collect() };
                    format!("#{}", if plain { crate::text_edit::accents(&tag) } else { tag })
                })
                .collect();
            (!tags.is_empty()).then(|| tags.join(" "))?
        }
        Zones => {
            let (w, h) = image::image_dimensions(at(0)).ok()?;
            let m = map::margins(at(1));
            // The picture fills the 1080 × 1920 screen, its edges may be cut off.
            let k = (1080. / w as f64).max(1920. / h as f64);
            let (dx, dy) = ((w as f64 * k - 1080.) / 2., (h as f64 * k - 1920.) / 2.);
            let x = [(m[3] + dx) / k, (1080. - m[1] + dx) / k];
            let y = [(m[0] + dy) / k, (1920. - m[2] + dy) / k];
            format!("{:.0} × {:.0} px\n{} {:.0} px, {} {:.0} px", x[1] - x[0], y[1] - y[0], t("Začíná zleva", "Starts from the left"), x[0], t("shora", "from the top"), y[0])
        }
        Sizes => {
            const SIZES: &[(&str, &str, &str)] = &[
                ("Instagram", "příspěvek na výšku|portrait post", "1080 × 1350"), ("Instagram", "čtverec|square", "1080 × 1080"), ("Instagram", "příběh, Reels|story, Reels", "1080 × 1920"), ("Instagram", "profilovka|profile picture", "320 × 320"),
                ("Facebook", "příspěvek|post", "1200 × 630"), ("Facebook", "úvodní fotka|cover", "851 × 315"), ("Facebook", "událost|event", "1920 × 1005"), ("Facebook", "profilovka|profile picture", "720 × 720"),
                ("YouTube", "náhled videa|thumbnail", "1280 × 720"), ("YouTube", "banner kanálu|channel banner", "2560 × 1440"), ("YouTube", "Shorts", "1080 × 1920"), ("YouTube", "profilovka|profile picture", "800 × 800"),
                ("TikTok", "video", "1080 × 1920"), ("TikTok", "profilovka|profile picture", "200 × 200"),
                ("X", "obrázek|picture", "1600 × 900"), ("X", "hlavička|header", "1500 × 500"), ("X", "profilovka|profile picture", "400 × 400"),
                ("LinkedIn", "příspěvek|post", "1200 × 627"), ("LinkedIn", "pozadí profilu|profile banner", "1584 × 396"), ("LinkedIn", "logo firmy|company logo", "400 × 400"),
                ("Pinterest", "pin", "1000 × 1500"), ("Threads", "příspěvek|post", "1080 × 1350"), ("Twitch", "banner", "1200 × 480"), ("Discord", "ikona serveru|server icon", "512 × 512"), ("Open Graph", "náhled odkazu|link preview", "1200 × 630"),
            ];
            let mut out = vec![t("síť;co;pixelů", "network;what;pixels").to_owned()];
            out.extend(SIZES.iter().filter(|s| at(0) == "all" || s.0 == at(0)).map(|s| format!("{};{};{}", s.0, crate::form::say(en, s.1), s.2)));
            out.join("\n")
        }
        Signature => {
            let c = crate::form::hex(at(6))?;
            let colour = format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
            let name = Some(safe(at(0))).filter(|n| !n.is_empty())?;
            let mut rows = vec![format!("<strong style=\"font-size:16px;color:{colour}\">{name}</strong>")];
            let job: Vec<String> = [at(1), at(2)].into_iter().map(safe).filter(|s| !s.is_empty()).collect();
            if !job.is_empty() {
                rows.push(job.join(", "));
            }
            for i in 3..6 {
                if !at(i).trim().is_empty() {
                    rows.push(format!("<a href=\"{}\" style=\"color:{colour};text-decoration:none\">{}</a>", address(at(i))?, safe(at(i))));
                }
            }
            let cells: String = rows.iter().map(|r| format!("\n    <tr><td style=\"padding:1px 0\">{r}</td></tr>")).collect();
            // Mail programs understand tables and little else.
            format!("<table cellpadding=\"0\" cellspacing=\"0\" style=\"border-left:3px solid {colour};padding-left:12px;font-family:Arial,sans-serif;font-size:14px;color:#333333\">{cells}\n</table>")
        }
        Links => {
            let (c, back) = (crate::form::hex(at(3))?, crate::form::hex(at(4))?);
            let css = |c: eframe::egui::Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
            // Letters are light or dark by what is behind them.
            let ink = |c: eframe::egui::Color32| if 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32 > 150. { "#111111" } else { "#ffffff" };
            let name = Some(safe(at(0))).filter(|n| !n.is_empty())?;
            let mut links = String::new();
            for row in at(2).lines() {
                let (title, url) = row.split_once(';')?;
                links += &format!("    <a href=\"{}\">{}</a>\n", address(url)?, safe(title));
            }
            (!links.is_empty()).then_some(())?;
            format!(
                "<!doctype html>\n<html lang=\"{}\">\n<head>\n  <meta charset=\"utf-8\">\n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n  <title>{name}</title>\n  <meta name=\"description\" content=\"{about}\">\n  <style>\n    body {{ margin: 0; min-height: 100vh; display: grid; place-items: center; background: {bg}; color: {ink}; font-family: system-ui, sans-serif; }}\n    main {{ width: min(420px, 100% - 40px); padding: 40px 0; text-align: center; }}\n    h1 {{ margin: 0 0 6px; font-size: 26px; }}\n    p {{ margin: 0 0 24px; opacity: 0.8; }}\n    a {{ display: block; margin: 12px 0; padding: 14px; border-radius: 12px; background: {button}; color: {on}; text-decoration: none; font-weight: 600; }}\n    a:hover, a:focus-visible {{ opacity: 0.85; }}\n  </style>\n</head>\n<body>\n  <main>\n    <h1>{name}</h1>\n    <p>{about}</p>\n{links}  </main>\n</body>\n</html>",
                if en { "en" } else { "cs" }, about = safe(at(1)), bg = css(back), ink = ink(back), button = css(c), on = ink(c)
            )
        }
        Feed => {
            let doc = roxmltree::Document::parse_with_options(at(0).trim_start_matches('\u{feff}').trim_start(), roxmltree::ParsingOptions { allow_dtd: false, nodes_limit: 500_000 }).ok()?;
            let named = |n: roxmltree::Node, name: &str| n.children().find(|c| c.tag_name().name() == name).and_then(|c| c.text()).map(|s| s.trim().to_owned());
            let clean = |s: String| crate::text_edit::plain_html(&s).split_whitespace().collect::<Vec<_>>().join(" ");
            let mut out = Vec::new();
            let root = doc.root_element();
            let head = root.descendants().find(|n| matches!(n.tag_name().name(), "channel" | "feed"))?;
            out.push(named(head, "title").map(clean).unwrap_or_default());
            for item in root.descendants().filter(|n| matches!(n.tag_name().name(), "item" | "entry")).take(500) {
                let link = named(item, "link").filter(|l| !l.is_empty()).or_else(|| item.children().filter(|c| c.tag_name().name() == "link").find(|c| c.attribute("rel").is_none_or(|r| r == "alternate")).and_then(|c| c.attribute("href")).map(str::to_owned)).unwrap_or_default();
                let date = ["pubDate", "published", "updated", "date"].iter().find_map(|k| named(item, k)).unwrap_or_default();
                let date = chrono::DateTime::parse_from_rfc2822(&date).or_else(|_| chrono::DateTime::parse_from_rfc3339(&date)).map_or(date, |d| crate::form::written(d.date_naive(), en));
                let about = ["description", "summary", "encoded", "content"].iter().find_map(|k| named(item, k)).map(clean).unwrap_or_default();
                let short: String = about.chars().take(200).collect();
                let title = named(item, "title").map(clean).unwrap_or_else(|| t("Bez názvu", "Untitled").into());
                out.push(format!("\n{title}\n{date}  {link}\n{short}{}", if about.chars().count() > 200 { "…" } else { "" }));
            }
            (out.len() > 1).then(|| out.join("\n"))?
        }
        Palindrome => {
            // With accents first, people often allow them to differ.
            let letters = |s: &str| s.nfc().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<Vec<char>>();
            let same = |v: &[char]| v.iter().eq(v.iter().rev());
            let (exact, loose) = (letters(at(0)), letters(&crate::text_edit::accents(at(0))));
            (!exact.is_empty()).then_some(())?;
            let verdict = if same(&exact) {
                t("Ano, je to palindrom.", "Yes, it is a palindrome.")
            } else if same(&loose) {
                t("Ano, když nehledíš na háčky a čárky.", "Yes, if accents do not matter.")
            } else {
                t("Ne, není to palindrom.", "No, it is not a palindrome.")
            };
            format!("{verdict}\n{} {}", t("Pozpátku:", "Backwards:"), at(0).trim().graphemes(true).rev().collect::<String>())
        }
        Forms => match at(0) {
            "nfc" => at(1).nfc().collect(),
            "nfd" => at(1).nfd().collect(),
            "nfkc" => at(1).nfkc().collect(),
            _ => at(1).nfkd().collect(),
        },
        Rich => Some(crate::markdown::from_html::convert(at(0))).filter(|s| !s.trim().is_empty())?,
        Table => {
            let rows: Vec<Vec<&str>> = at(1).lines().map(|l| l.split(';').map(str::trim).collect()).collect();
            let wide = rows.iter().map(|r| r.iter().rposition(|c| !c.is_empty()).map_or(0, |i| i + 1)).max().filter(|w| *w > 0)?;
            let cell = |r: &[&str], i: usize| r.get(i).copied().unwrap_or_default().replace('|', "\\|");
            let widths: Vec<usize> = (0..wide).map(|i| rows.iter().map(|r| cell(r, i).chars().count()).max().unwrap_or(0).max(3)).collect();
            let line = |r: &[&str]| format!("| {} |", (0..wide).map(|i| { let c = cell(r, i); let gap = " ".repeat(widths[i] - c.chars().count()); c + &gap }).collect::<Vec<_>>().join(" | "));
            let rule = |w: usize| match at(0) { "center" => format!(":{}:", "-".repeat(w - 2)), "right" => format!("{}:", "-".repeat(w - 1)), _ => "-".repeat(w) };
            let mut out = vec![line(&rows[0]), format!("| {} |", widths.iter().map(|w| rule(*w)).collect::<Vec<_>>().join(" | "))];
            out.extend(rows[1..].iter().map(|r| line(r)));
            out.join("\n")
        }
        Map => {
            let shapes = map::read(at(0))?;
            let b = map::bounds(&shapes);
            let count = |k: fn(&map::Shape) -> bool| shapes.iter().filter(|s| k(s)).count();
            let f = |x: f64| fmt((x * 1e6).round() / 1e6, en).unwrap_or_default();
            format!("{}: {}, {}: {}, {}: {}\n{} {}–{}, {} {}–{}", t("bodů", "points"), count(|s| s.points.len() == 1), t("čar", "lines"), count(|s| s.points.len() > 1 && !s.closed), t("ploch", "areas"), count(|s| s.closed), t("Délka", "Longitude"), f(b[0]), f(b[2]), t("šířka", "latitude"), f(b[1]), f(b[3]))
        }
    })
}

fn save(plan: &Plan, en: bool, cancel: &AtomicBool, dir: &Path, shown: &str) -> Result<String, String> {
    use Action::*;
    if matches!(plan.action, Map | Zones) {
        let svg = if plan.action == Map { map::svg(&plan.text) } else { None }.ok_or("SVG")?;
        let _ = en;
        return crate::data_plus::preview::publish_pair(svg, dir, "map", cancel);
    }
    let name = match plan.action {
        Links => "index.html",
        Signature => "signature.html",
        Rich | Table => "text.md",
        _ => "text.txt",
    };
    publish(dir, name, shown.as_bytes(), cancel)
}
