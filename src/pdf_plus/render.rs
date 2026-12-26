//! PDF page rendering and positioned text-run extraction.
//! Uses the same native renderers as `src/document.rs` (`Windows.Data.Pdf` on
//! Windows, Poppler `pdftoppm` on Linux) when available, otherwise `hayro`.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::engine::{check, err};
use image::RgbaImage;
use lopdf::{Document, ObjectId};
use std::{
    path::Path,
    sync::atomic::AtomicBool,
};

/// A positioned text span in PDF user space (origin bottom-left, points).
#[derive(Clone, Debug)]
pub struct TextRun {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Pieces of text with their place: a line, or its part between wide gaps.
/// `x` and `y` are along and across the direction of the text.
pub fn extract_page_runs(doc: &Document, page_id: ObjectId) -> Vec<TextRun> {
    use crate::pdf_text::{length, lines, place};
    let mut out: Vec<TextRun> = Vec::new();
    for line in lines(&crate::pdf_text::glyphs(doc, page_id)) {
        let mut end = None;
        for (g, space) in line.glyphs.iter().zip(&line.spaces) {
            let (middle, across) = place(g);
            let (start, stop) = (middle - length(g) / 2., middle + length(g) / 2.);
            let near = end.is_some_and(|e: f32| start - e < g.size * 0.9);
            match out.last_mut().filter(|_| near) {
                Some(run) => {
                    if *space && !run.text.ends_with(' ') {
                        run.text.push(' ');
                    }
                    run.text += &g.text;
                    run.width = stop - run.x;
                    run.height = run.height.max(g.size);
                }
                // The middle of a letter is a third of its size over the baseline.
                None => out.push(TextRun { text: g.text.clone(), x: start, y: across - g.size * 0.335, width: stop - start, height: g.size }),
            }
            end = Some(stop);
        }
    }
    out.retain(|r| !r.text.trim().is_empty());
    out
}

pub fn extract_page_text(doc: &Document, page_id: ObjectId) -> String {
    crate::pdf_text::text(doc, page_id)
}

/// Renders a single PDF page to RGBA pixels: uses Poppler (`pdftoppm`) on Linux
/// or `Windows.Data.Pdf` on Windows. Where Poppler is not installed, the page is
/// drawn by `hayro` right here.
pub fn render_page(
    pdf_path: &Path,
    doc: &Document,
    page_num: u32,
    dpi: u32,
    cancel: &AtomicBool,
) -> Result<RgbaImage, String> {
    check(cancel)?;
    let dpi = dpi.clamp(72, 300);
    // The system renderers cannot ask for a password.
    let mut open = None;
    if locked(pdf_path) {
        let mut copy = tempfile::Builder::new().suffix(".pdf").tempfile().map_err(err)?;
        let mut plain = doc.clone();
        plain.save_to(&mut copy).map_err(err)?;
        open = Some(copy);
    }
    let path = open.as_ref().map_or(pdf_path, |f| f.path());
    #[cfg(windows)]
    let drawn = render_page_windows(path, page_num, dpi, cancel);
    #[cfg(not(windows))]
    let drawn = render_page_poppler(path, page_num, dpi, cancel);
    match drawn {
        // Without Poppler the page is drawn here.
        Err(e) if e == "paper-poppler" => render_page_own(std::fs::read(path).map_err(err)?, page_num, dpi as f32 / 72.),
        drawn => drawn,
    }
}
/// Whether the file is encrypted. Only the end of the file tells.
fn locked(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else { return false };
    let mut data = Vec::new();
    let _ = file.seek(SeekFrom::End(0));
    let size = file.stream_position().unwrap_or(0);
    // A linearized file has its trailer at the start.
    for from in [0, size.saturating_sub(4096)] {
        if file.seek(SeekFrom::Start(from)).is_ok() {
            let _ = (&mut file).take(4096).read_to_end(&mut data);
        }
    }
    data.windows(8).any(|w| w == b"/Encrypt") || Document::load(path).is_ok_and(|d| d.is_encrypted() || d.trailer.has(b"Encrypt"))
}

#[cfg(not(windows))]
fn render_page_poppler(pdf_path: &Path, page_num: u32, dpi: u32, cancel: &AtomicBool) -> Result<RgbaImage, String> {
    let dir = tempfile::tempdir().map_err(err)?;
    let prefix = dir.path().join("page");
    let mut cmd = crate::document::command("pdftoppm", "paper-poppler")?;
    // Without `-cropbox` the picture has the size of the whole sheet.
    cmd.args(["-png", "-cropbox", "-r", &dpi.to_string(), "-f", &page_num.to_string(), "-l", &page_num.to_string(), "-singlefile"])
        .arg(pdf_path)
        .arg(&prefix);
    crate::engine::run(cmd, dir.path(), cancel)?;
    let png = dir.path().join("page.png");
    let img = image::open(png).map_err(err)?.into_rgba8();
    Ok(img)
}

#[cfg(windows)]
fn render_page_windows(pdf_path: &Path, page_num: u32, dpi: u32, cancel: &AtomicBool) -> Result<RgbaImage, String> {
    use windows::{
        Data::Pdf::{PdfDocument, PdfPageRenderOptions},
        Storage::{
            StorageFile,
            Streams::{DataReader, InMemoryRandomAccessStream},
        },
        core::HSTRING,
    };
    check(cancel)?;
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(pdf_path.as_os_str()))
        .map_err(err)?
        .join()
        .map_err(err)?;
    let pdf = PdfDocument::LoadFromFileAsync(&file).map_err(err)?.join().map_err(err)?;
    let page = pdf.GetPage(page_num.saturating_sub(1)).map_err(err)?;
    let size = page.Size().map_err(err)?;
    let scale = dpi as f64 / 96.0;
    let options = PdfPageRenderOptions::new().map_err(err)?;
    options.SetDestinationWidth((f64::from(size.Width) * scale).max(1.) as u32).map_err(err)?;
    options.SetDestinationHeight((f64::from(size.Height) * scale).max(1.) as u32).map_err(err)?;
    let stream = InMemoryRandomAccessStream::new().map_err(err)?;
    page.RenderWithOptionsToStreamAsync(&stream, &options).map_err(err)?.join().map_err(err)?;
    let mut data = vec![0u8; stream.Size().map_err(err)? as usize];
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0).map_err(err)?).map_err(err)?;
    reader.LoadAsync(data.len() as u32).map_err(err)?.join().map_err(err)?;
    reader.ReadBytes(&mut data).map_err(err)?;
    image::load_from_memory(&data).map(|i| i.into_rgba8()).map_err(err)
}

