//! Reads text and PDF files aloud: eSpeak NG on Linux, the voices of the system
//! on Windows. Sentences follow Open Jellykit (MIT), see THIRD_PARTY.md.
use super::*;
use crate::form::{MUTED, board, button, hint, title};
use crate::sound_lab::device::{AudioHandle, play_stereo_buffer};
use eframe::egui::{self, Color32, ComboBox, RichText, Sense, TextEdit, Ui};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, LazyLock, atomic::Ordering::Relaxed, mpsc::{Receiver, TryRecvError, channel}},
    time::{Duration, Instant},
};

const LONGEST: usize = 220;

/// A piece to say, with its place in the text and its page.
#[derive(Clone, PartialEq, Debug)]
pub struct Sentence {
    pub from: usize,
    pub to: usize,
    pub page: usize,
}
/// Sentences of at most 220 characters, a longer one is cut at a comma or a space.
pub fn sentences(text: &str, page: usize) -> Vec<Sentence> {
    let ends = |c: char| ".!?…。！？؟।".contains(c);
    let closes = |c: char| "\"'”’“)]»」』".contains(c);
    let mut out = Vec::new();
    let mut start = 0;
    let mut put = |from: usize, to: usize| {
        let mut from = from;
        while from < to {
            let rest = &text[from..to];
            let mut cut = rest.len();
            if let Some((most, _)) = rest.char_indices().nth(LONGEST) {
                let window = &rest[..most];
                let comma = window.char_indices().filter(|(i, c)| ",;:،、，；：".contains(*c) && window[i + c.len_utf8()..].starts_with(char::is_whitespace)).map(|(i, c)| i + c.len_utf8()).next_back();
                let space = window.char_indices().filter(|c| c.1.is_whitespace()).map(|(i, c)| i + c.len_utf8()).next_back();
                cut = [comma, space].into_iter().flatten().find(|at| *at > most / 3).unwrap_or(most);
            }
            let piece = &rest[..cut];
            let lead = piece.len() - piece.trim_start().len();
            if piece.chars().any(|c| c.is_alphanumeric() || u32::from(c) >= 0x1f000) {
                out.push(Sentence { from: from + lead, to: from + piece.trim_end().len(), page });
            }
            from += cut;
        }
    };
    let mut chars = text.char_indices().peekable();
    let mut before = ' ';
    let mut word = 0;
    while let Some((at, c)) = chars.next() {
        let blank = c == '\n' && text[at + 1..].trim_start_matches([' ', '\t', '\r']).starts_with('\n');
        if ends(c) || blank {
            // „24. prosince" and „např. takhle" go on.
            let digits = c == '.' && before.is_ascii_digit() && text[word..at].chars().all(|c| c.is_ascii_digit() || c == '.');
            let short = c == '.' && ["např", "tzv", "tj", "atd", "č", "str", "ul", "ing", "mgr", "mudr", "dr", "mr", "mrs", "ms", "st", "e.g", "i.e", "vs"].contains(&text[word..at].to_lowercase().as_str());
            while let Some((_, n)) = chars.peek() {
                if ends(*n) || closes(*n) { chars.next(); } else { break }
            }
            let end = chars.peek().map_or(text.len(), |n| n.0);
            let next = text[end..].trim_start().chars().next();
            let goes_on = (digits || short) && next.is_some_and(|n| n.is_lowercase() || n.is_ascii_digit());
            let open = text[end..].starts_with(char::is_whitespace) || end == text.len() || "。！？".contains(c);
            if blank || open && !goes_on {
                put(start, end);
                start = end;
            }
        }
        if c.is_whitespace() { word = at + c.len_utf8(); }
        before = c;
    }
    put(start, text.len());
    out
}

