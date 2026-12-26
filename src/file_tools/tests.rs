use super::*;
use std::{fs, io::Write};

fn cancel_flag() -> AtomicBool {
    AtomicBool::new(false)
}

#[test]
fn parses_czech_and_english_numbers() {
    assert_eq!(parse_number("1 234,50"), Some(1234.5));
    assert_eq!(parse_number("1234.50"), Some(1234.5));
    assert_eq!(parse_number("1.234,5"), Some(1234.5));
    assert_eq!(parse_number("1,234.5"), Some(1234.5));
    assert_eq!(parse_number("−42,25"), Some(-42.25));
    assert_eq!(parse_number(""), None);
    assert_eq!(parse_number("abc"), None);
    assert_eq!(format_decimal(12.5, 1, false), "12,5");
    assert_eq!(format_decimal(12.5, 1, true), "12.5");
}

#[test]
fn zip_create_browse_extract_and_aes() {
    let dir = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let f1 = dir.path().join("ahoj.txt");
    let f2 = dir.path().join("data.json");
    fs::write(&f1, "Příliš žluťoučký kůň úpěl ďábelské ódy.").unwrap();
    fs::write(&f2, r#"{"a":1}"#).unwrap();

    // Create encrypted ZIP with AES-256.
    let plan = Plan {
        action: Action::ZipCreate,
        files: vec![f1.clone(), f2.clone()],
        archive_name: "../tajný?.zip".into(),
        password: "moje-tajne-heslo".into(),
        zip_level: ZipLevel::Max,
        ..Default::default()
    };
    let created = apply(&plan, out.path(), false, &cancel_flag()).unwrap();
    let zip_path = created.files[0].clone();
    assert!(zip_path.file_name().unwrap().to_string_lossy().ends_with(".zip"));
    assert!(!zip_path.to_string_lossy().contains(".."));

    // Browse.
    let browsed = apply(
        &Plan { action: Action::ZipBrowse, files: vec![zip_path.clone()], ..Default::default() },
        out.path(),
        false,
        &cancel_flag(),
    )
    .unwrap();
    assert_eq!(browsed.zip_entries.len(), 2);
    assert!(browsed.zip_entries.iter().all(|e| e.encrypted));

    // Wrong password fails cleanly.
    let bad = apply(
        &Plan {
            action: Action::ZipExtract,
            files: vec![zip_path.clone()],
            password: "spatne".into(),
            ..Default::default()
        },
        out.path(),
        false,
        &cancel_flag(),
    );
    assert!(bad.is_err());

    // Extract only second entry with right password.
    let ex = apply(
        &Plan {
            action: Action::ZipExtract,
            files: vec![zip_path],
            password: "moje-tajne-heslo".into(),
            zip_selected: vec![1],
            ..Default::default()
        },
        out.path(),
        false,
        &cancel_flag(),
    )
    .unwrap();
    assert_eq!(ex.files.len(), 1);
    assert_eq!(fs::read_to_string(&ex.files[0]).unwrap(), r#"{"a":1}"#);
}

#[test]
fn zip_blocks_traversal_symlink_and_bomb() {
    let dir = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();

    assert!(archive::validate_entry_path("../evil.txt").is_none());
    assert!(archive::validate_entry_path("a/../../evil.txt").is_none());
    assert!(archive::validate_entry_path("/etc/passwd").is_none());
    assert!(archive::validate_entry_path("C:\\Windows\\System32\\cmd.exe").is_none());
    assert!(archive::validate_entry_path("bad\0name.txt").is_none());
    assert_eq!(archive::validate_entry_path("folder/ok.txt").unwrap(), PathBuf::from("folder/ok.txt"));

    // Craft a ZIP containing `../escape.txt`.
    let bad_zip = dir.path().join("evil.zip");
    {
        let f = fs::File::create(&bad_zip).unwrap();
        let mut w = zip::ZipWriter::new(f);
        w.start_file("../escape.txt", zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(b"nope").unwrap();
        w.finish().unwrap();
    }
    let res = apply(
        &Plan { action: Action::ZipExtract, files: vec![bad_zip], ..Default::default() },
        out.path(),
        true,
        &cancel_flag(),
    );
    assert!(res.unwrap_err().contains("unsafe path"));
    assert!(!out.path().join("escape.txt").exists());

    // Craft a ZIP containing a Unix symlink entry.
    let sym_zip = dir.path().join("sym.zip");
    {
        let f = fs::File::create(&sym_zip).unwrap();
        let mut w = zip::ZipWriter::new(f);
        w.add_symlink("link", "/etc/passwd", zip::write::SimpleFileOptions::default()).unwrap();
        w.finish().unwrap();
    }
    let sym_res = apply(
        &Plan { action: Action::ZipExtract, files: vec![sym_zip], ..Default::default() },
        out.path(),
        true,
        &cancel_flag(),
    );
    assert!(sym_res.unwrap_err().contains("symbolic link"));

    // Craft a small bomb-like repetitive archive and verify low limit blocks it.
    let bomb_zip = dir.path().join("bomb.zip");
    {
        let f = fs::File::create(&bomb_zip).unwrap();
        let mut w = zip::ZipWriter::new(f);
        w.start_file("big.txt", zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
        let zeros = vec![0u8; 64 * 1024];
        for _ in 0..32 {
            w.write_all(&zeros).unwrap(); // 2 MiB of zeros, compresses to ~2 KB
        }
        w.finish().unwrap();
    }
    let bomb_res = archive::extract_with_limits(
        &Plan { action: Action::ZipExtract, files: vec![bomb_zip], ..Default::default() },
        out.path(),
        true,
        &cancel_flag(),
        100_000,
        100_000,
    );
    assert!(bomb_res.is_err());
}

#[test]
fn encryption_roundtrip_wrong_password_and_corruption() {
    let fast = crypto::KdfParams { m_cost_kib: 1024, t_cost: 1, p_cost: 1 };
    let msg = "Tajná zpráva: ěščřžýáíé 👋 12345";
    for cipher in [Cipher::Aes256Gcm, Cipher::ChaCha20Poly1305] {
        let enc = crypto::encrypt_text(msg, "silne-heslo", cipher, fast, true).unwrap();
        assert!(enc.starts_with(crypto::TEXT_PREFIX));
        let dec = crypto::decrypt_text(&enc, "silne-heslo", true).unwrap();
        assert_eq!(dec, msg);
        assert!(crypto::decrypt_text(&enc, "spatne-heslo", true).is_err());

        // Corrupt a byte in the ciphertext.
        let raw_b64 = enc.strip_prefix(crypto::TEXT_PREFIX).unwrap();
        let mut raw = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, raw_b64).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 0xff;
        let corrupted = format!("{}{}", crypto::TEXT_PREFIX, base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &raw));
        assert!(crypto::decrypt_text(&corrupted, "silne-heslo", true).is_err());
    }

    // Multi-chunk streaming test (> 64 KiB).
    let payload: Vec<u8> = (0..150_000).map(|i| (i * 37 % 256) as u8).collect();
    let mut enc_buf = Vec::new();
    crypto::encrypt_stream(
        &mut payload.as_slice(),
        &mut enc_buf,
        "heslo",
        Cipher::Aes256Gcm,
        "../../evil\u{202e}fdp.exe",
        fast,
        true,
        &cancel_flag(),
    )
    .unwrap();
    let mut dec_buf = Vec::new();
    let (name, size) = crypto::decrypt_stream(&mut enc_buf.as_slice(), &mut dec_buf, "heslo", true, &cancel_flag()).unwrap();
    assert_eq!(size, payload.len() as u64);
    assert_eq!(dec_buf, payload);
    assert!(!crypto::safe_stored_name(&name, "fallback").contains('\u{202e}'));

    // Truncated ciphertext must fail.
    let mut trunc_out = Vec::new();
    assert!(crypto::decrypt_stream(&mut &enc_buf[..enc_buf.len() - 20], &mut trunc_out, "heslo", true, &cancel_flag()).is_err());
}

#[test]
fn hashes_match_standard_vectors_and_verify() {
    // Known FIPS 180 / RFC 1321 / RFC 7693 / CRC32 vectors for "abc".
    let abc = hashes::hash_bytes(b"abc");
    assert_eq!(abc.md5, "900150983cd24fb0d6963f7d28e17f72");
    assert_eq!(abc.sha1, "a9993e364706816aba3e25717850c26c9cd0d89d");
    assert_eq!(abc.sha256, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!(abc.sha384, "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7");
    assert_eq!(abc.sha512, "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f");
    assert_eq!(abc.blake2b, "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923");
    assert_eq!(abc.crc32, "352441c2");

    // Empty input vectors.
    let empty = hashes::hash_bytes(b"");
    assert_eq!(empty.md5, "d41d8cd98f00b204e9800998ecf8427e");
    assert_eq!(empty.sha256, "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert_eq!(empty.crc32, "00000000");

    // Verification formats (raw upper, BSD style, mismatch).
    assert!(hashes::compare_expected(&abc, &abc.sha256.to_uppercase(), HashAlgo::All, true).unwrap().0);
    assert!(hashes::compare_expected(&abc, &format!("SHA256 (a.txt) = {}", abc.sha256), HashAlgo::All, true).unwrap().0);
    assert!(!hashes::compare_expected(&abc, "deadbeef", HashAlgo::Crc32, true).unwrap().0);
}

#[test]
fn batch_rename_swap_collision_and_undo() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    fs::write(&a, "content-A").unwrap();
    fs::write(&b, "content-B").unwrap();

    // Swap a -> b and b -> a via find/replace? Better test template/collision first.
    let collide = Plan {
        action: Action::BatchRename,
        files: vec![a.clone(), b.clone()],
        rename_template: "same.txt".into(),
        ..Default::default()
    };
    let prev = rename::build_preview(&collide, true).unwrap();
    assert!(prev.iter().all(|p| p.problem.is_some()));
    assert!(rename::execute(&collide, true, &cancel_flag()).is_err());

    // Number + strip accents + prefix + execute + undo.
    let c = dir.path().join("článek 1.txt");
    fs::write(&c, "cz").unwrap();
    let plan = Plan {
        action: Action::BatchRename,
        files: vec![a.clone(), b.clone(), c.clone()],
        rename_prefix: "pre_".into(),
        rename_number: true,
        rename_start: 10,
        rename_step: 2,
        rename_pad: 3,
        rename_strip_accents: true,
        rename_case: RenameCase::Upper,
        ..Default::default()
    };
    let batch = rename::execute(&plan, true, &cancel_flag()).unwrap();
    assert!(dir.path().join("010_pre_A.txt").is_file());
    assert!(dir.path().join("012_pre_B.txt").is_file());
    assert!(dir.path().join("014_pre_CLANEK 1.txt").is_file());
    assert!(!a.exists());

    rename::undo(&batch, true, &cancel_flag()).unwrap();
    assert_eq!(fs::read_to_string(&a).unwrap(), "content-A");
    assert_eq!(fs::read_to_string(&b).unwrap(), "content-B");
    assert_eq!(fs::read_to_string(&c).unwrap(), "cz");

    // Two-phase swap: a.txt <-> b.txt without losing data.
    let swap = rename::execute_moves(
        &[
            (a.clone(), b.clone(), "a.txt".into()),
            (b.clone(), a.clone(), "b.txt".into()),
        ],
        true,
        &cancel_flag(),
    )
    .unwrap();
    assert_eq!(fs::read_to_string(&a).unwrap(), "content-B");
    assert_eq!(fs::read_to_string(&b).unwrap(), "content-A");
    rename::undo(&swap, true, &cancel_flag()).unwrap();
    assert_eq!(fs::read_to_string(&a).unwrap(), "content-A");
    assert_eq!(fs::read_to_string(&b).unwrap(), "content-B");
}

#[test]
fn info_type_hex_compare_tree_encoding_and_split_join() {
    let dir = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();

    // Magic-byte detection.
    assert_eq!(info::detect_bytes(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a], None).mime, "image/png");
    assert_eq!(info::detect_bytes(b"%PDF-1.7", None).mime, "application/pdf");
    assert_eq!(info::detect_bytes(&[0x7f, b'E', b'L', b'F', 2, 1], None).mime, "application/x-elf");
    assert_eq!(info::detect_bytes(b"{\"a\":1}", None).mime, "application/json");
    assert_eq!(info::detect_bytes(b"", None).mime, "application/x-empty");

    // HEX view + offset parsing.
    assert_eq!(info::parse_hex_offset("0x10", 64, true).unwrap(), 16);
    assert_eq!(info::parse_hex_offset("-16", 64, true).unwrap(), 48);
    assert!(info::parse_hex_offset("100", 64, true).is_err());
    let dump = info::format_hex_dump(b"Hello, world!\x00\x01\xff", 0);
    assert!(dump.contains("00000000  48 65 6c 6c 6f 2c 20 77  6f 72 6c 64 21 00 01 ff  |Hello, world!..."));

    // File compare.
    let f1 = dir.path().join("one.bin");
    let f2 = dir.path().join("two.bin");
    fs::write(&f1, b"abcdef").unwrap();
    fs::write(&f2, b"abXdef").unwrap();
    let cmp = apply(
        &Plan { action: Action::FileCompare, files: vec![f1.clone()], other_file: Some(f2), ..Default::default() },
        out.path(),
        true,
        &cancel_flag(),
    )
    .unwrap();
    assert!(cmp.text.contains("0x2"));

    // Folder tree.
    let sub = dir.path().join("sub");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("item.txt"), "hi").unwrap();
    let tree = apply(
        &Plan { action: Action::FolderTree, folder: Some(dir.path().to_path_buf()), ..Default::default() },
        out.path(),
        true,
        &cancel_flag(),
    )
    .unwrap();
    assert!(tree.text.contains("sub/") && tree.text.contains("item.txt"));

    // Encoding detection & CRLF conversion.
    let win1250 = b"P\xf8\xedli\x9a\r\n\x9elu\x9d";
    assert_eq!(info::detect_encoding(win1250).0, "Windows-1250 / ANSI");
    assert_eq!(info::detect_line_endings("a\r\nb\nc\r"), (1, 1, 1));
    assert_eq!(info::convert_line_endings("a\r\nb\rc", LineEnding::Lf), "a\nb\nc");

    // Split and join round-trip.
    let big = dir.path().join("data.bin");
    let orig: Vec<u8> = (0..5_000).map(|i| (i * 19 % 256) as u8).collect();
    fs::write(&big, &orig).unwrap();
    let split = apply(
        &Plan { action: Action::FileSplit, files: vec![big], split_by_parts: true, split_parts: 3, ..Default::default() },
        out.path(),
        true,
        &cancel_flag(),
    )
    .unwrap();
    assert_eq!(split.files.len(), 3);
    let joined = apply(
        &Plan { action: Action::FileJoin, files: vec![split.files[0].clone()], ..Default::default() },
        out.path(),
        true,
        &cancel_flag(),
    )
    .unwrap();
    assert_eq!(fs::read(&joined.files[0]).unwrap(), orig);

    // Missing middle part is detected.
    let missing_res = apply(
        &Plan { action: Action::FileJoin, files: vec![split.files[0].clone(), split.files[2].clone()], ..Default::default() },
        out.path(),
        true,
        &cancel_flag(),
    );
    assert!(missing_res.unwrap_err().contains("Missing"));
}

#[test]
fn keys_passphrase_strength_and_cert_decode() {
    // Check wordlists have plenty of unique words.
    assert!(keys::word_list(PassLang::English).len() >= 450);
    assert!(keys::word_list(PassLang::Czech).len() >= 450);

    let p = apply(&Plan { action: Action::Passphrase, pass_words: 6, count: 3, ..Default::default() }, Path::new("."), true, &cancel_flag()).unwrap();
    assert_eq!(p.text.lines().count(), 3);

    let pin = apply(&Plan { action: Action::Pin, length: 6, count: 5, ..Default::default() }, Path::new("."), true, &cancel_flag()).unwrap();
    assert!(pin.text.lines().all(|l| l.len() == 6 && l.chars().all(|c| c.is_ascii_digit())));

    let rb = apply(&Plan { action: Action::RandomBytes, length: 16, bytes_format: BytesFormat::Hex, ..Default::default() }, Path::new("."), true, &cancel_flag()).unwrap();
    assert_eq!(rb.text.len(), 32);

    let bc = apply(&Plan { action: Action::BackupCodes, count: 4, length: 8, backup_group: 4, backup_unambiguous: true, ..Default::default() }, Path::new("."), true, &cancel_flag()).unwrap();
    assert_eq!(bc.text.lines().count(), 4);
    assert!(bc.text.lines().all(|l| l.len() == 9 && !l.contains(['0', 'O', '1', 'I', 'L'])));

    // Strength checker matches reference expectations.
    assert_eq!(keys::analyze_password("password", "", true).score, 0);
    assert_eq!(keys::analyze_password("drowssap", "", true).score, 0);
    assert_eq!(keys::analyze_password("correct horse battery staple", "", true).score, 4);
    assert_eq!(keys::analyze_password("xK9#mQ2$vL7@pR4!", "", true).score, 4);
    assert!(keys::analyze_password("zanzibarfox1", "zanzibar", true).findings.iter().any(|f| f.contains("zanzibar")));

    // Ed25519 key pair in OpenSSH & PEM formats.
    let kp = apply(&Plan { action: Action::KeyPair, key_algo: KeyAlgo::Ed25519, key_comment: "test@quant".into(), ..Default::default() }, Path::new("."), true, &cancel_flag()).unwrap();
    assert!(kp.text.starts_with("ssh-ed25519 ") && kp.text.ends_with("test@quant"));
    assert!(kp.secondary_text.contains("BEGIN OPENSSH PRIVATE KEY"));
    assert!(kp.tertiary_text.contains("BEGIN PUBLIC KEY"));
    assert!(kp.quaternary_text.contains("BEGIN PRIVATE KEY"));
    assert!(kp.note.contains("SHA256:"));

    // RSA-2048 key pair in OpenSSH & PEM formats.
    let rsa_kp = apply(&Plan { action: Action::KeyPair, key_algo: KeyAlgo::Rsa2048, key_comment: "rsa@quant".into(), ..Default::default() }, Path::new("."), true, &cancel_flag()).unwrap();
    assert!(rsa_kp.text.starts_with("ssh-rsa ") && rsa_kp.text.ends_with("rsa@quant"));
    assert!(rsa_kp.secondary_text.contains("BEGIN OPENSSH PRIVATE KEY"));
    assert!(rsa_kp.tertiary_text.contains("BEGIN PUBLIC KEY"));
    assert!(rsa_kp.quaternary_text.contains("BEGIN PRIVATE KEY"));
    assert!(rsa_kp.note.contains("SHA256:"));

    // X.509 certificate decoding using a freshly generated self-signed cert via rcgen.
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into(), "quant.example".into()]).unwrap();
    let pem = cert.cert.pem();
    let decoded = keys::decode_certs(pem.as_bytes(), true).unwrap();
    assert!(decoded.contains("quant.example"));
    assert!(decoded.contains("signature valid"));
    assert!(keys::decode_certs(b"-----BEGIN PRIVATE KEY-----\nxxx\n-----END PRIVATE KEY-----", true).is_err());
    assert!(keys::decode_certs(b"-----BEGIN CERTIFICATE REQUEST-----\nxxx\n-----END CERTIFICATE REQUEST-----", true).is_err());
}

