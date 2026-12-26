//! Live audio lab using `cpal` with DSP fully
//! separated into `dsp.rs` so pitch detection, metronome, tap tempo, piano,
//! drum synthesis, speaker/hearing safe-capped signals and mic RMS/dBFS metering
//! are unit-testable on synthesized waves without audio hardware.
//! Never saves microphone audio to disk unless the user explicitly asks.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use crate::engine;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

pub mod device;
pub mod dsp;
mod panel;
pub use panel::{Panel, actions};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Action {
    #[default]
    Tuner,
    Metronome,
    TapTempo,
    Piano,
    DrumMachine,
    SpeakerTest,
    MicMeter,
    HearingTest,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SpeakerMode {
    #[default]
    Left,
    Right,
    Both,
    Alternate,
    Sweep,
}

pub fn save_wav_bytes(bytes: &[u8], name: &str, output: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(output).map_err(engine::err)?;
    let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
    let safe: String = name
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '-' } else { c })
        .take(60)
        .collect();
    let path = temp.path().join(format!("{safe}.wav"));
    fs::write(&path, bytes).map_err(engine::err)?;
    engine::publish(&path, output)
}

pub fn check_cancel(cancel: &AtomicBool) -> bool {
    cancel.load(std::sync::atomic::Ordering::SeqCst)
}

#[cfg(test)]
mod tests;
