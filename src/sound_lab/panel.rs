//! The screen of the live audio lab (`sound_lab`), matching QUANT's panel contract.
//! Separates UI & hardware (`device.rs`) from DSP (`dsp.rs`). Never writes mic
//! audio to disk.
use super::{
    Action, SpeakerMode,
    device::{AudioHandle, play_stereo_buffer, start_mic_monitor},
    dsp::{
        DRUM_INSTRUMENTS, DrumPattern, HEARING_FREQS, HEARING_MAX_DB, HEARING_MIN_DB,
        LevelSnapshot, MetronomeEngine, SAMPLE_RATE, SILENCE_DB, SPEAKER_MAX_DB, SPEAKER_MIN_DB,
        TapTempo, detect_pitch_hz, encode_wav_stereo, freq_to_note, render_drum_stereo,
        render_hearing_tone, render_piano_note, render_speaker_test,
    },
    save_wav_bytes,
};
use eframe::egui::{
    Color32, ComboBox, DragValue, Frame, Key, Label, Margin, ProgressBar, RichText, Slider, Ui,
};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const RED: Color32 = Color32::from_rgb(255, 116, 126);
const GREEN: Color32 = Color32::from_rgb(95, 220, 140);
const AMBER: Color32 = Color32::from_rgb(245, 190, 88);
const MUTED: Color32 = Color32::from_rgb(182, 182, 191);

const ACTIONS: [(Action, &str, &str); 8] = [
    (Action::Tuner, "Ladička (tolerance v centech)", "Chromatic tuner (cents)"),
    (Action::Metronome, "Metronom", "Metronome"),
    (Action::TapTempo, "Měření tempa klepáním (Tap)", "Tap tempo"),
    (Action::Piano, "Klavír na klávesnici", "Keyboard piano"),
    (Action::DrumMachine, "Bicí automat (uložení WAV)", "Drum machine (WAV export)"),
    (Action::SpeakerTest, "Test reproduktorů (L / P)", "Speaker test (L / R)"),
    (Action::MicMeter, "Test mikrofonu (úroveň)", "Mic level meter"),
    (Action::HearingTest, "Test sluchu (bezpečný limit)", "Hearing test (safe cap)"),
];

const PIANO_KEYS: [(Key, u8, &str, bool); 13] = [
    (Key::A, 60, "C4", false),
    (Key::W, 61, "C#", true),
    (Key::S, 62, "D4", false),
    (Key::E, 63, "D#", true),
    (Key::D, 64, "E4", false),
    (Key::F, 65, "F4", false),
    (Key::T, 66, "F#", true),
    (Key::G, 67, "G4", false),
    (Key::Y, 68, "G#", true),
    (Key::H, 69, "A4", false),
    (Key::U, 70, "A#", true),
    (Key::J, 71, "B4", false),
    (Key::K, 72, "C5", false),
];

pub struct Panel {
    action: Action,
    last_action: Option<Action>,
    status: String,
    error: Option<String>,
    // Hardware handles (dropped on stop / mode switch)
    play_handle: Option<AudioHandle>,
    mic_handle: Option<AudioHandle>,
    mic_ring: Arc<Mutex<Vec<f32>>>,
    mic_level: Arc<Mutex<LevelSnapshot>>,
    mic_sr: u32,
    // Tuner
    a4_hz: f32,
    tolerance_cents: f32,
    // Metronome
    metro_bpm: f32,
    metro_beats: u32,
    // Tap tempo
    tap: TapTempo,
    tap_start: Option<Instant>,
    // Drums
    drums: DrumPattern,
    drum_bars: u32,
    // Speaker test
    speaker_mode: SpeakerMode,
    speaker_db: f32,
    // Hearing test
    hearing_idx: usize,
    hearing_db: f32,
    hearing_answers: Vec<Option<bool>>,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            action: Action::default(),
            last_action: None,
            status: String::new(),
            error: None,
            play_handle: None,
            mic_handle: None,
            mic_ring: Arc::new(Mutex::new(Vec::new())),
            mic_level: Arc::new(Mutex::new(LevelSnapshot::default())),
            mic_sr: SAMPLE_RATE,
            a4_hz: 440.0,
            tolerance_cents: 5.0,
            metro_bpm: 120.0,
            metro_beats: 4,
            tap: TapTempo::default(),
            tap_start: None,
            drums: DrumPattern::default(),
            drum_bars: 2,
            speaker_mode: SpeakerMode::Left,
            speaker_db: -18.0,
            hearing_idx: 2,
            hearing_db: -30.0,
            hearing_answers: vec![None; HEARING_FREQS.len()],
        }
    }
}

/// Czech and English names of the actions, in the order that `Panel::choose` takes.
pub fn actions() -> Vec<(&'static str, &'static str)> {
    ACTIONS.iter().map(|a| (a.1, a.2)).collect()
}

