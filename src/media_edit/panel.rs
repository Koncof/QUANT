//! The screen of the audio and video tools, matching QUANT's panel contract.
use super::{
    Action, NoiseKind, Out, Plan, SubtitleFormat, SweepMode, VideoEncoder, WaveKind, apply,
    has_libx264,
};
use eframe::egui::{
    Color32, ComboBox, DragValue, FontId, Label, Margin, RichText, ScrollArea, Slider, TextEdit, Ui,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::SeqCst},
        mpsc::{Receiver, TryRecvError, channel},
    },
    thread,
    time::Duration,
};

const RED: Color32 = Color32::from_rgb(255, 116, 126);
const MUTED: Color32 = Color32::from_rgb(182, 182, 191);
const HINT: Color32 = Color32::from_rgb(110, 110, 120);

type Group = (&'static str, &'static str, &'static [(Action, &'static str, &'static str)]);
const GROUPS: &[Group] = &[
    ("Střih a spojení", "Cut and join", &[
        (Action::Trim, "Zkrácení videa / zvuku", "Trim video / audio"),
        (Action::Join, "Spojit více souborů", "Join multiple files"),
        (Action::ReverseAudio, "Zvuk pozpátku", "Reverse audio"),
        (Action::CropVideo, "Výřez videa (tažením myší)", "Crop video (mouse drag)"),
    ]),
    ("Zvukové efekty", "Audio effects", &[
        (Action::PitchShift, "Změna výšky tónu", "Pitch shift"),
        (Action::VoicePreset, "Změnit hlas v nahrávce", "Change the voice in a recording"),
        (Action::Fade, "Náběh a doznění (fade)", "Fade in and out"),
        (Action::Equalizer, "5pásmový ekvalizér", "5-band equalizer"),
        (Action::MixTracks, "Smíchat více stop", "Mix audio tracks"),
        (Action::SlowedReverb, "Zpomalení s dozvukem", "Slowed + reverb"),
        (Action::Audio8D, "8D zvuk", "8D audio"),
        (Action::Ringtone, "Vyzvánění", "Ringtone maker"),
        (Action::VideoVolumeBooster, "Zesílení zvuku videa (dB)", "Video volume booster (dB)"),
        (Action::NightcoreMaker, "Nightcore (rychleji a výš)", "Nightcore maker"),
    ]),
    ("Obraz a video", "Video and visuals", &[
        (Action::VideoText, "Text ve videu (s diakritikou)", "Burn text into video"),
        (Action::ExtractFrames, "Snímky v intervalu", "Extract frames at interval"),
        (Action::ThumbnailGrid, "Mřížka náhledů", "Thumbnail grid"),
        (Action::ImagesToVideo, "Video z obrázků a hudby", "Video from images and music"),
        (Action::AudioWaveformVideo, "Video ze zvuku s vlnou", "Waveform audiogram video"),
        (Action::WebcamPhoto, "Foto z webkamery", "Webcam photo"),
        (Action::WebcamRecorder, "Záznam z webkamery", "Webcam recorder"),
    ]),
    ("Informace a štítky", "Info and tags", &[
        (Action::Inspect, "Podrobnosti o souboru", "Inspect file"),
        (Action::Spectrogram, "Spektrogram (PNG)", "Spectrogram (PNG)"),
        (Action::WaveformImage, "Zvuková vlna (PNG)", "Waveform image (PNG)"),
        (Action::LoudnessLufs, "Hlasitost v LUFS", "Loudness meter (LUFS)"),
        (Action::BpmDetect, "Odhad BPM", "BPM detector"),
        (Action::ReadTags, "Číst štítky skladby", "Read tags"),
        (Action::EditTags, "Upravit štítky skladby", "Edit tags"),
    ]),
    ("Titulky", "Subtitles", &[
        (Action::SubtitleConvert, "Převod SRT / VTT / ASS / TXT", "Convert SRT / VTT / ASS / TXT"),
        (Action::SubtitleRetime, "Posun a rychlost titulků", "Shift and retime subtitles"),
    ]),
    ("Vytvoření zvuku (WAV)", "Audio synthesis (WAV)", &[
        (Action::SynthTone, "Tón", "Tone generator"),
        (Action::SynthSweep, "Plynulá změna frekvence (sweep)", "Frequency sweep"),
        (Action::SynthNoise, "Šum (bílý / růžový / hnědý)", "Noise (white / pink / brown)"),
        (Action::SynthDtmf, "Telefonní tóny (DTMF)", "DTMF keypad tones"),
        (Action::SynthBinaural, "Binaurální tóny (stereo)", "Binaural beats (stereo)"),
        (Action::SynthMetronome, "Metronom jako zvukový soubor", "Metronome as a sound file"),
    ]),
];

type Answer = Result<Out, String>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PickTarget {
    Main,
    Audio,
}

#[derive(Default)]
pub struct Panel {
    plan: Plan,
    working: Option<Receiver<Answer>>,
    picking: Option<Receiver<(PickTarget, Vec<PathBuf>)>>,
    cancel: Arc<AtomicBool>,
    out: Option<Answer>,
    last_action: Option<Action>,
    crop_tex: Option<eframe::egui::TextureHandle>,
    crop_file: Option<PathBuf>,
    crop_drag: Option<eframe::egui::Pos2>,
    cams_cache: Option<Vec<String>>,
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

/// Czech and English names of the actions, in the order that `Panel::choose` takes.
pub fn actions() -> Vec<(&'static str, &'static str)> {
    GROUPS.iter().flat_map(|g| g.2).map(|a| (a.1, a.2)).collect()
}

impl Panel {
    pub fn active(&self) -> bool {
        self.working.is_some() || self.picking.is_some()
    }

    /// Chooses an action by its place in `actions`.
    pub fn choose(&mut self, idx: usize) -> Option<&'static str> {
        let (a, _, en) = GROUPS.iter().flat_map(|g| g.2).nth(idx)?;
        self.plan.action = *a;
        self.last_action = None;
        Some(en)
    }

    fn pick(&mut self, target: PickTarget, multi: bool) {
        if self.picking.is_some() {
            return;
        }
        let (tx, rx) = channel();
        thread::spawn(move || {
            let dlg = rfd::FileDialog::new();
            let res = if multi { dlg.pick_files().unwrap_or_default() } else { dlg.pick_file().map(|p| vec![p]).unwrap_or_default() };
            let _ = tx.send((target, res));
        });
        self.picking = Some(rx);
    }

    fn run_job(&mut self, output: &Path, en: bool) {
        self.out = None;
        self.cancel = Arc::default();
        let (plan, out_dir, cancel) = (self.plan.clone(), output.to_owned(), self.cancel.clone());
        let (tx, rx) = channel();
        thread::spawn(move || {
            let _ = tx.send(apply(&plan, &out_dir, en, &cancel));
        });
        self.working = Some(rx);
    }

    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        if let Some((target, paths)) = poll(&mut self.picking)
            && !paths.is_empty()
        {
            match target {
                PickTarget::Main => {
                    if self.plan.action.supports_multi() {
                        self.plan.files.extend(paths);
                    } else {
                        self.plan.files = paths[..1].to_vec();
                    }
                }
                PickTarget::Audio => self.plan.audio_file = paths.into_iter().next(),
            }
            self.out = None;
        }
        if let Some(ans) = poll(&mut self.working) {
            self.out = Some(ans);
        }
        let dropped: Vec<PathBuf> = ui.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() && self.working.is_none() {
            if self.plan.action.supports_multi() {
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
            ComboBox::from_id_salt("media-edit-action")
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
        }
        if self.plan.action.uses_video_encoder() && !has_libx264() {
            ui.colored_label(
                MUTED,
                t("FFmpeg nemá kodér H.264 — použije se MPEG-4 (MP4) nebo VP8 (WebM).", "FFmpeg has no H.264 encoder — using MPEG-4 (MP4) or VP8 (WebM)."),
            );
        }

        ui.add_space(4.);
        ui.add_enabled_ui(self.working.is_none(), |ui| {
            self.draw_inputs(ui, en);
            self.draw_options(ui, en);
        });
        ui.add_space(6.);

        if self.working.is_some() {
            if matches!(self.plan.action, Action::WebcamPhoto | Action::WebcamRecorder) {
                ui.colored_label(RED, t("[REC] KAMERA AKTIVNÍ — nahrávám…", "[REC] CAMERA ACTIVE — capturing…"));
            }
            ui.horizontal(|ui| {
                ui.spinner();
                if ui.button(t("Zrušit", "Cancel")).clicked() {
                    self.cancel.store(true, SeqCst);
                }
            });
        } else if crate::form::button(ui, t("Spustit", "Run"), accent, true) {
            self.run_job(output, en);
        }
        ui.add_space(4.);

        if let Some(ans) = &self.out {
            match ans {
                Err(e) => { ui.colored_label(RED, e); }
                Ok(out) => {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(accent, t("Hotovo", "Done"));
                        if !out.note.is_empty() {
                            ui.colored_label(MUTED, &out.note);
                        }
                        if !out.text.is_empty() && ui.button(t("Kopírovat", "Copy")).clicked() {
                            ui.ctx().copy_text(out.text.clone());
                        }
                    });
                    for p in out.files.iter().take(8) {
                        let name = p.file_name().unwrap_or_default().to_string_lossy();
                        if ui.button(format!("{} {name}", t("Otevřít:", "Open:"))).clicked() {
                            let _ = crate::system::explore(p, true);
                        }
                    }
                    if out.files.len() > 8 {
                        ui.colored_label(MUTED, format!("+ {}", out.files.len() - 8));
                    }
                    if !out.text.is_empty() {
                        ScrollArea::vertical().id_salt("media-edit-out").max_height(260.).show(ui, |ui| {
                            ui.add(Label::new(RichText::new(&out.text).font(FontId::monospace(12.5))).wrap().selectable(true));
                        });
                    }
                }
            }
        }
    }

    fn draw_inputs(&mut self, ui: &mut Ui, en: bool) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        let action = self.plan.action;
        if action.needs_files() {
            ui.horizontal_wrapped(|ui| {
                if ui.button(if action.supports_multi() { t("Přidat soubory…", "Add files…") } else { t("Vybrat soubor…", "Choose file…") }).clicked() {
                    self.pick(PickTarget::Main, action.supports_multi());
                }
                if action == Action::ImagesToVideo && ui.button(t("Hudba na pozadí…", "Background music…")).clicked() {
                    self.pick(PickTarget::Audio, false);
                }
                if !self.plan.files.is_empty() && ui.button(t("Vymazat", "Clear")).clicked() {
                    self.plan.files.clear();
                }
                if self.plan.files.is_empty() {
                    ui.label(RichText::new(t("Vyber nebo sem přetáhni soubor", "Choose or drop a file here")).color(HINT));
                }
            });
            for (i, p) in self.plan.files.iter().take(12).enumerate() {
                ui.label(format!("{}. {}", i + 1, p.file_name().unwrap_or_default().to_string_lossy()));
            }
            if let Some(a) = &self.plan.audio_file {
                ui.colored_label(MUTED, format!("♫ {}", a.file_name().unwrap_or_default().to_string_lossy()));
            }
        }
        if matches!(action, Action::SubtitleConvert | Action::SubtitleRetime) {
            ScrollArea::vertical().id_salt("media-sub-in").max_height(130.).show(ui, |ui| {
                let hint = t("Vlož titulky SRT / VTT / ASS nebo vyber soubor výše", "Paste SRT / VTT / ASS subtitles or pick a file above");
                ui.add(TextEdit::multiline(&mut self.plan.text).code_editor().hint_text(RichText::new(hint).color(HINT)).margin(Margin::symmetric(8, 6)).desired_rows(4).desired_width(f32::INFINITY));
            });
        }
    }

    fn draw_options(&mut self, ui: &mut Ui, en: bool) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };
        let p = &mut self.plan;
        ui.horizontal_wrapped(|ui| {
            if p.action.uses_video_encoder() {
                ui.label(t("Kodér", "Codec"));
                for (enc, lbl) in [(VideoEncoder::Auto, "Auto"), (VideoEncoder::H264, "H.264"), (VideoEncoder::Mpeg4, "MPEG-4"), (VideoEncoder::Vp8Webm, "VP8 WebM")] {
                    ui.selectable_value(&mut p.video_encoder, enc, lbl);
                }
                ui.end_row();
            }
            match p.action {
                Action::Trim => {
                    ui.label(t("Od (s / m:ss)", "Start (s / m:ss)"));
                    ui.add(TextEdit::singleline(&mut p.start_time).margin(eframe::egui::Margin::symmetric(8, 6)).hint_text(crate::form::hint("0:00")).desired_width(80.));
                    ui.label(t("Do (s / m:ss)", "End (s / m:ss)"));
                    ui.add(TextEdit::singleline(&mut p.end_time).margin(eframe::egui::Margin::symmetric(8, 6)).hint_text(crate::form::hint("0:30")).desired_width(80.));
                }
                Action::PitchShift => {
                    ui.add(Slider::new(&mut p.semitones, -12.0..=12.0).text(t("půltóny", "semitones")));
                }
                Action::VoicePreset => {
                    for (i, (_, cs, name)) in super::edit::VOICES.iter().enumerate() {
                        ui.selectable_value(&mut p.voice, i, t(cs, name));
                    }
                }
                Action::Fade => {
                    ui.add(DragValue::new(&mut p.fade_in_s).range(0.0..=60.0).speed(0.1).prefix(t("náběh ", "in ")).suffix(" s"));
                    ui.add(DragValue::new(&mut p.fade_out_s).range(0.0..=60.0).speed(0.1).prefix(t("doznění ", "out ")).suffix(" s"));
                }
                Action::Equalizer => {
                    for (i, lbl) in ["60 Hz", "230 Hz", "910 Hz", "3.6 kHz", "14 kHz"].iter().enumerate() {
                        ui.add(DragValue::new(&mut p.eq_bands[i]).range(-12.0..=12.0).speed(0.5).prefix(format!("{lbl} ")).suffix(" dB"));
                    }
                }
                Action::SlowedReverb => {
                    ui.add(Slider::new(&mut p.slow_factor, 0.5..=1.0).text(t("tempo", "speed")));
                    ui.add(Slider::new(&mut p.reverb_wet, 0.1..=0.9).text(t("dozvuk", "reverb")));
                }
                Action::Ringtone => {
                    ui.label(t("Od (s / m:ss)", "Start (s / m:ss)"));
                    ui.add(TextEdit::singleline(&mut p.start_time).margin(eframe::egui::Margin::symmetric(8, 6)).hint_text(crate::form::hint("0:00")).desired_width(80.));
                    for len in [15u32, 30, 40] {
                        ui.selectable_value(&mut p.ringtone_len_s, len, format!("{len} s"));
                    }
                }
                Action::VideoText => {
                    ui.label("Text");
                    ui.add(TextEdit::singleline(&mut p.text).margin(eframe::egui::Margin::symmetric(8, 6)).hint_text(crate::form::hint(t("Text s diakritikou", "Text overlay"))).desired_width(220.));
                    ui.add(DragValue::new(&mut p.font_size).range(12..=200).prefix(t("velikost ", "size ")).suffix(" px"));
                }
                Action::ExtractFrames => {
                    ui.add(DragValue::new(&mut p.interval_s).range(0.2..=3600.0).speed(0.5).prefix(t("interval ", "every ")).suffix(" s"));
                }
                Action::ThumbnailGrid => {
                    ui.add(DragValue::new(&mut p.cols).range(1..=8).prefix(t("sloupců ", "cols ")));
                    ui.add(DragValue::new(&mut p.rows).range(1..=8).prefix(t("řádků ", "rows ")));
                }
                Action::ImagesToVideo => {
                    ui.add(DragValue::new(&mut p.image_duration_s).range(0.5..=30.0).speed(0.5).prefix(t("snímek ", "per img ")).suffix(" s"));
                }
                Action::AudioWaveformVideo => {
                    ui.label(t("Barva vlny", "Wave"));
                    crate::form::swatch(ui, &mut p.text_color);
                    ui.label(t("Pozadí", "BG"));
                    crate::form::swatch(ui, &mut p.bg_color);
                }
                Action::EditTags => {
                    ui.end_row();
                    let pairs = [
                        (t("Název", "Title"), &mut p.tag_title, t("Interpret", "Artist"), &mut p.tag_artist),
                        (t("Album", "Album"), &mut p.tag_album, t("Rok", "Year"), &mut p.tag_year),
                        (t("Žánr", "Genre"), &mut p.tag_genre, t("Komentář", "Comment"), &mut p.tag_comment),
                    ];
                    ui.vertical(|ui| {
                        for (l1, f1, l2, f2) in pairs {
                            ui.horizontal_wrapped(|ui| {
                                ui.add_sized([68., 18.], Label::new(l1));
                                ui.add(TextEdit::singleline(f1).margin(eframe::egui::Margin::symmetric(8, 6)).desired_width(170.));
                                ui.add_sized([68., 18.], Label::new(l2));
                                ui.add(TextEdit::singleline(f2).margin(eframe::egui::Margin::symmetric(8, 6)).desired_width(170.));
                            });
                        }
                    });
                }
                Action::SubtitleConvert => {
                    for (f, lbl) in [(SubtitleFormat::Srt, "SRT"), (SubtitleFormat::Vtt, "WebVTT"), (SubtitleFormat::Ass, "ASS"), (SubtitleFormat::Txt, "TXT")] {
                        ui.selectable_value(&mut p.sub_target, f, lbl);
                    }
                }
                Action::SubtitleRetime => {
                    ui.label(t("Posun (ms)", "Shift (ms)"));
                    ui.add(TextEdit::singleline(&mut p.sub_shift_ms).margin(eframe::egui::Margin::symmetric(8, 6)).hint_text(crate::form::hint("1000")).desired_width(90.));
                    ui.label(t("Rychlost", "Speed"));
                    ui.add(TextEdit::singleline(&mut p.sub_speed).margin(eframe::egui::Margin::symmetric(8, 6)).hint_text(crate::form::hint("1.0")).desired_width(70.));
                }
                Action::SynthTone => {
                    ui.add(DragValue::new(&mut p.synth_freq).range(20.0..=20000.0).suffix(" Hz"));
                    ui.add(DragValue::new(&mut p.synth_duration_s).range(0.1..=120.0).speed(0.5).suffix(" s"));
                    for (w, cs, eng) in [(WaveKind::Sine, "Sinus", "Sine"), (WaveKind::Square, "Čtverec", "Square"), (WaveKind::Triangle, "Trojúhelník", "Triangle"), (WaveKind::Sawtooth, "Pila", "Saw")] {
                        ui.selectable_value(&mut p.wave_kind, w, t(cs, eng));
                    }
                }
                Action::SynthSweep => {
                    ui.add(DragValue::new(&mut p.synth_freq).range(20.0..=20000.0).prefix(t("od ", "from ")).suffix(" Hz"));
                    ui.add(DragValue::new(&mut p.synth_freq_end).range(20.0..=20000.0).prefix(t("do ", "to ")).suffix(" Hz"));
                    ui.add(DragValue::new(&mut p.synth_duration_s).range(0.2..=120.0).speed(0.5).suffix(" s"));
                    ui.selectable_value(&mut p.sweep_mode, SweepMode::Linear, t("Lineární", "Linear"));
                    ui.selectable_value(&mut p.sweep_mode, SweepMode::Log, t("Logaritmický", "Log"));
                }
                Action::SynthNoise => {
                    for (k, cs, eng) in [(NoiseKind::White, "Bílý", "White"), (NoiseKind::Pink, "Růžový", "Pink"), (NoiseKind::Brown, "Hnědý", "Brown")] {
                        ui.selectable_value(&mut p.noise_kind, k, t(cs, eng));
                    }
                    ui.add(DragValue::new(&mut p.synth_duration_s).range(0.2..=120.0).speed(0.5).suffix(" s"));
                }
                Action::SynthDtmf => {
                    ui.label(t("Klávesy", "Keys"));
                    ui.add(TextEdit::singleline(&mut p.dtmf_keys).margin(eframe::egui::Margin::symmetric(8, 6)).desired_width(140.));
                    ui.add(DragValue::new(&mut p.dtmf_tone_ms).range(20..=2000).prefix(t("tón ", "tone ")).suffix(" ms"));
                    ui.add(DragValue::new(&mut p.dtmf_gap_ms).range(0..=2000).prefix(t("mezera ", "gap ")).suffix(" ms"));
                }
                Action::SynthBinaural => {
                    ui.add(DragValue::new(&mut p.synth_freq).range(40.0..=2000.0).prefix(t("nosná ", "carrier ")).suffix(" Hz"));
                    ui.add(DragValue::new(&mut p.binaural_beat_hz).range(0.5..=60.0).prefix(t("rozdíl ", "beat ")).suffix(" Hz"));
                    ui.add(DragValue::new(&mut p.synth_duration_s).range(0.5..=300.0).speed(0.5).suffix(" s"));
                }
                Action::SynthMetronome => {
                    ui.add(DragValue::new(&mut p.bpm).range(20.0..=300.0).suffix(" BPM"));
                    ui.add(DragValue::new(&mut p.beats_per_bar).range(1..=16).prefix(t("dob/takt ", "beats/bar ")));
                    ui.add(DragValue::new(&mut p.synth_duration_s).range(1.0..=300.0).speed(0.5).suffix(" s"));
                }
                Action::CropVideo => {
                    ui.add(DragValue::new(&mut p.crop_x).speed(0.01).range(0.0..=0.95).prefix("x "));
                    ui.add(DragValue::new(&mut p.crop_y).speed(0.01).range(0.0..=0.95).prefix("y "));
                    ui.add(DragValue::new(&mut p.crop_w).speed(0.01).range(0.05..=1.0).prefix(t("š ", "w ")));
                    ui.add(DragValue::new(&mut p.crop_h).speed(0.01).range(0.05..=1.0).prefix(t("v ", "h ")));
                    ui.end_row();
                    if let Some(video_path) = p.files.first().cloned() && self.crop_file.as_ref() != Some(&video_path) {
                        self.crop_file = Some(video_path.clone());
                        if let Ok((img, _, _)) = super::extras::extract_preview_frame(&video_path) {
                            let ci = eframe::egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                            self.crop_tex = Some(ui.ctx().load_texture("media-crop-frame", ci, eframe::egui::TextureOptions::LINEAR));
                        } else {
                            self.crop_tex = None;
                        }
                    }
                    if let Some(ref tex) = self.crop_tex {
                        let sz = tex.size_vec2();
                        let max_w = ui.available_width().clamp(160., 460.);
                        let sc = (max_w / sz.x.max(1.)).min(240. / sz.y.max(1.));
                        let (rect, resp) = ui.allocate_exact_size(sz * sc, eframe::egui::Sense::drag());
                        ui.painter().image(tex.id(), rect, eframe::egui::Rect::from_min_max(eframe::egui::pos2(0., 0.), eframe::egui::pos2(1., 1.)), Color32::WHITE);
                        let sel = eframe::egui::Rect::from_min_size(
                            eframe::egui::pos2(rect.left() + p.crop_x * rect.width(), rect.top() + p.crop_y * rect.height()),
                            eframe::egui::vec2(p.crop_w * rect.width(), p.crop_h * rect.height()),
                        );
                        ui.painter().rect_stroke(sel, 0., eframe::egui::Stroke::new(2_f32, Color32::from_rgb(96, 229, 160)), eframe::egui::StrokeKind::Inside);
                        if resp.drag_started() { self.crop_drag = resp.interact_pointer_pos(); }
                        if resp.drag_stopped() && let (Some(a), Some(b)) = (self.crop_drag.take(), resp.interact_pointer_pos()) {
                            let x0 = ((a.x.min(b.x) - rect.left()) / rect.width().max(1.)).clamp(0., 0.95);
                            let y0 = ((a.y.min(b.y) - rect.top()) / rect.height().max(1.)).clamp(0., 0.95);
                            let x1 = ((a.x.max(b.x) - rect.left()) / rect.width().max(1.)).clamp(x0 + 0.05, 1.);
                            let y1 = ((a.y.max(b.y) - rect.top()) / rect.height().max(1.)).clamp(y0 + 0.05, 1.);
                            p.crop_x = x0; p.crop_y = y0; p.crop_w = x1 - x0; p.crop_h = y1 - y0;
                        }
                    } else {
                        ui.label(RichText::new(t("Vyber video pro zobrazení náhledu a tažení výřezu myší.", "Pick a video to preview the frame and drag a crop box.")).color(HINT).size(11.5));
                    }
                }
                Action::VideoVolumeBooster => {
                    ui.add(Slider::new(&mut p.boost_db, -20.0..=20.0).text(t("Zesílení", "Gain")).suffix(" dB"));
                    ui.checkbox(&mut p.boost_guard, t("Ochrana proti přebuzení", "Clipping guard"));
                }
                Action::NightcoreMaker => {
                    ui.add(Slider::new(&mut p.nightcore_speed, 1.05..=1.80).text(t("Rychlost / výška", "Speed / pitch")).suffix("×"));
                }
                Action::WebcamPhoto | Action::WebcamRecorder => {
                    let cams = self.cams_cache.get_or_insert_with(super::extras::list_cameras);
                    ui.label(t("Kamera:", "Camera:"));
                    if !cams.is_empty() {
                        if p.webcam_device.is_empty() {
                            p.webcam_device = cams[0].clone();
                        }
                        ComboBox::from_id_salt("media-webcam-dev").selected_text(&p.webcam_device).show_ui(ui, |ui| {
                            for c in cams.iter() {
                                ui.selectable_value(&mut p.webcam_device, c.clone(), c);
                            }
                        });
                    } else {
                        ui.add(TextEdit::singleline(&mut p.webcam_device).margin(eframe::egui::Margin::symmetric(8, 6)).hint_text(crate::form::hint(if cfg!(windows) { "Integrated Camera" } else { "/dev/video0" })).desired_width(180.));
                        ui.label(RichText::new(t("Žádná kamera nebyla zjištěna.", "No camera detected.")).color(HINT).size(11.5));
                    }
                    if ui.button(t("Obnovit seznam", "Refresh")).clicked() {
                        self.cams_cache = None;
                    }
                    if p.action == Action::WebcamRecorder {
                        ui.add(DragValue::new(&mut p.webcam_duration_s).range(1..=300).prefix(t("délka ", "length ")).suffix(" s"));
                    }
                }
                _ => {}
            }
        });
    }
}

impl Action {
    fn needs_files(self) -> bool {
        !matches!(
            self,
            Action::SynthTone
                | Action::SynthSweep
                | Action::SynthNoise
                | Action::SynthDtmf
                | Action::SynthBinaural
                | Action::SynthMetronome
                | Action::WebcamPhoto
                | Action::WebcamRecorder
        )
    }
    fn supports_multi(self) -> bool {
        matches!(self, Action::Join | Action::MixTracks | Action::ImagesToVideo)
    }
    fn uses_video_encoder(self) -> bool {
        matches!(
            self,
            Action::Trim
                | Action::Join
                | Action::VideoText
                | Action::ImagesToVideo
                | Action::AudioWaveformVideo
                | Action::CropVideo
                | Action::WebcamRecorder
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
