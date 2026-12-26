use super::*;
use image::{Rgba, RgbaImage};
use std::sync::atomic::AtomicBool;

fn sample_photo(w: u32, h: u32) -> RgbaImage {
    RgbaImage::from_fn(w, h, |x, y| {
        let r = ((x * 255) / w.max(1)) as u8;
        let g = ((y * 255) / h.max(1)) as u8;
        let b = 128u8;
        Rgba([r, g, b, 255])
    })
}

#[test]
fn svg_trace_lut_dither_halftone_solarize_histogram_denoise() {
    let dir = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);

    // Mono black square inside white image -> SVG path
    let mut mono = RgbaImage::from_pixel(64, 64, Rgba([255, 255, 255, 255]));
    for y in 16..48 {
        for x in 16..48 {
            mono.put_pixel(x, y, Rgba([10, 10, 10, 255]));
        }
    }
    let mp = dir.path().join("mono.png");
    mono.save(&mp).unwrap();
    let svg_out = apply(&Plan { action: Action::SvgTrace, files: vec![mp], ..Default::default() }, dir.path(), false, &cancel).unwrap();
    let svg_txt = fs::read_to_string(&svg_out.files[0]).unwrap();
    assert!(svg_txt.contains("<svg") && svg_txt.contains("<path"));
    assert!(svg_out.preview.is_some());

    // .cube LUT parsing and identity check
    let id_cube = "TITLE \"Identity\"\nLUT_3D_SIZE 2\n\
        0 0 0\n1 0 0\n0 1 0\n1 1 0\n\
        0 0 1\n1 0 1\n0 1 1\n1 1 1\n";
    let lut = color::parse_cube_lut(id_cube).unwrap();
    let photo = sample_photo(48, 36);
    let graded = color::apply_lut(&photo, &lut, 1.0);
    assert_eq!(graded.get_pixel(12, 18), photo.get_pixel(12, 18));
    // Reject NaN/Infinity/wrong row count
    assert!(color::parse_cube_lut("LUT_3D_SIZE 2\n0 0 0\n1e999 0 0").is_err());

    let pp = dir.path().join("photo.png");
    photo.save(&pp).unwrap();
    for act in [Action::CubeLut, Action::Dither, Action::Halftone, Action::Solarize, Action::HistogramLevels, Action::Denoise] {
        let out = apply(&Plan { action: act, files: vec![pp.clone()], ..Default::default() }, dir.path(), false, &cancel).unwrap();
        assert_eq!(out.files.len(), 1);
    }
    // Check dithering mono strictly emits black/white
    let dith = effects::apply_dither(&photo, DitherMethod::FloydSteinberg, DitherPalette::Mono);
    for p in dith.pixels() {
        assert!(p.0 == [0, 0, 0, 255] || p.0 == [255, 255, 255, 255]);
    }
    // Check Bayer 4x4 too
    let bayer = effects::apply_dither(&photo, DitherMethod::Bayer4, DitherPalette::Gray4);
    assert_eq!(bayer.dimensions(), photo.dimensions());
}

#[test]
fn signature_color_blindness_diff_and_poster() {
    let dir = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);

    // Paper photo with shaded gradient and dark signature stroke
    let mut sig = RgbaImage::from_fn(200, 100, |x, _| {
        let shade = (220 - (x / 5)) as u8;
        Rgba([shade, shade, shade, 255])
    });
    for x in 40..160 {
        sig.put_pixel(x, 50, Rgba([15, 20, 40, 255]));
        sig.put_pixel(x, 51, Rgba([15, 20, 40, 255]));
    }
    let sp = dir.path().join("sig.png");
    sig.save(&sp).unwrap();
    let (cut, ink_px) = effects::extract_signature(&sig, 0.55, true, true, 8);
    assert!(ink_px >= 100);
    assert!(cut.get_pixel(0, 0)[3] == 0);
    assert!(cut.width() < 200);

    // Color-blindness sheet
    let p1 = dir.path().join("a.png");
    let p2 = dir.path().join("b.png");
    let img_a = sample_photo(64, 48);
    let mut img_b = img_a.clone();
    img_b.put_pixel(10, 10, Rgba([255, 255, 255, 255]));
    img_a.save(&p1).unwrap();
    img_b.save(&p2).unwrap();

    let cvd = apply(&Plan { action: Action::ColorBlindness, files: vec![p1.clone()], ..Default::default() }, dir.path(), false, &cancel).unwrap();
    assert!(cvd.files[0].is_file());

    let diff = apply(&Plan { action: Action::ImageDiff, files: vec![p1.clone()], other_file: Some(p2), diff_tolerance_pct: 2.0, ..Default::default() }, dir.path(), false, &cancel).unwrap();
    assert!(diff.text.contains("px"));

    // Poster splitter -> 400mm wide portrait A4 -> multi-page PDF
    let poster = apply(&Plan { action: Action::PosterSplitter, files: vec![p1], poster_width_mm: 400.0, ..Default::default() }, dir.path(), false, &cancel).unwrap();
    assert!(lopdf::Document::load(&poster.files[0]).unwrap().get_pages().len() >= 2);
}