impl Panel {
    pub fn active(&self) -> bool {
        self.mic_handle.is_some()
            || self.play_handle.as_ref().is_some_and(|h| !h.stop.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// Chooses an action by its place in `actions`.
    pub fn choose(&mut self, idx: usize) -> Option<&'static str> {
        let (a, _, en) = *ACTIONS.get(idx)?;
        self.action = a;
        self.last_action = None;
        Some(en)
    }

    fn stop_all(&mut self) {
        if let Some(h) = self.play_handle.take() {
            h.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if let Some(h) = self.mic_handle.take() {
            h.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    fn try_play(&mut self, samples: Vec<(f32, f32)>, loop_play: bool, en: bool) {
        self.error = None;
        match play_stereo_buffer(samples, loop_play, en) {
            Ok(h) => self.play_handle = Some(h),
            Err(e) => self.error = Some(e),
        }
    }

    fn try_mic(&mut self, en: bool) {
        self.error = None;
        match start_mic_monitor(self.mic_ring.clone(), self.mic_level.clone(), en) {
            Ok((h, sr)) => {
                self.mic_handle = Some(h);
                self.mic_sr = sr;
            }
            Err(e) => self.error = Some(e),
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path) {
        let t = |cs: &'static str, text: &'static str| if en { text } else { cs };

        if self.active() {
            ui.ctx().request_repaint_after(Duration::from_millis(60));
        }

        let title = |a: Action| ACTIONS.iter().find(|x| x.0 == a).map_or("", |x| t(x.1, x.2));
        ui.horizontal(|ui| {
            crate::form::title(ui, t("Co chceš udělat", "What to do"));
            ComboBox::from_id_salt("sound-lab-action")
                .width(290.)
                .selected_text(title(self.action))
                .show_ui(ui, |ui| {
                    for (a, cs, eng) in ACTIONS {
                        ui.selectable_value(&mut self.action, a, t(cs, eng));
                    }
                });
        });
        if self.last_action != Some(self.action) {
            self.last_action = Some(self.action);
            self.stop_all();
            self.error = None;
            self.status.clear();
        }
        ui.add_space(6.);

        match self.action {
            Action::Tuner => {
                ui.horizontal_wrapped(|ui| {
                    ui.label("A4:");
                    ui.add(DragValue::new(&mut self.a4_hz).range(415.0..=466.0).suffix(" Hz"));
                    ui.label(t("Tolerance:", "Tolerance:"));
                    ui.add(Slider::new(&mut self.tolerance_cents, 1.0..=25.0).suffix(" ¢"));
                });
                ui.horizontal(|ui| {
                    if self.mic_handle.is_none() {
                        if ui.button(t("Zapnout mikrofon", "Start mic")).clicked() {
                            self.try_mic(en);
                        }
                    } else if ui.button(t("Zastavit", "Stop")).clicked() {
                        self.stop_all();
                    }
                });
                ui.label(RichText::new(t("Zvuk z mikrofonu se nikam neukládá.", "Mic audio is never saved to disk.")).color(MUTED).size(11.5));
                if self.mic_handle.is_some()
                    && let Ok(buf) = self.mic_ring.try_lock()
                {
                    if let Some(hz) = detect_pitch_hz(&buf, self.mic_sr as f32)
                        && let Some(n) = freq_to_note(hz, self.a4_hz, self.tolerance_cents)
                    {
                        let col = if n.in_tune { GREEN } else { AMBER };
                        ui.label(RichText::new(format!("{}{}   {:.1} Hz   {:+.1} ¢", n.name, n.octave, n.freq_hz, n.cents)).size(24.).color(col).strong());
                    } else {
                        ui.label(RichText::new(t("Čekám na stálý tón…", "Waiting for a steady tone…")).color(MUTED));
                    }
                }
            }
            Action::Metronome => {
                ui.horizontal_wrapped(|ui| {
                    ui.label("BPM:");
                    ui.add(Slider::new(&mut self.metro_bpm, 30.0..=260.0));
                    ui.label(t("Dob v taktu:", "Beats/bar:"));
                    ui.add(DragValue::new(&mut self.metro_beats).range(1..=12));
                });
                if self.play_handle.is_none() {
                    if ui.button(t("Spustit metronom", "Start metronome")).clicked() {
                        let mut eng = MetronomeEngine::new(self.metro_bpm, self.metro_beats, SAMPLE_RATE as f32);
                        let loop_len = ((SAMPLE_RATE as f32 * 60.0 / self.metro_bpm.clamp(30.0, 260.0)).round() as usize)
                            .saturating_mul(self.metro_beats.clamp(1, 12) as usize)
                            .max(1);
                        let buf: Vec<(f32, f32)> = (0..loop_len).map(|_| { let s = eng.next_sample(); (s, s) }).collect();
                        self.try_play(buf, true, en);
                    }
                } else if ui.button(t("Zastavit", "Stop")).clicked() {
                    self.stop_all();
                }
            }
            Action::TapTempo => {
                if ui.button(RichText::new(t("KLEPNI (nebo mezerník)", "TAP (or Space)")).size(18.)).clicked()
                    || ui.input(|i| i.key_pressed(Key::Space))
                {
                    let now = self.tap_start.get_or_insert_with(Instant::now).elapsed().as_secs_f64();
                    let _ = self.tap.tap(now);
                }
                if ui.button(t("Vynulovat", "Reset")).clicked() {
                    self.tap.reset();
                }
                if let Some(bpm) = self.tap.bpm() {
                    ui.label(RichText::new(format!("{bpm:.1} BPM ({} {})", self.tap.count(), t("klepnutí", "taps"))).size(24.).color(accent).strong());
                } else {
                    ui.label(t("Klepni aspoň dvakrát do rytmu.", "Tap at least twice in rhythm."));
                }
            }
            Action::Piano => {
                ui.label(RichText::new(t("Hraj myší nebo klávesami A–K (půltóny W, E, T, Y, U).", "Play with mouse or keys A–K (sharps W, E, T, Y, U).")).color(MUTED).size(12.));
                ui.horizontal_wrapped(|ui| {
                    for (key, midi, label, sharp) in PIANO_KEYS {
                        let clicked = ui
                            .add(eframe::egui::Button::new(RichText::new(label).color(if sharp { Color32::WHITE } else { Color32::BLACK })).fill(if sharp { Color32::from_gray(45) } else { Color32::from_gray(235) }))
                            .clicked();
                        let pressed = ui.input(|i| i.key_pressed(key));
                        if clicked || pressed {
                            let mono = render_piano_note(midi, 0.85, SAMPLE_RATE);
                            let stereo: Vec<(f32, f32)> = mono.into_iter().map(|s| (s, s)).collect();
                            self.try_play(stereo, false, en);
                            self.status = format!("{label} (MIDI {midi})");
                        }
                    }
                });
            }
            Action::DrumMachine => {
                ui.horizontal_wrapped(|ui| {
                    ui.label("BPM:");
                    ui.add(Slider::new(&mut self.drums.bpm, 60.0..=220.0));
                    ui.label(t("Taktů:", "Bars:"));
                    ui.add(DragValue::new(&mut self.drum_bars).range(1..=8));
                });
                ui.scope(|ui| {
                    ui.spacing_mut().button_padding = eframe::egui::vec2(2., 2.);
                    eframe::egui::Grid::new("drum-grid").spacing([3., 3.]).min_col_width(20.).show(ui, |ui| {
                        for (inst, name) in DRUM_INSTRUMENTS.iter().enumerate() {
                            ui.label(*name);
                            for step in 0..16 {
                                let on = self.drums.steps[inst][step];
                                let fill = if on { accent } else if step % 4 == 0 { Color32::from_gray(65) } else { Color32::from_gray(44) };
                                let txt = if on { RichText::new("x").color(Color32::BLACK).strong() } else { RichText::new("·").color(Color32::from_gray(150)) };
                                if ui.add(eframe::egui::Button::new(txt).fill(fill).min_size(eframe::egui::vec2(22., 22.))).clicked() {
                                    self.drums.steps[inst][step] = !on;
                                }
                            }
                            ui.end_row();
                        }
                    });
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.button(t("Přehrát", "Play")).clicked() {
                        let audio = render_drum_stereo(&self.drums, self.drum_bars, SAMPLE_RATE);
                        self.try_play(audio, true, en);
                    }
                    if ui.button(t("Zastavit", "Stop")).clicked() {
                        self.stop_all();
                    }
                    if ui.button(t("Uložit WAV", "Export WAV")).clicked() {
                        let audio = render_drum_stereo(&self.drums, self.drum_bars, SAMPLE_RATE);
                        let wav = encode_wav_stereo(&audio, SAMPLE_RATE);
                        match save_wav_bytes(&wav, "bici-automat", output) {
                            Ok(p) => { self.error = None; self.status = format!("{}: {}", t("Uloženo", "Saved"), p.display()); }
                            Err(e) => self.error = Some(e),
                        }
                    }
                });
            }
            Action::SpeakerTest => {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.speaker_mode, SpeakerMode::Left, t("Levý", "Left"));
                    ui.selectable_value(&mut self.speaker_mode, SpeakerMode::Right, t("Pravý", "Right"));
                    ui.selectable_value(&mut self.speaker_mode, SpeakerMode::Both, t("Oba", "Both"));
                    ui.selectable_value(&mut self.speaker_mode, SpeakerMode::Alternate, t("Střídavě", "Alternate"));
                    ui.selectable_value(&mut self.speaker_mode, SpeakerMode::Sweep, "Sweep");
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(t("Hlasitost:", "Level:"));
                    ui.add(Slider::new(&mut self.speaker_db, SPEAKER_MIN_DB..=SPEAKER_MAX_DB).suffix(" dBFS"));
                });
                ui.horizontal(|ui| {
                    if ui.button(t("Přehrát test", "Play test")).clicked() {
                        let audio = render_speaker_test(self.speaker_mode, self.speaker_db, SAMPLE_RATE);
                        self.try_play(audio, false, en);
                    }
                    if ui.button(t("Zastavit", "Stop")).clicked() { self.stop_all(); }
                });
            }
            Action::MicMeter => {
                ui.label(RichText::new(t("Měření úrovně probíhá pouze v paměti — zvuk se nikam neukládá.", "Metering runs in memory only — audio is never saved.")).color(MUTED).size(12.));
                if self.mic_handle.is_none() {
                    if ui.button(t("Spustit měření mikrofonu", "Start mic meter")).clicked() {
                        self.try_mic(en);
                    }
                } else if ui.button(t("Zastavit", "Stop")).clicked() {
                    self.stop_all();
                }
                let snap = self.mic_level.lock().map(|g| *g).unwrap_or_default();
                let norm = ((snap.rms_db - SILENCE_DB) / (-SILENCE_DB)).clamp(0.0, 1.0);
                ui.add(ProgressBar::new(norm).text(format!("RMS {:.1} dBFS | Peak {:.1} dBFS", snap.rms_db, snap.peak_db)));
                if snap.clipped {
                    ui.label(RichText::new(t("PŘEBUZENÍ (CLIP)!", "CLIPPING!")).color(RED).strong());
                }
            }
            Action::HearingTest => {
                Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(245, 190, 88, 28))
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        ui.add(Label::new(RichText::new(t("Upozornění: Tento orientační test nenahrazuje vyšetření u lékaře (ORL). Hlasitost je bezpečnostně omezena na -12 dBFS.", "Disclaimer: This screening test does not replace a doctor/audiologist. Output is hard-capped at -12 dBFS.")).color(AMBER).size(12.)).wrap());
                    });
                let freq = HEARING_FREQS[self.hearing_idx.min(HEARING_FREQS.len() - 1)];
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("{}: {freq:.0} Hz", t("Frekvence", "Frequency")));
                    if ui.button("◀").clicked() && self.hearing_idx > 0 { self.hearing_idx -= 1; }
                    if ui.button("▶").clicked() && self.hearing_idx + 1 < HEARING_FREQS.len() { self.hearing_idx += 1; }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(t("Hlasitost (max −12 dBFS):", "Level (max −12 dBFS):"));
                    ui.add(Slider::new(&mut self.hearing_db, HEARING_MIN_DB..=HEARING_MAX_DB).suffix(" dBFS"));
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.button(t("Přehrát tón", "Play tone")).clicked() {
                        let audio = render_hearing_tone(freq, self.hearing_db, 1.2, SAMPLE_RATE);
                        self.try_play(audio, false, en);
                    }
                    if ui.button(t("Slyšel(a) jsem", "Heard")).clicked() {
                        self.hearing_answers[self.hearing_idx] = Some(true);
                    }
                    if ui.button(t("Neslyšel(a) jsem", "Not heard")).clicked() {
                        self.hearing_answers[self.hearing_idx] = Some(false);
                    }
                });
                let summary: Vec<String> = HEARING_FREQS
                    .iter()
                    .zip(self.hearing_answers.iter())
                    .map(|(f, a)| match a {
                        Some(true) => format!("{f:.0}:{}", t("ano", "yes")),
                        Some(false) => format!("{f:.0}:{}", t("ne", "no")),
                        None => format!("{f:.0}:·"),
                    })
                    .collect();
                ui.label(RichText::new(summary.join("  ")).color(MUTED).size(11.5));
            }
        }

        if !self.status.is_empty() {
            ui.add_space(4.);
            ui.label(RichText::new(&self.status).color(accent));
        }
        if let Some(ref e) = self.error {
            ui.add_space(4.);
            ui.add(Label::new(RichText::new(e).color(RED)).wrap());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Context;

    #[test]
    fn every_screen_draws() {
        let ctx = Context::default();
        let out = std::env::temp_dir();
        for en in [false, true] {
            for (action, _, _) in ACTIONS {
                let mut panel = Panel::default();
                panel.action = action;
                let _ = ctx.run(Default::default(), |ctx| {
                    eframe::egui::CentralPanel::default().show(ctx, |ui| {
                        panel.ui(ui, en, Color32::from_rgb(100, 180, 255), &out);
                    });
                });
            }
        }
    }
}
