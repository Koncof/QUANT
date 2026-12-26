use super::*;
use image::{Rgba, imageops};

fn no_cancel() -> AtomicBool {
    AtomicBool::new(false)
}

#[test]
fn all_qr_payload_kinds_roundtrip_and_verify() {
    let out = tempfile::tempdir().unwrap();
    let cases: Vec<Plan> = vec![
        Plan { qr_kind: QrKind::Text, text: "Příliš žluťoučký kůň".into(), ..Default::default() },
        Plan { qr_kind: QrKind::Url, text: "example.com/test".into(), ..Default::default() },
        Plan { qr_kind: QrKind::Wifi, wifi_ssid: "Caf;é".into(), wifi_password: "p:ss,1".into(), wifi_hidden: true, ..Default::default() },
        Plan { qr_kind: QrKind::VCard, vc_name: "Jan Novák".into(), vc_phone: "+420123456789".into(), vc_email: "jan@example.com".into(), ..Default::default() },
        Plan { qr_kind: QrKind::Email, text: "jan@example.com".into(), subject: "Ahoj".into(), body: "Test".into(), ..Default::default() },
        Plan { qr_kind: QrKind::Phone, text: "+420 123 456 789".into(), ..Default::default() },
        Plan { qr_kind: QrKind::Sms, text: "+420123456789".into(), body: "Čau".into(), ..Default::default() },
        Plan { qr_kind: QrKind::Geo, latitude: "50,0755".into(), longitude: "14.4378".into(), ..Default::default() },
        Plan { qr_kind: QrKind::Event, ev_title: "Schůzka".into(), ev_location: "Praha".into(), ..Default::default() },
    ];
    for mut plan in cases {
        plan.export = ExportFormat::Both;
        let res = apply(&plan, out.path(), true, true, &no_cancel()).unwrap();
        assert_eq!(res.verified, Some(true), "failed verify for {:?}", plan.qr_kind);
        assert!(res.svg.starts_with("<svg ") && res.svg.ends_with("</svg>"));
        assert_eq!(res.files.len(), 2);
        let decoded = qr::scan_image(res.preview.as_ref().unwrap());
        assert_eq!(decoded, vec![res.text]);
    }
}

#[test]
fn qr_with_logo_colors_and_multi_scan() {
    let dir = tempfile::tempdir().unwrap();
    let logo_path = dir.path().join("logo.png");
    RgbaImage::from_pixel(64, 64, Rgba([220, 40, 40, 255])).save(&logo_path).unwrap();

    // QR with center logo must auto-upgrade to EcLevel::H and remain scannable!
    let with_logo = apply(
        &Plan {
            qr_kind: QrKind::Url,
            text: "https://quant.example".into(),
            logo_file: Some(logo_path),
            logo_scale: 0.2,
            fg_hex: "#102040".into(),
            bg_hex: "#f8fafc".into(),
            export: ExportFormat::Both,
            ..Default::default()
        },
        dir.path(),
        true,
        true,
        &no_cancel(),
    )
    .unwrap();
    assert_eq!(with_logo.verified, Some(true));
    assert!(with_logo.svg.contains("data:image/png;base64,"));

    // Place TWO distinct QR codes on one canvas and verify multi-QR scanning finds both!
    let (q1, _) = qr::render_qr("FIRST-QR-CODE", EcLevel::M, [0, 0, 0, 255], [255, 255, 255, 255], 4, 280, None, 0.0, true).unwrap();
    let (q2, _) = qr::render_qr("SECOND-QR-CODE", EcLevel::M, [0, 0, 0, 255], [255, 255, 255, 255], 4, 280, None, 0.0, true).unwrap();
    let mut sheet = RgbaImage::from_pixel(q1.width() + q2.width() + 40, q1.height().max(q2.height()) + 40, Rgba([255, 255, 255, 255]));
    imageops::overlay(&mut sheet, &q1, 10, 20);
    imageops::overlay(&mut sheet, &q2, i64::from(q1.width() + 30), 20);
    let found = qr::scan_image(&sheet);
    assert_eq!(found.len(), 2, "found {found:?}");
    assert!(found.contains(&"FIRST-QR-CODE".to_owned()));
    assert!(found.contains(&"SECOND-QR-CODE".to_owned()));

    // Unreadable low-contrast QR triggers verification false warning.
    let low = apply(
        &Plan { text: "test".into(), fg_hex: "#dddddd".into(), bg_hex: "#eeeeee".into(), ..Default::default() },
        dir.path(),
        false,
        true,
        &no_cancel(),
    )
    .unwrap();
    assert_eq!(low.verified, Some(false));
    assert!(low.note.contains("low contrast"));
}

