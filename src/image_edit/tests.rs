use super::*;
use image::Rgba;

fn no_cancel() -> AtomicBool {
    AtomicBool::new(false)
}

fn sample_image(w: u32, h: u32) -> RgbaImage {
    RgbaImage::from_fn(w, h, |x, y| {
        Rgba([(x * 255 / w.max(1)) as u8, (y * 255 / h.max(1)) as u8, 128, if x < 4 && y < 4 { 0 } else { 255 }])
    })
}

#[test]
fn size_presets_crop_id_and_target_kb() {
    let dir = tempfile::tempdir().unwrap();
    let img_path = dir.path().join("src.png");
    sample_image(400, 300).save(&img_path).unwrap();

    assert_eq!(size::social_dims(SocialPreset::IgSquare), (1080, 1080));
    assert_eq!(size::social_dims(SocialPreset::YtThumb), (1280, 720));
    assert_eq!(size::id_dims_px(IdSpec::EuCzPassport, 0., 0.), (413, 531));
    assert_eq!(size::id_dims_px(IdSpec::UsPassport, 0., 0.), (600, 600));

    let src = sample_image(400, 300);
    // Preserve alpha on square pad!
    let sq_pad = size::transform_one(&src, &Plan { resize_mode: ResizeMode::SquarePad, bg_hex: "#00000000".into(), ..Default::default() });
    assert_eq!(sq_pad.dimensions(), (400, 400));
    assert_eq!(sq_pad.get_pixel(0, 0)[3], 0);

    // Crop rect exact pixels.
    let cropped = size::transform_one(&src, &Plan { resize_mode: ResizeMode::Crop, crop_rect: NormRect { x: 0.25, y: 0.25, w: 0.5, h: 0.5 }, ..Default::default() });
    assert_eq!(cropped.dimensions(), (200, 150));

    // Target KB compression fits under budget.
    let noisy = RgbaImage::from_fn(600, 400, |x, y| Rgba([((x * 13 ^ y * 7) % 256) as u8, ((x * 5 + y * 17) % 256) as u8, ((x * 29) % 256) as u8, 255]));
    let (bytes, q, _) = size::compress_to_target(&noisy, 25, 20).unwrap();
    assert!(bytes.len() <= 25_000, "got {} bytes at q={q}", bytes.len());
}

#[test]
fn text_watermark_caption_and_meme_render_czech_diacritics() {
    let base = RgbaImage::from_pixel(320, 200, Rgba([20, 40, 80, 255]));
    let with_text = text::apply_text(&base, &Plan { text: "Příliš žluťoučký kůň úpěl ďábelské ódy".into(), font_size: 22.0, ..Default::default() });
    assert_ne!(with_text.as_raw(), base.as_raw());

    let captioned = text::apply_caption(&base, &Plan { text: "Český popisek".into(), ..Default::default() });
    assert!(captioned.height() > base.height());

    let wm = text::apply_watermark_text(&base, &Plan { text: "© Test".into(), tiled: true, opacity: 0.4, ..Default::default() });
    assert_ne!(wm.as_raw(), base.as_raw());

    let logo = RgbaImage::from_pixel(40, 40, Rgba([255, 0, 0, 200]));
    let wm_logo = text::apply_watermark_logo(&base, &logo, &Plan::default());
    assert_ne!(wm_logo.as_raw(), base.as_raw());

    let meme = text::apply_meme(&base, &Plan { text: "HORNÍ TEXT".into(), text_bottom: "DOLNÍ TEXT".into(), ..Default::default() });
    assert_ne!(meme.as_raw(), base.as_raw());
}