#[derive(Clone, PartialEq, Debug)]
pub struct Voice {
    pub id: String,
    pub lang: String,
    pub name: String,
}
/// Voices of this computer, Czech and English first.
pub fn voices() -> &'static [Voice] {
    static ALL: LazyLock<Vec<Voice>> = LazyLock::new(|| {
        let mut all = engine::voices().unwrap_or_default();
        let rank = |v: &Voice| ["cs", "sk", "en-gb", "en-us", "en", "de", "pl"].iter().position(|l| v.lang.to_lowercase() == *l || v.lang.to_lowercase().split('-').next() == Some(*l)).unwrap_or(99);
        all.sort_by(|a, b| rank(a).cmp(&rank(b)).then(a.name.cmp(&b.name)));
        all
    });
    &ALL
}
#[derive(Clone, PartialEq, Debug)]
pub struct Settings {
    voice: String,
    /// One is the usual speed.
    rate: f32,
    /// From -1 to 1.
    pitch: f32,
}

#[cfg(not(windows))]
mod engine {
    use super::*;
    use std::{io::Write, process::{Command, Stdio}};

    fn command() -> Option<Command> {
        ["espeak-ng", "espeak"].iter().find_map(|n| crate::document::command(n, "paper-tesseract").ok()).map(crate::engine::hidden)
    }
    pub fn voices() -> Option<Vec<Voice>> {
        let out = command()?.arg("--voices").stdin(Stdio::null()).output().ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let list = text.lines().skip(1).filter_map(|l| {
            let mut parts = l.split_whitespace().skip(1);
            let (lang, _, name) = (parts.next()?, parts.next()?, parts.next()?);
            Some(Voice { id: lang.into(), lang: lang.into(), name: name.replace('_', " ") })
        });
        Some(list.collect())
    }
    /// A WAV file with the text said.
    pub fn say(text: &str, s: &Settings) -> Option<Vec<u8>> {
        let speed = (175. * s.rate).round().clamp(80., 450.);
        let pitch = (50. + 45. * s.pitch).round().clamp(0., 99.);
        let mut child = command()?.args(["-v", &s.voice, "-s", &speed.to_string(), "-p", &pitch.to_string(), "-b", "1", "--stdin", "--stdout"])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let mut input = child.stdin.take()?;
        let text = text.to_owned();
        let writer = std::thread::spawn(move || input.write_all(text.as_bytes()));
        let out = child.wait_with_output().ok()?;
        let _ = writer.join();
        (out.status.success() && out.stdout.len() > 44).then_some(out.stdout)
    }
}
#[cfg(windows)]
mod engine {
    use super::*;
    use windows::{Media::SpeechSynthesis::SpeechSynthesizer, Storage::Streams::DataReader};

