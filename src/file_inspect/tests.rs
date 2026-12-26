use super::*;
use flate2::{Compression, write::GzEncoder};
use std::{io::Write, sync::atomic::AtomicBool};
use zip::{ZipWriter, write::SimpleFileOptions};

fn make_minimal_elf64() -> Vec<u8> {
    let mut b = vec![0u8; 128];
    b[0..4].copy_from_slice(b"\x7fELF");
    b[4] = 2; // 64-bit
    b[5] = 1; // LE
    b[6] = 1; // version
    b[16..18].copy_from_slice(&3u16.to_le_bytes()); // ET_DYN
    b[18..20].copy_from_slice(&62u16.to_le_bytes()); // x86-64
    b[24..32].copy_from_slice(&0x1040u64.to_le_bytes()); // entry
    b[32..40].copy_from_slice(&64u64.to_le_bytes()); // phoff
    b[54..56].copy_from_slice(&56u16.to_le_bytes()); // phentsize
    b[56..58].copy_from_slice(&1u16.to_le_bytes()); // phnum
    // PT_GNU_STACK non-executable (flags=6 RW)
    b[64..68].copy_from_slice(&0x6474_e551u32.to_le_bytes());
    b[68..72].copy_from_slice(&6u32.to_le_bytes());
    b
}

fn make_minimal_pe64() -> Vec<u8> {
    let mut b = vec![0u8; 256];
    b[0..2].copy_from_slice(b"MZ");
    b[0x3C..0x40].copy_from_slice(&64u32.to_le_bytes());
    b[64..68].copy_from_slice(b"PE\0\0");
    b[68..70].copy_from_slice(&0x8664u16.to_le_bytes()); // AMD64
    b[70..72].copy_from_slice(&0u16.to_le_bytes()); // 0 sections
    b[84..86].copy_from_slice(&112u16.to_le_bytes()); // opt header size
    b[88..90].copy_from_slice(&0x020bu16.to_le_bytes()); // PE32+
    b[88 + 68..88 + 70].copy_from_slice(&3u16.to_le_bytes()); // Console
    b[88 + 70..88 + 72].copy_from_slice(&0x0140u16.to_le_bytes()); // ASLR + NX
    b
}

#[test]
fn exec_apk_plist_and_torrent_parsers() {
    let elf = exec::inspect_executable(&make_minimal_elf64()).unwrap();
    assert!(elf.contains("ELF 64-bit") && elf.contains("x86-64") && elf.contains("NX zapnuto"));

    let pe = exec::inspect_executable(&make_minimal_pe64()).unwrap();
    assert!(pe.contains("PE32+") && pe.contains("ASLR=ano"));

    // Minimal APK zip
    let mut apk_buf = Vec::new();
    {
        let mut w = ZipWriter::new(std::io::Cursor::new(&mut apk_buf));
        let o = SimpleFileOptions::default();
        w.start_file("classes.dex", o).unwrap();
        w.write_all(b"dex\n035\0").unwrap();
        w.start_file("lib/arm64-v8a/libapp.so", o).unwrap();
        w.write_all(b"x").unwrap();
        w.start_file("META-INF/CERT.RSA", o).unwrap();
        w.write_all(b"sig").unwrap();
        w.finish().unwrap();
    }
    let apk = apk_plist::inspect_apk(&apk_buf).unwrap();
    assert!(apk.contains("DEX soubory: 1") && apk.contains("arm64-v8a"));

    // XML plist
    let xml_plist = br#"<?xml version="1.0"?><plist version="1.0"><dict><key>Name</key><string>QUANT</string><key>Count</key><integer>42</integer></dict></plist>"#;
    let pl = apk_plist::inspect_plist(xml_plist).unwrap();
    assert!(pl.contains("\"Name\": \"QUANT\"") && pl.contains("42"));

    // Valid bencode torrent
    let tor = b"d8:announce19:https://tr.test/ann4:infod6:lengthi1024e4:name8:test.bin12:piece lengthi512e6:pieces40:aaaaaaaaaaaaaaaaaaaabbbbbbbbbbbbbbbbbbbbee";
    let ti = torrent::inspect_torrent(tor).unwrap();
    assert!(ti.contains("test.bin") && ti.contains("1024 B") && ti.contains("Počet kusů: 2") && ti.contains("https://tr.test/ann"));
}