#[test]
fn adjust_filters_awb_replace_and_remove_bg() {
    let mut img = sample_image(64, 64);
    let orig = img.clone();
    adjust::apply_basic_tone(&mut img, &Plan { brightness: 20.0, contrast: 15.0, saturation: -50.0, temperature: 10.0, curve_midtones: 160, ..Default::default() });
    assert_ne!(img.as_raw(), orig.as_raw());
    // Alpha preserved!
    assert_eq!(img.get_pixel(0, 0)[3], 0);

    // Gray world balance shifts a heavily red-tinted image closer to neutral.
    let red_tint = RgbaImage::from_pixel(32, 32, Rgba([220, 100, 100, 255]));
    let bal = adjust::auto_white_balance(&red_tint, BalanceMethod::GrayWorld, 100.0, [255, 255, 255]);
    assert!(bal.get_pixel(0, 0)[0] < 220);

    for f in [
        FilterKind::Sepia,
        FilterKind::Duotone,
        FilterKind::Threshold,
        FilterKind::Posterize,
        FilterKind::Noise,
        FilterKind::Vignette,
        FilterKind::Edges,
        FilterKind::Emboss,
        FilterKind::Sketch,
    ] {
        let out = adjust::apply_filter(sample_image(32, 32), &Plan { filter: f, filter_amount: 50.0, ..Default::default() });
        assert_eq!(out.dimensions(), (32, 32), "{f:?}");
    }

    // Replace color swaps red to blue.
    let red = RgbaImage::from_pixel(16, 16, Rgba([255, 0, 0, 255]));
    let swapped = adjust::apply_filter(red, &Plan { filter: FilterKind::ReplaceColor, color_hex: "#ff0000".into(), color2_hex: "#0000ff".into(), tolerance: 10.0, ..Default::default() });
    assert_eq!(swapped.get_pixel(4, 4).0, [0, 0, 255, 255]);

    // Remove solid white border background leaving green center opaque.
    let mut card = RgbaImage::from_pixel(40, 40, Rgba([255, 255, 255, 255]));
    for y in 12..28 {
        for x in 12..28 {
            card.put_pixel(x, y, Rgba([20, 180, 40, 255]));
        }
    }
    let cut = adjust::apply_filter(card, &Plan { filter: FilterKind::RemoveSolidBg, color_hex: "#auto".into(), tolerance: 10.0, softness: 5.0, ..Default::default() });
    assert_eq!(cut.get_pixel(0, 0)[3], 0);
    assert_eq!(cut.get_pixel(20, 20)[3], 255);
}

#[test]
fn compose_frames_and_rounded_corners() {
    let a = RgbaImage::from_pixel(100, 60, Rgba([255, 0, 0, 255]));
    let b = RgbaImage::from_pixel(80, 80, Rgba([0, 255, 0, 255]));
    assert_eq!(compose::collage(&[a.clone(), b.clone()], 2, 10, Rgba([0, 0, 0, 255])).dimensions(), (230, 100));
    assert_eq!(compose::stitch_horizontal(&[a.clone(), b.clone()], 5, Rgba([0, 0, 0, 255])).height(), 80);
    assert_eq!(compose::stitch_vertical(&[a.clone(), b.clone()], 5, Rgba([0, 0, 0, 255])).width(), 100);
    assert_eq!(compose::split_tiles(&a, 2, 2).len(), 4);
    let (sheet, meta) = compose::sprite_sheet(&[("a.png".into(), a.clone()), ("b.png".into(), b.clone())], 2, 4);
    assert!(sheet.width() >= 204 && meta.contains("\"frames\""));
    let cmp = compose::compare_before_after(&a, &b, 0.5);
    assert_eq!(cmp.dimensions(), (100, 80));

    // Rounded corners produce transparent corner pixels.
    let rc = frames::round_corners(&a, 16);
    assert_eq!(rc.get_pixel(0, 0)[3], 0);
    assert_eq!(rc.get_pixel(50, 30)[3], 255);

    for fk in [FrameKind::MacWindow, FrameKind::WindowsWindow, FrameKind::Browser, FrameKind::Phone, FrameKind::Laptop, FrameKind::Polaroid, FrameKind::Border] {
        let framed = frames::apply_frame(&a, &Plan { frame_kind: fk, ..Default::default() });
        assert!(framed.width() >= a.width() && framed.height() >= a.height(), "{fk:?}");
    }
}