#[test]
fn gif_pixel_art_and_steganography_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);

    // GIF text animation -> optimize -> reverse
    let gif_out = apply(
        &Plan {
            action: Action::GifText,
            gif_text: "Ahoj světe".into(),
            gif_duration_frames: 6,
            gif_fps: 6,
            ..Default::default()
        },
        dir.path(),
        false,
        &cancel,
    )
    .unwrap();
    let opt = apply(&Plan { action: Action::GifOptimize, files: gif_out.files.clone(), gif_max_width: 200, gif_drop_step: 2, ..Default::default() }, dir.path(), false, &cancel).unwrap();
    assert!(opt.files[0].is_file());
    let rev = apply(&Plan { action: Action::GifReverseLoop, files: gif_out.files, gif_loop_mode: GifLoopMode::PingPong, ..Default::default() }, dir.path(), false, &cancel).unwrap();
    assert!(rev.files[0].is_file());

    // Pixel art draw, fill, undo, export PNG & ICO
    let mut canvas = pixel_art::Canvas::new(16, 16);
    canvas.color = [255, 0, 0, 255];
    canvas.tool = pixel_art::DrawTool::Pencil;
    canvas.apply_at(0, 0, true);
    canvas.tool = pixel_art::DrawTool::Fill;
    canvas.apply_at(5, 5, true);
    assert_eq!(canvas.pixels[0], [255, 0, 0, 255]);
    assert!(canvas.undo());
    assert_eq!(canvas.pixels[5 * 16 + 5], [0, 0, 0, 0]);
    let ico_out = apply(&Plan { action: Action::PixelArt, pixel_canvas: canvas, pixel_export_ico: true, ..Default::default() }, dir.path(), false, &cancel).unwrap();
    assert_eq!(&fs::read(&ico_out.files[0]).unwrap()[..4], &[0, 0, 1, 0]);

    // LSB steganography round-trip + mandatory warning
    let cover = dir.path().join("cover.png");
    sample_photo(80, 60).save(&cover).unwrap();
    let hidden = apply(
        &Plan {
            action: Action::StegoHide,
            files: vec![cover],
            stego_message: "Tajná zpráva: příšerně žluťoučký!".into(),
            ..Default::default()
        },
        dir.path(),
        false,
        &cancel,
    )
    .unwrap();
    assert!(hidden.warning.as_deref().unwrap_or("").contains("NENÍ šifrování"));
    let revealed = apply(&Plan { action: Action::StegoReveal, files: hidden.files, ..Default::default() }, dir.path(), false, &cancel).unwrap();
    assert_eq!(revealed.text, "Tajná zpráva: příšerně žluťoučký!");
    assert!(revealed.warning.as_deref().unwrap_or("").contains("NENÍ šifrování"));
}

#[test]
fn weird_inputs_never_panic() {
    let tiny = RgbaImage::from_pixel(1, 1, Rgba([0, 0, 0, 0]));
    assert!(stego::hide_text(&tiny, "x").is_err());
    assert!(stego::reveal_text(&tiny).is_err());
    assert!(!trace::trace_image_to_svg(&tiny, 128, false, 50.0, "#000", None).is_empty());
    let _ = effects::apply_median_denoise(&tiny, 3);
    let _ = color::parse_cube_lut("");
    let _ = color::parse_cube_lut("LUT_3D_SIZE 999999");
}

