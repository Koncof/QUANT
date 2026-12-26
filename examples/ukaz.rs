//! Photographs every action of the offline tools, for looking them over.
//! ukaz <cs|en> <width> <folder> [tool...]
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

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let en = args[0] == "en";
    let width: f32 = args[1].parse().unwrap();
    let dir = PathBuf::from(&args[2]);
    fs::create_dir_all(&dir).unwrap();
    let only = args[3..].to_vec();
    let list: Vec<_> = quant::kit::actions().filter(|f| !matches!(f.tool, "pdfedit" | "textedit" | "dataedit" | "markdown")).filter(|f| only.is_empty() || only.iter().any(|t| t == f.tool)).collect();
    // More processes share the work, each takes its part.
    let part: Vec<usize> = std::env::var("CAST").map_or(vec![0, 1], |s| s.split('/').map(|n| n.parse().unwrap()).collect());
    let size = list.len().div_ceil(part[1]);
    let first = (part[0] * size).min(list.len());
    let list = list[first..(first + size).min(list.len())].to_vec();
    let mut kit = quant::kit::Kit::default();
    let (mut at, mut frame, mut asked) = (0, 0, false);
    let mut ready = false;
    let options = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_title("UKAZ").with_inner_size([width, 720.]), vsync: false, ..Default::default() };
    eframe::run_simple_native("UKAZ", options, move |ctx, _| {
        if !ready {
            setup(ctx);
            fonts(ctx);
            ready = true;
            ctx.request_repaint();
            return;
        }
        let shot = ctx.input(|i| i.raw.events.iter().find_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None }));
        if let Some(image) = shot {
            let f = list[at];
            let pixels: Vec<u8> = image.pixels.iter().flat_map(|p| [p.r(), p.g(), p.b()]).collect();
            let name = dir.join(format!("{:03}-{}-{}.png", first + at, f.tool, f.index));
            image::save_buffer(name, &pixels, image.width() as u32, image.height() as u32, image::ColorType::Rgb8).unwrap();
            at += 1;
            frame = 0;
            asked = false;
        }
        let Some(f) = list.get(at) else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        };
        if frame == 0 {
            kit = Default::default();
            kit.open(f);
        }
        frame += 1;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(PANEL).inner_margin(18)).show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| kit.ui(ui, en, ACCENT, std::path::Path::new("/tmp/vystup"), f.tool));
        });
        if frame > 4 && !asked && (!kit.active() || frame > 400) {
            asked = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        ctx.request_repaint();
    })
}