#[test]
fn vcf_csv_and_ics_roundtrip() {
    let vcard = [
        "BEGIN:VCARD",
        "VERSION:3.0",
        "FN:Zoë Ångström",
        "N:Ångström;Zoë;;;",
        "ORG:Acme\\, Inc.;Research",
        "EMAIL;TYPE=WORK:zoe@acme.example",
        "TEL;TYPE=CELL:+46 70 123 45 67",
        "NOTE:Line one\\nLine two",
        "END:VCARD",
    ]
    .join("\r\n");
    let contacts = contacts::parse_vcards(&vcard);
    assert_eq!(contacts.len(), 1);
    assert_eq!(contacts[0].full_name, "Zoë Ångström");
    assert_eq!(contacts[0].note, "Line one\nLine two");
    let csv = contacts::contacts_to_csv(&contacts);
    let back = contacts::csv_to_contacts(&csv).unwrap();
    assert_eq!(back[0].full_name, "Zoë Ångström");
    assert_eq!(back[0].emails[0].1, "zoe@acme.example");
    let vcf_out = contacts::write_vcard(&back[0], 3);
    assert!(vcf_out.contains("BEGIN:VCARD\r\nVERSION:3.0"));

    // vCard 2.1 quoted-printable with UTF-8 soft break.
    let qp = "BEGIN:VCARD\nVERSION:2.1\nN;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:M=C3=BCller;J=C3=\n=BCrgen;;;\nEND:VCARD";
    let qp_c = contacts::parse_vcards(qp);
    assert_eq!(qp_c[0].family, "Müller");
    assert_eq!(qp_c[0].given, "Jürgen");

    // Fold/unfold preserves UTF-8 octet limit.
    let long = format!("DESCRIPTION:{}", "á".repeat(90));
    let folded = contacts::fold_line(&long);
    assert!(folded.split("\r\n").all(|s| s.len() <= 75));
    assert_eq!(contacts::unfold_lines(&folded)[0], long);

    // ICS parsing.
    let ics = [
        "BEGIN:VCALENDAR",
        "X-WR-CALNAME:Sprint 14",
        "BEGIN:VEVENT",
        "SUMMARY:Kickoff\\, Team",
        "DTSTART;TZID=Europe/Prague:20261201T090000",
        "DTEND;TZID=Europe/Prague:20261201T100000",
        "RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,FR;COUNT=10",
        "BEGIN:VALARM",
        "TRIGGER:-PT15M",
        "END:VALARM",
        "END:VEVENT",
        "END:VCALENDAR",
    ]
    .join("\r\n");
    let cal = contacts::parse_ics(&ics, true).unwrap();
    assert_eq!(cal.name.as_deref(), Some("Sprint 14"));
    assert_eq!(cal.events.len(), 1);
    assert_eq!(cal.events[0].summary, "Kickoff, Team");
    assert_eq!(cal.events[0].rrule_summary.as_deref(), Some("Every 2 weeks · on Mon, Fri · 10 times"));
    assert_eq!(cal.events[0].alarms[0], "15m before");
}

