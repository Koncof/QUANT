//! QR code generator (with automatic read-back verification), multi-QR image
//! scanner, and barcode generator (Code 128, EAN-13, EAN-8, UPC-A, batch list).
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::engine;
use image::RgbaImage;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

pub mod barcode;
pub mod payload;
pub mod qr;
mod panel;
pub use panel::{Panel, actions};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    QrGenerate,
    QrScan,
    Barcode,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum QrKind {
    #[default]
    Text,
    Url,
    Wifi,
    VCard,
    Email,
    Phone,
    Sms,
    Geo,
    Event,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum EcLevel {
    L,
    #[default]
    M,
    Q,
    H,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum WifiAuth {
    #[default]
    Wpa,
    Wep,
    NoPass,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BarcodeFormat {
    #[default]
    Code128,
    Ean13,
    Ean8,
    UpcA,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ExportFormat {
    #[default]
    Png,
    Svg,
    Both,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub action: Action,
    pub qr_kind: QrKind,
    pub ec_level: EcLevel,
    pub export: ExportFormat,
    pub files: Vec<PathBuf>,
    pub logo_file: Option<PathBuf>,
    // Common QR / colors
    pub text: String,
    pub fg_hex: String,
    pub bg_hex: String,
    pub margin: u32,
    pub size_px: u32,
    pub logo_scale: f32,
    // Wi-Fi
    pub wifi_ssid: String,
    pub wifi_password: String,
    pub wifi_auth: WifiAuth,
    pub wifi_hidden: bool,
    // vCard
    pub vc_name: String,
    pub vc_org: String,
    pub vc_phone: String,
    pub vc_email: String,
    pub vc_url: String,
    // Email / SMS
    pub subject: String,
    pub body: String,
    // Geo
    pub latitude: String,
    pub longitude: String,
    // Event
    pub ev_title: String,
    pub ev_start: String,
    pub ev_end: String,
    pub ev_location: String,
    // Barcode
    pub barcode_format: BarcodeFormat,
    pub barcode_list: String,
    pub bar_module_w: u32,
    pub bar_height: u32,
    pub bar_show_text: bool,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            action: Action::default(),
            qr_kind: QrKind::Text,
            ec_level: EcLevel::M,
            export: ExportFormat::Png,
            files: Vec::new(),
            logo_file: None,
            text: String::new(),
            fg_hex: "#000000".into(),
            bg_hex: "#ffffff".into(),
            margin: 4,
            size_px: 512,
            logo_scale: 0.2,
            wifi_ssid: String::new(),
            wifi_password: String::new(),
            wifi_auth: WifiAuth::Wpa,
            wifi_hidden: false,
            vc_name: String::new(),
            vc_org: String::new(),
            vc_phone: String::new(),
            vc_email: String::new(),
            vc_url: String::new(),
            subject: String::new(),
            body: String::new(),
            latitude: "50.0755".into(),
            longitude: "14.4378".into(),
            ev_title: String::new(),
            ev_start: "20261226T100000Z".into(),
            ev_end: "20261226T110000Z".into(),
            ev_location: String::new(),
            barcode_format: BarcodeFormat::Ean13,
            barcode_list: String::new(),
            bar_module_w: 3,
            bar_height: 110,
            bar_show_text: true,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Out {
    pub preview: Option<RgbaImage>,
    pub text: String,
    pub svg: String,
    pub note: String,
    pub verified: Option<bool>,
    pub files: Vec<PathBuf>,
}

pub(crate) fn tr(en: bool, cs: &str, text: &str) -> String {
    if en { text.to_owned() } else { cs.to_owned() }
}

pub(crate) fn save_bytes(bytes: &[u8], name: &str, ext: &str, output: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let safe: String = name
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '-' } else { c })
        .take(64)
        .collect();
    let stem = if safe.trim().is_empty() { "kod" } else { safe.trim() };
    let path = temp.path().join(format!("{stem}.{ext}"));
    fs::write(&path, bytes).map_err(engine::err)?;
    engine::publish(&path, output)
}

pub fn apply(plan: &Plan, output: &Path, save: bool, en: bool, cancel: &AtomicBool) -> Result<Out, String> {
    if cancel.load(std::sync::atomic::Ordering::SeqCst) {
        return Err(tr(en, "Zrušeno.", "Cancelled."));
    }
    match plan.action {
        Action::QrGenerate => qr::generate_action(plan, output, save, en),
        Action::QrScan => qr::scan_action(plan, en, cancel),
        Action::Barcode => barcode::run(plan, output, save, en, cancel),
    }
}

#[cfg(test)]
mod tests;