#[test]
fn privacy_redact_exif_and_gps_strip() {
    let white = RgbaImage::from_pixel(64, 64, Rgba([255, 255, 255, 255]));
    let red = privacy::apply_redact(&white, &[NormRect { x: 0.25, y: 0.25, w: 0.5, h: 0.5 }], RedactMode::Blackout);
    assert_eq!(red.get_pixel(32, 32).0, [0, 0, 0, 255]);
    assert_eq!(red.get_pixel(2, 2).0, [255, 255, 255, 255]);

    // Build a synthetic JPEG with APP1 Exif header containing Make="TestCam" and a GPS IFD pointer.
    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"II"); // little-endian
    tiff.extend_from_slice(&42u16.to_le_bytes());
    tiff.extend_from_slice(&8u32.to_le_bytes()); // IFD0 at offset 8
    tiff.extend_from_slice(&2u16.to_le_bytes()); // 2 entries
    // Entry 1: Make (0x010f), ASCII (2), count=8, offset=38
    tiff.extend_from_slice(&0x010fu16.to_le_bytes());
    tiff.extend_from_slice(&2u16.to_le_bytes());
    tiff.extend_from_slice(&8u32.to_le_bytes());
    tiff.extend_from_slice(&38u32.to_le_bytes());
    // Entry 2: GPS IFD pointer (0x8825), LONG (4), count=1, offset=46
    tiff.extend_from_slice(&0x8825u16.to_le_bytes());
    tiff.extend_from_slice(&4u16.to_le_bytes());
    tiff.extend_from_slice(&1u32.to_le_bytes());
    tiff.extend_from_slice(&46u32.to_le_bytes());
    tiff.extend_from_slice(&0u32.to_le_bytes()); // next IFD = 0
    tiff.extend_from_slice(b"TestCam\0"); // offset 38..46
    // GPS IFD at offset 46: 1 entry (LatitudeRef = 'N')
    tiff.extend_from_slice(&1u16.to_le_bytes());
    tiff.extend_from_slice(&0x0001u16.to_le_bytes());
    tiff.extend_from_slice(&2u16.to_le_bytes());
    tiff.extend_from_slice(&2u32.to_le_bytes());
    tiff.extend_from_slice(b"N\0\0\0");
    tiff.extend_from_slice(&0u32.to_le_bytes());

    let mut jpg = vec![0xff, 0xd8, 0xff, 0xe1];
    let seg_len = (2 + 6 + tiff.len()) as u16;
    jpg.extend_from_slice(&seg_len.to_be_bytes());
    jpg.extend_from_slice(b"Exif\0\0");
    jpg.extend_from_slice(&tiff);
    jpg.extend_from_slice(&[0xff, 0xd9]);

    let summary = privacy::parse_exif(&jpg);
    assert!(summary.has_gps);
    assert!(summary.tags.iter().any(|(k, v)| k == "Make" && v == "TestCam"));

    let (no_gps, had) = privacy::strip_jpeg_gps(&jpg).unwrap();
    assert!(had);
    let after_gps = privacy::parse_exif(&no_gps);
    assert!(!after_gps.has_gps);
    assert!(after_gps.tags.iter().any(|(k, v)| k == "Make" && v == "TestCam"));

    let stripped = privacy::strip_jpeg_metadata(&jpg).unwrap();
    assert!(privacy::parse_exif(&stripped).tags.is_empty());
}

#[test]
fn icons_gif_svg_base64_and_ascii() {
    let dir = tempfile::tempdir().unwrap();
    let img = sample_image(128, 128);
    let ico = icons_gif::encode_ico(&img, &[16, 32, 48]).unwrap();
    assert_eq!(&ico[0..4], &[0, 0, 1, 0]);
    assert_eq!(u16::from_le_bytes([ico[4], ico[5]]), 3);

    // GIF roundtrip.
    let f1 = RgbaImage::from_pixel(40, 30, Rgba([255, 0, 0, 255]));
    let f2 = RgbaImage::from_pixel(40, 30, Rgba([0, 0, 255, 255]));
    let gif_bytes = icons_gif::encode_gif(&[(f1, 100), (f2, 200)]).unwrap();
    let gif_path = dir.path().join("anim.gif");
    std::fs::write(&gif_path, &gif_bytes).unwrap();
    let decoded = icons_gif::decode_gif_frames(&gif_path, true).unwrap();
    assert_eq!(decoded.len(), 2);

    // SVG -> PNG preserves shape transparency.
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><circle cx="32" cy="32" r="20" fill="#ff0000"/></svg>"##;
    let png = generate::render_svg(svg, 64, 64, true).unwrap();
    assert_eq!(png.get_pixel(0, 0)[3], 0);
    assert_eq!(png.get_pixel(32, 32).0, [255, 0, 0, 255]);

    // Canvas & placeholder: default 135° runs top-right (63,0) -> bottom-left (0,63).
    let grad = generate::render_canvas(&Plan { canvas_kind: CanvasKind::LinearGradient, width: 64, height: 64, ..Default::default() });
    assert_eq!(grad.dimensions(), (64, 64));
    assert_ne!(grad.get_pixel(63, 0), grad.get_pixel(0, 63));
    let grad45 = generate::render_canvas(&Plan { canvas_kind: CanvasKind::LinearGradient, width: 64, height: 64, angle_deg: 45.0, ..Default::default() });
    assert_ne!(grad45.get_pixel(0, 0), grad45.get_pixel(63, 63));

    // Base64 roundtrip.
    let raw_png = encode_image_bytes(&img, OutputFormat::Png, 90).unwrap();
    let uri = format!("data:image/png;base64,{}", base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &raw_png));
    let (_, ext, back) = generate::decode_base64_image(&uri, true).unwrap();
    assert_eq!(ext, "png");
    assert_eq!(back.dimensions(), (128, 128));

    // ASCII art.
    let art = generate::image_to_ascii(&img, 24, AsciiRamp::Blocks);
    assert!(!art.is_empty() && art.lines().count() > 2);
}

