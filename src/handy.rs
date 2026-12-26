//! Small tools that the other modules lacked: links, networks, paper templates,
//! textures, GZIP and a page that opens with a password.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::calculate::common::*;
pub use crate::calculate::data_sizes;
use crate::form::{hex, unpack};
use std::{path::Path, sync::atomic::AtomicBool};

mod art;
mod items;
mod sums;
mod panel;
mod papers;
mod browser;
pub mod css;
pub mod receipt;
pub mod speech;
#[cfg(test)]
mod tests;
pub use items::ITEMS;
pub use panel::Panel;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    Clean,
    Github,
    Curl,
    Keys,
    Subnets,
    Hourly,
    Revenue,
    Change,
    Spelled,
    Nda,
    Privacy,
    Grain,
    Mesh,
    Brutal,
    Snap,
    Viewport,
    Pack,
    Unpack,
    Locked,
    Poster,
    Ratio,
    Phrases,
    Codes,
    Placeholder,
    Letter,
    Matrix,
    Triangle,
    Energy,
    WriteOff,
    Receipt,
    Speak,
    SpeakPdf,
    Browser,
    Css,
}
pub type Plan = Input<Action>;
pub const ENGINE: crate::form::Engine<Action> = crate::form::Engine { items: ITEMS, run, draw: art::draw, save: Some(save) };

pub fn apply(plan: &Plan, en: bool) -> Result<String, String> {
    run(plan, en, &AtomicBool::new(false))
}
fn run(plan: &Plan, en: bool, cancel: &AtomicBool) -> Result<String, String> {
    use Action::*;
    if plan.text.len() > 2_000_000 {
        return Err(tr(en, "Text je příliš dlouhý.", "The text is too long.").into());
    }
    let v = unpack(&plan.text);
    match plan.action {
        Pack | Unpack => return gzip(v[0], plan.action == Pack, en, cancel).map(|(name, data)| format!("{name}\n{} B", data.len())),
        Locked => return locked(v[0], v.get(1).copied().unwrap_or_default(), v.get(2).copied().unwrap_or_default(), en),
        _ => {}
    }
    solve(plan.action, &v, en).ok_or_else(|| tr(en, "Z těchto hodnot nejde nic vytvořit. Zkontroluj, jestli dávají smysl.", "These values give no result. Check that they make sense.").into())
}

/// Parameters that only follow people. Names ending with `*` are beginnings.
const TRACKERS: &[&str] = &[
    "utm_*", "fbclid", "gclid", "gclsrc", "dclid", "gbraid", "wbraid", "msclkid", "yclid", "ysclid", "twclid", "ttclid", "li_fat_id", "igshid", "igsh", "mc_cid", "mc_eid", "mkt_tok", "_hsenc", "_hsmi", "__hsfp",
    "__hssc", "__hstc", "hsctatracking", "vero_id", "vero_conv", "oly_enc_id", "oly_anon_id", "rb_clickid", "s_cid", "wickedid", "_openstat", "_ga", "_gl", "epik", "pk_*", "piwik_*", "matomo_*", "mtm_*", "cmpid", "ref_src", "ref_url",
    "spm", "scm", "srsltid", "si", "sznclid", "sbclid", "gad_source", "gad_campaignid", "at_medium", "at_campaign", "trk", "trkcampaign", "sc_cid", "campaign_id", "ad_id", "adset_id", "guccounter", "guce_referrer", "guce_referrer_sig",
];
fn tracker(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    TRACKERS.iter().any(|t| t.strip_suffix('*').map_or(name == *t, |start| name.starts_with(start)))
}
fn clean_link(s: &str) -> Option<(String, usize)> {
    let mut url = url::Url::parse(s.trim()).ok().filter(|u| matches!(u.scheme(), "http" | "https"))?;
    let host = url.host_str()?.trim_start_matches("www.").to_owned();
    // Redirects of search engines and networks hide the real address inside.
    let inner = match (host.as_str(), url.path()) {
        ("google.com" | "google.cz", "/url") => Some(["q", "url"]),
        ("l.facebook.com" | "lm.facebook.com" | "l.instagram.com", _) => Some(["u", "u"]),
        ("out.reddit.com", _) => Some(["url", "url"]),
        _ => None,
    };
    if let Some(keys) = inner
        && let Some(target) = url.query_pairs().find(|(k, v)| keys.contains(&k.as_ref()) && v.starts_with("http")).map(|p| p.1.into_owned())
    {
        return clean_link(&target).map(|(u, n)| (u, n + 1));
    }
    let all: Vec<(String, String)> = url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    // `si` marks sharing on these sites, elsewhere it may mean something.
    let shared = ["youtube.com", "youtu.be", "spotify.com"].iter().any(|h| host.ends_with(h));
    let kept: Vec<_> = all.iter().filter(|(k, _)| !tracker(k) || k == "si" && !shared).collect();
    let gone = all.len() - kept.len();
    if gone > 0 {
        // The other parameters keep their exact form.
        let query: Vec<&str> = url.query()?.split('&').filter(|p| {
            let k = url::form_urlencoded::parse(p.as_bytes()).next().map(|k| k.0.into_owned()).unwrap_or_default();
            !tracker(&k) || k == "si" && !shared
        }).collect();
        let query = query.join("&");
        url.set_query((!query.is_empty()).then_some(query.as_str()));
    }
    Some((url.to_string(), gone))
}