#[test]
fn sqlite_font_gzip_tar_dummy_strings_and_entropy() {
    let dir = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);

    // Build synthetic 1-page SQLite 3 database with sqlite_master leaf cell pointing to itself?
    // Even simpler: valid header + 1 leaf table B-tree page with 1 schema row (table "items" root=0).
    let mut db = vec![0u8; 4096];
    db[..16].copy_from_slice(b"SQLite format 3\0");
    db[16..18].copy_from_slice(&4096u16.to_be_bytes());
    db[28..32].copy_from_slice(&1u32.to_be_bytes());
    db[56..60].copy_from_slice(&1u32.to_be_bytes()); // UTF-8
    db[100] = 0x0D; // leaf table B-tree
    db[103..105].copy_from_slice(&1u16.to_be_bytes()); // 1 cell
    db[108..110].copy_from_slice(&2000u16.to_be_bytes()); // cell offset
    // Record: ("table", "users", "users", 2, "CREATE TABLE users(id INT)")
    let rec: Vec<u8> = {
        let mut r = vec![0x06, 23, 23, 23, 8, 65]; // hdr_len=6; stypes: 5-byte text x3, int 0, 26-byte text
        r.extend_from_slice(b"tableusersusersCREATE TABLE users(id INT)");
        r
    };
    let mut cell = vec![rec.len() as u8, 1]; // payload len varint, rowid=1
    cell.extend_from_slice(&rec);
    db[2000..2000 + cell.len()].copy_from_slice(&cell);
    let sq = sqlite::inspect_sqlite(&db).unwrap();
    assert!(sq.contains("SQLite 3") && sq.contains("users"));

    // Font inspect using embedded Ubuntu-Light font bytes
    let fonts = eframe::egui::FontDefinitions::default();
    let ttf_bytes = fonts.font_data.get("Ubuntu-Light").unwrap().font.to_vec();
    let (ftxt, fimg) = font_archive::inspect_font(&ttf_bytes).unwrap();
    assert!(ftxt.contains("Česká diakritika: kompletní"));
    assert_eq!(fimg.dimensions(), (720, 160));

    // GZIP round-trip + CRC check
    let mut enc = GzEncoder::new(Vec::new(), Compression::default());
    enc.write_all(b"Ahoj z GZIP testu!").unwrap();
    let gz = enc.finish().unwrap();
    let gi = font_archive::inspect_gzip(&gz).unwrap();
    assert!(gi.contains("Kontrola CRC-32: OK") && gi.contains("Ahoj z GZIP"));

    // TAR header test with valid checksum
    let mut tar = vec![0u8; 1536];
    tar[..9].copy_from_slice(b"hello.txt");
    tar[100..107].copy_from_slice(b"0000644");
    tar[124..135].copy_from_slice(b"00000000005");
    tar[156] = b'0';
    tar[148..156].fill(b' ');
    let chk: u32 = tar[..512].iter().map(|&b| u32::from(b)).sum();
    tar[148..155].copy_from_slice(format!("{chk:06o}\0").as_bytes());
    tar[512..517].copy_from_slice(b"hello");
    let ti = font_archive::inspect_tar(&tar).unwrap();
    assert!(ti.contains("hello.txt") && ti.contains("5 B"));

    // Dummy file
    let dummy = misc::create_dummy_file(4096, DummyFill::Pattern, dir.path(), &cancel).unwrap();
    assert_eq!(std::fs::metadata(dummy).unwrap().len(), 4096);

    // Strings extractor (ASCII + UTF-16LE)
    let mut bin = vec![0u8, 0, 1, 2];
    bin.extend_from_slice(b"HelloWorld");
    bin.extend_from_slice(&[0, 0]);
    for c in "WinText".encode_utf16() { bin.extend_from_slice(&c.to_le_bytes()); }
    let strs = misc::extract_strings(&bin, 4, 100);
    assert!(strs.contains("HelloWorld") && strs.contains("WinText"));

    // Entropy graph: zeros = 0.0, uniform bytes ≈ 8.0
    assert!((misc::shannon_entropy(&[0u8; 1024]) - 0.0).abs() < 0.001);
    let uniform: Vec<u8> = (0..1024).map(|i| (i % 256) as u8).collect();
    assert!(misc::shannon_entropy(&uniform) > 7.99);
    let (eg_img, eg_txt) = misc::entropy_graph(&uniform, 16);
    assert_eq!(eg_img.dimensions(), (640, 240));
    assert!(eg_txt.contains("7,5") || eg_txt.contains("8.000") || eg_txt.contains("bitů/bajt"));
}