#[test]
fn part_c_background_exif_signature_dpi_quote_and_avif_heic() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let cancel = AtomicBool::new(false);

    // Prepare tiny PNG and JPEG.
    let src_png = dir.path().join("src.png");
    let src_jpg = dir.path().join("src.jpg");
    let img = RgbaImage::from_pixel(40, 20, Rgba([220, 80, 40, 255]));
    img.save(&src_png).unwrap();
    image::DynamicImage::ImageRgba8(img).to_rgb8().save(&src_jpg).unwrap();

    // AddBackground (padding 25% of shorter side 20 = 5px each side -> 50x30)
    let bg = apply(
        &Plan { action: Action::AddBackground, files: vec![src_png.clone()], bg_mode: extras::BgMode::Solid, bg_padding_pct: 25.0, bg_color1: "#112233".into(), ..Default::default() },
        &out, true, &cancel,
    ).unwrap();
    let bg_img = image::open(&bg.files[0]).unwrap().to_rgba8();
    assert_eq!((bg_img.width(), bg_img.height()), (50, 30));
    assert_eq!(bg_img.get_pixel(0, 0).0, [0x11, 0x22, 0x33, 255]);

    // ExifEditor (write & verify APP1 segment carries DateTimeOriginal, Artist, Description, GPS)
    let ex = apply(
        &Plan {
            action: Action::ExifEditor, files: vec![src_jpg.clone()],
            exif_date: "2026:12:26 12:30:00".into(), exif_artist: "Jan Novak".into(),
            exif_description: "Praha".into(), exif_lat: "50.0755".into(), exif_lon: "14.4378".into(),
            ..Default::default()
        },
        &out, true, &cancel,
    ).unwrap();
    let ex_bytes = std::fs::read(&ex.files[0]).unwrap();
    assert!(ex_bytes.windows(b"Jan Novak".len()).any(|w| w == b"Jan Novak"));
    assert!(ex_bytes.windows(b"2026:12:26 12:30:00".len()).any(|w| w == b"2026:12:26 12:30:00"));
    assert!(ex_bytes.windows(b"Praha".len()).any(|w| w == b"Praha"));
    assert!(image::open(&ex.files[0]).is_ok());

    // SignatureGenerator (transparent bg + trim)
    let sig = apply(
        &Plan {
            action: Action::SignatureGenerator,
            sig_strokes: vec![vec![[0.2, 0.4], [0.5, 0.6], [0.8, 0.3]]],
            sig_trim: true,
            ..Default::default()
        },
        &out, true, &cancel,
    ).unwrap();
    let sig_img = image::open(&sig.files[0]).unwrap().to_rgba8();
    assert_eq!(sig_img.get_pixel(0, 0).0[3], 0, "corner must stay transparent");
    assert!(sig_img.width() < 900 && sig_img.height() < 320, "trim must shrink canvas");

    // ImageDpiChanger (PNG pHYs + JPEG JFIF)
    let dp = apply(&Plan { action: Action::ImageDpiChanger, files: vec![src_png], target_dpi: 300, ..Default::default() }, &out, true, &cancel).unwrap();
    let png_b = std::fs::read(&dp.files[0]).unwrap();
    let ppos = png_b.windows(4).position(|w| w == b"pHYs").expect("pHYs chunk missing");
    let ppm = u32::from_be_bytes([png_b[ppos+4], png_b[ppos+5], png_b[ppos+6], png_b[ppos+7]]);
    assert_eq!(ppm, 11811); // 300 / 0.0254
    assert!(image::open(&dp.files[0]).is_ok());

    let dj = apply(&Plan { action: Action::ImageDpiChanger, files: vec![src_jpg], target_dpi: 150, ..Default::default() }, &out, true, &cancel).unwrap();
    let jpg_b = std::fs::read(&dj.files[0]).unwrap();
    let jpos = jpg_b.windows(5).position(|w| w == b"JFIF\0").expect("JFIF header missing");
    assert_eq!(u16::from_be_bytes([jpg_b[jpos+8], jpg_b[jpos+9]]), 150);

    // QuoteCardMaker (Czech text + contrast ratio)
    let qc = apply(
        &Plan { action: Action::QuoteCardMaker, quote_text: "Příliš žluťoučký kůň úpěl ďábelské ódy.".into(), quote_author: "Test".into(), ..Default::default() },
        &out, false, &cancel,
    ).unwrap();
    let qimg = image::open(&qc.files[0]).unwrap();
    assert_eq!((qimg.width(), qimg.height()), (1080, 1080));
    assert!(extras::contrast_ratio([0, 0, 0, 255], [255, 255, 255, 255]) > 20.0);

    // Real FFmpeg AVIF -> JPG
    let avif = dir.path().join("t.avif");
    let ok = std::process::Command::new(crate::engine::tool("ffmpeg.exe"))
        .args(["-y", "-loglevel", "error", "-f", "lavfi", "-i", "color=c=green:s=64x64:d=0.1", "-frames:v", "1", "-c:v", "libaom-av1", "-f", "avif"])
        .arg(&avif).status().is_ok_and(|s| s.success());
    if ok {
        let res = apply(&Plan { action: Action::AvifToJpg, files: vec![avif], jpg_quality: 85, ..Default::default() }, &out, true, &cancel).unwrap();
        assert_eq!(image::image_dimensions(&res.files[0]).unwrap(), (64, 64));
    }

    // Real FFmpeg HEVC/MOV-HEIC -> JPG
    let heic = dir.path().join("t.heic");
    let hok = std::process::Command::new(crate::engine::tool("ffmpeg.exe"))
        .args(["-y", "-loglevel", "error", "-f", "lavfi", "-i", "color=c=red:s=64x64:d=0.1", "-frames:v", "1", "-c:v", "libx265", "-f", "mp4"])
        .arg(&heic).status().is_ok_and(|s| s.success());
    if hok {
        let res = apply(&Plan { action: Action::HeicToJpg, files: vec![heic], jpg_quality: 85, ..Default::default() }, &out, true, &cancel).unwrap();
        assert_eq!(image::image_dimensions(&res.files[0]).unwrap(), (64, 64));
    }
}

