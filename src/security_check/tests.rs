use super::*;
use std::{io::Write, sync::atomic::AtomicBool};
use zip::{ZipWriter, write::SimpleFileOptions};

#[test]
fn url_homoglyph_email_headers_and_csp() {
    let (url_txt, url_hits) = web::analyze_url("http://paypal.com.evil.tk/login?redirect=http://x", false);
    assert!(url_hits >= 3);
    assert!(url_txt.contains("nezaručuje"));

    let (hg_txt, hg_hits) = web::analyze_homoglyphs("p\u{0430}ypal.com\u{200B}", false);
    assert!(hg_hits >= 2);
    assert!(hg_txt.contains("Cyrillic"));

    let mail = "From: a@example.com\nReply-To: b@evil.org\nAuthentication-Results: mx; spf=fail dkim=pass dmarc=reject\nReceived: hop1\n\nBody";
    let em = web::analyze_email_headers(mail, false);
    assert!(em.contains("SPF: fail"));
    assert!(em.contains("DKIM: pass"));
    assert!(em.contains("DMARC: reject"));
    assert!(em.contains("≠"));

    let sec = web::analyze_security_headers("Content-Security-Policy: default-src 'self' 'unsafe-inline'\nX-Powered-By: PHP/8", false);
    assert!(sec.contains("VAROVÁNÍ"));
    assert!(sec.contains("CHYBÍ"));
    assert!(sec.contains("x-powered-by"));

    let csp = web::build_csp(&Plan::default());
    assert!(csp.starts_with("Content-Security-Policy: default-src 'self'"));
}

#[test]
fn hash_identify_luhn_and_pii_redaction() {
    assert!(text::identify_hash("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855", false).contains("SHA-256"));
    assert!(text::identify_hash("$2b$12$abcdefghijklmnopqrstuu", false).contains("bcrypt"));
    assert!(text::identify_hash("$argon2id$v=19$m=19456,t=2,p=1$abc$def", false).contains("Argon2id"));

    assert!(text::luhn_valid("4532015112830366")); // classic Visa test number
    assert!(!text::luhn_valid("4532015112830367"));
    assert_eq!(text::luhn_check_digit("453201511283036"), Some(6));
    // Extra Open Jellykit published Luhn test vectors
    for ok in ["4111111111111111", "4012888888881881", "5555555555554444", "2223003122003222", "378282246310005", "6011111111111117", "3530111333300000", "30569309025904", "6200000000000005", "79927398713"] {
        assert!(text::luhn_valid(ok), "failed Luhn: {ok}");
    }
    assert!(!text::luhn_valid("5555555555555444")); // transposed digits
    assert!(!text::luhn_valid("79927398710"));
    assert_eq!(text::luhn_check_digit("7992739871"), Some(3));
    assert_eq!(text::luhn_check_digit("37828224631000"), Some(5));

    let sample = "Email jan@novak.cz, tel +420 777 123 456, RČ 850101/0012, účet 19-2000145399/0800, IBAN CZ65 0800 0000 1920 0014 5399, karta 4532 0151 1283 0366, tajné SLOVO.";
    let plan = Plan {
        redact_custom_terms: "SLOVO".into(),
        ..Default::default()
    };
    let (red, cnt) = text::redact_pii(sample, &plan);
    assert!(cnt >= 6, "cnt={cnt}, red={red}");
    assert!(!red.contains("jan@novak.cz"));
    assert!(!red.contains("850101/0012"));
    assert!(!red.contains("2000145399/0800"));
    assert!(!red.contains("4532 0151 1283 0366"));
    assert!(!red.contains("SLOVO"));
    assert!(red.contains("[EMAIL]"));
    assert!(red.contains("[RODNÉ ČÍSLO]"), "red={red}");
    assert!(red.contains("[KARTA]"));
}