#[test]
fn weird_and_corrupted_inputs_never_panic() {
    for sample in [
        &b""[..],
        &b"\x7fELF\x02\x01\xff\xff"[..],
        &b"MZ\x00\x00"[..],
        &b"bplist00\xff\xff\xff\xff"[..],
        &b"SQLite format 3\0\x00\x01"[..],
        &b"\x1f\x8b\x08\x00\x00"[..],
        &b"d999999999:abc"[..],
        &b"d1:ai1ee"[..],
    ] {
        let _ = exec::inspect_executable(sample);
        let _ = apk_plist::inspect_apk(sample);
        let _ = apk_plist::inspect_plist(sample);
        let _ = torrent::inspect_torrent(sample);
        let _ = sqlite::inspect_sqlite(sample);
        let _ = font_archive::inspect_font(sample);
        let _ = font_archive::inspect_gzip(sample);
        let _ = font_archive::inspect_tar(sample);
        let _ = misc::extract_strings(sample, 4, 100);
        let _ = misc::entropy_graph(sample, 16);
    }
}

#[test]
fn audit_fuzz_2500_seeded_inputs_all_parsers() {
    use rand::{Rng, SeedableRng, rngs::StdRng};
    let mut rng = StdRng::seed_from_u64(0xA0D1_7202);
    let fonts = eframe::egui::FontDefinitions::default();
    let ttf_bytes = fonts.font_data.get("Ubuntu-Light").unwrap().font.to_vec();

    for i in 0..2_500usize {
        let len = rng.gen_range(0..=160usize);
        let mut buf = vec![0u8; len];
        rng.fill(&mut buf[..]);
        // Mutate real magic prefixes for deep parser fuzzing (not just early rejects).
        match i % 10 {
            0 if buf.len() >= 4 => buf[..4].copy_from_slice(b"\x7fELF"),
            1 if buf.len() >= 2 => buf[..2].copy_from_slice(b"MZ"),
            2 if buf.len() >= 8 => buf[..8].copy_from_slice(b"bplist00"),
            3 if buf.len() >= 16 => buf[..16].copy_from_slice(b"SQLite format 3\0"),
            4 if buf.len() >= 2 => buf[..2].copy_from_slice(&[0x1F, 0x8B]),
            5 if buf.len() >= 7 => buf[..7].copy_from_slice(b"d4:info"),
            6 if buf.len() >= 4 => buf[..4].copy_from_slice(&ttf_bytes[..4]),
            7 if buf.len() >= 4 => buf[..4].copy_from_slice(&[0x50, 0x4B, 0x03, 0x04]),
            8 if buf.len() >= 5 => buf[..5].copy_from_slice(b"%PDF-"),
            _ => {}
        }
        let s = String::from_utf8_lossy(&buf);

        // file_inspect
        let _ = exec::inspect_executable(&buf);
        let _ = apk_plist::inspect_apk(&buf);
        let _ = apk_plist::inspect_plist(&buf);
        let _ = torrent::inspect_torrent(&buf);
        let _ = sqlite::inspect_sqlite(&buf);
        let _ = font_archive::inspect_font(&buf);
        let _ = font_archive::inspect_gzip(&buf);
        let _ = font_archive::inspect_tar(&buf);
        let _ = misc::extract_strings(&buf, 4, 32);

        // security_check
        let _ = crate::security_check::web::analyze_url(&s, false);
        let _ = crate::security_check::web::analyze_homoglyphs(&s, false);
        let _ = crate::security_check::web::analyze_email_headers(&s, false);
        let _ = crate::security_check::web::analyze_security_headers(&s, false);
        let _ = crate::security_check::text::identify_hash(&s, false);
        let _ = crate::security_check::text::luhn_valid(&s);
        let _ = crate::security_check::text::redact_pii(&s, &crate::security_check::Plan::default());
        let _ = crate::security_check::office::strip_office_bytes(&buf, false);
        let _ = crate::security_check::crypto_keys::jwk_to_pem(&s);
        let _ = crate::security_check::crypto_keys::pem_to_jwk(&s);
        let _ = crate::security_check::crypto_keys::decode_csr(&s, false);

        // file_tools / media_edit / qr_codes / image_plus / sound_lab parsers
        let _ = crate::image_plus::color::parse_cube_lut(&s);
        let _ = crate::pdf_plus::outline::parse_bookmarks(&s, 5);
        let _ = crate::pdf_plus::decode_pdf_string(&buf);
        let _ = crate::sound_lab::dsp::freq_to_note(rng.gen_range(-100.0..20000.0), 440.0, 5.0);
        let _ = crate::media_edit::subtitles::parse_subtitles(&s);
        let _ = crate::file_tools::info::detect_bytes(&buf, None);
        let _ = crate::file_tools::info::detect_encoding(&buf);
        let _ = crate::file_tools::info::parse_hex_offset(&s, 1024, false);
        let _ = crate::file_tools::contacts::parse_ics(&s, false);
        let _ = crate::qr_codes::payload::describe_payload(&s, false);
        if i % 10 == 0 {
            let _ = crate::pdf_plus::redact::verify_absent(&buf, "secret");
        }
    }
}

