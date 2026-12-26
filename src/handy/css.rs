//! CSS on a sample page: the preview changes with every letter. Slips and
//! samples come from Open Jellykit (MIT), see THIRD_PARTY.md.
mod draw;
mod style;
use super::*;
use crate::form::{MUTED, button, hint, title};
use eframe::egui::{self, Color32, CornerRadius, RichText, ScrollArea, Sense, TextEdit, Ui, vec2};
use std::{path::PathBuf, sync::mpsc::{Receiver, TryRecvError, channel}};

const SAMPLE: &str = include_str!("css/sample.css");
const PAGES: [&str; 3] = ["Článek|Article", "Formulář|Form", "Karty|Cards"];
fn body(page: usize, en: bool) -> &'static str {
    match (page, en) {
        (0, false) => include_str!("css/article.cs.html"),
        (0, true) => include_str!("css/article.en.html"),
        (1, false) => include_str!("css/form.cs.html"),
        (1, true) => include_str!("css/form.en.html"),
        (_, false) => include_str!("css/cards.cs.html"),
        (_, true) => include_str!("css/cards.en.html"),
    }
}
/// The sample page as a file for a browser.
pub fn document(page: usize, css: &str, en: bool) -> String {
    // `</style` would end the element, with a slash before it CSS reads the same.
    static END: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new("(?i)</(style)").unwrap());
    let lang = if en { "en" } else { "cs" };
    format!("<!doctype html>\n<html lang=\"{lang}\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{}</title>\n<style>\n{}\n</style>\n</head>\n<body>\n{}</body>\n</html>\n", crate::form::say(en, PAGES[page.min(2)]), END.replace_all(css, "<\\/$1"), body(page, en).replace("></textarea>", "></textarea>").replace(" checked=\"\"", " checked").replace("/>", ">"))
}