fn solve(a: Action, v: &[&str], en: bool) -> Option<String> {
    use Action::*;
    let at = |i: usize| v.get(i).copied().unwrap_or_default().trim();
    let t = |cs: &'static str, text: &'static str| tr(en, cs, text);
    let least = |i: usize, low: f64| number(at(i)).filter(|x| *x >= low);
    let over = |i: usize| number(at(i)).filter(|x| *x > 0.);
    let money = |x: f64| (x.is_finite() && x.abs() < 1e13).then(|| { let s = format!("{x:.2}"); if en { s } else { s.replace('.', ",") } });
    Some(match a {
        Clean => {
            let mut out = Vec::new();
            for line in at(0).lines().filter(|l| !l.trim().is_empty()) {
                out.push(clean_link(line)?.0);
            }
            (!out.is_empty()).then(|| out.join("\n"))?
        }
        Github => {
            let s = at(0);
            let s = s.strip_prefix("git@github.com:").map(|r| format!("https://github.com/{r}")).unwrap_or_else(|| if s.contains("://") { s.into() } else { format!("https://{s}") });
            let url = url::Url::parse(&s).ok()?;
            let raw = url.host_str()? == "raw.githubusercontent.com";
            if !raw && !matches!(url.host_str()?, "github.com" | "www.github.com") {
                return None;
            }
            let parts: Vec<String> = url.path_segments()?.filter(|p| !p.is_empty()).map(|p| percent_encoding::percent_decode_str(p).decode_utf8_lossy().into_owned()).collect();
            let (owner, repo) = (parts.first()?, parts.get(1)?.trim_end_matches(".git"));
            let mut out = vec![format!("{}  {owner}", t("Vlastník", "Owner")), format!("{}  {repo}", t("Repozitář", "Repository"))];
            let rest = parts.get(2..).unwrap_or(&[]);
            let file = if raw { Some((rest.first()?.clone(), rest.get(1..)?.join("/"))) } else if rest.first().is_some_and(|k| matches!(k.as_str(), "blob" | "tree" | "raw" | "blame")) { Some((rest.get(1)?.clone(), rest.get(2..).unwrap_or(&[]).join("/"))) } else { None };
            match (&file, rest) {
                (Some((branch, path)), _) => {
                    out.push(format!("{}  {branch}", t("Větev nebo revize", "Branch or revision")));
                    if !path.is_empty() {
                        out.push(format!("{}  {path}", t("Cesta", "Path")));
                        if let Some(lines) = url.fragment().filter(|f| f.starts_with('L')) {
                            out.push(format!("{}  {}", t("Řádky", "Lines"), lines.replace('L', "")));
                        }
                        if rest.first().is_none_or(|k| k != "tree") {
                            out.push(format!("Raw  https://raw.githubusercontent.com/{owner}/{repo}/{branch}/{path}"));
                        }
                    }
                }
                (None, [kind, id, ..]) => out.push(format!("{}  {id}", match kind.as_str() { "issues" => "Issue", "pull" => "Pull request", "commit" => "Commit", "releases" => t("Vydání", "Release"), "discussions" => t("Diskuse", "Discussion"), other => return Some(out.join("\n") + &format!("\n{}  {other}", t("Část", "Section"))) })),
                _ => {}
            }
            out.push(format!("HTTPS  https://github.com/{owner}/{repo}.git"));
            out.push(format!("SSH  git@github.com:{owner}/{repo}.git"));
            out.join("\n")
        }
        Curl => {
            let url = url::Url::parse(at(1)).ok().filter(|u| matches!(u.scheme(), "http" | "https"))?;
            let quote = |s: &str| shlex::try_quote(s).ok().map(|s| s.into_owned());
            let mut out = String::from("curl");
            let method = at(0);
            let body = v.get(3).copied().unwrap_or_default();
            if method != "GET" && !(method == "POST" && !body.is_empty()) {
                out += &format!(" -X {method}");
            }
            for row in at(2).lines() {
                let (k, value) = row.split_once(';')?;
                http::HeaderName::from_bytes(k.trim().as_bytes()).ok()?;
                http::HeaderValue::from_str(value.trim()).ok()?;
                out += &format!(" \\\n  -H {}", quote(&format!("{}: {}", k.trim(), value.trim()))?);
            }
            if !body.trim().is_empty() {
                out += &format!(" \\\n  --data-raw {}", quote(body)?);
            }
            for (i, flag) in [(4, "-L"), (5, "-i")] {
                if at(i) == "yes" {
                    out += &format!(" {flag}");
                }
            }
            out + &format!(" \\\n  {}", quote(url.as_str())?)
        }
        Keys | Receipt | Speak | SpeakPdf | Browser | Css => return Some(String::new()).filter(|_| false),
        Subnets => {
            let (address, prefix) = at(0).split_once('/')?;
            let ip: std::net::IpAddr = address.trim().parse().ok()?;
            let (bits, value) = match ip { std::net::IpAddr::V4(a) => (32u32, u32::from(a) as u128), std::net::IpAddr::V6(a) => (128, u128::from(a)) };
            let from: u32 = prefix.trim().parse().ok().filter(|p| *p <= bits)?;
            let many = at(1).parse::<u128>().ok().filter(|n| *n >= 1)?;
            // By the number of networks, or by the addresses that each needs.
            let to = if at(2) == "hosts" {
                let need = if bits == 32 { many + 2 } else { many };
                bits.checked_sub(need.next_power_of_two().trailing_zeros())?
            } else {
                from + many.next_power_of_two().trailing_zeros()
            };
            if to < from || to > bits || to - from > 10 {
                return None;
            }
            let show = |n: u128| if bits == 32 { std::net::Ipv4Addr::from(n as u32).to_string() } else { std::net::Ipv6Addr::from(n).to_string() };
            let mask = |p: u32| if p == 0 { 0 } else { (u128::MAX << (bits - p)) & if bits == 32 { u32::MAX as u128 } else { u128::MAX } };
            let start = value & mask(from);
            let step = 1u128.checked_shl(bits - to).unwrap_or(0);
            let mut out = vec![t("síť;první;poslední;všesměrová;zařízení", "network;first;last;broadcast;hosts").to_owned()];
            if bits == 128 {
                out[0] = t("síť;první;poslední", "network;first;last").into();
            }
            for i in 0..1u128 << (to - from) {
                let net = start + i * step;
                let end = net + step.wrapping_sub(1);
                out.push(if bits == 32 && to <= 30 { format!("{}/{to};{};{};{};{}", show(net), show(net + 1), show(end - 1), show(end), step - 2) } else if bits == 32 { format!("{}/{to};{};{};-;{step}", show(net), show(net), show(end)) } else { format!("{}/{to};{};{}", show(net), show(net), show(end)) });
            }
            out.join("\n")
        }
        Hourly => {
            let (income, costs, tax, hours, weeks) = (over(0)?, least(1, 0.)?, least(2, 0.).filter(|x| *x < 95.)?, over(3)?, over(4).filter(|x| *x <= 52.)?);
            // What has to come in before tax and costs are paid.
            let yearly = (income * 12.) / (1. - tax / 100.) + costs * 12.;
            let rate = yearly / (hours * weeks);
            format!("{}\n{} {}\n{} {}", money(rate)?, t("Fakturovat za měsíc", "To invoice per month"), money(yearly / 12.)?, t("Fakturovat za rok", "To invoice per year"), money(yearly)?)
        }
        Revenue => {
            let (pieces, price, cost, fixed) = (least(0, 0.)?, least(1, 0.)?, if at(2).is_empty() { 0. } else { least(2, 0.)? }, if at(3).is_empty() { 0. } else { least(3, 0.)? });
            let sales = pieces * price;
            let profit = sales - pieces * cost - fixed;
            format!("{}\n{} {}\n{} {} %", money(sales)?, t("Zisk", "Profit"), money(profit)?, t("Zisk z tržeb", "Profit of revenue"), fmt(if sales > 0. { (profit / sales * 1000.).round() / 10. } else { 0. }, en)?)
        }
        Change => {
            let (a, b) = (number(at(0)).filter(|x| *x != 0.)?, number(at(1))?);
            let change = (b - a) / a.abs() * 100.;
            format!("{}{} %\n{} {}\n{} {}×", if change > 0. { "+" } else { "" }, fmt((change * 100.).round() / 100., en)?, t("Rozdíl", "Difference"), fmt(((b - a) * 1e8).round() / 1e8, en)?, t("Násobek", "Multiple"), fmt((b / a * 1e4).round() / 1e4, en)?)
        }
        Spelled => {
            let cents = decimal(at(0), 2).filter(|c| (0..100_000_000).contains(c))?;
            let (whole, rest) = ((cents / 100) as usize, (cents % 100) as usize);
            let words = |n| crate::calculate::words::render(n, false);
            let unit = |n: usize, [one, few, many]: [&'static str; 3]| match n { 1 => one, 2..=4 => few, _ => many };
            let mut cs = format!("{} {}", words(whole)?, unit(whole, ["koruna česká", "koruny české", "korun českých"]));
            // Crowns are feminine: one is `jedna` and two are `dvě`.
            for (end, new) in [("jeden", "jedna"), ("dva", "dvě")] {
                if let Some(i) = cs.find(' ').and(words(whole)?.strip_suffix(end).map(str::len)) {
                    cs = format!("{}{new}{}", &cs[..i], &cs[i + end.len()..]);
                }
            }
            if rest > 0 {
                cs += &format!(" {} {}", words(rest)?, unit(rest, ["haléř", "haléře", "haléřů"]));
            }
            let en_words = format!("{} {}{}", crate::calculate::words::render(whole, true)?, if whole == 1 { "Czech koruna" } else { "Czech koruna" }, if rest > 0 { format!(" and {rest:02}/100") } else { String::new() });
            let mut first = cs.chars();
            let cs = first.next()?.to_uppercase().collect::<String>() + first.as_str();
            format!("{cs}\n{}{}", en_words[..1].to_uppercase(), &en_words[1..])
        }
        Nda => papers::nda(v, en)?,
        Privacy => papers::privacy(v, en)?,
        Grain => {
            let (size, power, c) = (over(0).filter(|x| *x <= 5.)?, over(1).filter(|x| *x <= 100.)?, hex(at(2))?);
            let svg = art::grain(size, power / 100., 200., 200.);
            format!("background-color: #{:02x}{:02x}{:02x};\nbackground-image: url(\"data:image/svg+xml,{}\");", c.r(), c.g(), c.b(), svg.replace('"', "'").replace('%', "%25").replace('#', "%23").replace('<', "%3c").replace('>', "%3e"))
        }
        Mesh => {
            let colors: Vec<_> = (0..5).map(|i| hex(at(i))).collect::<Option<_>>()?;
            let css = |c: eframe::egui::Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
            let spots: Vec<String> = art::SPOTS.iter().zip(&colors[1..]).map(|((x, y), c)| format!("  radial-gradient(at {x}% {y}%, {} 0, transparent 55%)", css(*c))).collect();
            format!("background-color: {};\nbackground-image:\n{};", css(colors[0]), spots.join(",\n"))
        }
        Brutal => {
            let (back, ink, border, shift) = (hex(at(0))?, hex(at(1))?, over(2).filter(|x| *x <= 40.)?, least(3, 0.).filter(|x| *x <= 80.)?);
            let css = |c: eframe::egui::Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
            let (b, s) = (fmt(border, true)?, fmt(shift, true)?);
            format!(".box {{\n  background: {};\n  color: {ink};\n  border: {b}px solid {ink};\n  box-shadow: {s}px {s}px 0 {ink};\n  padding: 16px 24px;\n  font-weight: 700;\n}}\n.box:active {{\n  transform: translate({s}px, {s}px);\n  box-shadow: none;\n}}", css(back), ink = css(ink))
        }
        Snap => {
            let grid = over(0)?;
            let mut out = vec![t("hodnota;nejbližší;dolů;nahoru;dílků", "value;nearest;down;up;steps").to_owned()];
            for x in numbers(&at(1).replace('\n', ";"))? {
                let f = |n: f64| fmt((n * 1e6).round() / 1e6, en);
                let steps = (x / grid).round();
                out.push(format!("{};{};{};{};{}", f(x)?, f(steps * grid)?, f((x / grid + 1e-9).floor() * grid)?, f((x / grid - 1e-9).ceil() * grid)?, f(steps)?));
            }
            out.join("\n")
        }
        Viewport => {
            let (x, w, h, root) = (number(at(0))?, over(1)?, over(2)?, over(3)?);
            let f = |n: f64| fmt((n * 1e4).round() / 1e4, true);
            format!("{} vw\n{} vh\n{} vmin\n{} vmax\n{} rem\n{} % {}", f(x / w * 100.)?, f(x / h * 100.)?, f(x / w.min(h) * 100.)?, f(x / w.max(h) * 100.)?, f(x / root)?, f(x / w * 100.)?, t("šířky okna", "of the window width"))
        }
        Matrix => sums::matrix(v, en)?,
        Triangle => sums::triangle(v, en)?,
        Energy => sums::energy(v, en)?,
        WriteOff => sums::write_off(v, en)?,
        Ratio => {
            let numbers: Vec<f64> = at(0).split([';', ':', '/']).map(str::trim).filter(|s| !s.is_empty()).map(|s| number(s).filter(|x| *x > 0. && *x < 1e9)).collect::<Option<_>>()?;
            if !(2..=20).contains(&numbers.len()) {
                return None;
            }
            // Up to six decimal places become whole numbers.
            let whole: Vec<u64> = numbers.iter().map(|x| (x * 1e6).round() as u64).collect();
            let gcd = whole.iter().copied().reduce(|mut a, mut b| { while b > 0 { (a, b) = (b, a % b); } a }).filter(|g| *g > 0)?;
            let sum: f64 = numbers.iter().sum();
            let mut out = vec![whole.iter().map(|x| (x / gcd).to_string()).collect::<Vec<_>>().join(" : ")];
            let least = numbers.iter().copied().fold(f64::MAX, f64::min);
            out.push(format!("{}  {}", t("Vůči nejmenšímu", "Against the smallest"), numbers.iter().map(|x| fmt((x / least * 1e4).round() / 1e4, en)).collect::<Option<Vec<_>>>()?.join(" : ")));
            for x in &numbers {
                out.push(format!("{}  {} %", fmt(*x, en)?, fmt((x / sum * 1e4).round() / 100., en)?));
            }
            out.join("\n")
        }
        Phrases => {
            let count = number(at(1)).filter(|n| (2. ..=6.).contains(n) && n.fract() == 0.)? as usize;
            static WORD: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"[\p{L}\p{N}][\p{L}\p{M}\p{N}]*(?:['’-][\p{L}\p{N}]+)*|[.!?;:\n]").unwrap());
            let mut found: std::collections::HashMap<String, (usize, usize)> = Default::default();
            // A phrase never goes over the end of a sentence.
            let words: Vec<String> = WORD.find_iter(at(0)).map(|m| m.as_str().to_lowercase()).collect();
            for (i, part) in words.windows(count).enumerate() {
                if part.iter().all(|w| w.starts_with(char::is_alphanumeric)) {
                    found.entry(part.join(" ")).or_insert((0, i)).0 += 1;
                }
            }
            let mut all: Vec<_> = found.into_iter().filter(|(_, (n, _))| *n > 1).collect();
            all.sort_by_key(|(_, (n, first))| (std::cmp::Reverse(*n), *first));
            if all.is_empty() {
                return Some(t("Žádné spojení se neopakuje.", "No phrase repeats.").into());
            }
            all.iter().take(500).map(|(p, (n, _))| format!("{n}× {p}")).collect::<Vec<_>>().join("\n")
        }
        Codes => {
            if at(0) == "-" {
                let codes = v.get(1)?.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';')).filter(|s| !s.is_empty());
                codes.map(|s| s.parse::<u32>().ok().and_then(char::from_u32)).collect::<Option<String>>().filter(|s| !s.is_empty())?
            } else {
                v.get(1).filter(|s| !s.is_empty())?.chars().map(|c| (c as u32).to_string()).collect::<Vec<_>>().join(" ")
            }
        }
        Placeholder => {
            art::placeholder(v)?;
            format!("{} × {} px", at(0), at(1))
        }
        Letter => {
            art::letter(v)?;
            "512 × 512 px".into()
        }
        Poster => {
            art::poster(v)?;
            t("Hotovo", "Done").into()
        }
        Pack | Unpack | Locked => return None,
    })
}

