//! Offline security inspection, redaction, password hashing and key tools.
//! Everything runs strictly locally with zero network access, and no result
//! ever claims that a link, email, header or file is guaranteed safe.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::engine;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

pub mod crypto_keys;
pub mod extras;
pub mod office;
pub mod text;
pub mod web;
mod panel;
pub use panel::{Panel, actions};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    UrlAnalyze,
    HomoglyphCheck,
    EmailHeaders,
    SecurityHeaders,
    CspBuild,
    HashIdentify,
    LuhnCheck,
    TextRedact,
    OfficeMetaStrip,
    BcryptHash,
    BcryptVerify,
    Argon2Hash,
    Argon2Verify,
    PemDerConvert,
    JwkPemConvert,
    CsrDecode,
    CsrGenerate,
    SshKeyFingerprint,
    JwtGenerate,
    CryptoRecipe,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum DerPemLabel {
    #[default]
    Auto,
    Certificate,
    CertificateRequest,
    PublicKey,
    PrivateKey,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub action: Action,
    pub input: String,
    pub secondary: String, // hash to verify / extra terms / DER label
    pub files: Vec<PathBuf>,
    // Redact toggles
    pub redact_email: bool,
    pub redact_phone: bool,
    pub redact_rc: bool,
    pub redact_card: bool,
    pub redact_bank: bool,
    pub redact_ip: bool,
    pub redact_custom_terms: String,
    // CSP builder
    pub csp_default_src: String,
    pub csp_script_src: String,
    pub csp_style_src: String,
    pub csp_img_src: String,
    pub csp_connect_src: String,
    pub csp_font_src: String,
    pub csp_frame_ancestors: String,
    pub csp_upgrade_insecure: bool,
    pub csp_report_only: bool,
    // Password hashing
    pub bcrypt_cost: u32,
    pub argon2_mem_kib: u32,
    pub argon2_iterations: u32,
    pub argon2_parallelism: u32,
    // PEM/DER
    pub pem_label: DerPemLabel,
    // CSR generate
    pub csr_cn: String,
    pub csr_org: String,
    pub csr_country: String,
    pub csr_city: String,
    pub csr_sans: String,
    // Part C: JWT HS256
    pub jwt_secret: String,
    pub jwt_sub: String,
    pub jwt_iss: String,
    pub jwt_aud: String,
    pub jwt_exp_minutes: u32,
    // Part C: Crypto recipe workbench
    pub recipe_steps: Vec<extras::RecipeOp>,
    pub recipe_next_op: extras::RecipeOp,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            action: Action::default(),
            input: String::new(),
            secondary: String::new(),
            files: Vec::new(),
            redact_email: true,
            redact_phone: true,
            redact_rc: true,
            redact_card: true,
            redact_bank: true,
            redact_ip: false,
            redact_custom_terms: String::new(),
            csp_default_src: "'self'".into(),
            csp_script_src: "'self'".into(),
            csp_style_src: "'self'".into(),
            csp_img_src: "'self' data:".into(),
            csp_connect_src: "'self'".into(),
            csp_font_src: "'self'".into(),
            csp_frame_ancestors: "'none'".into(),
            csp_upgrade_insecure: true,
            csp_report_only: false,
            bcrypt_cost: 10,
            argon2_mem_kib: 19_456,
            argon2_iterations: 2,
            argon2_parallelism: 1,
            pem_label: DerPemLabel::Auto,
            csr_cn: "example.cz".into(),
            csr_org: String::new(),
            csr_country: "CZ".into(),
            csr_city: String::new(),
            csr_sans: String::new(),
            jwt_secret: String::new(),
            jwt_sub: "user-123".into(),
            jwt_iss: "quant-local".into(),
            jwt_aud: String::new(),
            jwt_exp_minutes: 60,
            recipe_steps: vec![extras::RecipeOp::Base64Encode, extras::RecipeOp::Sha256],
            recipe_next_op: extras::RecipeOp::Base64Encode,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Out {
    pub text: String,
    pub note: String,
    pub warning: Option<String>,
    pub files: Vec<PathBuf>,
}

pub(crate) fn tr(en: bool, cs: &str, text: &str) -> String {
    if en { text.to_owned() } else { cs.to_owned() }
}

pub(crate) fn check_cancel(cancel: &AtomicBool, en: bool) -> Result<(), String> {
    if cancel.load(std::sync::atomic::Ordering::SeqCst) {
        Err(tr(en, "Zrušeno.", "Cancelled."))
    } else {
        Ok(())
    }
}

pub(crate) fn safety_disclaimer(en: bool) -> String {
    tr(
        en,
        "Pouze místní rozbor (nic se neposílá na internet). Výsledek nikdy nezaručuje, že je odkaz, e-mail nebo soubor bezpečný.",
        "Local offline analysis only (nothing is sent over the network). Results never guarantee that a link, email or file is safe.",
    )
}

pub(crate) fn save_bytes(bytes: &[u8], name: &str, ext: &str, output: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let safe: String = name
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '-' } else { c })
        .take(80)
        .collect();
    let path = temp.path().join(format!("{safe}.{ext}"));
    fs::write(&path, bytes).map_err(engine::err)?;
    engine::publish(&path, output)
}

pub fn apply(plan: &Plan, output: &Path, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    crate::form::speak(en);
    check_cancel(cancel, en)?;
    match plan.action {
        Action::UrlAnalyze | Action::HomoglyphCheck | Action::EmailHeaders | Action::SecurityHeaders | Action::CspBuild => {
            web::run(plan, en)
        }
        Action::HashIdentify | Action::LuhnCheck | Action::TextRedact => text::run(plan, en),
        Action::OfficeMetaStrip => office::run(plan, output, en, cancel),
        Action::BcryptHash
        | Action::BcryptVerify
        | Action::Argon2Hash
        | Action::Argon2Verify
        | Action::PemDerConvert
        | Action::JwkPemConvert
        | Action::CsrDecode
        | Action::CsrGenerate => crypto_keys::run(plan, output, en, cancel),
        Action::SshKeyFingerprint => extras::ssh_fingerprints(&plan.input, en),
        Action::JwtGenerate => extras::generate_jwt_hs256(plan, en),
        Action::CryptoRecipe => extras::run_recipe(&plan.input, &plan.recipe_steps, en),
    }
}

#[cfg(test)]
mod tests;
