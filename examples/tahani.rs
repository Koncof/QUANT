#![allow(dead_code)]
// Photographs every action of the offline tools, for looking them over.
// ukaz <cs|en> <width> <folder> [tool...]
use eframe::egui::{self, Color32, Context, CursorIcon, FontId, Stroke, vec2};
use std::{fs, path::PathBuf, process::Command};
#[allow(dead_code)]
const TEXT: Color32 = Color32::from_rgb(247, 247, 250);
const PANEL: Color32 = Color32::from_rgb(19, 19, 22);
const BG: Color32 = Color32::from_rgb(11, 11, 14);
const FIELD: Color32 = Color32::from_rgb(25, 25, 29);
const LINE: Color32 = Color32::from_rgb(40, 40, 46);
const ACCENT: Color32 = Color32::from_rgb(96, 229, 160);
fn fonts(ctx: &Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut names = fonts.families[&egui::FontFamily::Proportional].clone();
    names.push("Hack".into());
    for (family, name, style) in [
        (egui::FontFamily::Proportional, "regular", "regular"),
        (egui::FontFamily::Name("bold".into()), "bold", "semibold"),
    ] {
        let mut names = names.clone();
        if let Some(data) = system_font(style) {
            fonts.font_data.insert(name.into(), data.into());
            names.insert(0, name.into());
        }
        fonts.families.insert(family, names);
    }
    ctx.set_fonts(fonts);
}
fn system_font(style: &str) -> Option<egui::FontData> {
    let out = quant::engine::hidden(Command::new("fc-match"))
        .args(["-f", "%{index}\n%{file}"])
        .arg(format!("Inter,Noto Sans,DejaVu Sans,sans-serif:{style}"))
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let (index, file) = text.split_once('\n')?;
    // The high bits name an instance of a variable font.
    let index = index.parse::<u32>().ok()? & 0xffff;
    let bytes = fs::read(file).ok()?;
    // egui panics on fonts it cannot parse.
    ab_glyph::FontRef::try_from_slice_and_index(&bytes, index).ok()?;
    let mut data = egui::FontData::from_owned(bytes);
    data.index = index;
    Some(data)
}
fn setup(ctx: &Context) {
    let mut style = egui::Style::default();
    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.override_text_color = Some(TEXT);
    v.interact_cursor = Some(CursorIcon::PointingHand);
    v.window_fill = PANEL;
    v.panel_fill = BG;
    v.extreme_bg_color = FIELD;
    v.faint_bg_color = FIELD;
    v.selection.bg_fill = Color32::from_rgb(31, 74, 55);
    v.selection.stroke = Stroke::new(1.0_f32, TEXT);
    v.widgets.inactive.weak_bg_fill = FIELD;
    v.widgets.inactive.bg_fill = FIELD;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, LINE);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(41, 41, 46);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(74, 74, 84));
    v.widgets.active.weak_bg_fill = Color32::from_rgb(51, 51, 59);
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(95, 95, 107));
    v.widgets.open.weak_bg_fill = Color32::from_rgb(37, 37, 43);
    v.widgets.open.bg_stroke = v.widgets.hovered.bg_stroke;
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
        &mut v.widgets.noninteractive,
    ] {
        w.corner_radius = egui::CornerRadius::same(9);
        w.expansion = 0.;
    }
    // Slider rails and check boxes have to stand out from the panel.
    v.slider_trailing_fill = true;
    v.widgets.inactive.bg_fill = Color32::from_rgb(52, 52, 61);
    v.widgets.hovered.bg_fill = Color32::from_rgb(66, 66, 77);
    v.hyperlink_color = TEXT;
    style.text_styles.insert(
        egui::TextStyle::Body,
        FontId::proportional(14.),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        FontId::proportional(14.),
    );
    style.spacing.item_spacing = vec2(8., 8.);
    style.spacing.button_padding = vec2(10., 6.);
    style.spacing.interact_size.y = 32.;
    style.animation_time = 0.13;
    // Reserve a gutter for scroll bars so they never slide over tool rows,
    // result buttons or the Windows badge when hovered.
    let scroll = &mut style.spacing.scroll;
    scroll.floating = true;
    scroll.floating_allocated_width = 12.0;
    scroll.bar_width = 8.0;
    scroll.floating_width = 5.0;
    scroll.handle_min_length = 28.0;
    scroll.foreground_color = true;
    scroll.dormant_background_opacity = 0.0;
    scroll.active_background_opacity = 0.0;
    scroll.interact_background_opacity = 0.0;
    scroll.dormant_handle_opacity = 0.45;
    scroll.active_handle_opacity = 0.65;
    scroll.interact_handle_opacity = 1.0;
    ctx.set_style(style);
    fonts(ctx);
}

