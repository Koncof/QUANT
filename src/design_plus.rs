//! More looks for the web, colours beyond sRGB and work with SVG.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::calculate::common::*;
use crate::form::unpack;
use rand::Rng;
use std::{path::Path, sync::atomic::AtomicBool};

mod colour;
mod items;
mod path;
mod preview;
mod panel;
#[cfg(test)]
mod tests;
pub use items::ITEMS;
pub use panel::Panel;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    Shadow,
    Letters,
    Dashed,
    Triangle,
    Motion,
    Loader,
    Scrollbar,
    Flex,
    Filter,
    Warmth,
    Gamut,
    Golden,
    Fonts,
    Random,
    Path,
    Sprite,
    Raster,
}
pub type Plan = Input<Action>;
pub const ENGINE: crate::form::Engine<Action> = crate::form::Engine { items: ITEMS, run, draw: preview::draw, save: Some(save) };

pub fn apply(plan: &Plan, en: bool) -> Result<String, String> {
    run(plan, en, &AtomicBool::new(false))
}
fn run(plan: &Plan, en: bool, _: &AtomicBool) -> Result<String, String> {
    if plan.text.len() > 4_000_000 {
        return Err(tr(en, "Text je příliš dlouhý.", "The text is too long.").into());
    }
    solve(plan.action, &unpack(&plan.text), en)
        .ok_or_else(|| tr(en, "Z těchto hodnot nejde nic vytvořit. Zkontroluj, jestli dávají smysl.", "These values give no result. Check that they make sense.").into())
}

/// Pairs that work well together, all of them free fonts.
const FONTS: &[(&str, &str, &str, &str)] = &[
    ("Playfair Display", "Source Sans 3", "serif", "časopis, elegantní web|magazine, elegant site"),
    ("Montserrat", "Merriweather", "sans-serif", "blog a delší čtení|blog and long reading"),
    ("Oswald", "Lato", "sans-serif", "výrazné titulky, sport|bold headlines, sport"),
    ("Lora", "Inter", "serif", "firemní web, články|company site, articles"),
    ("Poppins", "Open Sans", "sans-serif", "aplikace a produkty|apps and products"),
    ("Raleway", "Roboto", "sans-serif", "portfolio"),
    ("Bitter", "Work Sans", "serif", "zprávy, dokumentace|news, documentation"),
    ("Space Grotesk", "IBM Plex Sans", "sans-serif", "technika|technology"),
];