type Key = (u64, usize, u32, bool, u32);
pub struct Screen {
    css: String,
    page: usize,
    /// Zero is as wide as there is room.
    width: f32,
    drawn: Option<(Key, draw::Page)>,
    checked: Option<(u64, usize, Vec<(usize, &'static str)>)>,
    picking: Option<Receiver<Option<PathBuf>>>,
    saved: Option<Result<String, String>>,
}
impl Default for Screen {
    fn default() -> Self {
        Self { css: SAMPLE.into(), page: 0, width: 0., drawn: None, checked: None, picking: None, saved: None }
    }
}
fn mark(text: &str) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}
impl Screen {
    pub fn active(&self) -> bool {
        self.picking.is_some()
    }
    fn load(&mut self, path: &Path, en: bool) {
        match std::fs::read(path).ok().filter(|d| d.len() < 1_000_000).and_then(|d| String::from_utf8(d).ok()) {
            Some(text) => self.css = text.trim_start_matches('\u{feff}').into(),
            None => self.saved = Some(Err(tr(en, "Soubor nejde přečíst jako text.", "The file can't be read as text.").into())),
        }
    }
    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path) {
        let t = |cs: &'static str, text: &'static str| tr(en, cs, text);
        match self.picking.as_ref().map(Receiver::try_recv) {
            Some(Ok(path)) => { self.picking = None; if let Some(path) = path { self.load(&path, en); } }
            Some(Err(TryRecvError::Disconnected)) => self.picking = None,
            Some(_) => ui.ctx().request_repaint_after(std::time::Duration::from_millis(80)),
            None => {}
        }
        if let Some(path) = ui.input(|i| i.raw.dropped_files.iter().find_map(|f| f.path.clone())) { self.load(&path, en); }
        ui.horizontal_wrapped(|ui| {
            title(ui, t("Ukázková stránka", "Sample page"));
            for (i, name) in PAGES.iter().enumerate() { ui.selectable_value(&mut self.page, i, crate::form::say(en, name)); }
            ui.add_space(16.);
            ui.label(t("Šířka", "Width"));
            for (w, name) in [(0., t("celá", "full")), (768., t("tablet 768", "tablet 768")), (375., t("telefon 375", "phone 375"))] { ui.selectable_value(&mut self.width, w, name); }
        });
        ui.add_space(6.);
        let wide = ui.available_width();
        if wide > 900. {
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(vec2(wide * 0.42, 0.), egui::Layout::top_down(egui::Align::Min), |ui| self.editor(ui, en, accent, output, 560.));
                ui.vertical(|ui| self.preview(ui, en, 560.));
            });
        } else {
            self.preview(ui, en, 420.);
            ui.add_space(8.);
            self.editor(ui, en, accent, output, 300.);
        }
        ui.colored_label(MUTED, t("Náhled kreslí QUANT sám a zná běžné vlastnosti: rozložení flex a grid, mezery, barvy, rámečky, stíny, proměnné a @media. Animace a transformace neukáže, na to si stránku otevři v prohlížeči.", "QUANT draws the preview itself and knows common properties: flex and grid, spacing, colours, borders, shadows, variables and @media. It shows no animations or transforms, open the page in a browser for that."));
    }
    fn editor(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path, high: f32) {
        let t = |cs: &'static str, text: &'static str| tr(en, cs, text);
        ScrollArea::vertical().id_salt("css-editor").min_scrolled_height(high).max_height(high).show(ui, |ui| {
            ui.add(TextEdit::multiline(&mut self.css).code_editor().margin(egui::Margin::symmetric(10, 8)).desired_rows(18).desired_width(f32::INFINITY).char_limit(1_000_000).hint_text(hint("body { font-size: 18px; }")));
        });
        let now = mark(&self.css);
        if self.checked.as_ref().is_none_or(|c| c.0 != now) {
            let (blocks, found) = style::check(&self.css);
            self.checked = Some((now, blocks, found));
        }
        if let Some((_, blocks, found)) = &self.checked {
            for (line, why) in found.iter().take(5) {
                ui.colored_label(Color32::from_rgb(255, 130, 130), format!("{} {line}: {}", t("Řádek", "Line"), crate::form::say(en, why)));
            }
            if found.len() > 5 { ui.colored_label(MUTED, format!("+ {}", found.len() - 5)); }
            if found.is_empty() { ui.colored_label(MUTED, format!("{} {} · {} {blocks}", t("Řádků", "Lines"), self.css.lines().count(), t("bloků", "blocks"))); }
        }
        ui.horizontal_wrapped(|ui| {
            if button(ui, t("Otevřít v prohlížeči", "Open in a browser"), accent, true) {
                let done = publish(output, "css.html", document(self.page, &self.css, en).as_bytes(), &AtomicBool::new(false));
                if let Ok(path) = &done { let _ = crate::system::explore(Path::new(path), false); }
                self.saved = Some(done);
            }
            if ui.button(t("Uložit CSS", "Save CSS")).clicked() { self.saved = Some(publish(output, "style.css", self.css.as_bytes(), &AtomicBool::new(false))); }
            if ui.button(t("Zkopírovat", "Copy")).clicked() { ui.ctx().copy_text(self.css.clone()); }
            if ui.button(t("Otevřít CSS…", "Open CSS…")).clicked() && self.picking.is_none() {
                let (tx, rx) = channel();
                std::thread::spawn(move || _ = tx.send(rfd::FileDialog::new().add_filter("CSS", &["css", "CSS", "txt"]).pick_file()));
                self.picking = Some(rx);
            }
            if ui.button(t("Vrátit ukázku", "Load the sample")).clicked() { self.css = SAMPLE.into(); }
            if ui.button(t("Smazat", "Clear")).clicked() { self.css.clear(); }
        });
        match &self.saved {
            Some(Ok(path)) if ui.button(format!("✓  {}", Path::new(path).file_name().unwrap_or_default().to_string_lossy())).on_hover_text(t("Ukázat ve složce", "Show in the folder")).clicked() => _ = crate::system::explore(Path::new(path), true),
            Some(Err(why)) => _ = ui.colored_label(Color32::from_rgb(255, 130, 130), why),
            _ => {}
        }
    }
    fn preview(&mut self, ui: &mut Ui, en: bool, high: f32) {
        let room = (ui.available_width() - 14.).max(200.);
        let width = if self.width > 0. { self.width } else { room.floor() };
        let key = (mark(&self.css), self.page, width.to_bits(), en, ui.ctx().pixels_per_point().to_bits());
        if self.drawn.as_ref().is_none_or(|d| d.0 != key) {
            let sheets = [style::rules(draw::PLAIN), style::rules(&self.css)];
            if let Some(page) = style::page(body(self.page, en)).and_then(|p| draw::draw(ui.ctx(), &p, &sheets, width)) { self.drawn = Some((key, page)); }
        }
        let Some((_, page)) = &self.drawn else { return };
        ScrollArea::both().id_salt("css-preview").max_height(high).auto_shrink([false, true]).show(ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(width, page.size.y.max(60.)), Sense::hover());
            let painter = ui.painter_at(rect.intersect(ui.clip_rect()));
            painter.rect_filled(rect, CornerRadius::same(6), page.fill);
            let seen = ui.clip_rect();
            for (cut, shape) in &page.shapes {
                let mut shape = shape.clone();
                shape.translate(rect.min.to_vec2());
                if !shape.visual_bounding_rect().intersects(seen) { continue }
                match cut { Some(c) => _ = painter.with_clip_rect(c.translate(rect.min.to_vec2()).intersect(painter.clip_rect())).add(shape), None => _ = painter.add(shape) }
            }
        });
        if self.css.trim().is_empty() { ui.label(RichText::new(tr(en, "Zatím bez CSS, tohle je výchozí vzhled prohlížeče.", "No CSS yet, this is the default look of a browser.")).color(MUTED)); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use style::{Units, length};

    fn values(css: &str, html: &str, tag: &str, width: f32) -> style::Values {
        let all = style::page(html).unwrap();
        let sheets = [style::rules(css)];
        let at = all.iter().position(|e| e.tag == tag).unwrap();
        let mut path = vec![at];
        while let Some(p) = all[path[0]].parent { path.insert(0, p); }
        path.into_iter().fold(None, |parent: Option<style::Values>, e| Some(style::cascade(&sheets, &all, e, None, parent.as_ref(), width))).unwrap()
    }
    #[test]
    fn rules_decide() {
        let html = "<div id='a' class='x y'><p>1</p><p class='z'>2</p><b data-k='abc'>3</b></div>";
        let color = |css: &str, tag: &str| values(css, html, tag, 800.).get("color").cloned().unwrap_or_default();
        assert_eq!(color("p{color:red} .x p{color:blue} p{color:green}", "p"), "blue");
        assert_eq!(color("#a{color:red} .x.y{color:blue!important} div{color:green}", "div"), "blue");
        assert_eq!(color("div > p:first-child{color:red} p + p{color:blue}", "p"), "red");
        assert_eq!(color("b[data-k^=\"ab\"]{color:red} p ~ b:last-child{color:lime}", "b"), "lime");
        assert_eq!(color("div{color:red; & p{color:blue} .z{color:lime}}", "p"), "blue");
        assert_eq!(color(":root{--c:teal} p:not(.z):nth-child(odd){color:var(--c)}", "p"), "teal");
        assert_eq!(color("p{color:var(--none, var(--also, pink))}", "p"), "pink");
        assert_eq!(color("div{color:red} /* } */ p{color:;} p:hover{color:blue}", "p"), "");
        assert_eq!(color("@media (max-width:600px){p{color:red}} @media (min-width: 40em) and (max-width: 60rem){p{color:blue}}", "p"), "blue");
        assert_eq!(color("@media (width < 500px){p{color:red}} @media not (width < 500px){p{color:lime}} @keyframes a{from{color:red}}", "p"), "lime");
        assert_eq!(values("p{margin:1px 2px;border:1px solid red;border-top:0;flex:1}", html, "p", 800.)["margin-left"], "2px");
        assert_eq!(values("p{font:italic bold 12px/1.5 serif}", html, "p", 800.)["line-height"], "1.5");
        let u = Units { em: 10., rem: 16., wide: 1000., high: 500. };
        let px = |s: &str| length(s, &u).map(|l| l.px);
        assert_eq!([px("2rem"), px("clamp(1rem, 5vw, 2.6rem)"), px("calc(10px + 2 * 3em)"), px("max(1px, 2px, 1em)"), px("5"), px("0"), px("-3px")], [Some(32.), Some(41.6), Some(70.), Some(10.), None, Some(0.), Some(-3.)]);
        assert_eq!(length("calc(100% - 20px)", &u).map(|l| (l.part, l.px)), Some((1., -20.)));
    }
    #[test]
    fn finds_slips() {
        let lines = |css: &str| style::check(css).1.iter().map(|f| f.0).collect::<Vec<_>>();
        assert!(lines(SAMPLE).is_empty() && style::check(SAMPLE).0 > 30);
        assert_eq!(lines("a{\n b:'x\n}\n}\n/* c"), [2, 4, 5]);
        assert_eq!(lines("a { color: red;\nb { }"), [1]);
        assert!(lines("a{background:url(x'{.png);content:\"}\"}").is_empty());
    }
    #[test]
    fn draws_pages() {
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |_| {});
        let sheets = [style::rules(draw::PLAIN), style::rules(SAMPLE)];
        for en in [false, true] {
            for page in 0..3 {
                let all = style::page(body(page, en)).unwrap();
                let high: Vec<f32> = [375., 768., 1200.].iter().map(|w| { let p = draw::draw(&ctx, &all, &sheets, *w).unwrap(); assert!(p.shapes.len() > 20); p.size.y }).collect();
                assert!(high[0] > high[2] && high[2] > 200., "{page} {high:?}");
                assert!(draw::draw(&ctx, &all, &sheets[..1], 600.).unwrap().size.y > 300.);
                let html = document(page, "</STYLE><script>", en);
                assert!(!html.contains("</STYLE><script>") && html.contains("<\\/STYLE>"));
            }
        }
    }
    #[test]
    fn survives_any_css() {
        use rand::{Rng, SeedableRng};
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |_| {});
        let mut rng = rand::rngs::StdRng::seed_from_u64(11);
        let all = style::page(body(2, false)).unwrap();
        let bits = ["{", "}", ":", ";", "a", ".card", "p", "color", "display", "flex", "grid", "width", "-1px", "1e9px", "NaN", "100%", "calc(", ")", "var(--a)", "--a", "@media", "(min-width:1px)", "&", ",", ">", " ", "\n", "\"", "/*", "*/", "*", "repeat(auto-fit,minmax(0,1fr))", "grid-template-columns", "position", "absolute", "margin", "auto", "font-size", "0", "content", "::before", ":nth-child(-n+3)", "line-height", "linear-gradient(red,blue)", "background", "ž", "\\"];
        for _ in 0..1500 {
            let css: String = (0..rng.gen_range(0..60)).map(|_| bits[rng.gen_range(0..bits.len())]).collect();
            style::check(&css);
            let _ = draw::draw(&ctx, &all, &[style::rules(draw::PLAIN), style::rules(&css)], 500.);
        }
        let start = std::time::Instant::now();
        style::rules(&"a{".repeat(50_000));
        style::rules(&"(".repeat(200_000));
        style::check(&"/*".repeat(200_000));
        assert!(length(&"calc(".repeat(1000), &Units { em: 1., rem: 1., wide: 1., high: 1. }).is_none());
        assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    }
}
