//! The screen of the file and security tools, matching QUANT's panel contract.
use super::{
    Action, BytesFormat, Cipher, EncodingChoice, HashAlgo, IcsFormat, KeyAlgo, LineEnding, Out,
    PassCase, PassLang, PassSep, Plan, RenameCase, SplitUnit, TreeStyle, ZipLevel, apply, rename,
};
use crate::engine;
use eframe::egui::{
    Button, Color32, ComboBox, DragValue, FontId, Grid, Label, Margin, RichText, ScrollArea,
    TextEdit, Ui, vec2,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::SeqCst},
        mpsc::{Receiver, TryRecvError, channel},
    },
    thread,
    time::{Duration, Instant},
};

const RED: Color32 = Color32::from_rgb(255, 116, 126);
const MUTED: Color32 = Color32::from_rgb(182, 182, 191);
const HINT: Color32 = Color32::from_rgb(110, 110, 120);
const SHOWN: usize = 40_000;

type Group = (&'static str, &'static str, &'static [(Action, &'static str, &'static str)]);
const GROUPS: &[Group] = &[
    ("ZIP archivy", "ZIP archives", &[
        (Action::ZipCreate, "Vytvořit ZIP (i s heslem AES)", "Create ZIP (optional AES)"),
        (Action::ZipBrowse, "Prohlédnout ZIP", "Browse ZIP"),
        (Action::ZipExtract, "Rozbalit ZIP", "Extract ZIP"),
    ]),
    ("Šifrování", "Encryption", &[
        (Action::EncryptFile, "Zašifrovat soubor", "Encrypt file"),
        (Action::DecryptFile, "Dešifrovat soubor", "Decrypt file"),
        (Action::EncryptText, "Zašifrovat text", "Encrypt text"),
        (Action::DecryptText, "Dešifrovat text", "Decrypt text"),
    ]),
    ("Kontrola a přejmenování", "Checksums and rename", &[
        (Action::Hash, "Otisky a ověření (hash)", "Checksums and verify"),
        (Action::BatchRename, "Hromadné přejmenování", "Batch rename"),
    ]),
    ("Informace o souborech", "File info", &[
        (Action::FileType, "Typ souboru podle obsahu", "File type by content"),
        (Action::HexView, "HEX náhled", "HEX viewer"),
        (Action::FileCompare, "Porovnat dva soubory", "Compare two files"),
        (Action::FolderTree, "Strom složky", "Folder tree"),
        (Action::TextEncoding, "Kódování textu a konce řádků", "Text encoding and line endings"),
        (Action::FileSplit, "Rozdělit velký soubor", "Split a large file"),
        (Action::FileJoin, "Složit části souboru", "Join file parts"),
    ]),
    ("Klíče a zabezpečení", "Keys and security", &[
        (Action::Passphrase, "Heslo ze slov", "Passphrase"),
        (Action::Pin, "PIN", "PIN"),
        (Action::RandomBytes, "Náhodné bajty", "Random bytes"),
        (Action::BackupCodes, "Záložní kódy", "Backup codes"),
        (Action::PasswordStrength, "Síla hesla", "Password strength"),
        (Action::KeyPair, "Pár klíčů Ed25519 / RSA", "Ed25519 / RSA key pair"),
        (Action::CertDecode, "Čtení certifikátu (X.509)", "Certificate decoder (X.509)"),
    ]),
    ("Kontakty a kalendář", "Contacts and calendar", &[
        (Action::VcfToCsv, "VCF na CSV", "VCF to CSV"),
        (Action::CsvToVcf, "CSV na VCF", "CSV to VCF"),
        (Action::IcsRead, "Čtení kalendáře ICS", "Read ICS calendar"),
    ]),
];

type Answer = Result<Out, String>;
type UndoAnswer = Result<usize, String>;

#[derive(Default)]
pub struct Panel {
    plan: Plan,
    working: Option<Receiver<Answer>>,
    undoing: Option<Receiver<UndoAnswer>>,
    picking: Option<Receiver<(PickerTarget, Vec<PathBuf>)>>,
    cancel: Arc<AtomicBool>,
    out: Option<Answer>,
    last_undo: Option<rename::UndoBatch>,
    undo_msg: Option<Result<String, String>>,
    copied: Option<Instant>,
    saved: Option<Result<PathBuf, String>>,
    last_action: Option<Action>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PickerTarget {
    Files,
    Folder,
    OtherFile,
}

fn poll<T>(slot: &mut Option<Receiver<T>>) -> Option<T> {
    match slot.as_ref()?.try_recv() {
        Ok(v) => {
            *slot = None;
            Some(v)
        }
        Err(TryRecvError::Disconnected) => {
            *slot = None;
            None
        }
        Err(TryRecvError::Empty) => None,
    }
}

fn save_text(text: &str, name: &str, ext: &str, output: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let safe: String = name
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '-' } else { c })
        .collect();
    let path = temp.path().join(format!("{safe}.{ext}"));
    let mark = if ext == "csv" { "\u{feff}" } else { "" };
    fs::write(&path, format!("{mark}{text}")).map_err(engine::err)?;
    engine::publish(&path, output)
}