#[test]
fn office_metadata_strip_docx_and_odt_and_reject_ole2() {
    assert!(office::strip_office_bytes(&[0xD0, 0xCF, 0x11, 0xE0, 0, 0], false).is_err());

    // Build minimal DOCX zip
    let mut raw = Vec::new();
    {
        let mut w = ZipWriter::new(std::io::Cursor::new(&mut raw));
        let o = SimpleFileOptions::default();
        w.start_file("[Content_Types].xml", o).unwrap();
        w.write_all(br#"<Types><Override PartName="/docProps/custom.xml" ContentType="x"/></Types>"#).unwrap();
        w.start_file("_rels/.rels", o).unwrap();
        w.write_all(br#"<Relationships><Relationship Id="r1" Target="docProps/custom.xml"/></Relationships>"#).unwrap();
        w.start_file("docProps/core.xml", o).unwrap();
        w.write_all(b"<cp:coreProperties><dc:creator>Tajny Autor</dc:creator><dc:title>Tajny Nazev</dc:title></cp:coreProperties>").unwrap();
        w.start_file("docProps/custom.xml", o).unwrap();
        w.write_all(b"<Properties>SECRET</Properties>").unwrap();
        w.start_file("word/document.xml", o).unwrap();
        w.write_all(b"<w:document>Obsah zustane</w:document>").unwrap();
        w.finish().unwrap();
    }
    let (cleaned_bytes, parts) = office::strip_office_bytes(&raw, false).unwrap();
    assert!(!parts.is_empty());
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(&cleaned_bytes)).unwrap();
    assert!(z.by_name("docProps/custom.xml").is_err());
    let mut core = String::new();
    std::io::Read::read_to_string(&mut z.by_name("docProps/core.xml").unwrap(), &mut core).unwrap();
    assert!(!core.contains("Tajny Autor"));
    let mut doc = String::new();
    std::io::Read::read_to_string(&mut z.by_name("word/document.xml").unwrap(), &mut doc).unwrap();
    assert!(doc.contains("Obsah zustane"));

    // Build minimal ODT zip
    let mut odt_raw = Vec::new();
    {
        let mut w = ZipWriter::new(std::io::Cursor::new(&mut odt_raw));
        let o = SimpleFileOptions::default();
        w.start_file("meta.xml", o).unwrap();
        w.write_all(b"<office:document-meta><meta:initial-creator>Petr Tajny</meta:initial-creator></office:document-meta>").unwrap();
        w.finish().unwrap();
    }
    let (odt_clean, _) = office::strip_office_bytes(&odt_raw, false).unwrap();
    let mut oz = zip::ZipArchive::new(std::io::Cursor::new(&odt_clean)).unwrap();
    let mut meta = String::new();
    std::io::Read::read_to_string(&mut oz.by_name("meta.xml").unwrap(), &mut meta).unwrap();
    assert!(!meta.contains("Petr Tajny"));
}

#[test]
fn bcrypt_argon2_jwk_pem_der_and_csr_roundtrips() {
    let dir = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);

    // bcrypt hash + verify (low cost for fast test)
    let h = apply(&Plan { action: Action::BcryptHash, input: "Heslo123!".into(), bcrypt_cost: 4, ..Default::default() }, dir.path(), false, &cancel).unwrap();
    let ok = apply(&Plan { action: Action::BcryptVerify, input: "Heslo123!".into(), secondary: h.text.clone(), ..Default::default() }, dir.path(), false, &cancel).unwrap();
    assert!(ok.text.contains("SHODA"));
    let bad = apply(&Plan { action: Action::BcryptVerify, input: "spatne".into(), secondary: h.text, ..Default::default() }, dir.path(), false, &cancel).unwrap();
    assert!(bad.text.contains("NESHODA"));

    // Argon2id hash + verify
    let ah = apply(&Plan { action: Action::Argon2Hash, input: "Dlouhé heslo ěščřž".into(), argon2_mem_kib: 1024, argon2_iterations: 1, ..Default::default() }, dir.path(), false, &cancel).unwrap();
    let aok = apply(&Plan { action: Action::Argon2Verify, input: "Dlouhé heslo ěščřž".into(), secondary: ah.text, ..Default::default() }, dir.path(), false, &cancel).unwrap();
    assert!(aok.text.contains("SHODA"));

    // Ed25519 JWK -> PEM -> JWK round-trip
    let ed_jwk = r#"{"kty":"OKP","crv":"Ed25519","x":"11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo"}"#;
    let pem = crypto_keys::jwk_to_pem(ed_jwk).unwrap();
    assert!(pem.contains("BEGIN PUBLIC KEY"));
    let jwk_back = crypto_keys::pem_to_jwk(&pem).unwrap();
    assert!(jwk_back.contains("11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo"));

    // PEM -> DER -> PEM round-trip + CSR generate & decode (signature verified!)
    let csr_out = apply(
        &Plan {
            action: Action::CsrGenerate,
            csr_cn: "test.example.cz".into(),
            csr_org: "QUANT Test".into(),
            csr_sans: "www.example.cz, 127.0.0.1".into(),
            ..Default::default()
        },
        dir.path(),
        false,
        &cancel,
    )
    .unwrap();
    let csr_pem = fs::read_to_string(&csr_out.files[0]).unwrap();
    let dec = crypto_keys::decode_csr(&csr_pem, false).unwrap();
    assert!(dec.contains("test.example.cz"));
    assert!(dec.contains("PLATNÝ"));
    let der = crypto_keys::parse_pem_blocks(&csr_pem);
    assert_eq!(der.len(), 1);
    let pem2 = crypto_keys::encode_pem("CERTIFICATE REQUEST", &der[0].1);
    assert_eq!(crypto_keys::parse_pem_blocks(&pem2)[0].1, der[0].1);
}

#[test]
fn weird_inputs_never_panic() {
    let _ = web::analyze_url("\u{202E}http://[::1]:99999/\x00", false);
    let _ = web::analyze_homoglyphs("\u{0}\u{FEFF}\u{202E}аbс", false);
    let _ = web::analyze_email_headers(":::\n \t\nFrom ", false);
    let _ = text::redact_pii("999999/9999 000000/0000 1234", &Plan::default());
    assert!(crypto_keys::jwk_to_pem("{}").is_err());
    assert!(crypto_keys::pem_to_jwk("garbage").is_err());
    assert!(crypto_keys::decode_csr("garbage", false).is_err());
    assert!(office::strip_office_bytes(b"not zip", false).is_err());
}