#[test]
fn image_edit_rejects_empty_and_bad_input() {
    let dir = tempfile::tempdir().unwrap();
    assert!(apply(&Plan::default(), dir.path(), false, true, &no_cancel()).is_err());
    assert!(generate::decode_base64_image("not-base64!!!", true).is_err());
    assert!(generate::render_svg(b"<broken", 64, 64, true).is_err());
}

#[test]
fn weird_inputs_never_panic() {
    // NaN percent falls back safely instead of panicking or producing 0x0.
    let img = sample_image(32, 24);
    let res = size::transform_one(&img, &Plan { resize_mode: ResizeMode::Percent, percent: f32::NAN, ..Default::default() });
    assert_eq!(res.dimensions(), (32, 24));
    let neg_crop = size::transform_one(&img, &Plan { resize_mode: ResizeMode::Crop, crop_rect: NormRect { x: -1.0, y: -1.0, w: 99.0, h: -5.0 }, ..Default::default() });
    assert!(neg_crop.width() >= 1 && neg_crop.height() >= 1);

    // Cyclic TIFF ExifIFD pointer (0x8769 -> offset 8, pointing to itself) must stop cleanly at depth limit.
    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"II");
    tiff.extend_from_slice(&42u16.to_le_bytes());
    tiff.extend_from_slice(&8u32.to_le_bytes());
    tiff.extend_from_slice(&1u16.to_le_bytes());
    tiff.extend_from_slice(&0x8769u16.to_le_bytes());
    tiff.extend_from_slice(&4u16.to_le_bytes());
    tiff.extend_from_slice(&1u32.to_le_bytes());
    tiff.extend_from_slice(&8u32.to_le_bytes());
    tiff.extend_from_slice(&0u32.to_le_bytes());
    let mut jpg = vec![0xff, 0xd8, 0xff, 0xe1];
    jpg.extend_from_slice(&((2 + 6 + tiff.len()) as u16).to_be_bytes());
    jpg.extend_from_slice(b"Exif\0\0");
    jpg.extend_from_slice(&tiff);
    jpg.extend_from_slice(&[0xff, 0xd9]);
    let _ = privacy::parse_exif(&jpg);
    let _ = privacy::strip_jpeg_gps(&jpg);
    // Emoji text rendering works cleanly.
    let _ = text::apply_text(&img, &Plan { text: "Ahoj 😀 ěščř".into(), font_size: 16.0, ..Default::default() });
    // Corrupt image bytes rejected cleanly.
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("bad.png");
    std::fs::write(&bad, b"broken png").unwrap();
    assert!(load_image(&bad, true).is_err());
}

#[test]
fn tints_and_blends() {
    let img = RgbaImage::from_pixel(100, 100, Rgba([100, 100, 100, 255]));
    let plan = Plan { filter: FilterKind::Tint, filter_amount: 100., color_hex: "#FF0000".into(), ..Default::default() };
    let tinted = super::adjust::apply_filter(img.clone(), &plan);
    let p = tinted.get_pixel(5, 5);
    assert!(p[0] > 190 && p[1] < 10 && p[2] < 10, "{p:?}");
    let logo = RgbaImage::from_pixel(10, 10, Rgba([128, 255, 0, 255]));
    for (blend, want) in [(Blend::Normal, [128, 255, 0]), (Blend::Multiply, [50, 100, 0]), (Blend::Screen, [178, 255, 100]), (Blend::Overlay, [100, 200, 0])] {
        let plan = Plan { blend, opacity: 1., logo_scale: 0.8, pos: TextPos::Center, ..Default::default() };
        let out = super::text::apply_watermark_logo(&img, &logo, &plan);
        let p = out.get_pixel(50, 50);
        assert!((0..3).all(|c| p[c].abs_diff(want[c]) <= 1), "{blend:?} {p:?}");
    }
}

#[test]
fn turns_and_mirrors() {
    let mut img = RgbaImage::from_pixel(4, 2, Rgba([0, 0, 0, 255]));
    img.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
    let red = |quarters, mirror, upside| {
        let out = size::transform_one(&img, &Plan { resize_mode: ResizeMode::Percent, percent: 100., quarters, mirror, upside, ..Default::default() });
        let at = out.enumerate_pixels().find(|p| p.2[0] > 200).map(|p| (p.0, p.1)).unwrap();
        (out.dimensions(), at)
    };
    assert_eq!(red(0, false, false), ((4, 2), (0, 0)));
    assert_eq!(red(1, false, false), ((2, 4), (1, 0)));
    assert_eq!(red(3, false, false), ((2, 4), (0, 3)));
    assert_eq!(red(0, true, true), ((4, 2), (3, 1)));
}