#[test]
fn weird_inputs_never_panic() {
    let dir = tempfile::tempdir().unwrap();
    let bad_file = dir.path().join("broken.zip");
    fs::write(&bad_file, b"not a zip \xf0\x9f\x92\xa3").unwrap();
    assert!(apply(&Plan { action: Action::ZipBrowse, files: vec![bad_file.clone()], ..Default::default() }, dir.path(), true, &cancel_flag()).is_err());
    assert!(apply(&Plan { action: Action::ZipExtract, files: vec![bad_file.clone()], ..Default::default() }, dir.path(), true, &cancel_flag()).is_err());
    assert!(apply(&Plan { action: Action::DecryptFile, files: vec![bad_file.clone()], password: "pw".into(), ..Default::default() }, dir.path(), true, &cancel_flag()).is_err());
    assert!(apply(&Plan { action: Action::DecryptText, text: "QUANT-ENC-1:!!!".into(), password: "pw".into(), ..Default::default() }, dir.path(), true, &cancel_flag()).is_err());
    assert!(info::parse_hex_offset("0x10", 0, true).is_err());
    assert!(info::parse_hex_offset("-99999999999999999999999", 10, true).is_err());
    assert!(contacts::parse_ics("BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART:ěščřžýáíéůúťďň\nEND:VEVENT\nEND:VCALENDAR", true).is_ok());
    assert!(keys::analyze_password("mañana-東京-👩‍💻", "", true).entropy_bits > 0.0);
    assert!(keys::decode_certs(b"not a cert \xff\xfe", true).is_err());
    assert!(apply(&Plan { action: Action::FileSplit, files: vec![dir.path().join("missing")], split_size: "-5".into(), ..Default::default() }, dir.path(), true, &cancel_flag()).is_err());
    assert_eq!(rename::validate_file_name("CON.txt", true).is_some(), true);
    assert_eq!(rename::validate_file_name("bad.", true).is_some(), true);
    assert_eq!(rename::validate_file_name("emoji😀.png", true), None);
}

