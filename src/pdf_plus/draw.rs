//! Text, highlights and shapes that the mouse puts on a page.
use super::{Out, Plan, check_cancel, open_pdf, save_doc, stem_of, tr};
use crate::pdf_edit::{font, shapes};
use std::{collections::BTreeSet, path::Path, sync::atomic::AtomicBool};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Pen {
    #[default]
    Text,
    Highlight,
    Free,
    Line,
    Arrow,
    Frame,
    Circle,
    White,
}
pub const PENS: [(Pen, &str, &str); 8] = [
    (Pen::Text, "Text", "Text"),
    (Pen::Highlight, "Zvýraznění", "Highlight"),
    (Pen::Free, "Kreslení", "Drawing"),
    (Pen::Line, "Čára", "Line"),
    (Pen::Arrow, "Šipka", "Arrow"),
    (Pen::Frame, "Rámeček", "Frame"),
    (Pen::Circle, "Elipsa", "Ellipse"),
    (Pen::White, "Zabílení", "Whiteout"),
];

/// One thing on a page. Points go from 0 to 1 from its top left corner.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mark {
    pub page: u32,
    pub pen: Pen,
    pub points: Vec<(f32, f32)>,
    pub text: String,
    pub color: [u8; 3],
    /// Height of letters or width of a line in points.
    pub size: f32,
}

/// Both ends of an arrow head for a line from `a` to `b`.
pub fn head(a: (f32, f32), b: (f32, f32), size: f32) -> [(f32, f32); 2] {
    let angle = (b.1 - a.1).atan2(b.0 - a.0);
    [0.45, -0.45].map(|turn: f32| (b.0 - size * (angle + turn).cos(), b.1 - size * (angle + turn).sin()))
}

/// Commands for a page of this size, from its bottom left corner.
fn commands(mark: &Mark, w: f32, h: f32, font: &ab_glyph::FontArc) -> String {
    let at = |p: &(f32, f32)| (p.0 * w, (1. - p.1) * h);
    let [r, g, b] = mark.color.map(|c| f32::from(c) / 255.);
    let points: Vec<_> = mark.points.iter().map(at).collect();
    let (Some(&a), Some(&z)) = (points.first(), points.last()) else { return String::new() };
    let (x, y, bw, bh) = (a.0.min(z.0), a.1.min(z.1), (a.0 - z.0).abs(), (a.1 - z.1).abs());
    let pen = format!("{r:.3} {g:.3} {b:.3} rg {r:.3} {g:.3} {b:.3} RG {:.2} w 1 J 1 j", mark.size);
    let path = |all: &[(f32, f32)]| all.iter().enumerate().map(|(i, p)| format!("{:.2} {:.2} {} ", p.0, p.1, if i == 0 { 'm' } else { 'l' })).collect::<String>();
    match mark.pen {
        Pen::Text => {
            let rows = mark.text.lines().enumerate().map(|(i, row)| {
                let (drawing, _) = shapes(font, row);
                format!("q {0:.2} 0 0 {0:.2} {1:.2} {2:.2} cm\n{drawing}\nQ\n", mark.size, a.0, a.1 - mark.size * (0.95 + 1.25 * i as f32))
            });
            format!("{pen}\n{}", rows.collect::<String>())
        }
        Pen::Highlight => format!("{pen} {x:.2} {y:.2} {bw:.2} {bh:.2} re f"),
        Pen::White => format!("1 g {x:.2} {y:.2} {bw:.2} {bh:.2} re f"),
        Pen::Frame => format!("{pen} {x:.2} {y:.2} {bw:.2} {bh:.2} re S"),
        // One click leaves a dot.
        Pen::Free if points.len() == 1 => format!("{pen} {0:.2} {1:.2} m {0:.2} {1:.2} l S", a.0, a.1),
        Pen::Free | Pen::Line => format!("{pen} {}S", path(&points)),
        Pen::Arrow => {
            let [left, right] = head(a, z, (mark.size * 4.).max(9.));
            format!("{pen} {}{}S", path(&[a, z]), path(&[left, z, right]))
        }
        Pen::Circle => {
            let (cx, cy, rx, ry) = (x + bw / 2., y + bh / 2., bw / 2., bh / 2.);
            let k = 0.552_284_8;
            let mut out = format!("{pen} {:.2} {cy:.2} m ", cx + rx);
            for [(ax, ay), (bx, by), (ex, ey)] in [[(1., k), (k, 1.), (0., 1.)], [(-k, 1.), (-1., k), (-1., 0.)], [(-1., -k), (-k, -1.), (0., -1.)], [(k, -1.), (1., -k), (1., 0.)]] {
                out += &format!("{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c ", cx + ax * rx, cy + ay * ry, cx + bx * rx, cy + by * ry, cx + ex * rx, cy + ey * ry);
            }
            out + "S"
        }
    }
}

pub fn run(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    let path = plan.files.first().ok_or_else(|| tr(en, "Vyber PDF soubor.", "Select a PDF file."))?;
    let marks: Vec<&Mark> = plan.marks.iter().filter(|m| !m.points.is_empty() && (m.pen != Pen::Text || !m.text.trim().is_empty())).collect();
    if marks.is_empty() {
        return Err(tr(en, "Na stránce zatím nic není. Vyber nástroj a klikni nebo táhni myší.", "There is nothing on the page yet. Choose a tool and click or drag the mouse."));
    }
    let font = font()?;
    use ab_glyph::Font;
    if let Some(c) = marks.iter().filter(|m| m.pen == Pen::Text).flat_map(|m| m.text.chars()).find(|c| !c.is_whitespace() && font.glyph_id(*c).0 == 0) {
        return Err(format!("{} {c}", tr(en, "Tenhle znak písmo neumí:", "The font lacks this character:")));
    }
    let mut doc = open_pdf(path, &plan.password, en)?;
    let pages = doc.get_pages();
    for mark in &marks {
        check_cancel(cancel, en)?;
        let Some(id) = pages.get(&mark.page) else { continue };
        let alpha = if mark.pen == Pen::Highlight { 0.38 } else { 1. };
        crate::pdf_edit::sketch(&mut doc, *id, alpha, |w, h| commands(mark, w, h, &font)).map_err(|e| crate::pdf_edit::explain(en, &e))?;
    }
    let used: BTreeSet<u32> = marks.iter().map(|m| m.page).collect();
    let saved = save_doc(&mut doc, &format!("{} - {}", stem_of(path), tr(en, "upravené", "edited")), output)?;
    Ok(Out {
        note: format!("{}: {} · {}: {}", tr(en, "Přidáno", "Added"), marks.len(), tr(en, "stránek", "pages"), used.len()),
        extension: "pdf",
        files: vec![saved],
        ..Default::default()
    })
}