#[test]
fn audit_random_roundtrips_and_cli_cross_checks() {
    use rand::{Rng, SeedableRng, rngs::StdRng};
    use std::process::Command;
    let dir = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);
    let mut rng = StdRng::seed_from_u64(0x524F_554E);

    // 1. Randomized QENC text + LSB steganography + PEM/DER round-trips
    for round in 0..16 {
        let len = rng.gen_range(1..120usize);
        let msg: String = (0..len)
            .map(|_| {
                const CHARS: &[char] = &['a', 'z', '0', '9', ' ', 'ě', 'š', 'č', 'ř', 'ž', 'ů', 'Á', '!', '/'];
                CHARS[rng.gen_range(0..CHARS.len())]
            })
            .collect();
        // Stego round-trip
        let cover = image::RgbaImage::from_fn(48, 48, |x, y| {
            image::Rgba([(x * 5) as u8, (y * 5) as u8, ((x + y) * 3) as u8, 255])
        });
        let stego_img = crate::image_plus::stego::hide_text(&cover, &msg).unwrap();
        assert_eq!(crate::image_plus::stego::reveal_text(&stego_img).unwrap(), msg, "stego round {round}");

        // PDF string encode/decode round-trip (ASCII + Czech UTF-16BE)
        let pdf_obj = crate::pdf_plus::encode_pdf_string(&msg);
        if let lopdf::Object::String(bytes, _) = pdf_obj {
            assert_eq!(crate::pdf_plus::decode_pdf_string(&bytes), msg, "pdf string round {round}");
        }
    }

    // 2. Real SQLite 3 database, binary plist, gzip & tar created by Python stdlib
    let py_ok = Command::new("python3").arg("--version").output().is_ok_and(|o| o.status.success());
    if py_ok {
        let script = r#"
import sqlite3, plistlib, gzip, tarfile, io, sys, pathlib
d = pathlib.Path(sys.argv[1])
con = sqlite3.connect(d / "real.sqlite")
con.execute("CREATE TABLE zakaznici (id INTEGER PRIMARY KEY, jmeno TEXT, castka REAL)")
con.execute("INSERT INTO zakaznici (jmeno, castka) VALUES ('Jan Novák', 1234.5)")
con.execute("INSERT INTO zakaznici (jmeno, castka) VALUES ('Eva Malá', 99.0)")
con.commit()
con.close()
with open(d / "real.bplist", "wb") as f:
    plistlib.dump({"app": "QUANT", "ver": 2, "items": [1, True, "čeština"]}, f, fmt=plistlib.FMT_BINARY)
with gzip.open(d / "real.gz", "wb") as f:
    f.write(b"Independent Python gzip check 12345")
with tarfile.open(d / "real.tar", "w") as tf:
    data = b"tar payload data"
    ti = tarfile.TarInfo("dir/ukazka.txt")
    ti.size = len(data)
    tf.addfile(ti, io.BytesIO(data))
"#;
        let st = Command::new("python3").args(["-c", script]).arg(dir.path()).status().unwrap();
        assert!(st.success(), "python fixture script failed");

        let db = std::fs::read(dir.path().join("real.sqlite")).unwrap();
        let sq = sqlite::inspect_sqlite(&db).unwrap();
        assert!(sq.contains("zakaznici") && sq.contains("Jan Novák") && sq.contains("Eva Malá"), "sq={sq}");

        let bp = std::fs::read(dir.path().join("real.bplist")).unwrap();
        let pl = apk_plist::inspect_plist(&bp).unwrap();
        assert!(pl.contains("Binary plist") && pl.contains("QUANT") && pl.contains("čeština"), "pl={pl}");

        let gz = std::fs::read(dir.path().join("real.gz")).unwrap();
        let gi = font_archive::inspect_gzip(&gz).unwrap();
        assert!(gi.contains("CRC-32: OK") && gi.contains("Independent Python gzip"), "gi={gi}");

        let tr_b = std::fs::read(dir.path().join("real.tar")).unwrap();
        let ti = font_archive::inspect_tar(&tr_b).unwrap();
        assert!(ti.contains("dir/ukazka.txt") && ti.contains("16 B"), "ti={ti}");
    }

    // 3. Independent OpenSSL verification of generated CSR
    let ssl_ok = Command::new("openssl").arg("version").output().is_ok_and(|o| o.status.success());
    if ssl_ok {
        let csr_out = crate::security_check::apply(
            &crate::security_check::Plan {
                action: crate::security_check::Action::CsrGenerate,
                csr_cn: "audit.example.cz".into(),
                csr_org: "QUANT Audit".into(),
                csr_sans: "www.audit.example.cz".into(),
                ..Default::default()
            },
            dir.path(),
            false,
            &cancel,
        )
        .unwrap();
        let out = Command::new("openssl")
            .args(["req", "-in"])
            .arg(&csr_out.files[0])
            .args(["-noout", "-verify", "-subject"])
            .output()
            .unwrap();
        let combined = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "openssl csr verify failed: {combined}");
        assert!(combined.contains("audit.example.cz"), "subject missing: {combined}");
    }

    // 4. Independent ffprobe verification of drum machine WAV export
    let ffprobe_ok = Command::new("ffprobe").arg("-version").output().is_ok_and(|o| o.status.success());
    if ffprobe_ok {
        let stereo = crate::sound_lab::dsp::render_drum_stereo(&crate::sound_lab::dsp::DrumPattern::default(), 1, 44_100);
        let wav = crate::sound_lab::dsp::encode_wav_stereo(&stereo, 44_100);
        let wp = crate::sound_lab::save_wav_bytes(&wav, "audit-drums", dir.path()).unwrap();
        let probe = Command::new("ffprobe")
            .args(["-v", "error", "-show_entries", "stream=codec_name,sample_rate,channels", "-of", "csv=p=0"])
            .arg(&wp)
            .output()
            .unwrap();
        let txt = String::from_utf8_lossy(&probe.stdout);
        assert!(probe.status.success() && txt.contains("pcm_s16le") && txt.contains("44100") && txt.contains(",2"), "ffprobe={txt}");
    }

    // 5. Independent `unzip -t` check of our ZIP creator
    let unzip_ok = Command::new("unzip").arg("-v").output().is_ok_and(|o| o.status.success());
    if unzip_ok {
        let sample = dir.path().join("ukazka.txt");
        std::fs::write(&sample, "Obsah pro unzip -t test ěščřž!").unwrap();
        let zout = crate::file_tools::apply(
            &crate::file_tools::Plan {
                action: crate::file_tools::Action::ZipCreate,
                files: vec![sample],
                ..Default::default()
            },
            dir.path(),
            false,
            &cancel,
        )
        .unwrap();
        let ut = Command::new("unzip").args(["-t"]).arg(&zout.files[0]).output().unwrap();
        assert!(ut.status.success(), "unzip -t failed: {}", String::from_utf8_lossy(&ut.stdout));
    }
}