#[test]
fn part_a_rename_rollback_preserves_swap_cycle_2_and_3() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    let c = dir.path().join("missing_sub").join("c.txt");
    fs::write(&a, "CONTENT_A").unwrap();
    fs::write(&b, "CONTENT_B").unwrap();
    // 2-cycle swap + 3rd move to non-existent folder forces failure on step 3 of Phase 2!
    let moves = vec![
        (a.clone(), b.clone(), "a.txt".to_owned()),
        (b.clone(), a.clone(), "b.txt".to_owned()),
        (a.clone(), c.clone(), "a.txt".to_owned()), // wait: distinct src file needed
    ];
    let _ = moves;
    let c_src = dir.path().join("c.txt");
    fs::write(&c_src, "CONTENT_C").unwrap();
    let swap2 = vec![
        (a.clone(), b.clone(), "a.txt".to_owned()),
        (b.clone(), a.clone(), "b.txt".to_owned()),
        (c_src.clone(), dir.path().join("nonexistent_dir").join("c.txt"), "c.txt".to_owned()),
    ];
    assert!(rename::execute_moves(&swap2, false, &cancel_flag()).is_err());
    assert_eq!(fs::read_to_string(&a).unwrap(), "CONTENT_A", "a.txt was corrupted/lost!");
    assert_eq!(fs::read_to_string(&b).unwrap(), "CONTENT_B", "b.txt was corrupted/lost!");
    assert_eq!(fs::read_to_string(&c_src).unwrap(), "CONTENT_C", "c.txt was corrupted/lost!");

    // 3-cycle swap + 4th failing move in reverse/forward order
    let d_src = dir.path().join("d.txt");
    fs::write(&d_src, "CONTENT_D").unwrap();
    let swap3 = vec![
        (a.clone(), b.clone(), "a.txt".to_owned()),
        (b.clone(), c_src.clone(), "b.txt".to_owned()),
        (c_src.clone(), a.clone(), "c.txt".to_owned()),
        (d_src.clone(), dir.path().join("no_such_dir").join("d.txt"), "d.txt".to_owned()),
    ];
    assert!(rename::execute_moves(&swap3, false, &cancel_flag()).is_err());
    assert_eq!(fs::read_to_string(&a).unwrap(), "CONTENT_A");
    assert_eq!(fs::read_to_string(&b).unwrap(), "CONTENT_B");
    assert_eq!(fs::read_to_string(&c_src).unwrap(), "CONTENT_C");
    assert_eq!(fs::read_to_string(&d_src).unwrap(), "CONTENT_D");
}