/// Czech and English names of the actions, in the order that `Panel::choose` takes.
pub fn actions() -> Vec<(&'static str, &'static str)> {
    GROUPS.iter().flat_map(|g| g.2).map(|a| (a.1, a.2)).collect()
}

impl Panel {
    pub fn active(&self) -> bool {
        self.working.is_some() || self.undoing.is_some() || self.picking.is_some()
    }

    /// Chooses an action by its place in `actions`.
    pub fn choose(&mut self, idx: usize) -> Option<&'static str> {
        let (a, _, en) = GROUPS.iter().flat_map(|g| g.2).nth(idx)?;
        self.plan.action = *a;
        // Six suits a PIN, a key needs more.
        if *a == Action::RandomBytes && self.plan.length < 16 {
            self.plan.length = 32;
        }
        self.last_action = None;
        Some(en)
    }

    fn start_work(&mut self, output: &Path, en: bool) {
        self.out = None;
        self.saved = None;
        self.undo_msg = None;
        self.cancel = Arc::default();
        let (plan, out_dir, cancel) = (self.plan.clone(), output.to_owned(), self.cancel.clone());
        let (tx, rx) = channel();
        thread::spawn(move || {
            let res = if plan.action == Action::BatchRename {
                rename::preview_action(&plan, en)
            } else {
                apply(&plan, &out_dir, en, &cancel)
            };
            let _ = tx.send(res);
        });
        self.working = Some(rx);
    }

    fn start_rename_execute(&mut self, en: bool) {
        self.undo_msg = None;
        self.cancel = Arc::default();
        let (plan, cancel) = (self.plan.clone(), self.cancel.clone());
        let (tx, rx) = channel();
        thread::spawn(move || {
            let res = rename::execute(&plan, en, &cancel).map(|batch| {
                let count = batch.items.len();
                Out {
                    text: if en { format!("Renamed {count} files.") } else { format!("Přejmenováno souborů: {count}.") },
                    note: format!("{count}"),
                    extension: "txt",
                    rename_undo: Some(batch),
                    ..Default::default()
                }
            });
            let _ = tx.send(res);
        });
        self.working = Some(rx);
    }

    fn start_undo(&mut self, en: bool) {
        let Some(batch) = self.last_undo.clone() else {
            return;
        };
        self.cancel = Arc::default();
        let cancel = self.cancel.clone();
        let (tx, rx) = channel();
        thread::spawn(move || {
            let _ = tx.send(rename::undo(&batch, en, &cancel));
        });
        self.undoing = Some(rx);
    }

    fn pick(&mut self, target: PickerTarget, multi: bool, folder: bool) {
        if self.picking.is_some() {
            return;
        }
        let (tx, rx) = channel();
        thread::spawn(move || {
            let dialog = rfd::FileDialog::new();
            let paths = if folder {
                dialog.pick_folder().map(|p| vec![p]).unwrap_or_default()
            } else if multi {
                dialog.pick_files().unwrap_or_default()
            } else {
                dialog.pick_file().map(|p| vec![p]).unwrap_or_default()
            };
            let _ = tx.send((target, paths));
        });
        self.picking = Some(rx);
    }

    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        if let Some((target, paths)) = poll(&mut self.picking)
            && !paths.is_empty()
        {
            match target {
                PickerTarget::Files => {
                    if self.plan.action.supports_multi_file() {
                        self.plan.files.extend(paths);
                    } else {
                        self.plan.files = paths[..1].to_vec();
                    }
                    self.plan.zip_selected.clear();
                }
                PickerTarget::Folder => self.plan.folder = paths.into_iter().next(),
                PickerTarget::OtherFile => self.plan.other_file = paths.into_iter().next(),
            }
            self.out = None;
        }
        if let Some(ans) = poll(&mut self.working) {
            if let Ok(ref o) = ans
                && let Some(batch) = &o.rename_undo
            {
                self.last_undo = Some(batch.clone());
                self.plan.files = batch.items.iter().map(|(p, _)| p.clone()).collect();
            }
            self.out = Some(ans);
        }
        if let Some(res) = poll(&mut self.undoing) {
            match res {
                Ok(n) => {
                    if let Some(batch) = self.last_undo.take() {
                        self.plan.files = batch
                            .items
                            .into_iter()
                            .filter_map(|(p, old)| p.parent().map(|d| d.join(old)))
                            .collect();
                    }
                    self.undo_msg = Some(Ok(if en { format!("Restored {n} original names.") } else { format!("Vráceno původních názvů: {n}.") }));
                }
                Err(e) => self.undo_msg = Some(Err(e)),
            }
        }
        let dropped: Vec<PathBuf> = ui.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() && self.working.is_none() {
            if self.plan.action == Action::FolderTree {
                if let Some(dir) = dropped.into_iter().find(|p| p.is_dir()) {
                    self.plan.folder = Some(dir);
                }
            } else if self.plan.action == Action::FileCompare && !self.plan.files.is_empty() {
                self.plan.other_file = dropped.into_iter().next();
            } else if self.plan.action.supports_multi_file() {
                self.plan.files.extend(dropped);
            } else {
                self.plan.files = dropped[..1].to_vec();
            }
            self.out = None;
        }
        if self.active() {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
        }

        let title = |a: Action| GROUPS.iter().flat_map(|g| g.2).find(|x| x.0 == a).map_or("", |x| t(x.1, x.2));
        ui.horizontal(|ui| {
            crate::form::title(ui, t("Co chceš udělat", "What to do"));
            ComboBox::from_id_salt("file-tools-action")
                .width(290.)
                .height(440.)
                .selected_text(title(self.plan.action))
                .show_ui(ui, |ui| {
                    for (cs, text, actions) in GROUPS {
                        ui.label(RichText::new(t(cs, text)).size(12.).color(MUTED));
                        for (action, cs, text) in *actions {
                            ui.selectable_value(&mut self.plan.action, *action, t(cs, text));
                        }
                    }
                });
        });
        if self.last_action != Some(self.plan.action) {
            self.last_action = Some(self.plan.action);
            self.out = None;
            self.saved = None;
        }
        ui.add_space(4.);
        ui.add_enabled_ui(self.working.is_none(), |ui| {
            self.draw_inputs(ui, en);
            self.draw_options(ui, en);
        });
        ui.add_space(6.);

        let action = self.plan.action;
        ui.horizontal_wrapped(|ui| {
            if self.working.is_some() || self.undoing.is_some() {
                ui.spinner();
                if ui.button(t("Zrušit", "Cancel")).clicked() {
                    self.cancel.store(true, SeqCst);
                }
            } else {
                let run_label = match action {
                    Action::BatchRename => t("Zobrazit náhled", "Preview"),
                    Action::ZipCreate => t("Vytvořit ZIP", "Create ZIP"),
                    Action::ZipExtract => t("Rozbalit", "Extract"),
                    Action::EncryptFile | Action::EncryptText => t("Zašifrovat", "Encrypt"),
                    Action::DecryptFile | Action::DecryptText => t("Dešifrovat", "Decrypt"),
                    Action::KeyPair => t("Vygenerovat klíče", "Generate keys"),
                    _ => t("Spustit", "Run"),
                };
                if crate::form::button(ui, run_label, accent, true) {
                    self.start_work(output, en);
                }
                if action == Action::BatchRename {
                    let can_exec = matches!(&self.out, Some(Ok(o)) if !o.rename_preview.is_empty() && o.rename_preview.iter().all(|i| i.problem.is_none()) && o.rename_preview.iter().any(|i| i.from != i.to));
                    if ui.add_enabled(can_exec, Button::new(t("Přejmenovat soubory", "Rename files"))).clicked() {
                        self.start_rename_execute(en);
                    }
                    if self.last_undo.is_some() && ui.button(t("Vrátit zpět", "Undo")).clicked() {
                        self.start_undo(en);
                    }
                }
            }
        });
        if let Some(res) = &self.undo_msg {
            match res {
                Ok(msg) => { ui.colored_label(accent, msg); }
                Err(e) => { ui.colored_label(RED, e); }
            }
        }
        ui.add_space(4.);
        self.draw_output(ui, en, accent, output, title(action));
    }

    fn draw_inputs(&mut self, ui: &mut Ui, en: bool) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        let action = self.plan.action;
        if action.needs_folder() {
            ui.horizontal(|ui| {
                if ui.button(t("Vybrat složku…", "Choose folder…")).clicked() {
                    self.pick(PickerTarget::Folder, false, true);
                }
                if let Some(dir) = &self.plan.folder {
                    ui.label(dir.to_string_lossy());
                    if ui.button("×").clicked() {
                        self.plan.folder = None;
                    }
                } else {
                    ui.label(RichText::new(t("Vyber nebo sem přetáhni složku", "Choose or drop a folder here")).color(HINT));
                }
            });
        }
        if action.needs_files() {
            ui.horizontal_wrapped(|ui| {
                let label = if action.supports_multi_file() {
                    t("Přidat soubory…", "Add files…")
                } else {
                    t("Vybrat soubor…", "Choose file…")
                };
                if ui.button(label).clicked() {
                    self.pick(PickerTarget::Files, action.supports_multi_file(), false);
                }
                if action == Action::ZipCreate && ui.button(t("Přidat složku…", "Add folder…")).clicked() {
                    self.pick(PickerTarget::Folder, false, true);
                }
                if !self.plan.files.is_empty() && ui.button(t("Vymazat seznam", "Clear")).clicked() {
                    self.plan.files.clear();
                    self.plan.zip_selected.clear();
                }
                if action == Action::FileCompare && ui.button(t("Druhý soubor…", "Second file…")).clicked() {
                    self.pick(PickerTarget::OtherFile, false, false);
                }
                if self.plan.files.is_empty() && !action.needs_text() {
                    ui.label(RichText::new(t("Vyber nebo sem přetáhni soubor", "Choose or drop a file here")).color(HINT));
                }
            });
            if !self.plan.files.is_empty() || self.plan.other_file.is_some() {
                ScrollArea::vertical().id_salt("ft-files").max_height(90.).show(ui, |ui| {
                    let mut remove = None;
                    for (i, p) in self.plan.files.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if ui.button("×").clicked() {
                                remove = Some(i);
                            }
                            ui.label(p.file_name().unwrap_or_default().to_string_lossy());
                        });
                    }
                    if let Some(i) = remove {
                        self.plan.files.remove(i);
                    }
                    if let Some(other) = &self.plan.other_file {
                        ui.label(format!("B: {}", other.file_name().unwrap_or_default().to_string_lossy()));
                    }
                });
            }
        }
        if action.needs_text() {
            let hint = match action {
                Action::PasswordStrength => t("Zadej heslo k analýze", "Enter a password to check"),
                Action::DecryptText => t("Vlož zašifrovaný text QUANT-ENC-1:...", "Paste encrypted text QUANT-ENC-1:..."),
                Action::CertDecode => t("Vlož certifikát PEM nebo vyber soubor DER/PEM", "Paste a PEM certificate or pick a DER/PEM file"),
                Action::VcfToCsv => t("Vlož obsah souboru VCF nebo vyber soubor", "Paste VCF text or pick a file"),
                Action::CsvToVcf => t("Vlož obsah souboru CSV nebo vyber soubor", "Paste CSV text or pick a file"),
                Action::IcsRead => t("Vlož obsah kalendáře ICS nebo vyber soubor", "Paste ICS text or pick a file"),
                Action::EncryptText => t("Napiš nebo vlož text", "Type or paste text"),
                _ => t("Vlož text (nebo vyber soubor výše)", "Paste text (or select a file above)"),
            };
            if action == Action::PasswordStrength {
                ui.add(TextEdit::singleline(&mut self.plan.text).password(false).hint_text(RichText::new(hint).color(HINT)).margin(Margin::symmetric(9, 6)).desired_width(320.));
            } else {
                ScrollArea::vertical().id_salt("ft-text").max_height(130.).show(ui, |ui| {
                    ui.add(TextEdit::multiline(&mut self.plan.text).code_editor().hint_text(RichText::new(hint).color(HINT)).margin(Margin::symmetric(9, 7)).desired_rows(4).desired_width(f32::INFINITY));
                });
            }
        }
    }

    fn draw_options(&mut self, ui: &mut Ui, en: bool) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        let p = &mut self.plan;
        let line = |ui: &mut Ui, label: &str, value: &mut String, hint: &str, width: f32| {
            ui.label(label);
            ui.add(TextEdit::singleline(value).hint_text(RichText::new(hint).color(HINT)).margin(Margin::symmetric(8, 5)).desired_width(width));
        };
        ui.horizontal_wrapped(|ui| match p.action {
            Action::ZipCreate => {
                line(ui, t("Název", "Name"), &mut p.archive_name, "archiv", 140.);
                for (lvl, cs, eng) in [(ZipLevel::Store, "Bez komprese", "Store"), (ZipLevel::Normal, "Běžná", "Normal"), (ZipLevel::Max, "Max", "Max")] {
                    ui.selectable_value(&mut p.zip_level, lvl, t(cs, eng));
                }
                ui.end_row();
                ui.label(t("Heslo AES (volitelné)", "AES password (optional)"));
                ui.add(TextEdit::singleline(&mut p.password).margin(eframe::egui::Margin::symmetric(8, 6)).password(true).desired_width(180.));
            }
            Action::ZipExtract => {
                ui.label(t("Heslo (pokud je)", "Password (if any)"));
                ui.add(TextEdit::singleline(&mut p.password).margin(eframe::egui::Margin::symmetric(8, 6)).password(true).desired_width(160.));
                if !p.zip_selected.is_empty() {
                    ui.label(format!("{} {}", t("Vybráno položek:", "Selected entries:"), p.zip_selected.len()));
                }
            }
            Action::EncryptFile | Action::EncryptText => {
                ui.label(t("Heslo", "Password"));
                ui.add(TextEdit::singleline(&mut p.password).margin(eframe::egui::Margin::symmetric(8, 6)).password(true).desired_width(160.));
                ui.selectable_value(&mut p.cipher, Cipher::Aes256Gcm, "AES-256-GCM");
                ui.selectable_value(&mut p.cipher, Cipher::ChaCha20Poly1305, "ChaCha20-Poly1305");
            }
            Action::DecryptFile | Action::DecryptText => {
                ui.label(t("Heslo", "Password"));
                ui.add(TextEdit::singleline(&mut p.password).margin(eframe::egui::Margin::symmetric(8, 6)).password(true).desired_width(180.));
            }
            Action::Hash => {
                let hash_label = |a: HashAlgo| match a {
                    HashAlgo::All => t("Všechny", "All"),
                    HashAlgo::Md5 => "MD5",
                    HashAlgo::Sha1 => "SHA-1",
                    HashAlgo::Sha256 => "SHA-256",
                    HashAlgo::Sha384 => "SHA-384",
                    HashAlgo::Sha512 => "SHA-512",
                    HashAlgo::Blake2b => "BLAKE2b-512",
                    HashAlgo::Crc32 => "CRC32",
                };
                ComboBox::from_id_salt("ft-hash-algo").selected_text(hash_label(p.hash_algo)).show_ui(ui, |ui| {
                    for a in [HashAlgo::All, HashAlgo::Md5, HashAlgo::Sha1, HashAlgo::Sha256, HashAlgo::Sha384, HashAlgo::Sha512, HashAlgo::Blake2b, HashAlgo::Crc32] {
                        ui.selectable_value(&mut p.hash_algo, a, hash_label(a));
                    }
                });
                line(ui, t("Ověřit proti", "Verify against"), &mut p.expected_hash, t("očekávaný hash", "expected hash"), 220.);
            }
            Action::BatchRename => {
                line(ui, t("Najít", "Find"), &mut p.rename_find, "", 110.);
                line(ui, t("Nahradit", "Replace"), &mut p.rename_replace, "", 110.);
                ui.checkbox(&mut p.rename_regex, "Regex");
                ui.checkbox(&mut p.rename_case_sensitive, t("Velká/malá", "Match case"));
                ui.end_row();
                line(ui, t("Předpona", "Prefix"), &mut p.rename_prefix, "", 90.);
                line(ui, t("Přípona", "Suffix"), &mut p.rename_suffix, "", 90.);
                ui.checkbox(&mut p.rename_number, t("Číslovat", "Number"));
                ui.add(DragValue::new(&mut p.rename_start).prefix(t("od ", "from ")));
                ui.add(DragValue::new(&mut p.rename_step).range(1..=1000).prefix(t("krok ", "step ")));
                ui.add(DragValue::new(&mut p.rename_pad).range(1..=8).prefix(t("číslic ", "digits ")));
                ui.end_row();
                line(ui, t("Šablona", "Template"), &mut p.rename_template, "{n}_{name}.{ext}", 140.);
                ui.checkbox(&mut p.rename_strip_accents, t("Bez diakritiky", "No accents"));
                for (c, cs, eng) in [(RenameCase::Keep, "Beze změny", "Keep"), (RenameCase::Lower, "malá", "lower"), (RenameCase::Upper, "VELKÁ", "UPPER"), (RenameCase::Title, "První velké", "Title")] {
                    ui.selectable_value(&mut p.rename_case, c, t(cs, eng));
                }
            }
            Action::HexView => {
                line(ui, t("Pozice (bajt)", "Offset (byte)"), &mut p.hex_offset, "0 / 0x100 / -16", 110.);
                ui.label(t("Délka", "Length"));
                ui.add(DragValue::new(&mut p.hex_length).range(16..=16384).suffix(" B"));
                line(ui, t("Hledat", "Find"), &mut p.hex_query, "", 120.);
                ui.checkbox(&mut p.hex_query_is_hex, "HEX");
            }
            Action::FolderTree => {
                ui.label(t("Hloubka", "Depth"));
                ui.add(DragValue::new(&mut p.tree_depth).range(1..=32));
                ui.checkbox(&mut p.tree_hidden, t("Skryté", "Hidden"));
                ui.checkbox(&mut p.tree_sizes, t("Velikosti", "Sizes"));
                ui.selectable_value(&mut p.tree_style, TreeStyle::Unicode, "Unicode");
                ui.selectable_value(&mut p.tree_style, TreeStyle::Ascii, "ASCII");
            }
            Action::TextEncoding => {
                let enc_label = |e: EncodingChoice| match e {
                    EncodingChoice::Utf8 => "UTF-8",
                    EncodingChoice::Utf8Bom => "UTF-8 BOM",
                    EncodingChoice::Utf16Le => "UTF-16 LE",
                    EncodingChoice::Utf16Be => "UTF-16 BE",
                    EncodingChoice::Windows1250 => "Windows-1250",
                    EncodingChoice::Windows1252 => "Windows-1252",
                    EncodingChoice::Iso8859_2 => "ISO-8859-2",
                };
                ComboBox::from_id_salt("ft-enc").selected_text(enc_label(p.target_encoding)).show_ui(ui, |ui| {
                    for e in [EncodingChoice::Utf8, EncodingChoice::Utf8Bom, EncodingChoice::Utf16Le, EncodingChoice::Utf16Be, EncodingChoice::Windows1250, EncodingChoice::Windows1252, EncodingChoice::Iso8859_2] {
                        ui.selectable_value(&mut p.target_encoding, e, enc_label(e));
                    }
                });
                for (le, lbl) in [(LineEnding::Keep, t("Konce ponechat", "Keep EOL")), (LineEnding::Lf, "LF"), (LineEnding::Crlf, "CRLF"), (LineEnding::Cr, "CR")] {
                    ui.selectable_value(&mut p.line_ending, le, lbl);
                }
                ui.checkbox(&mut p.strip_bom, t("Odstranit BOM", "Strip BOM"));
            }
            Action::FileSplit => {
                ui.checkbox(&mut p.split_by_parts, t("Podle počtu částí", "By part count"));
                if p.split_by_parts {
                    ui.add(DragValue::new(&mut p.split_parts).range(2..=999).suffix(t(" částí", " parts")));
                } else {
                    line(ui, t("Velikost", "Size"), &mut p.split_size, "10", 80.);
                    ui.selectable_value(&mut p.split_unit, SplitUnit::Bytes, "B");
                    ui.selectable_value(&mut p.split_unit, SplitUnit::Kb, "KB");
                    ui.selectable_value(&mut p.split_unit, SplitUnit::Mb, "MB");
                }
            }
            Action::Passphrase => {
                ui.selectable_value(&mut p.pass_lang, PassLang::Czech, "Čeština");
                ui.selectable_value(&mut p.pass_lang, PassLang::English, "English");
                ui.add(DragValue::new(&mut p.pass_words).range(3..=16).prefix(t("slov ", "words ")));
                ui.add(DragValue::new(&mut p.count).range(1..=50).prefix(t("počet ", "count ")));
                ui.checkbox(&mut p.pass_digit, t("Číslice", "Digit"));
                ui.end_row();
                ui.label(t("Oddělovač:", "Separator:"));
                for (sep, lbl) in [(PassSep::Hyphen, "-"), (PassSep::Space, t("mezera", "space")), (PassSep::Dot, "."), (PassSep::Underscore, "_"), (PassSep::None, t("žádný", "none"))] {
                    ui.selectable_value(&mut p.pass_sep, sep, lbl);
                }
                ui.label(t("Písmo:", "Case:"));
                for (c, lbl) in [(PassCase::Lower, "abc"), (PassCase::Title, "Abc"), (PassCase::Upper, "ABC")] {
                    ui.selectable_value(&mut p.pass_case, c, lbl);
                }
            }
            Action::Pin => {
                ui.add(DragValue::new(&mut p.length).range(3..=16).prefix(t("délka ", "length ")));
                ui.add(DragValue::new(&mut p.count).range(1..=100).prefix(t("počet ", "count ")));
                ui.checkbox(&mut p.avoid_repeats, t("Bez opakování", "No repeats"));
                ui.checkbox(&mut p.avoid_sequences, t("Bez sekvencí", "No sequences"));
            }
            Action::RandomBytes => {
                ui.add(DragValue::new(&mut p.length).range(1..=4096).prefix(t("bajtů ", "bytes ")));
                for (f, lbl) in [(BytesFormat::Hex, "hex"), (BytesFormat::HexUpper, "HEX"), (BytesFormat::Base64, "Base64"), (BytesFormat::Base64Url, "Base64URL"), (BytesFormat::RustArray, "[0x..]")] {
                    ui.selectable_value(&mut p.bytes_format, f, lbl);
                }
            }
            Action::BackupCodes => {
                ui.add(DragValue::new(&mut p.count).range(1..=100).prefix(t("počet ", "count ")));
                ui.add(DragValue::new(&mut p.length).range(4..=32).prefix(t("znaků ", "chars ")));
                ui.add(DragValue::new(&mut p.backup_group).range(0..=8).prefix(t("skupina ", "group ")));
                ui.checkbox(&mut p.backup_unambiguous, t("Bez 0/O/1/I/L", "No 0/O/1/I/L"));
            }
            Action::PasswordStrength => {
                line(ui, t("Vlastní slova (jméno…)", "Personal words"), &mut p.user_words, "jan, praha", 180.);
            }
            Action::KeyPair => {
                for (a, lbl) in [(KeyAlgo::Ed25519, "Ed25519"), (KeyAlgo::Rsa2048, "RSA-2048"), (KeyAlgo::Rsa3072, "RSA-3072"), (KeyAlgo::Rsa4096, "RSA-4096")] {
                    ui.selectable_value(&mut p.key_algo, a, lbl);
                }
                line(ui, t("Komentář", "Comment"), &mut p.key_comment, "quant", 140.);
            }
            Action::CsvToVcf => {
                ui.selectable_value(&mut p.vcard_version, 3, "vCard 3.0");
                ui.selectable_value(&mut p.vcard_version, 4, "vCard 4.0");
                ui.checkbox(&mut p.vcf_dedupe, t("Bez duplicit", "Dedupe"));
            }
            Action::VcfToCsv => {
                ui.checkbox(&mut p.vcf_dedupe, t("Bez duplicit", "Dedupe"));
            }
            Action::IcsRead => {
                ui.selectable_value(&mut p.ics_format, IcsFormat::Summary, t("Souhrn", "Summary"));
                ui.selectable_value(&mut p.ics_format, IcsFormat::Csv, "CSV");
                ui.selectable_value(&mut p.ics_format, IcsFormat::Json, "JSON");
            }
            _ => {}
        });
        if p.action == Action::BatchRename {
            ui.colored_label(MUTED, t("Jediná akce, která mění původní soubory — pouze jejich názvy.", "The only action that changes original files — only their names."));
        }
    }

    fn draw_output(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path, action_title: &str) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        let Some(ans) = &self.out else {
            return;
        };
        let out = match ans {
            Ok(o) => o,
            Err(e) => {
                ui.colored_label(RED, e);
                return;
            }
        };
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(accent, t("Výsledek", "Result"));
            let copied = self.copied.is_some_and(|at| at.elapsed() < Duration::from_secs(2));
            if !out.text.is_empty() && ui.button(if copied { t("Zkopírováno", "Copied") } else { t("Kopírovat", "Copy") }).clicked() {
                ui.ctx().copy_text(out.text.clone());
                self.copied = Some(Instant::now());
            }
            if !out.text.is_empty() && out.files.is_empty() && ui.button(format!("{} {}", t("Uložit jako", "Save as"), out.extension.to_uppercase())).clicked() {
                self.saved = Some(save_text(&out.text, action_title, out.extension, output));
            }
            if !out.note.is_empty() {
                ui.colored_label(MUTED, &out.note);
            }
        });
        if let Some(res) = &self.saved {
            match res {
                Ok(p) => {
                    let name = p.file_name().unwrap_or_default().to_string_lossy();
                    if ui.button(format!("{} {name}", t("Otevřít:", "Open:"))).clicked() {
                        let _ = crate::system::explore(p, true);
                    }
                }
                Err(e) => { ui.colored_label(RED, e); }
            }
        }
        for path in out.files.iter().take(8) {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if ui.button(format!("{} {name}", t("Otevřít:", "Open:"))).clicked() {
                let _ = crate::system::explore(path, true);
            }
        }
        if out.files.len() > 8 {
            ui.colored_label(MUTED, format!("+ {}", out.files.len() - 8));
        }
        // Interactive ZIP entry selection list when browsing.
        if !out.zip_entries.is_empty() {
            let mut toggled = None;
            ScrollArea::vertical().id_salt("ft-zip-list").max_height(220.).show(ui, |ui| {
                Grid::new("ft-zip-grid").striped(true).spacing(vec2(12., 4.)).show(ui, |ui| {
                    for entry in out.zip_entries.iter().take(300) {
                        let mut sel = self.plan.zip_selected.contains(&entry.index);
                        if !entry.is_dir && ui.checkbox(&mut sel, &entry.path).changed() {
                            toggled = Some((entry.index, sel));
                        } else if entry.is_dir {
                            ui.label(format!("[DIR] {}", entry.path));
                        }
                        ui.label(super::format_bytes(entry.size, en));
                        ui.label(if entry.encrypted { "AES/ENC" } else { "" });
                        if let Some(warn) = &entry.suspicious {
                            ui.colored_label(RED, warn);
                        } else {
                            ui.label("");
                        }
                        ui.end_row();
                    }
                });
            });
            if let Some((idx, sel)) = toggled {
                if sel && !self.plan.zip_selected.contains(&idx) {
                    self.plan.zip_selected.push(idx);
                } else if !sel {
                    self.plan.zip_selected.retain(|&x| x != idx);
                }
            }
            return;
        }
        let end = out.text.char_indices().nth(SHOWN).map_or(out.text.len(), |(i, _)| i);
        if !out.text.is_empty() {
            ScrollArea::vertical().id_salt("ft-out").max_height(280.).show(ui, |ui| {
                ui.add(Label::new(RichText::new(&out.text[..end]).font(FontId::monospace(12.5))).wrap().selectable(true));
                if end < out.text.len() {
                    ui.colored_label(MUTED, t("Zobrazen je začátek. Kopírování a uložení vezme vše.", "Only the start is shown. Copy and save take everything."));
                }
            });
        }
        // Extra key outputs for KeyPair.
        for (label, text, ext) in [
            (&out.secondary_label, &out.secondary_text, out.secondary_ext),
            (&out.tertiary_label, &out.tertiary_text, out.tertiary_ext),
            (&out.quaternary_label, &out.quaternary_text, out.quaternary_ext),
        ] {
            if !text.is_empty() {
                ui.horizontal(|ui| {
                    ui.colored_label(MUTED, label);
                    if ui.button(t("Kopírovat", "Copy")).clicked() {
                        ui.ctx().copy_text(text.clone());
                    }
                    if ui.button(format!("{} {}", t("Uložit", "Save"), ext.to_uppercase())).clicked() {
                        self.saved = Some(save_text(text, label, ext, output));
                    }
                });
            }
        }
    }
}