/// Draws a page without any other program. The pictures of both ways are
/// compared by a test, small differences are in the edges of letters.
pub(crate) fn render_page_own(data: Vec<u8>, page_num: u32, scale: f32) -> Result<RgbaImage, String> {
    use hayro::{PixmapSettings, RenderCache, RenderSettings, hayro_interpret::InterpreterSettings, hayro_syntax::Pdf, vello_cpu::color::palette::css::WHITE};
    let draw = || {
        let pdf = Pdf::new(data).ok()?;
        let page = pdf.pages().iter().nth(page_num.checked_sub(1)? as usize)?;
        let (w, h) = page.render_dimensions();
        // The size of a picture is kept in 16 bits.
        let scale = scale.min(16_000. / w.max(h).max(1.));
        // The library cuts the fraction off, a hair more keeps whole pixels.
        let side = |x: f32| ((x * scale).round().max(1.) + 0.01) / x.max(0.01);
        let settings = PixmapSettings { x_scale: side(w), y_scale: side(h), bg_color: WHITE };
        let map = hayro::render(page, &RenderCache::new(), &InterpreterSettings::default(), &RenderSettings::default(), &settings);
        let (w, h) = (u32::from(map.width()), u32::from(map.height()));
        let pixels = map.data_as_u8_slice().to_vec();
        RgbaImage::from_raw(w, h, pixels)
    };
    // A damaged file must not close the whole app.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(draw)).ok().flatten().ok_or_else(|| "paper-open".into())
}