#[test]
fn part_a_zip_extract_rejects_normalized_duplicate_paths() {
    let dir = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let dup_zip = dir.path().join("dup.zip");
    {
        let f = fs::File::create(&dup_zip).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let o = zip::write::SimpleFileOptions::default();
        w.start_file("data/file.txt", o).unwrap();
        w.write_all(b"FIRST").unwrap();
        w.start_file("data/./file.txt", o).unwrap();
        w.write_all(b"SECOND").unwrap();
        w.finish().unwrap();
    }
    let res = apply(
        &Plan { action: Action::ZipExtract, files: vec![dup_zip], ..Default::default() },
        out.path(),
        false,
        &cancel_flag(),
    );
    let err = res.expect_err("duplicate normalized ZIP paths must fail");
    assert!(err.contains("data/file.txt") && err.contains("data/./file.txt"), "err={err}");
}

/// Swaps and cycles with an error in each step, and in two steps at once. Every
/// content must survive, and a file that is not back has to be named.
#[test]
fn renaming_never_loses_a_file() {
    use super::rename::execute_moves_with;
    let cycles: [&[(&str, &str)]; 4] = [&[("a", "b"), ("b", "a")], &[("a", "b"), ("b", "c"), ("c", "a")], &[("a", "x"), ("b", "a"), ("c", "b")], &[("a", "b"), ("b", "a"), ("c", "d"), ("e", "f")]];
    for cycle in cycles {
        for first in 0..14 {
            for second in 0..14 {
                let dir = tempfile::tempdir().unwrap();
                let path = |n: &str| dir.path().join(n);
                for (from, _) in cycle {
                    fs::write(path(from), from).unwrap();
                }
                let moves: Vec<_> = cycle.iter().map(|(a, b)| (path(a), path(b), a.to_string())).collect();
                let mut step = 0;
                let done = execute_moves_with(&moves, false, &AtomicBool::new(false), |a, b| {
                    step += 1;
                    if step - 1 == first || step - 1 == second {
                        return Err(std::io::Error::other("zkouška"));
                    }
                    assert!(!b.exists(), "overwrites {b:?}");
                    fs::rename(a, b)
                });
                let files: Vec<_> = fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().path()).collect();
                let mut contents: Vec<String> = files.iter().map(|f| fs::read_to_string(f).unwrap()).collect();
                contents.sort();
                let mut names: Vec<String> = cycle.iter().map(|c| c.0.to_owned()).collect();
                names.sort();
                assert_eq!(contents, names, "{cycle:?} {first} {second}");
                match done {
                    Ok(_) => assert!(cycle.iter().all(|(a, b)| fs::read_to_string(path(b)).unwrap() == *a)),
                    Err(message) => {
                        for f in &files {
                            let content = fs::read_to_string(f).unwrap();
                            let home = *f == path(&content);
                            assert!(home || message.contains(&f.display().to_string()), "{f:?} is not named in: {message}");
                        }
                    }
                }
            }
        }
    }
    // A file that appears meanwhile is not overwritten.
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    fs::write(&a, "a").unwrap();
    let late = b.clone();
    let mut first = true;
    let done = execute_moves_with(&[(a.clone(), b.clone(), "a".into())], false, &AtomicBool::new(false), |from, to| {
        if std::mem::take(&mut first) {
            fs::write(&late, "cizí").unwrap();
        }
        fs::rename(from, to)
    });
    assert!(done.is_err());
    assert_eq!((fs::read_to_string(&a).unwrap(), fs::read_to_string(&b).unwrap()), ("a".into(), "cizí".into()));
}