impl Action {
    fn needs_folder(self) -> bool {
        matches!(self, Action::FolderTree)
    }
    fn needs_files(self) -> bool {
        matches!(
            self,
            Action::ZipCreate
                | Action::ZipBrowse
                | Action::ZipExtract
                | Action::EncryptFile
                | Action::DecryptFile
                | Action::Hash
                | Action::BatchRename
                | Action::FileType
                | Action::HexView
                | Action::FileCompare
                | Action::TextEncoding
                | Action::FileSplit
                | Action::FileJoin
                | Action::CertDecode
                | Action::VcfToCsv
                | Action::CsvToVcf
                | Action::IcsRead
        )
    }
    fn supports_multi_file(self) -> bool {
        matches!(
            self,
            Action::ZipCreate | Action::Hash | Action::BatchRename | Action::FileType | Action::FileJoin
        )
    }
    fn needs_text(self) -> bool {
        matches!(
            self,
            Action::EncryptText
                | Action::DecryptText
                | Action::Hash
                | Action::TextEncoding
                | Action::PasswordStrength
                | Action::CertDecode
                | Action::VcfToCsv
                | Action::CsvToVcf
                | Action::IcsRead
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_screen_draws() {
        let ctx = eframe::egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        for en in [false, true] {
            for (action, ..) in GROUPS.iter().flat_map(|g| g.2) {
                let mut panel = Panel::default();
                panel.plan.action = *action;
                panel.plan.text = "ukázka".into();
                for _ in 0..2 {
                    let out = ctx.run(Default::default(), |ctx| {
                        eframe::egui::CentralPanel::default()
                            .show(ctx, |ui| panel.ui(ui, en, Color32::GREEN, dir.path()));
                    });
                    assert!(!out.shapes.is_empty(), "{action:?} en={en}");
                }
            }
        }
    }
}