/// Drops a file on a tool and moves the mouse, then takes a picture:
/// `tahani <cs|en> <tool> <index> <file> <out.png> [x,y>x,y ...]`, a point alone is a click.
struct Show {
    kit: quant::kit::Kit,
    en: bool,
    found: &'static quant::kit::Found,
    file: PathBuf,
    out: PathBuf,
    moves: Vec<Vec<egui::Pos2>>,
    frame: u32,
    /// Frames without work, after them the next step comes.
    quiet: u32,
    step: usize,
    asked: bool,
}
impl eframe::App for Show {
    fn raw_input_hook(&mut self, _: &Context, input: &mut egui::RawInput) {
        self.frame += 1;
        if self.frame == 4 && self.file.exists() {
            input.dropped_files.push(egui::DroppedFile { path: Some(self.file.clone()), ..Default::default() });
        }
        let still = std::env::var("KLID").is_ok();
        if self.frame < if still { 120 } else { 40 } || self.kit.active() && !still {
            return;
        }
        self.quiet += 1;
        let Some(points) = self.moves.get(self.step) else { return };
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        let last = points[points.len() - 1];
        match self.quiet {
            10 => input.events.push(egui::Event::PointerMoved(points[0])),
            12 => input.events.push(button(points[0], true)),
            13..=22 if points.len() > 1 => {
                let t = (self.quiet - 12) as f32 / 10. * (points.len() - 1) as f32;
                let i = (t as usize).min(points.len() - 2);
                input.events.push(egui::Event::PointerMoved(points[i].lerp(points[i + 1], t - i as f32)));
            }
            24 => input.events.push(button(last, false)),
            30 => (self.step, self.quiet) = (self.step + 1, 0),
            _ => {}
        }
    }
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        if self.frame <= 2 {
            setup(ctx);
            fonts(ctx);
            self.kit.open(self.found);
        } else {
            egui::CentralPanel::default().frame(egui::Frame::new().fill(PANEL).inner_margin(18)).show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.kit.ui(ui, self.en, ACCENT, std::path::Path::new("/o/vystup"), self.found.tool));
            });
        }
        for event in ctx.input(|i| i.raw.events.clone()) {
            if let egui::Event::Screenshot { image, .. } = event {
                let pixels: Vec<u8> = image.pixels.iter().flat_map(|p| [p.r(), p.g(), p.b()]).collect();
                image::save_buffer(&self.out, &pixels, image.width() as u32, image.height() as u32, image::ColorType::Rgb8).unwrap();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if self.step >= self.moves.len() && self.quiet > std::env::var("KLID").map_or(60, |k| k.parse().unwrap()) && !self.asked {
            self.asked = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(12));
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let index: usize = args[2].parse().unwrap();
    let found = quant::kit::actions().find(|f| f.tool == args[1] && f.index == index && std::env::var("MODUL").map_or(true, |m| m.is_empty() || m == f.module)).unwrap();
    let point = |s: &str| { let (x, y) = s.split_once(',').unwrap(); egui::pos2(x.parse().unwrap(), y.parse().unwrap()) };
    let moves = args[5..].iter().map(|m| m.split('>').map(point).collect()).collect();
    let size: Vec<f32> = std::env::var("OKNO").map_or(vec![900., 1250.], |s| s.split('x').map(|n| n.parse().unwrap()).collect());
    let show = Show { kit: Default::default(), en: args[0] == "en", found, file: (&args[3]).into(), out: (&args[4]).into(), moves, frame: 0, quiet: 0, step: 0, asked: false };
    let options = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_title("UKAZ").with_inner_size([size[0], size[1]]), vsync: false, ..Default::default() };
    eframe::run_native("UKAZ", options, Box::new(|_| Ok(Box::new(show))))
}