/// Every size around the edge of a block, every damaged byte and every cut.
#[test]
fn encryption_survives_sizes_and_notices_every_change() {
    let fast = crypto::KdfParams { m_cost_kib: 8, t_cost: 1, p_cost: 1 };
    let block = crypto::DEFAULT_CHUNK_SIZE as usize;
    let data: Vec<u8> = (0..3 * block + 9).map(|i| (i * 31 % 251) as u8).collect();
    let seal = |data: &[u8], cipher| {
        let mut out = Vec::new();
        crypto::encrypt_stream(&mut &*data, &mut out, "heslo", cipher, "a.txt", fast, true, &cancel_flag()).unwrap();
        out
    };
    let open = |data: &[u8], password: &str| {
        let mut out = Vec::new();
        crypto::decrypt_stream(&mut &*data, &mut out, password, true, &cancel_flag()).map(|_| out)
    };
    for cipher in [Cipher::Aes256Gcm, Cipher::ChaCha20Poly1305] {
        for size in [0, 1, 15, 16, 17, block - 1, block, block + 1, 2 * block - 1, 2 * block, 2 * block + 1, 3 * block] {
            assert_eq!(open(&seal(&data[..size], cipher), "heslo").unwrap(), &data[..size], "{size}");
        }
        let small = seal(b"Tajemstvi", cipher);
        for at in 0..small.len() {
            // A higher cost of the key is refused or takes time, so only its low bits.
            for bit in if (6..18).contains(&at) { 0..1 } else { 0..8 } {
                let mut bad = small.clone();
                bad[at] ^= 1 << bit;
                assert!(open(&bad, "heslo").is_err(), "{at} {bit}");
            }
            assert!(open(&small[..at], "heslo").is_err(), "{at}");
        }
        for password in ["", "Heslo", "heslo ", "hesl", "heslo\0"] {
            assert!(open(&small, password).is_err());
        }
        let mut longer = small.clone();
        longer.extend([0; 4]);
        assert!(open(&longer, "heslo").is_err());
        // Blocks can't change places or leave from the end.
        let long = seal(&data, cipher);
        let whole = 4 + block + 16;
        let first = long.len() - 3 * whole - (4 + 9 + 16);
        let mut swapped = long.clone();
        swapped[first..first + 2 * whole].rotate_left(whole);
        assert!(open(&swapped, "heslo").is_err());
        assert!(open(&long[..first + 3 * whole], "heslo").is_err());
        // The same text never looks the same twice.
        assert_ne!(seal(b"Tajemstvi", cipher)[crypto::HEADER_LEN..], small[crypto::HEADER_LEN..]);
    }
}