#[test]
fn part_a_office_strip_removes_alt_namespace_prefix_and_rejects_bad_utf8() {
    let mut raw = Vec::new();
    {
        let mut w = ZipWriter::new(std::io::Cursor::new(&mut raw));
        let o = SimpleFileOptions::default();
        w.start_file("[Content_Types].xml", o).unwrap();
        w.write_all(br#"<Types></Types>"#).unwrap();
        w.start_file("docProps/core.xml", o).unwrap();
        w.write_all(
            br#"<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:d="http://purl.org/dc/elements/1.1/"><d:creator>Eva</d:creator><d:title>Tajna</d:title></cp:coreProperties>"#,
        )
        .unwrap();
        w.finish().unwrap();
    }
    let (cleaned_bytes, _) = office::strip_office_bytes(&raw, false).unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(&cleaned_bytes)).unwrap();
    let mut core = String::new();
    std::io::Read::read_to_string(&mut z.by_name("docProps/core.xml").unwrap(), &mut core).unwrap();
    assert!(!core.contains("Eva"), "alt prefix d:creator survived: {core}");
    assert!(!core.contains("Tajna"), "alt prefix d:title survived: {core}");

    // Invalid UTF-8 in core.xml must fail instead of silently copying original bytes.
    let mut bad_utf8 = Vec::new();
    {
        let mut w = ZipWriter::new(std::io::Cursor::new(&mut bad_utf8));
        let o = SimpleFileOptions::default();
        w.start_file("[Content_Types].xml", o).unwrap();
        w.write_all(br#"<Types></Types>"#).unwrap();
        w.start_file("docProps/core.xml", o).unwrap();
        w.write_all(b"<d:creator>\xff\xfeEva</d:creator>").unwrap();
        w.finish().unwrap();
    }
    assert!(office::strip_office_bytes(&bad_utf8, false).is_err(), "invalid UTF-8 core.xml must error");
}

#[test]
fn part_c_ssh_fingerprint_jwt_hs256_and_crypto_recipe() {
    // Generate real Ed25519 key via file_tools/ssh-key and check SHA256 fingerprint matches ssh-key crate!
    let kp = crate::file_tools::apply(
        &crate::file_tools::Plan { action: crate::file_tools::Action::KeyPair, key_algo: crate::file_tools::KeyAlgo::Ed25519, key_comment: "audit@quant".into(), ..Default::default() },
        std::path::Path::new("."), true, &AtomicBool::new(false),
    ).unwrap();
    let fp = extras::ssh_fingerprints(&kp.text, true).unwrap();
    assert!(fp.text.contains("256 SHA256:") && fp.text.contains("audit@quant") && fp.text.contains("MD5:"));
    let expected_sha = kp.note.split_whitespace().find(|s| s.starts_with("SHA256:")).unwrap();
    assert!(fp.text.contains(expected_sha), "fingerprint mismatch: {} vs {}", fp.text, expected_sha);

    // JWT HS256 generation + independent HMAC-SHA256 verification
    let plan = Plan {
        action: Action::JwtGenerate,
        jwt_secret: "0123456789abcdef0123456789abcdef".into(),
        jwt_sub: "eva".into(),
        jwt_iss: "quant".into(),
        jwt_exp_minutes: 30,
        ..Default::default()
    };
    let out = apply(&plan, std::path::Path::new("."), true, &AtomicBool::new(false)).unwrap();
    let token = out.text.lines().next().unwrap();
    let parts: Vec<&str> = token.split('.').collect();
    assert_eq!(parts.len(), 3);
    use hmac::{Hmac, Mac};
    use sha2::Sha256;
    use base64::Engine as _;
    let mut mac = Hmac::<Sha256>::new_from_slice(plan.jwt_secret.as_bytes()).unwrap();
    mac.update(format!("{}.{}", parts[0], parts[1]).as_bytes());
    let sig = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
    assert_eq!(parts[2], sig);

    // Short secret warning
    let short_out = apply(&Plan { jwt_secret: "abc".into(), ..plan }, std::path::Path::new("."), false, &AtomicBool::new(false)).unwrap();
    assert!(short_out.warning.unwrap().contains("32 bajt"));

    // Crypto recipe workbench: round-trip + known SHA-256 vector of "hello"
    let rt = extras::run_recipe(
        "Ahoj světe",
        &[extras::RecipeOp::Utf8ToHex, extras::RecipeOp::Base64Encode, extras::RecipeOp::Base64Decode, extras::RecipeOp::HexToUtf8],
        true,
    ).unwrap();
    assert_eq!(rt.text.lines().next().unwrap(), "Ahoj světe");

    let sh = extras::run_recipe("hello", &[extras::RecipeOp::Sha256], true).unwrap();
    assert!(sh.text.starts_with("2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"));
}