/// Name of the new file and its content.
fn gzip(path: &str, pack: bool, en: bool, cancel: &AtomicBool) -> Result<(String, Vec<u8>), String> {
    use std::io::{Read, Write};
    const MOST: u64 = 512 << 20;
    let t = |cs: &str, text: &str| if en { text.to_owned() } else { cs.to_owned() };
    let path = Path::new(path.trim());
    let file = std::fs::File::open(path).map_err(|_| t("Soubor nejde otevřít.", "The file cannot be opened."))?;
    let size = file.metadata().map_err(crate::engine::err)?;
    if !size.is_file() || size.len() > MOST {
        return Err(t("Nejvíc 512 MB.", "At most 512 MB."));
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut out = Vec::new();
    let copy = |reader: &mut dyn Read, writer: &mut dyn Write| -> Result<(), String> {
        let mut buffer = vec![0; 1 << 16];
        let mut sum = 0;
        loop {
            crate::engine::check(cancel)?;
            let n = reader.read(&mut buffer).map_err(|_| t("Soubor je poškozený nebo to není GZIP.", "The file is damaged or not a GZIP."))?;
            if n == 0 {
                return Ok(());
            }
            sum += n as u64;
            // A small file may hold an endless row of zeros.
            if sum > MOST {
                return Err(t("Obsah má přes 512 MB.", "The content is over 512 MB."));
            }
            writer.write_all(&buffer[..n]).map_err(crate::engine::err)?;
        }
    };
    if pack {
        let mut writer = flate2::GzBuilder::new().filename(crate::text_edit::accents(&name).as_bytes().iter().copied().filter(|b| *b != 0).collect::<Vec<u8>>()).write(&mut out, flate2::Compression::best());
        copy(&mut std::io::BufReader::new(file), &mut writer)?;
        writer.finish().map_err(crate::engine::err)?;
        return Ok((format!("{name}.gz"), out));
    }
    copy(&mut flate2::read::MultiGzDecoder::new(std::io::BufReader::new(file)), &mut out)?;
    let plain = name.strip_suffix(".gz").or_else(|| name.strip_suffix(".GZ")).map(str::to_owned).or_else(|| name.strip_suffix(".tgz").map(|s| format!("{s}.tar"))).unwrap_or_else(|| format!("{name}.out"));
    Ok((plain, out))
}

/// A page that asks for the password and decrypts its text in any browser.
/// AES-256-GCM with a key from PBKDF2, nothing leaves the page.
fn locked(title: &str, text: &str, password: &str, en: bool) -> Result<String, String> {
    use aes_gcm::{Aes256Gcm, KeyInit, Nonce, aead::Aead};
    use base64::{Engine, engine::general_purpose::STANDARD};
    use rand::RngCore;
    let t = |cs: &'static str, text: &'static str| tr(en, cs, text);
    if text.trim().is_empty() {
        return Err(t("Napiš text, který se má zamknout.", "Write the text to lock.").into());
    }
    if password.chars().count() < 8 {
        return Err(t("Heslo má mít aspoň 8 znaků.", "The password needs at least 8 characters.").into());
    }
    let (mut salt, mut nonce) = ([0; 16], [0; 12]);
    rand::rngs::OsRng.fill_bytes(&mut salt);
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let rounds = if cfg!(test) { 1000 } else { 600_000 };
    let key = stretch(password.as_bytes(), &salt, rounds);
    let data = Aes256Gcm::new_from_slice(&key).ok().and_then(|c| c.encrypt(Nonce::from_slice(&nonce), text.as_bytes()).ok()).ok_or("AES")?;
    let name = if title.trim().is_empty() { t("Zamčený text", "Locked text") } else { title.trim() }.replace('&', "&amp;").replace('<', "&lt;");
    Ok(format!(
        r#"<!doctype html>
<html lang="{lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'">
<title>{name}</title>
<style>body{{font:17px/1.6 system-ui,sans-serif;max-width:680px;margin:12vh auto;padding:0 20px;background:#101114;color:#eee}}input,button{{font:inherit;padding:10px 14px;border-radius:9px;border:1px solid #444;background:#1b1c21;color:#eee}}button{{background:#60e5a0;color:#111;border:0;font-weight:600}}pre{{white-space:pre-wrap;font:inherit}}</style>
</head>
<body>
<h1>{name}</h1>
<form><input type="password" aria-label="{ask}" placeholder="{ask}" autofocus> <button>{open}</button></form>
<p id="state" role="status"></p>
<pre id="text"></pre>
<script>
const bytes = s => Uint8Array.from(atob(s), c => c.charCodeAt(0));
document.forms[0].onsubmit = async event => {{
  event.preventDefault();
  const state = document.getElementById("state");
  state.textContent = "…";
  try {{
    const secret = await crypto.subtle.importKey("raw", new TextEncoder().encode(document.querySelector("input").value), "PBKDF2", false, ["deriveKey"]);
    const key = await crypto.subtle.deriveKey({{ name: "PBKDF2", hash: "SHA-256", salt: bytes("{salt}"), iterations: {rounds} }}, secret, {{ name: "AES-GCM", length: 256 }}, false, ["decrypt"]);
    const plain = await crypto.subtle.decrypt({{ name: "AES-GCM", iv: bytes("{nonce}") }}, key, bytes("{data}"));
    document.getElementById("text").textContent = new TextDecoder().decode(plain);
    document.forms[0].remove();
    state.remove();
  }} catch {{
    state.textContent = "{wrong}";
  }}
}};
</script>
</body>
</html>"#,
        lang = if en { "en" } else { "cs" }, ask = t("Heslo", "Password"), open = t("Otevřít", "Open"), wrong = t("Heslo nesouhlasí.", "Wrong password."),
        salt = STANDARD.encode(salt), nonce = STANDARD.encode(nonce), data = STANDARD.encode(data)
    ))
}
/// PBKDF2 with HMAC-SHA-256 for one block of 32 bytes.
fn stretch(password: &[u8], salt: &[u8], rounds: u32) -> [u8; 32] {
    use hmac::{Hmac, Mac};
    let Ok(start) = <Hmac<sha2::Sha256> as Mac>::new_from_slice(password) else { return [0; 32] };
    let sign = |parts: &[&[u8]]| -> [u8; 32] {
        let mut mac = start.clone();
        parts.iter().for_each(|p| mac.update(p));
        mac.finalize().into_bytes().into()
    };
    let mut u = sign(&[salt, &1u32.to_be_bytes()]);
    let mut out = u;
    for _ in 1..rounds {
        u = sign(&[&u]);
        out.iter_mut().zip(u).for_each(|(o, u)| *o ^= u);
    }
    out
}

fn save(plan: &Plan, en: bool, cancel: &AtomicBool, dir: &Path, shown: &str) -> Result<String, String> {
    use Action::*;
    let v = unpack(&plan.text);
    let name = match plan.action {
        Pack | Unpack => {
            let (name, data) = gzip(v[0], plan.action == Pack, en, cancel)?;
            std::fs::create_dir_all(dir).map_err(crate::engine::err)?;
            // The library names files by their stem and extension, some have none.
            let name = if Path::new(&name).extension().is_none() { format!("{name}.bin") } else { name };
            return publish(dir, &name, &data, cancel);
        }
        Poster => return crate::data_plus::preview::publish_pair(art::poster(&v).ok_or("SVG")?, dir, "poster", cancel),
        Placeholder => return crate::data_plus::preview::publish_pair(art::placeholder(&v).ok_or("SVG")?, dir, "placeholder", cancel),
        Letter => return crate::data_plus::preview::publish_pair(art::letter(&v).ok_or("SVG")?, dir, "icon", cancel),
        Nda | Privacy => {
            let bytes = crate::paperwork::pdf::plain(shown, en, cancel)?;
            return publish(dir, if plan.action == Nda { tr(en, "Dohoda o mlcenlivosti.pdf", "NDA.pdf") } else { tr(en, "Ochrana soukromi.pdf", "Privacy.pdf") }, &bytes, cancel);
        }
        Locked => "locked.html",
        Grain | Mesh | Brutal => "style.css",
        _ => "text.txt",
    };
    publish(dir, name, shown.as_bytes(), cancel)
}

