//! Sound devices through `cpal`. Sound from the microphone is never saved.
mod inner {
    use super::super::dsp::{LevelSnapshot, compute_level};
    use cpal::{
        FromSample, Sample, SizedSample, StreamConfig,
        traits::{DeviceTrait, HostTrait, StreamTrait},
    };
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    };

    pub struct AudioHandle {
        _stream: cpal::Stream,
        pub stop: Arc<AtomicBool>,
    }

    /// Samples in a second that the output takes.
    pub fn output_rate() -> Option<u32> {
        Some(cpal::default_host().default_output_device()?.default_output_config().ok()?.sample_rate())
    }

    pub fn play_stereo_buffer(samples: Vec<(f32, f32)>, loop_play: bool, en: bool) -> Result<AudioHandle, String> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| if en { "No sound output was found." } else { "Nebylo nalezeno žádné výstupní zvukové zařízení." }.to_owned())?;
        let supported = device
            .default_output_config()
            .map_err(|e| if en { format!("Cannot read the settings of the output: {e}") } else { format!("Nelze načíst nastavení výstupu: {e}") })?;
        let channels = usize::from(supported.channels()).max(1);
        let config: StreamConfig = supported.into();
        let data = Arc::new(samples);
        let pos = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let stop_cb = stop.clone();

        let stream = device
            .build_output_stream(
                config,
                move |out: &mut [f32], _| {
                    if stop_cb.load(Relaxed) || data.is_empty() {
                        out.fill(0.0);
                        return;
                    }
                    let mut idx = pos.load(Relaxed);
                    for frame in out.chunks_mut(channels) {
                        let (l, r) = if idx < data.len() {
                            let v = data[idx];
                            idx += 1;
                            v
                        } else if loop_play {
                            idx = 1;
                            data[0]
                        } else {
                            stop_cb.store(true, Relaxed);
                            (0.0, 0.0)
                        };
                        if channels == 1 {
                            frame[0] = (l + r) * 0.5;
                        } else {
                            frame[0] = l;
                            frame[1] = r;
                            for extra in &mut frame[2..] {
                                *extra = 0.0;
                            }
                        }
                    }
                    pos.store(idx, Relaxed);
                },
                |_| {},
                None,
            )
            .map_err(|e| if en { format!("Cannot open the sound output: {e}") } else { format!("Nelze otevřít zvukový výstup: {e}") })?;
        stream.play().map_err(|e| if en { format!("Playing failed: {e}") } else { format!("Přehrávání selhalo: {e}") })?;
        Ok(AudioHandle { _stream: stream, stop })
    }

    pub fn start_mic_monitor(
        ring: Arc<Mutex<Vec<f32>>>,
        level: Arc<Mutex<LevelSnapshot>>,
        en: bool,
    ) -> Result<(AudioHandle, u32), String> {
        crate::form::speak(en);
        let host = cpal::default_host();
        let device = host
            .default_input_device()
            .ok_or_else(|| if en { "No microphone was found." } else { "Nebyl nalezen žádný mikrofon." }.to_owned())?;
        let supported = device
            .default_input_config()
            .map_err(|e| if en { format!("Cannot read the settings of the microphone: {e}") } else { format!("Nelze načíst nastavení mikrofonu: {e}") })?;
        let sr = supported.sample_rate();
        let channels = usize::from(supported.channels()).max(1);
        let fmt = supported.sample_format();
        let config: StreamConfig = supported.into();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_cb = stop.clone();

        fn build<T: SizedSample>(
            device: &cpal::Device,
            config: StreamConfig,
            channels: usize,
            ring: Arc<Mutex<Vec<f32>>>,
            level: Arc<Mutex<LevelSnapshot>>,
            stop: Arc<AtomicBool>,
        ) -> Result<cpal::Stream, String>
        where
            f32: FromSample<T>,
        {
            device
                .build_input_stream(
                    config,
                    move |data: &[T], _| {
                        if stop.load(Relaxed) {
                            return;
                        }
                        let mut mono = Vec::with_capacity(data.len() / channels + 1);
                        for frame in data.chunks(channels) {
                            let s: f32 = frame.iter().map(|v| f32::from_sample(*v)).sum::<f32>() / frame.len().max(1) as f32;
                            mono.push(s);
                        }
                        // Strictly in-memory metering only — never written to disk.
                        if let Ok(mut lv) = level.try_lock() {
                            *lv = compute_level(&mono);
                        }
                        if let Ok(mut buf) = ring.try_lock() {
                            buf.extend_from_slice(&mono);
                            if buf.len() > 8192 {
                                let drop_n = buf.len() - 4096;
                                buf.drain(..drop_n);
                            }
                        }
                    },
                    |_| {},
                    None,
                )
                .map_err(|e| crate::form::told!("Nelze otevřít mikrofon: {e}", "Cannot open the microphone: {e}"))
        }

        let stream = match fmt {
            cpal::SampleFormat::F32 => build::<f32>(&device, config, channels, ring, level, stop_cb)?,
            cpal::SampleFormat::I16 => build::<i16>(&device, config, channels, ring, level, stop_cb)?,
            cpal::SampleFormat::U16 => build::<u16>(&device, config, channels, ring, level, stop_cb)?,
            _ => return Err(if en { "The microphone uses an unknown format." } else { "Nepodporovaný formát vzorků mikrofonu." }.into()),
        };
        stream.play().map_err(|e| if en { format!("Reading the microphone failed: {e}") } else { format!("Snímání mikrofonu selhalo: {e}") })?;
        Ok((AudioHandle { _stream: stream, stop }, sr))
    }
}

pub use inner::{AudioHandle, output_rate, play_stereo_buffer, start_mic_monitor};
