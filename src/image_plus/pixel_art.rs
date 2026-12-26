//! Interactive pixel-art canvas with pencil, eraser, BFS flood fill, mirror X,
//! undo/redo history, and crisp nearest-neighbor PNG / multi-size ICO export.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Out, Plan, save_bytes, save_png, tr};
use crate::engine;
use image::{ImageFormat, Rgba, RgbaImage, imageops};
use std::{collections::VecDeque, io::Cursor, path::Path};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum DrawTool {
    #[default]
    Pencil,
    Eraser,
    Fill,
}

#[derive(Clone, Debug)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<[u8; 4]>,
    pub color: [u8; 4],
    pub tool: DrawTool,
    pub mirror_x: bool,
    pub show_grid: bool,
    undo: Vec<Vec<[u8; 4]>>,
    redo: Vec<Vec<[u8; 4]>>,
}

impl Default for Canvas {
    fn default() -> Self {
        Self::new(16, 16)
    }
}

impl Canvas {
    pub fn new(width: u32, height: u32) -> Self {
        let w = width.clamp(4, 64);
        let h = height.clamp(4, 64);
        Self {
            width: w,
            height: h,
            pixels: vec![[0, 0, 0, 0]; (w * h) as usize],
            color: [32, 160, 255, 255],
            tool: DrawTool::Pencil,
            mirror_x: false,
            show_grid: true,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn snapshot(&mut self) {
        if self.undo.len() >= 64 {
            self.undo.remove(0);
        }
        self.undo.push(self.pixels.clone());
        self.redo.clear();
    }

    pub fn undo(&mut self) -> bool {
        if let Some(prev) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.pixels, prev));
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self) -> bool {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.pixels, next));
            true
        } else {
            false
        }
    }

    pub fn clear(&mut self) {
        self.snapshot();
        self.pixels.fill([0, 0, 0, 0]);
    }

    fn set_px(&mut self, x: u32, y: u32, col: [u8; 4]) {
        if x < self.width && y < self.height {
            self.pixels[(y * self.width + x) as usize] = col;
            if self.mirror_x {
                let mx = self.width - 1 - x;
                self.pixels[(y * self.width + mx) as usize] = col;
            }
        }
    }

    pub fn apply_at(&mut self, x: u32, y: u32, record_undo: bool) {
        if x >= self.width || y >= self.height {
            return;
        }
        if record_undo {
            self.snapshot();
        }
        match self.tool {
            DrawTool::Pencil => self.set_px(x, y, self.color),
            DrawTool::Eraser => self.set_px(x, y, [0, 0, 0, 0]),
            DrawTool::Fill => {
                let target = self.pixels[(y * self.width + x) as usize];
                let fill = self.color;
                if target == fill {
                    return;
                }
                let mut q = VecDeque::new();
                q.push_back((x, y));
                while let Some((cx, cy)) = q.pop_front() {
                    let idx = (cy * self.width + cx) as usize;
                    if self.pixels[idx] != target {
                        continue;
                    }
                    self.pixels[idx] = fill;
                    if cx > 0 { q.push_back((cx - 1, cy)); }
                    if cx + 1 < self.width { q.push_back((cx + 1, cy)); }
                    if cy > 0 { q.push_back((cx, cy - 1)); }
                    if cy + 1 < self.height { q.push_back((cx, cy + 1)); }
                }
            }
        }
    }

    pub fn to_rgba(&self, scale: u32) -> RgbaImage {
        let mut base = RgbaImage::new(self.width, self.height);
        for y in 0..self.height {
            for x in 0..self.width {
                base.put_pixel(x, y, Rgba(self.pixels[(y * self.width + x) as usize]));
            }
        }
        let s = scale.clamp(1, 64);
        if s == 1 {
            base
        } else {
            imageops::resize(&base, self.width * s, self.height * s, imageops::FilterType::Nearest)
        }
    }
}

/// Encodes a multi-size PNG-in-ICO file (`16`, `32`, `48`, `256` px).
pub fn encode_png_ico(src: &RgbaImage, sizes: &[u32]) -> Result<Vec<u8>, String> {
    let mut payloads = Vec::with_capacity(sizes.len());
    for &sz in sizes {
        let resized = imageops::resize(src, sz, sz, imageops::FilterType::Nearest);
        let mut buf = Vec::new();
        resized.write_to(&mut Cursor::new(&mut buf), ImageFormat::Png).map_err(engine::err)?;
        payloads.push((sz, buf));
    }
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type = ICO
    out.extend_from_slice(&(payloads.len() as u16).to_le_bytes());
    let mut offset = 6u32 + 16u32 * payloads.len() as u32;
    for (sz, data) in &payloads {
        out.push(if *sz >= 256 { 0 } else { *sz as u8 });
        out.push(if *sz >= 256 { 0 } else { *sz as u8 });
        out.push(0); // colors
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bpp
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset = offset.saturating_add(data.len() as u32);
    }
    for (_, data) in payloads {
        out.extend_from_slice(&data);
    }
    Ok(out)
}

pub fn run(plan: &Plan, output: &Path, en: bool) -> Result<Out, String> {
    let img = plan.pixel_canvas.to_rgba(plan.pixel_export_scale);
    if plan.pixel_export_ico {
        let base = plan.pixel_canvas.to_rgba(1);
        let ico = encode_png_ico(&base, &[16, 32, 48, 256])?;
        let saved = save_bytes(&ico, "pixel-art", "ico", output)?;
        Ok(Out {
            text: format!("ICO (16/32/48/256 px, {} B)", ico.len()),
            note: tr(en, "ICO uloženo", "ICO saved"),
            extension: "ico",
            files: vec![saved],
            preview: Some(img),
            ..Default::default()
        })
    } else {
        let saved = save_png(&img, "pixel-art", output)?;
        Ok(Out {
            text: format!("PNG {}×{} px", img.width(), img.height()),
            note: format!("{}×{} px", img.width(), img.height()),
            extension: "png",
            files: vec![saved],
            preview: Some(img),
            ..Default::default()
        })
    }
}