/// A photo from an iPhone is a grid of tiles, turned by a note in the file.
#[test]
fn tiled_photo_is_joined_or_refused() {
    let dir = tempfile::tempdir().unwrap();
    let heic = dir.path().join("tiles.heic");
    std::fs::write(&heic, include_bytes!("tiles.heic")).unwrap();
    let plan = Plan { action: Action::HeicToJpg, files: vec![heic], jpg_quality: 95, ..Default::default() };
    match apply(&plan, dir.path(), true, &Default::default()) {
        Ok(out) => {
            let picture = image::open(&out.files[0]).unwrap().into_rgb8();
            assert_eq!(picture.dimensions(), (100, 120));
            // The yellow corner was at the top left before the turn.
            let corner = picture.get_pixel(4, 115);
            assert!(corner[0] > 200 && corner[1] > 200 && corner[2] < 90, "{corner:?}");
            for photo_format in [PhotoFormat::Png, PhotoFormat::Webp] {
                let out = apply(&Plan { photo_format, ..plan.clone() }, dir.path(), true, &Default::default()).unwrap();
                assert_eq!(image::image_dimensions(&out.files[0]).unwrap(), (100, 120));
            }
            let two = vec![plan.files[0].clone(), plan.files[0].clone()];
            for photo_a4 in [true, false] {
                let out = apply(&Plan { photo_format: PhotoFormat::Pdf, photo_a4, files: two.clone(), ..plan.clone() }, dir.path(), true, &Default::default()).unwrap();
                let doc = lopdf::Document::load(&out.files[0]).unwrap();
                assert_eq!(doc.get_pages().len(), 2);
                let page = crate::pdf_plus::render::render_page(&out.files[0], &doc, 2, 150, &Default::default()).unwrap();
                let (w, h) = if photo_a4 { (1240, 1754) } else { (100, 120) };
                // Poppler rounds the size up.
                assert!(page.width().abs_diff(w) < 2 && page.height().abs_diff(h) < 2, "{:?}", page.dimensions());
                // The left side of the photo is red.
                let side = page.get_pixel(page.width() / 7, page.height() / 2);
                assert!(side[0] > 170 && side[1] < 60 && side[2] < 90, "{side:?}");
            }
            let out = apply(&Plan { files: two, ..plan.clone() }, dir.path(), true, &Default::default()).unwrap();
            assert!(out.files.len() == 2 && out.files[0] != out.files[1]);
        }
        Err(e) => assert!(e.contains("FFmpeg 8"), "{e}"),
    }
}

/// The text goes over an animation that already exists.
#[test]
fn adds_text_to_an_animation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.gif");
    let mut data = Vec::new();
    {
        let mut out = image::codecs::gif::GifEncoder::new(&mut data);
        for c in [40, 90, 140, 190] {
            out.encode_frame(image::Frame::new(RgbaImage::from_pixel(200, 120, image::Rgba([c, 0, 0, 255])))).unwrap();
        }
    }
    std::fs::write(&path, data).unwrap();
    for gif_motion in [GifMotion::Static, GifMotion::Blink, GifMotion::ScrollLeft] {
        let plan = Plan { action: Action::GifText, files: vec![path.clone()], gif_text: "Žluťoučký kůň".into(), fg_hex: "#ffffff".into(), gif_motion, ..Default::default() };
        let out = apply(&plan, dir.path(), false, &Default::default()).unwrap();
        let frames = image::AnimationDecoder::into_frames(image::codecs::gif::GifDecoder::new(std::io::Cursor::new(std::fs::read(&out.files[0]).unwrap())).unwrap()).collect_frames().unwrap();
        assert_eq!(frames.len(), 4);
        let white = |i: usize| frames[i].buffer().pixels().filter(|p| p[1] > 120).count();
        assert!(white(1) > 50, "{gif_motion:?} {}", white(1));
        assert_eq!(white(3) > 50, gif_motion != GifMotion::Blink, "{gif_motion:?}");
    }
}