fn solve(a: Action, v: &[&str], en: bool) -> Option<String> {
    use Action::*;
    let at = |i: usize| v.get(i).copied().unwrap_or_default().trim();
    let n = |i: usize, low: f64, high: f64| number(at(i)).filter(|x| (low..=high).contains(x)).and_then(|x| fmt(x, true));
    let color = |i: usize| crate::form::hex(at(i)).map(|c| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b()));
    let word = |i: usize, list: &[&'static str]| list.iter().find(|w| **w == at(i)).copied();
    Some(match a {
        Shadow => format!("text-shadow: {}px {}px {}px {};", n(0, -200., 200.)?, n(1, -200., 200.)?, n(2, 0., 200.)?, color(3)?),
        Letters => format!("background: linear-gradient({}deg, {}, {});\n-webkit-background-clip: text;\nbackground-clip: text;\ncolor: transparent;", n(0, -360., 360.)?, color(1)?, color(2)?),
        Dashed => {
            // The border itself cannot set its dashes, a picture can.
            let (width, dash, gap, radius) = (n(0, 1., 100.)?, n(1, 1., 500.)?, n(2, 0., 500.)?, n(3, 0., 500.)?);
            let svg = format!("<svg width='100%' height='100%' xmlns='http://www.w3.org/2000/svg'><rect width='100%' height='100%' fill='none' rx='{radius}' ry='{radius}' stroke='{}' stroke-width='{}' stroke-dasharray='{dash} {gap}'/></svg>", color(4)?.replace('#', "%23"), fmt(number(&width)? * 2., true)?);
            format!("border-radius: {radius}px;\nbackground-image: url(\"data:image/svg+xml,{}\");", svg.replace('<', "%3c").replace('>', "%3e"))
        }
        Triangle => {
            let (w, h, c) = (number(at(1)).filter(|x| (1.0..=2000.).contains(x))?, number(at(2)).filter(|x| (1.0..=2000.).contains(x))?, color(3)?);
            let half = |x: f64| fmt(x / 2., true);
            let whole = |x: f64| fmt(x, true);
            let (sides, tip, base, size) = match at(0) {
                "up" => (["left", "right"], "bottom", half(w)?, whole(h)?),
                "down" => (["left", "right"], "top", half(w)?, whole(h)?),
                "left" => (["top", "bottom"], "right", half(h)?, whole(w)?),
                "right" => (["top", "bottom"], "left", half(h)?, whole(w)?),
                _ => return None,
            };
            format!("width: 0;\nheight: 0;\nborder-{}: {base}px solid transparent;\nborder-{}: {base}px solid transparent;\nborder-{tip}: {size}px solid {c};", sides[0], sides[1])
        }
        Motion => {
            let (kind, seconds) = (at(0), n(1, 0.05, 60.)?);
            let (from, middle, to) = match kind {
                "fade" => ("opacity: 0;", "", "opacity: 1;"),
                "slide" => ("opacity: 0; transform: translateY(24px);", "", "opacity: 1; transform: none;"),
                "zoom" => ("opacity: 0; transform: scale(0.8);", "", "opacity: 1; transform: none;"),
                "bounce" => ("transform: none;", "transform: translateY(-24px);", "transform: none;"),
                "shake" => ("transform: none;", "transform: translateX(-10px) rotate(-2deg);", "transform: none;"),
                "spin" => ("transform: rotate(0deg);", "", "transform: rotate(360deg);"),
                _ => return None,
            };
            let half = if middle.is_empty() { String::new() } else { format!("  50% {{ {middle} }}\n") };
            let times = if at(2) == "yes" { "infinite" } else { "1" };
            format!("@keyframes {kind} {{\n  from {{ {from} }}\n{half}  to {{ {to} }}\n}}\n.element {{\n  animation: {kind} {seconds}s ease {times} both;\n}}\n@media (prefers-reduced-motion: reduce) {{\n  .element {{ animation: none; }}\n}}")
        }
        Loader => {
            let (size, seconds, c) = (n(1, 4., 1000.)?, n(2, 0.1, 60.)?, color(3)?);
            match at(0) {
                "ring" => format!(".loader {{\n  width: {size}px;\n  height: {size}px;\n  border: {}px solid {c}33;\n  border-top-color: {c};\n  border-radius: 50%;\n  animation: loader {seconds}s linear infinite;\n}}\n@keyframes loader {{\n  to {{ transform: rotate(360deg); }}\n}}", fmt((number(&size)? / 10.).max(2.).round(), true)?),
                "pulse" => format!(".loader {{\n  width: {size}px;\n  height: {size}px;\n  background: {c};\n  border-radius: 50%;\n  animation: loader {seconds}s ease-in-out infinite;\n}}\n@keyframes loader {{\n  0%, 100% {{ transform: scale(0.5); opacity: 0.4; }}\n  50% {{ transform: scale(1); opacity: 1; }}\n}}"),
                "dots" => {
                    let dot = fmt((number(&size)? / 4.).max(2.).round(), true)?;
                    format!(".loader {{\n  width: {size}px;\n  aspect-ratio: 4 / 1;\n  background: radial-gradient(circle closest-side, {c} 90%, transparent) 0 0 / {dot}px 100% repeat-x;\n  clip-path: inset(0 100% 0 0);\n  animation: loader {seconds}s steps(5) infinite;\n}}\n@keyframes loader {{\n  to {{ clip-path: inset(0 -25% 0 0); }}\n}}")
                }
                _ => return None,
            }
        }
        Scrollbar => {
            let (width, radius, thumb, track) = (n(0, 1., 60.)?, n(1, 0., 60.)?, color(2)?, color(3)?);
            format!("/* Firefox, Chrome 121+ */\n* {{\n  scrollbar-width: {};\n  scrollbar-color: {thumb} {track};\n}}\n/* Safari */\n@supports not (scrollbar-color: auto) {{\n  ::-webkit-scrollbar {{ width: {width}px; height: {width}px; }}\n  ::-webkit-scrollbar-track {{ background: {track}; }}\n  ::-webkit-scrollbar-thumb {{ background: {thumb}; border-radius: {radius}px; }}\n}}", if number(&width)? <= 10. { "thin" } else { "auto" })
        }
        Flex => {
            let direction = word(0, &["row", "column", "row-reverse", "column-reverse"])?;
            let justify = word(1, &["flex-start", "center", "flex-end", "space-between", "space-around", "space-evenly"])?;
            let align = word(2, &["stretch", "flex-start", "center", "flex-end"])?;
            format!("display: flex;\nflex-direction: {direction};\njustify-content: {justify};\nalign-items: {align};\nflex-wrap: {};\ngap: {}px;", word(3, &["nowrap", "wrap"])?, n(4, 0., 500.)?)
        }
        Filter => {
            let c = crate::form::hex(at(0))?;
            let (f, off) = colour::solve([c.r(), c.g(), c.b()].map(|v| v as f64 / 255.));
            let p = |x: f64| fmt((x * 1000.).round() / 10., true);
            let word = if off < 2. { tr(en, "okem nerozeznáš", "you will not see the difference") } else if off < 5. { tr(en, "velmi blízko", "very close") } else { tr(en, "jen přibližně", "only roughly") };
            format!("filter: invert({}%) sepia({}%) saturate({}%) hue-rotate({}deg) brightness({}%) contrast({}%);\n/* {word}, {} {} */", p(f[0])?, p(f[1])?, p(f[2])?, fmt(f[3], true)?, p(f[4])?, p(f[5])?, tr(en, "odchylka", "difference"), show(off))
        }
        Warmth => {
            let k = number(at(0)).filter(|k| (1000.0..=40000.).contains(k))?;
            let [r, g, b] = colour::kelvin(k);
            let like = match k as u32 {
                0..=2200 => tr(en, "svíčka", "a candle"),
                2201..=3200 => tr(en, "žárovka", "a light bulb"),
                3201..=4500 => tr(en, "zářivka", "a fluorescent lamp"),
                4501..=6800 => tr(en, "denní světlo", "daylight"),
                _ => tr(en, "stín a modrá obloha", "shade and blue sky"),
            };
            format!("#{r:02X}{g:02X}{b:02X}\nrgb({r} {g} {b})\n{} {like}", tr(en, "Svítí tak", "Similar to"))
        }
        Gamut => {
            let mut rows = vec![tr(en, "barva;sRGB;Display P3;Rec. 2020;náhrada sRGB;náhrada P3", "colour;sRGB;Display P3;Rec. 2020;sRGB fallback;P3 fallback").to_owned()];
            for line in at(0).lines().map(str::trim).filter(|l| !l.is_empty()).take(200) {
                let g = colour::gamut(colour::read(line)?);
                let yes = |b: bool| if b { tr(en, "ano", "yes") } else { tr(en, "ne", "no") };
                rows.push(format!("{};{};{};{};{};{}", line.replace(';', ""), yes(g.srgb), yes(g.p3), yes(g.rec), g.hex, g.wide));
            }
            (rows.len() > 1).then(|| rows.join("\n"))?
        }
        Golden => {
            let x = number(at(0)).filter(|x| *x > 0. && *x < 1e12)?;
            let phi = (1. + 5f64.sqrt()) / 2.;
            let f = |x: f64| fmt((x * 1000.).round() / 1000., en);
            match at(1) {
                "whole" => format!("{} + {}", f(x / phi)?, f(x - x / phi)?),
                "long" => format!("{} + {}\n{} {}", f(x)?, f(x / phi)?, tr(en, "Celek", "Whole"), f(x * phi)?),
                "short" => format!("{} + {}\n{} {}", f(x * phi)?, f(x)?, tr(en, "Celek", "Whole"), f(x * phi * phi)?),
                _ => return None,
            }
        }
        Fonts => {
            let (head, body, kind, _) = FONTS.iter().find(|f| f.0 == at(0))?;
            let link = |f: &str| f.replace(' ', "+");
            format!("<link rel=\"stylesheet\" href=\"https://fonts.googleapis.com/css2?family={}:wght@700&family={}&display=swap\">\n\nh1, h2, h3 {{ font-family: \"{head}\", {kind}; }}\nbody {{ font-family: \"{body}\", {}; }}", link(head), link(body), if *body == "Merriweather" { "serif" } else { "sans-serif" })
        }
        Random => {
            let many = at(0).parse::<usize>().ok().filter(|n| (1..=64).contains(n))?;
            let (light, chroma) = match at(1) {
                "bright" => (0.6..0.78, 0.14..0.22),
                "pastel" => (0.82..0.92, 0.04..0.09),
                "dark" => (0.22..0.4, 0.05..0.13),
                _ => (0.1..0.98, 0.0..0.25),
            };
            let mut rng = rand::thread_rng();
            let start = rng.gen_range(0.0..360.);
            (0..many)
                .map(|i| {
                    // Golden-angle steps keep neighbours apart.
                    let h: f64 = start + i as f64 * 137.508;
                    let c = colour::read(&format!("oklch({} {} {})", rng.gen_range(light.clone()), rng.gen_range(chroma.clone()), h % 360.))?;
                    Some(colour::gamut(c).hex)
                })
                .collect::<Option<Vec<_>>>()?
                .join("\n")
        }
        Path => {
            let k = number(at(1)).filter(|k| *k != 0. && k.abs() <= 1000.)?;
            let places = at(4).parse::<usize>().ok().filter(|p| *p <= 6)?;
            path::change(at(0), k, number(at(2))?, number(at(3))?, places)?
        }
        Sprite => {
            let mut out = String::from("<svg xmlns=\"http://www.w3.org/2000/svg\" style=\"display:none\">\n");
            let mut use_it = String::new();
            let text = v.first().copied().unwrap_or_default();
            let mut from = 0;
            let mut count = 0;
            while let Some(start) = text[from..].find("<svg").map(|i| from + i) {
                let end = start + text[start..].find("</svg>")?;
                let open = start + crate::text_edit::tag_end(&text[start..]);
                let doc = roxmltree::Document::parse(&text[start..end + 6]).ok()?;
                let root = doc.root_element();
                let side = |name: &str| root.attribute(name).and_then(|w| w.trim_end_matches("px").parse::<f64>().ok());
                let view = root.attribute("viewBox").map(str::to_owned).or_else(|| Some(format!("0 0 {} {}", side("width")?, side("height")?)))?;
                count += 1;
                let title = root.children().find(|c| c.tag_name().name() == "title").and_then(|t| t.text()).or(root.attribute("id")).unwrap_or("");
                let name: String = crate::text_edit::accents(title).to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
                let name = if name.trim_matches('-').is_empty() { format!("icon-{count}") } else { name.trim_matches('-').to_owned() };
                // Colours and strokes set on the whole icon belong to the symbol.
                let kept: String = root.attributes().filter(|a| matches!(a.name(), "fill" | "stroke" | "stroke-width" | "stroke-linecap" | "stroke-linejoin")).map(|a| format!(" {}=\"{}\"", a.name(), a.value().replace('"', "&quot;"))).collect();
                out += &format!("  <symbol id=\"{name}\" viewBox=\"{view}\"{kept}>{}</symbol>\n", text[open..end].trim());
                use_it += &format!("<svg width=\"24\" height=\"24\"><use href=\"#{name}\"/></svg>\n");
                from = end + 6;
            }
            (count > 0).then(|| format!("{out}</svg>\n\n<!-- {} -->\n{use_it}", tr(en, "použití", "usage")))?
        }
        Raster => {
            let (w, h) = raster_size(at(0), at(1))?;
            format!("{w} × {h} px")
        }
    })
}
/// The same path in fewer characters, without a visible change.
pub(crate) fn shorten(d: &str) -> Option<String> {
    path::change(d, 1., 0., 0., 3)
}
fn show(x: f64) -> String {
    format!("{x:.1}")
}
fn raster_size(svg: &str, width: &str) -> Option<(u32, u32)> {
    let size = resvg::usvg::Tree::from_data(svg.as_bytes(), &Default::default()).ok()?.size();
    let w = number(width).filter(|w| (1.0..=8192.).contains(w))? as f32;
    let h = (w * size.height() / size.width()).round().max(1.);
    (h <= 8192.).then_some((w as u32, h as u32))
}