#[test]
fn part_c_parquet_viewer() {
    // Build real minimal Apache Parquet file (UNCOMPRESSED, PLAIN, 1 INT32 col `id` with values [10, 20, 30])
    fn varint(out: &mut Vec<u8>, mut n: u64) {
        loop {
            let mut b = (n & 0x7F) as u8;
            n >>= 7;
            if n != 0 { b |= 0x80; }
            out.push(b);
            if n == 0 { break; }
        }
    }
    fn zigzag(out: &mut Vec<u8>, n: i64) {
        varint(out, ((n << 1) ^ (n >> 63)) as u64);
    }
    let mut pq = Vec::new();
    pq.extend_from_slice(b"PAR1");
    let page_off = pq.len() as i64;
    let payload: Vec<u8> = [10i32, 20, 30].iter().flat_map(|v| v.to_le_bytes()).collect();
    // PageHeader (Thrift Compact): type=0 (DATA_PAGE), uncomp_size=12, comp_size=12, data_page_header={num_values=3, encoding=0, def_enc=3, rep_enc=3}
    let mut ph = Vec::new();
    ph.push((1 << 4) | 5); zigzag(&mut ph, 0);
    ph.push((1 << 4) | 5); zigzag(&mut ph, 12);
    ph.push((1 << 4) | 5); zigzag(&mut ph, 12);
    ph.push((2 << 4) | 12); // field 5 (delta 2) struct DataPageHeader
    ph.push((1 << 4) | 5); zigzag(&mut ph, 3); // num_values=3
    ph.push((1 << 4) | 5); zigzag(&mut ph, 0); // encoding=PLAIN
    ph.push((1 << 4) | 5); zigzag(&mut ph, 3); // def_enc=RLE
    ph.push((1 << 4) | 5); zigzag(&mut ph, 3); // rep_enc=RLE
    ph.push(0); // end DataPageHeader
    ph.push(0); // end PageHeader
    pq.extend_from_slice(&ph);
    pq.extend_from_slice(&payload);
    let total_col_sz = (ph.len() + payload.len()) as i64;

    // FileMetaData
    let mut fm = Vec::new();
    fm.push((1 << 4) | 5); zigzag(&mut fm, 2); // version=2
    // field 2: list<SchemaElement> length 2 (root + `id`)
    fm.push((1 << 4) | 9); fm.push((2 << 4) | 12);
    // root schema elem: name="schema", num_children=1
    fm.push((4 << 4) | 8); varint(&mut fm, 6); fm.extend_from_slice(b"schema");
    fm.push((1 << 4) | 5); zigzag(&mut fm, 1);
    fm.push(0);
    // col elem: type=INT32(1), repetition=REQUIRED(0), name="id"
    fm.push((1 << 4) | 5); zigzag(&mut fm, 1);
    fm.push((2 << 4) | 5); zigzag(&mut fm, 0);
    fm.push((1 << 4) | 8); varint(&mut fm, 2); fm.extend_from_slice(b"id");
    fm.push(0);
    // field 3: num_rows=3
    fm.push((1 << 4) | 6); zigzag(&mut fm, 3);
    // field 4: list<RowGroup> length 1
    fm.push((1 << 4) | 9); fm.push((1 << 4) | 12);
    // RowGroup: field 1 columns (list 1 struct), field 3 num_rows=3
    fm.push((1 << 4) | 9); fm.push((1 << 4) | 12);
    // ColumnChunk: field 3 meta_data (struct)
    fm.push((3 << 4) | 12);
    fm.push((4 << 4) | 5); zigzag(&mut fm, 0); // codec UNCOMPRESSED
    fm.push((1 << 4) | 6); zigzag(&mut fm, 3); // num_values
    fm.push((2 << 4) | 6); zigzag(&mut fm, total_col_sz); // total_compressed_size
    fm.push((2 << 4) | 6); zigzag(&mut fm, page_off); // data_page_offset
    fm.push(0); // end ColumnMetaData
    fm.push(0); // end ColumnChunk
    fm.push((2 << 4) | 6); zigzag(&mut fm, 3); // rg num_rows
    fm.push(0); // end RowGroup
    fm.push(0); // end FileMetaData

    let fm_len = fm.len() as u32;
    pq.extend_from_slice(&fm);
    pq.extend_from_slice(&fm_len.to_le_bytes());
    pq.extend_from_slice(b"PAR1");

    let report = msg_parquet::inspect_parquet(&pq).unwrap();
    assert!(report.contains("id : INT32 [UNCOMPRESSED]") && report.contains("Řádků: 3") && report.contains("10") && report.contains("20") && report.contains("30"), "{report}");
    assert!(msg_parquet::inspect_parquet(b"PAR1BADPARE").is_err());
}

/// Every report has both languages.
#[test]
fn reports_speak_both_languages() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.bin");
    for (action, data) in [(Action::ExecInspect, make_minimal_elf64()), (Action::ExecInspect, make_minimal_pe64()), (Action::PlistInspect, b"<plist><dict><key>A</key><integer>42</integer></dict></plist>".to_vec()), (Action::SqliteInspect, b"no".to_vec()), (Action::TorrentInspect, b"d".to_vec()), (Action::GzipInspect, b"x".to_vec()), (Action::ParquetInspect, b"PAR1".to_vec())] {
        std::fs::write(&path, data).unwrap();
        let plan = Plan { action, files: vec![path.clone()], ..Default::default() };
        let [cs, en] = [false, true].map(|en| match apply(&plan, dir.path(), en, &AtomicBool::new(false)) { Ok(o) => o.text, Err(e) => e });
        assert_ne!(cs, en, "{action:?}");
        assert!(!en.contains(['ě', 'š', 'č', 'ř', 'ž', 'ý', 'á', 'í', 'é', 'ů']), "{en}");
    }
}