#[test]
fn wifi_payload_descriptor_handles_escapes() {
    let desc = payload::describe_payload("WIFI:T:WPA;S:Caf\\;é \\\"Guest\\\";P:p\\:ss\\,1;H:true;;", true);
    assert!(desc.contains("Caf;é \"Guest\""));
    assert!(desc.contains("p:ss,1"));
    assert!(desc.contains("Hidden network: yes"));
}

#[test]
fn barcodes_check_digits_validation_and_batch() {
    let out = tempfile::tempdir().unwrap();
    // Published GS1 test vectors (matching Open Jellykit).
    assert_eq!(barcode::gs1_check_digit("590123412345"), Some(7));
    assert_eq!(barcode::gs1_check_digit("400638133393"), Some(1));
    assert_eq!(barcode::gs1_check_digit("03600029145"), Some(2));
    assert_eq!(barcode::gs1_check_digit("9638507"), Some(4));
    assert_eq!(barcode::gs1_check_digit("000000000000"), Some(0));

    assert_eq!(barcode::normalize_value(BarcodeFormat::Ean13, "590123412345", true).unwrap(), "5901234123457");
    assert_eq!(barcode::normalize_value(BarcodeFormat::UpcA, "03600029145", true).unwrap(), "036000291452");
    assert_eq!(barcode::normalize_value(BarcodeFormat::Ean8, "9638507", true).unwrap(), "96385074");
    assert!(barcode::normalize_value(BarcodeFormat::Ean13, "5901234123458", true).is_err()); // wrong check digit
    assert!(barcode::normalize_value(BarcodeFormat::Ean13, "5901234A", true).is_err());
    assert!(barcode::normalize_value(BarcodeFormat::Code128, "Příliš", true).is_err());

    // Batch generation of EAN-13 (both PNG + SVG = 4 files for 2 codes).
    let batch = apply(
        &Plan {
            action: Action::Barcode,
            barcode_format: BarcodeFormat::Ean13,
            barcode_list: "590123412345\n4006381333931\n".into(),
            export: ExportFormat::Both,
            ..Default::default()
        },
        out.path(),
        true,
        true,
        &no_cancel(),
    )
    .unwrap();
    assert_eq!(batch.files.len(), 4);
    assert_eq!(batch.text, "5901234123457\n4006381333931");
    assert!(batch.svg.contains("<svg "));

    // Code 128 generation.
    let c128 = apply(
        &Plan {
            action: Action::Barcode,
            barcode_format: BarcodeFormat::Code128,
            barcode_list: "Order #42".into(),
            export: ExportFormat::Both,
            ..Default::default()
        },
        out.path(),
        true,
        true,
        &no_cancel(),
    )
    .unwrap();
    assert_eq!(c128.files.len(), 2);
}

#[test]
fn weird_inputs_never_panic() {
    let dir = tempfile::tempdir().unwrap();
    assert!(apply(&Plan { qr_kind: QrKind::Text, text: "".into(), ..Default::default() }, dir.path(), false, true, &no_cancel()).is_err());
    assert!(apply(&Plan { qr_kind: QrKind::Text, text: "A".repeat(10_000), ..Default::default() }, dir.path(), false, true, &no_cancel()).is_err());
    assert!(apply(&Plan { qr_kind: QrKind::Geo, latitude: "99".into(), longitude: "14".into(), ..Default::default() }, dir.path(), false, true, &no_cancel()).is_err());
    assert!(apply(&Plan { qr_kind: QrKind::Geo, latitude: "NaN".into(), longitude: "14".into(), ..Default::default() }, dir.path(), false, true, &no_cancel()).is_err());
    assert!(apply(&Plan { qr_kind: QrKind::Wifi, wifi_ssid: "".into(), ..Default::default() }, dir.path(), false, true, &no_cancel()).is_err());
    assert!(apply(&Plan { action: Action::Barcode, barcode_list: "   ".into(), ..Default::default() }, dir.path(), false, true, &no_cancel()).is_err());
    assert!(apply(&Plan { action: Action::Barcode, barcode_format: BarcodeFormat::Code128, barcode_list: "a\0b".into(), ..Default::default() }, dir.path(), false, true, &no_cancel()).is_err());
    // Emoji QR payload encodes safely or errors cleanly without panicking.
    let emoji_res = apply(&Plan { qr_kind: QrKind::Text, text: "Ahoj 😀👋".into(), ..Default::default() }, dir.path(), false, true, &no_cancel());
    assert!(emoji_res.is_ok());
    // Empty/non-QR image returns 0 codes cleanly.
    let blank = dir.path().join("blank.png");
    RgbaImage::from_pixel(64, 64, Rgba([255, 255, 255, 255])).save(&blank).unwrap();
    let scan = apply(&Plan { action: Action::QrScan, files: vec![blank], ..Default::default() }, dir.path(), false, true, &no_cancel()).unwrap();
    assert_eq!(scan.verified, Some(false));
}