    pub fn voices() -> Option<Vec<Voice>> {
        let all = SpeechSynthesizer::AllVoices().ok()?;
        Some(all.into_iter().filter_map(|v| Some(Voice { id: v.Id().ok()?.to_string(), lang: v.Language().ok()?.to_string(), name: v.DisplayName().ok()?.to_string() })).collect())
    }
    pub fn say(text: &str, s: &Settings) -> Option<Vec<u8>> {
        let speaker = SpeechSynthesizer::new().ok()?;
        if let Some(v) = SpeechSynthesizer::AllVoices().ok()?.into_iter().find(|v| v.Id().is_ok_and(|id| id.to_string() == s.voice)) {
            speaker.SetVoice(&v).ok()?;
        }
        let options = speaker.Options().ok()?;
        let _ = options.SetSpeakingRate(f64::from(s.rate).clamp(0.5, 6.));
        let _ = options.SetAudioPitch(f64::from(1. + s.pitch).clamp(0., 2.));
        let stream = speaker.SynthesizeTextToStreamAsync(&text.into()).ok()?.join().ok()?;
        let size = u32::try_from(stream.Size().ok()?).ok()?;
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0).ok()?).ok()?;
        reader.LoadAsync(size).ok()?.join().ok()?;
        let mut out = vec![0; size as usize];
        reader.ReadBytes(&mut out).ok()?;
        Some(out)
    }
}
/// Samples and their rate from a WAV with 16 bits.
fn samples(wav: &[u8]) -> Option<(Vec<f32>, u32)> {
    let mut at = 12;
    let (mut rate, mut channels) = (22_050, 1);
    while at + 8 <= wav.len() {
        let size = u32::from_le_bytes(wav[at + 4..at + 8].try_into().ok()?) as usize;
        let body = &wav[at + 8..];
        match &wav[at..at + 4] {
            b"fmt " => {
                channels = usize::from(u16::from_le_bytes(body.get(2..4)?.try_into().ok()?)).max(1);
                rate = u32::from_le_bytes(body.get(4..8)?.try_into().ok()?);
                if u16::from_le_bytes(body.get(14..16)?.try_into().ok()?) != 16 {
                    return None;
                }
            }
            // A program that writes to a pipe doesn't know the size before.
            b"data" => {
                let body = &body[..size.min(body.len())];
                let list = body.chunks_exact(2 * channels).map(|f| f32::from(i16::from_le_bytes([f[0], f[1]])) / 32_768.).collect();
                return Some((list, rate)).filter(|r| (4000..=192_000).contains(&r.1));
            }
            _ => {}
        }
        at += 8 + size + size % 2;
    }
    None
}
/// One WAV with everything, sentences divided by a short pause.
fn whole(text: &str, all: &[Sentence], s: &Settings, cancel: &AtomicBool, done: &dyn Fn(usize)) -> Option<Vec<u8>> {
    let mut data: Vec<f32> = Vec::new();
    let mut rate = 0;
    for (i, piece) in all.iter().enumerate() {
        if cancel.load(Relaxed) {
            return None;
        }
        let (one, own) = samples(&engine::say(&text[piece.from..piece.to], s)?)?;
        rate = own;
        data.extend(one);
        data.extend(std::iter::repeat_n(0., own as usize / 5));
        // Four hours of speech.
        if data.len() > 330_000_000 {
            return None;
        }
        done(i + 1);
    }
    let size = u32::try_from(data.len() * 2).ok()?;
    let mut out = Vec::with_capacity(data.len() * 2 + 44);
    out.extend(b"RIFF");
    out.extend((size + 36).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    out.extend(rate.to_le_bytes());
    out.extend((rate * 2).to_le_bytes());
    out.extend(b"\x02\0\x10\0data");
    out.extend(size.to_le_bytes());
    out.extend(data.iter().flat_map(|v| ((v * 32_767.).round() as i16).to_le_bytes()));
    Some(out)
}

type Said = (usize, u64, Option<(Vec<f32>, u32)>);
struct Playing {
    index: usize,
    handle: AudioHandle,
    begin: Instant,
    long: Duration,
    /// Where in the sentence it started, after a pause.
    from: Duration,
}
#[derive(Default)]
pub struct Screen {
    text: String,
    /// Pages of a PDF, only their text is changed to sentences.
    file: Option<String>,
    list: Vec<Sentence>,
    listed: Option<(usize, u64)>,
    settings: Option<Settings>,
    ready: BTreeMap<usize, (Vec<f32>, u32)>,
    asked: BTreeMap<usize, Receiver<Said>>,
    /// Changes with the voice, older sound is thrown away.
    turn: u64,
    playing: Option<Playing>,
    /// The sentence that is read or that comes next.
    now: usize,
    going: bool,
    paused: Duration,
    picking: Option<Receiver<Option<PathBuf>>>,
    opening: Option<Receiver<Result<(String, Vec<Sentence>), String>>>,
    saving: Option<Receiver<Result<usize, Result<String, String>>>>,
    said: usize,
    cancel: Arc<AtomicBool>,
    trouble: Option<String>,
    saved: Option<String>,
    from_page: usize,
}
fn mark(text: &str) -> (usize, u64) {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    (text.len(), h.finish())
}
impl Drop for Screen {
    fn drop(&mut self) {
        self.stop();
    }
}
impl Screen {
    pub fn active(&self) -> bool {
        self.going || self.picking.is_some() || self.opening.is_some() || self.saving.is_some()
    }
    fn stop(&mut self) {
        if let Some(p) = self.playing.take() {
            p.handle.stop.store(true, Relaxed);
        }
        self.going = false;
        self.paused = Duration::ZERO;
    }
    fn pause(&mut self) {
        let at = self.playing.as_ref().map_or(self.paused, |p| (p.from + p.begin.elapsed()).min(p.long));
        self.stop();
        self.paused = at;
    }
    fn go(&mut self, index: usize) {
        self.stop();
        self.now = index.min(self.list.len().saturating_sub(1));
        self.going = !self.list.is_empty();
        self.trouble = None;
    }
    /// Asks for the sound of this sentence and the next two, plays what is ready.
    fn step(&mut self, en: bool) {
        let Some(settings) = self.settings.clone() else { return };
        self.asked.retain(|_, rx| match rx.try_recv() {
            Ok((i, turn, Some(sound))) => {
                if turn == self.turn { self.ready.insert(i, sound); }
                false
            }
            Ok((_, turn, None)) => {
                if turn == self.turn && self.going {
                    self.trouble = Some(tr(en, "Hlas větu nepřečetl.", "The voice did not read the sentence.").into());
                    self.going = false;
                }
                false
            }
            Err(TryRecvError::Disconnected) => false,
            Err(TryRecvError::Empty) => true,
        });
        if !self.going {
            return;
        }
        if self.playing.as_ref().is_some_and(|p| p.handle.stop.load(Relaxed) || p.from + p.begin.elapsed() > p.long + Duration::from_millis(400)) {
            let done = self.playing.take().map_or(self.now, |p| p.index);
            self.paused = Duration::ZERO;
            self.now = done + 1;
            if self.now >= self.list.len() {
                self.now = 0;
                self.going = false;
                return;
            }
        }
        let near = self.now..(self.now + 3).min(self.list.len());
        self.ready.retain(|i, _| near.contains(i));
        for i in near {
            if self.ready.contains_key(&i) || self.asked.contains_key(&i) {
                continue;
            }
            let (tx, rx) = channel();
            let (text, settings, turn) = (self.text[self.list[i].from..self.list[i].to].to_owned(), settings.clone(), self.turn);
            std::thread::spawn(move || _ = tx.send((i, turn, engine::say(&text, &settings).and_then(|w| samples(&w)))));
            self.asked.insert(i, rx);
        }
        if self.playing.is_none()
            && let Some((data, rate)) = self.ready.get(&self.now)
        {
            let skip = (self.paused.as_secs_f64() * f64::from(*rate)) as usize;
            let long = Duration::from_secs_f64(data.len() as f64 / f64::from(*rate));
            match play(&data[skip.min(data.len())..], *rate, en) {
                Ok(handle) => self.playing = Some(Playing { index: self.now, handle, begin: Instant::now(), long, from: self.paused }),
                Err(why) => {
                    self.trouble = Some(why);
                    self.going = false;
                }
            }
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, en: bool, accent: Color32, output: &Path, pdf: bool) {
        let t = |cs: &'static str, text: &'static str| tr(en, cs, text);
        if voices().is_empty() {
            board(ui, |ui| ui.label(t("Chybí hlasy. Nainstaluj balíček espeak-ng, ve Fedoře i Debianu se jmenuje stejně.", "There are no voices. Install the espeak-ng package, it has the same name on Fedora and Debian.")));
            return;
        }
        if self.settings.is_none() {
            let want = if en { "en" } else { "cs" };
            let voice = voices().iter().find(|v| v.lang.starts_with(want)).unwrap_or(&voices()[0]);
            self.settings = Some(Settings { voice: voice.id.clone(), rate: 1., pitch: 0. });
            if !pdf {
                self.text = t("Dobrý den. Tenhle text ti QUANT přečte nahlas. Kliknutím na větu začneš číst od ní.", "Hello. QUANT reads this text aloud. Click a sentence to start from it.").into();
            }
        }
        if let Some(got) = self.picking.as_ref().map(Receiver::try_recv)
            && !matches!(got, Err(TryRecvError::Empty))
        {
            self.picking = None;
            if let Ok(Some(path)) = got { self.open(path, en); }
        }
        let dropped = ui.input(|i| i.raw.dropped_files.iter().find_map(|f| f.path.clone()));
        if let Some(path) = dropped.filter(|_| self.opening.is_none()) {
            self.open(path, en);
        }
        if let Some(got) = self.opening.as_ref().map(Receiver::try_recv)
            && !matches!(got, Err(TryRecvError::Empty))
        {
            self.opening = None;
            match got {
                Ok(Ok((text, list))) => {
                    self.listed = Some(mark(&text));
                    (self.text, self.list) = (text, list);
                    self.now = 0;
                }
                Ok(Err(why)) => (self.trouble, self.file) = (Some(why), None),
                Err(_) => {}
            }
        }
        while let Some(got) = self.saving.as_ref().map(Receiver::try_recv) {
            match got {
                Ok(Ok(n)) => self.said = n,
                Ok(Err(done)) => {
                    self.saving = None;
                    match done { Ok(path) => self.saved = Some(path), Err(why) => self.trouble = Some(why) }
                }
                Err(TryRecvError::Disconnected) => self.saving = None,
                Err(TryRecvError::Empty) => break,
            }
        }
        if self.listed != Some(mark(&self.text)) {
            self.list = sentences(&self.text, 0);
            self.listed = Some(mark(&self.text));
            self.reset();
        }
        self.step(en);
        if self.active() {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }

        let before = self.settings.clone();
        if let Some(s) = &mut self.settings {
            ui.horizontal_wrapped(|ui| {
                title(ui, t("Hlas", "Voice"));
                let name = |v: &Voice| format!("{}  {}", v.lang, v.name);
                let now = voices().iter().find(|v| v.id == s.voice).map(name).unwrap_or_default();
                ComboBox::from_id_salt(("speech-voice", pdf)).width(230.).height(360.).selected_text(now).show_ui(ui, |ui| {
                    for v in voices() {
                        ui.selectable_value(&mut s.voice, v.id.clone(), name(v));
                    }
                });
                ui.label(t("Rychlost", "Speed"));
                ui.add(egui::Slider::new(&mut s.rate, 0.5..=2.5).suffix("×").fixed_decimals(1));
                ui.label(t("Výška", "Pitch"));
                ui.add(egui::Slider::new(&mut s.pitch, -1.0..=1.0).fixed_decimals(1));
            });
        }
        if before != self.settings {
            self.turn += 1;
            self.ready.clear();
            self.asked.clear();
        }
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            if ui.button(if pdf { t("Vybrat PDF…", "Choose a PDF…") } else { t("Otevřít soubor…", "Open a file…") }).clicked() && self.picking.is_none() {
                let (tx, rx) = channel();
                std::thread::spawn(move || {
                    let types: &[&str] = if pdf { &["pdf", "PDF"] } else { &["txt", "md", "pdf", "TXT", "PDF"] };
                    _ = tx.send(rfd::FileDialog::new().add_filter("PDF, TXT", types).pick_file());
                });
                self.picking = Some(rx);
            }
            if self.opening.is_some() { ui.spinner(); }
            if let Some(name) = &self.file {
                ui.label(name);
            } else if pdf {
                ui.colored_label(MUTED, t("Vyber nebo sem přetáhni PDF s textem.", "Choose or drop a PDF with text."));
            }
        });
        let reading = self.going || self.paused > Duration::ZERO;
        if !pdf && !reading {
            let edit = TextEdit::multiline(&mut self.text).margin(egui::Margin::symmetric(9, 7)).desired_rows(8).desired_width(f32::INFINITY).char_limit(1_000_000).hint_text(hint(t("Sem napiš nebo vlož text", "Write or paste a text here")));
            egui::ScrollArea::vertical().id_salt("speech-text").max_height(300.).show(ui, |ui| ui.add(edit));
        }
        ui.add_space(8.);
        ui.horizontal_wrapped(|ui| {
            let any = !self.list.is_empty();
            if self.going {
                if button(ui, t("Pozastavit", "Pause"), accent, true) { self.pause(); }
            } else if button(ui, if reading { t("Pokračovat", "Continue") } else { t("Přečíst nahlas", "Read aloud") }, accent, any) {
                self.going = true;
                self.trouble = None;
            }
            if ui.add_enabled(any, egui::Button::new(t("Předchozí věta", "Previous sentence"))).clicked() { self.go(self.now.saturating_sub(1)); }
            if ui.add_enabled(any && self.now + 1 < self.list.len(), egui::Button::new(t("Další věta", "Next sentence"))).clicked() { self.go(self.now + 1); }
            if ui.add_enabled(reading, egui::Button::new(t("Zastavit", "Stop"))).clicked() {
                self.stop();
                self.now = 0;
            }
            if self.saving.is_some() {
                ui.spinner();
                ui.label(format!("{} {} / {}", t("Ukládám větu", "Saving sentence"), self.said, self.list.len()));
                if ui.button(t("Zrušit", "Cancel")).clicked() { self.cancel.store(true, Relaxed); }
            } else if ui.add_enabled(any, egui::Button::new(t("Uložit jako WAV", "Save as WAV"))).clicked() {
                self.save(output, en);
            }
        });
        if let Some(why) = &self.trouble { ui.colored_label(Color32::from_rgb(255, 130, 130), why); }
        if let Some(path) = &self.saved
            && ui.button(format!("✓  {}", Path::new(path).file_name().unwrap_or_default().to_string_lossy())).on_hover_text(t("Ukázat ve složce", "Show in the folder")).clicked()
        {
            let _ = crate::system::explore(Path::new(path), true);
        }
        let pages = self.list.last().map_or(0, |s| s.page);
        if pages > 1 {
            ui.horizontal(|ui| {
                ui.label(t("Začít od stránky", "Start from page"));
                self.from_page = self.from_page.clamp(1, pages);
                if ui.add(egui::DragValue::new(&mut self.from_page).range(1..=pages)).changed()
                    && let Some(i) = self.list.iter().position(|s| s.page >= self.from_page)
                {
                    let going = self.going;
                    self.go(i);
                    self.going = going;
                }
                ui.label(format!("/ {pages}"));
            });
        }
        if self.list.is_empty() || !pdf && !reading { return self.about(ui, en); }
        ui.add_space(8.);
        let mut jump = None;
        board(ui, |ui| {
            // Only sentences that fit on the screen are drawn.
            let from = self.now.saturating_sub(40);
            egui::ScrollArea::vertical().id_salt(("speech-list", pdf)).max_height(420.).auto_shrink([false, true]).show(ui, |ui| {
                for (i, s) in self.list.iter().enumerate().skip(from).take(160) {
                    if s.page > 0 && (i == from || self.list[i - 1].page != s.page) {
                        ui.label(RichText::new(format!("{} {}", t("Stránka", "Page"), s.page)).size(12.).color(MUTED));
                    }
                    let mut text = RichText::new(self.text[s.from..s.to].split_whitespace().collect::<Vec<_>>().join(" ")).size(16.);
                    text = if i == self.now { text.color(Color32::BLACK).background_color(accent) } else { text.color(Color32::from_gray(215)) };
                    let row = ui.add(egui::Label::new(text).wrap().sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
                    if i == self.now && self.going && self.playing.as_ref().is_some_and(|p| p.begin.elapsed() < Duration::from_millis(200)) {
                        row.scroll_to_me(Some(egui::Align::Center));
                    }
                    if row.clicked() { jump = Some(i); }
                }
            });
        });
        if let Some(i) = jump { self.go(i); }
        self.about(ui, en);
    }
    fn about(&self, ui: &mut Ui, en: bool) {
        ui.add_space(4.);
        ui.colored_label(MUTED, if cfg!(windows) {
            tr(en, "Čtou hlasy z Windows, text nikam neodchází. Další hlasy přidáš v Nastavení, Čas a jazyk.", "The voices of Windows read, the text goes nowhere. Add more voices in Settings, Time & language.")
        } else {
            tr(en, "Čte program eSpeak NG v tomhle počítači, text nikam neodchází. Umí přes sto jazyků, ale hlas zní trochu jako robot.", "eSpeak NG on this computer reads, the text goes nowhere. It knows over a hundred languages, but sounds a bit like a robot.")
        });
    }
    fn reset(&mut self) {
        self.stop();
        self.turn += 1;
        self.ready.clear();
        self.asked.clear();
        self.now = 0;
        self.saved = None;
    }
    pub fn open(&mut self, path: PathBuf, en: bool) {
        self.reset();
        self.trouble = None;
        self.file = Some(path.file_name().unwrap_or_default().to_string_lossy().into_owned());
        let (tx, rx) = channel();
        std::thread::spawn(move || _ = tx.send(load(&path, en)));
        self.opening = Some(rx);
    }
    fn save(&mut self, output: &Path, en: bool) {
        let Some(settings) = self.settings.clone() else { return };
        self.cancel = Arc::default();
        (self.said, self.saved, self.trouble) = (0, None, None);
        let (text, list, cancel, output) = (self.text.clone(), self.list.clone(), self.cancel.clone(), output.to_owned());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let step = tx.clone();
            let made = whole(&text, &list, &settings, &cancel, &|n| _ = step.send(Ok(n)));
            let done = match made {
                Some(wav) => publish(&output, tr(en, "Namluveny text.wav", "Spoken text.wav"), &wav, &cancel),
                None if cancel.load(Relaxed) => Err(tr(en, "Zrušeno.", "Cancelled.").into()),
                None => Err(tr(en, "Hlas text nenamluvil.", "The voice did not say the text.").into()),
            };
            let _ = tx.send(Err(done));
        });
        self.saving = Some(rx);
    }
}
fn load(path: &Path, en: bool) -> Result<(String, Vec<Sentence>), String> {
    let bad = |cs, text| Err(tr(en, cs, text).to_owned());
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
        let Ok(data) = std::fs::read(path) else { return bad("Soubor nejde otevřít.", "The file can't be opened.") };
        if data.len() > 5_000_000 { return bad("Soubor je příliš velký.", "The file is too large.") }
        let text = String::from_utf8_lossy(&data).replace("\r\n", "\n").trim_start_matches('\u{feff}').to_owned();
        let list = sentences(&text, 0);
        return Ok((text, list));
    }
    let Ok(doc) = lopdf::Document::load(path) else { return bad("PDF nejde otevřít.", "The PDF can't be opened.") };
    if doc.is_encrypted() && doc.encryption_state.is_none() { return bad("PDF je zamčené heslem.", "The PDF has a password.") }
    let (mut text, mut list) = (String::new(), Vec::new());
    for (n, page) in doc.get_pages() {
        let from = text.len();
        // Lines of one paragraph belong together and divided words too.
        for part in crate::pdf_text::text(&doc, page).split("\n\n") {
            let mut whole = String::new();
            for line in part.lines().map(str::trim).filter(|l| !l.is_empty()) {
                let divided = whole.ends_with('-') && line.starts_with(char::is_lowercase) && whole.chars().rev().nth(1).is_some_and(char::is_alphabetic);
                if divided { whole.pop(); } else if !whole.is_empty() { whole.push(' '); }
                whole += line;
            }
            if !whole.is_empty() { text += &(whole + "\n\n"); }
        }
        list.extend(sentences(&text[from..], n as usize).into_iter().map(|s| Sentence { from: s.from + from, to: s.to + from, page: s.page }));
        if text.len() > 5_000_000 { break }
    }
    if list.is_empty() { return bad("V PDF není text, nejspíš jsou v něm jen obrázky stránek. Nejdřív ho převeď nástrojem na čtení textu.", "The PDF has no text, probably only pictures of pages. Read its text with the OCR tool first.") }
    Ok((text, list))
}
/// The output has its own rate, so the sound is stretched to it.
fn play(data: &[f32], rate: u32, en: bool) -> Result<AudioHandle, String> {
    let to = crate::sound_lab::device::output_rate().unwrap_or(48_000);
    let k = f64::from(rate) / f64::from(to);
    let long = (data.len() as f64 / k) as usize;
    let at = |i: usize| data.get(i).copied().unwrap_or(0.);
    let out = (0..long).map(|i| {
        let x = i as f64 * k;
        let (a, part) = (x as usize, x.fract() as f32);
        let v = at(a) * (1. - part) + at(a + 1) * part;
        (v, v)
    }).collect();
    play_stereo_buffer(out, false, en)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn divides_sentences() {
        let show = |s: &str| sentences(s, 0).iter().map(|x| s[x.from..x.to].to_owned()).collect::<Vec<_>>();
        assert_eq!(show("Ahoj. Jak se máš?  „Dobře!“ Díky…\n\nNadpis\n\nDne 24. prosince 2026 přijdu, např. ráno. Konec"), ["Ahoj.", "Jak se máš?", "„Dobře!“", "Díky…", "Nadpis", "Dne 24. prosince 2026 přijdu, např. ráno.", "Konec"]);
        assert_eq!(show("你好。再见！"), ["你好。", "再见！"]);
        let long = "slovo, ".repeat(100);
        let all = show(&long);
        assert!(all.len() > 3 && all.iter().all(|s| s.chars().count() <= LONGEST) && all[0].ends_with(','));
        assert!(show(&"ž".repeat(1000)).iter().all(|s| s.chars().count() <= LONGEST));
        assert!(show(" . ! \n\n -- ").is_empty());
        use rand::{Rng, SeedableRng};
        let mut rng = rand::rngs::StdRng::seed_from_u64(5);
        let bits = [".", "!", " ", "\n", "\n\n", "a", "Ž", "1", "”", "漢", "。", ",", "slovo", "\u{a0}", "🙂"];
        for _ in 0..3000 {
            let s: String = (0..rng.gen_range(0..60)).map(|_| bits[rng.gen_range(0..bits.len())]).collect();
            let mut last = 0;
            for x in sentences(&s, 1) {
                assert!(x.from >= last && x.to > x.from && !s[x.from..x.to].is_empty());
                last = x.to;
            }
        }
    }
    /// Runs where the voices are installed.
    #[test]
    fn says_a_text() {
        let Some(v) = voices().iter().find(|v| v.lang.starts_with("cs")) else { return };
        let s = Settings { voice: v.id.clone(), rate: 1., pitch: 0. };
        let text = "Příliš žluťoučký kůň. Úpěl ďábelské ódy.";
        let list = sentences(text, 0);
        let wav = whole(text, &list, &s, &AtomicBool::new(false), &|_| {}).unwrap();
        let (data, rate) = samples(&wav).unwrap();
        let long = data.len() as f32 / rate as f32;
        assert!((2. ..12.).contains(&long) && data.iter().any(|v| v.abs() > 0.1), "{long}");
        let fast = whole(text, &list, &Settings { rate: 2., ..s }, &AtomicBool::new(false), &|_| {}).unwrap();
        assert!(fast.len() * 10 < wav.len() * 8);
    }
    #[test]
    fn opens_a_pdf() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.pdf");
        let mut paper = crate::paperwork::pdf::Paper::new(400., 300., false).unwrap();
        paper.text(30., 40., 12., [0.; 3], false, "První věta je roz-").unwrap();
        paper.text(30., 55., 12., [0.; 3], false, "dělená. Druhá.").unwrap();
        paper.pages.push(String::new());
        paper.text(30., 40., 12., [0.; 3], false, "Další stránka.").unwrap();
        std::fs::write(&path, paper.finish().unwrap()).unwrap();
        let (text, list) = load(&path, false).unwrap();
        assert_eq!(list.iter().map(|s| (s.page, &text[s.from..s.to])).collect::<Vec<_>>(), [(1, "První věta je rozdělená."), (1, "Druhá."), (2, "Další stránka.")]);
        assert!(samples(b"RIFF").is_none());
    }
}