/// Files made by Info-ZIP and 7-Zip, also with both kinds of password.
#[test]
fn opens_archives_of_other_programs() {
    let dir = tempfile::tempdir().unwrap();
    for (name, data, password) in [("info", &include_bytes!("samples/info.zip")[..], ""), ("stare", include_bytes!("samples/stare.zip"), "heslo"), ("sedm", include_bytes!("samples/sedm.zip"), "heslo")] {
        let path = dir.path().join(format!("{name}.zip"));
        fs::write(&path, data).unwrap();
        let extract = |password: &str| {
            let plan = Plan { action: Action::ZipExtract, files: vec![path.clone()], password: password.into(), ..Default::default() };
            apply(&plan, dir.path(), true, &cancel_flag())
        };
        if !password.is_empty() {
            assert!(extract("jine").is_err(), "{name}");
            assert!(extract("").is_err(), "{name}");
        }
        let out = extract(password).unwrap_or_else(|e| panic!("{name}: {e}"));
        let text = out.files.iter().find(|f| f.ends_with("složka/kůň.txt")).unwrap_or_else(|| panic!("{name}: {:?}", out.files));
        assert_eq!(fs::read_to_string(text).unwrap(), "Příliš žluťoučký kůň");
        assert!(out.files.iter().any(|f| f.ends_with("nuly.bin") && fs::read(f).unwrap() == [0; 5000]));
    }
}

/// Leaves archives for `test-zip.sh`, which opens them with 7-Zip and Info-ZIP.
#[test]
#[ignore = "its output is checked by other programs"]
fn archives_for_other_programs() {
    let out = std::path::PathBuf::from(std::env::var_os("QUANT_ZIP_OUT").unwrap());
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("kůň.txt");
    fs::write(&file, "Příliš žluťoučký kůň").unwrap();
    for (name, password) in [("volny", ""), ("zamceny", "heslo")] {
        let plan = Plan { action: Action::ZipCreate, files: vec![file.clone()], archive_name: name.into(), password: password.into(), ..Default::default() };
        apply(&plan, &out, true, &cancel_flag()).unwrap();
    }
}