fn save(plan: &Plan, en: bool, cancel: &AtomicBool, dir: &Path, shown: &str) -> Result<String, String> {
    use Action::*;
    if plan.action == Raster {
        let v = unpack(&plan.text);
        let fail = || tr(en, "SVG nejde vykreslit.", "Cannot draw the SVG.").to_string();
        let (w, h) = raster_size(v[0], v.get(1).copied().unwrap_or_default()).ok_or_else(fail)?;
        let tree = resvg::usvg::Tree::from_data(v[0].as_bytes(), &Default::default()).map_err(|_| fail())?;
        let mut map = resvg::tiny_skia::Pixmap::new(w, h).ok_or_else(fail)?;
        let jpg = v.get(2).is_none_or(|k| *k == "jpg");
        if jpg {
            // JPG has no transparency.
            let c = v.get(3).and_then(|c| crate::form::hex(c)).unwrap_or(eframe::egui::Color32::WHITE);
            map.fill(resvg::tiny_skia::Color::from_rgba8(c.r(), c.g(), c.b(), 255));
        }
        let k = w as f32 / tree.size().width();
        resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(k, k), &mut map.as_mut());
        let pixels: Vec<u8> = map.pixels().iter().flat_map(|p| { let c = p.demultiply(); [c.red(), c.green(), c.blue(), c.alpha()] }).collect();
        let image = image::DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w, h, pixels).ok_or_else(fail)?);
        let mut data = std::io::Cursor::new(Vec::new());
        if jpg {
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut data, 92).encode_image(&image.to_rgb8()).map_err(crate::engine::err)?;
        } else {
            image.write_to(&mut data, image::ImageFormat::WebP).map_err(crate::engine::err)?;
        }
        return publish(dir, if jpg { "picture.jpg" } else { "picture.webp" }, data.get_ref(), cancel);
    }
    let name = match plan.action {
        Sprite => "sprite.svg.html",
        Fonts => "fonts.html",
        Path | Random | Gamut | Warmth => "design.txt",
        _ => "style.css",
    };
    publish(dir, name, shown.as_bytes(), cancel)
}
