//! Pure-Rust subtitle converter and retimer for SRT, WebVTT, ASS and TXT.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Action, Out, Plan, SubtitleFormat, tr};
use crate::engine;
use std::{fs, path::Path};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cue {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

fn parse_hms(s: &str) -> Option<i64> {
    let cleaned = s.trim().replace(',', ".");
    let parts: Vec<&str> = cleaned.split(':').collect();
    let (h, m, sec_str) = match parts.as_slice() {
        [m, s] => (0i64, m.parse::<i64>().ok()?, *s),
        [h, m, s] => (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?, *s),
        _ => return None,
    };
    let (sec, frac_ms) = if let Some((whole, frac)) = sec_str.split_once('.') {
        let mut f = frac.chars().take(3).collect::<String>();
        while f.len() < 3 {
            f.push('0');
        }
        (whole.parse::<i64>().ok()?, f.parse::<i64>().ok()?)
    } else {
        (sec_str.parse::<i64>().ok()?, 0)
    };
    Some((((h * 60 + m) * 60) + sec) * 1000 + frac_ms)
}

pub fn format_srt_time(ms: i64) -> String {
    let ms = ms.max(0);
    let h = ms / 3_600_000;
    let m = (ms / 60_000) % 60;
    let s = (ms / 1_000) % 60;
    let r = ms % 1_000;
    format!("{h:02}:{m:02}:{s:02},{r:03}")
}

pub fn format_vtt_time(ms: i64) -> String {
    format_srt_time(ms).replace(',', ".")
}

pub fn format_ass_time(ms: i64) -> String {
    let ms = ms.max(0);
    let h = ms / 3_600_000;
    let m = (ms / 60_000) % 60;
    let s = (ms / 1_000) % 60;
    let cs = (ms % 1_000) / 10;
    format!("{h}:{m:02}:{s:02}.{cs:02}")
}

fn strip_ass_overrides(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut depth = 0usize;
    for c in text.chars() {
        match c {
            '{' => depth += 1,
            '}' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out.replace("\\N", "\n").replace("\\n", "\n").replace("\\h", " ")
}

fn strip_html_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

pub fn detect_format(raw: &str) -> SubtitleFormat {
    let s = raw.trim_start_matches('\u{feff}').trim_start();
    if s.starts_with("WEBVTT") {
        return SubtitleFormat::Vtt;
    }
    if s.contains("[Script Info]") || s.lines().any(|l| l.starts_with("Dialogue:")) {
        return SubtitleFormat::Ass;
    }
    if s.contains("-->") {
        return SubtitleFormat::Srt;
    }
    SubtitleFormat::Txt
}

pub fn parse_subtitles(raw: &str) -> (SubtitleFormat, Vec<Cue>) {
    let fmt = detect_format(raw);
    let text = raw.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    let mut cues = Vec::new();
    match fmt {
        SubtitleFormat::Ass => {
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("Dialogue:") {
                    // Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
                    let mut parts = rest.splitn(10, ',');
                    let _layer = parts.next();
                    let Some(start) = parts.next().and_then(parse_hms) else { continue };
                    let Some(end) = parts.next().and_then(parse_hms) else { continue };
                    for _ in 0..6 {
                        let _ = parts.next();
                    }
                    let txt = strip_ass_overrides(parts.next().unwrap_or_default()).trim().to_owned();
                    cues.push(Cue { start_ms: start, end_ms: end.max(start), text: txt });
                }
            }
        }
        SubtitleFormat::Srt | SubtitleFormat::Vtt => {
            for block in text.split("\n\n") {
                let lines: Vec<&str> = block.lines().map(str::trim_end).collect();
                let Some(ts_idx) = lines.iter().position(|l| l.contains("-->")) else {
                    continue;
                };
                let arrow_line = lines[ts_idx];
                let Some((a, b)) = arrow_line.split_once("-->") else {
                    continue;
                };
                let start_s = a.split_whitespace().next().unwrap_or_default();
                let end_s = b.split_whitespace().next().unwrap_or_default();
                let (Some(start), Some(end)) = (parse_hms(start_s), parse_hms(end_s)) else {
                    continue;
                };
                let body = lines[ts_idx + 1..].join("\n").trim().to_owned();
                if !body.is_empty() {
                    cues.push(Cue { start_ms: start, end_ms: end.max(start), text: body });
                }
            }
        }
        SubtitleFormat::Txt => {
            let mut t = 0i64;
            for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
                cues.push(Cue { start_ms: t, end_ms: t + 3000, text: line.to_owned() });
                t += 3000;
            }
        }
    }
    (fmt, cues)
}

pub fn write_subtitles(cues: &[Cue], target: SubtitleFormat) -> String {
    match target {
        SubtitleFormat::Srt => cues
            .iter()
            .enumerate()
            .map(|(i, c)| format!("{}\n{} --> {}\n{}", i + 1, format_srt_time(c.start_ms), format_srt_time(c.end_ms), strip_ass_overrides(&c.text)))
            .collect::<Vec<_>>()
            .join("\n\n"),
        SubtitleFormat::Vtt => {
            let body = cues
                .iter()
                .map(|c| format!("{} --> {}\n{}", format_vtt_time(c.start_ms), format_vtt_time(c.end_ms), strip_ass_overrides(&c.text)))
                .collect::<Vec<_>>()
                .join("\n\n");
            format!("WEBVTT\n\n{body}")
        }
        SubtitleFormat::Ass => {
            let mut out = vec![
                "[Script Info]".to_owned(),
                "ScriptType: v4.00+".to_owned(),
                "PlayResX: 1920".to_owned(),
                "PlayResY: 1080".to_owned(),
                String::new(),
                "[V4+ Styles]".to_owned(),
                "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding".to_owned(),
                "Style: Default,Arial,48,&H00FFFFFF,&H000000FF,&H00000000,&H64000000,0,0,0,0,100,100,0,0,1,2,1,2,20,20,30,1".to_owned(),
                String::new(),
                "[Events]".to_owned(),
                "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text".to_owned(),
            ];
            for c in cues {
                let txt = strip_html_tags(&c.text).replace('\n', "\\N");
                out.push(format!("Dialogue: 0,{},{},Default,,0,0,0,,{txt}", format_ass_time(c.start_ms), format_ass_time(c.end_ms)));
            }
            out.join("\n")
        }
        SubtitleFormat::Txt => cues
            .iter()
            .map(|c| strip_html_tags(&strip_ass_overrides(&c.text)))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

pub fn retime(cues: &[Cue], shift_ms: i64, speed_factor: f64) -> Vec<Cue> {
    let f = if speed_factor.is_finite() && speed_factor > 0.01 { speed_factor } else { 1.0 };
    cues.iter()
        .map(|c| {
            let s = ((c.start_ms as f64 / f).round() as i64).saturating_add(shift_ms).max(0);
            let e = ((c.end_ms as f64 / f).round() as i64).saturating_add(shift_ms).max(s);
            Cue { start_ms: s, end_ms: e, text: c.text.clone() }
        })
        .collect()
}

pub fn ext_for(fmt: SubtitleFormat) -> &'static str {
    match fmt {
        SubtitleFormat::Srt => "srt",
        SubtitleFormat::Vtt => "vtt",
        SubtitleFormat::Ass => "ass",
        SubtitleFormat::Txt => "txt",
    }
}

fn read_input(plan: &Plan, en: bool) -> Result<String, String> {
    if let Some(path) = plan.files.first() {
        let data = fs::read(path).map_err(engine::err)?;
        crate::data_edit::decode(&data).ok_or_else(|| tr(en, "Soubor není text.", "File is not text."))
    } else if !plan.text.trim().is_empty() {
        Ok(plan.text.clone())
    } else {
        Err(tr(en, "Vyber soubor s titulky nebo vlož text.", "Select a subtitle file or paste text."))
    }
}

pub fn run(plan: &Plan, output: &Path, en: bool) -> Result<Out, String> {
    let raw = read_input(plan, en)?;
    let (src_fmt, mut cues) = parse_subtitles(&raw);
    if cues.is_empty() {
        return Err(tr(en, "Nenalezeny žádné titulky.", "No subtitle cues found."));
    }
    let target = if plan.action == Action::SubtitleRetime { src_fmt } else { plan.sub_target };
    if plan.action == Action::SubtitleRetime {
        let shift = crate::file_tools::parse_number(&plan.sub_shift_ms).unwrap_or(0.0).round() as i64;
        let speed = crate::file_tools::parse_number(&plan.sub_speed).unwrap_or(1.0);
        if speed <= 0.0 || !speed.is_finite() {
            return Err(tr(en, "Rychlost musí být kladné číslo (třeba 1,0 nebo 0,96).", "Speed must be a positive number (e.g. 1.0 or 0.96)."));
        }
        cues = retime(&cues, shift, speed);
    }
    let out_text = write_subtitles(&cues, target);
    let ext = ext_for(target);
    let mut files = Vec::new();
    if let Some(src) = plan.files.first() {
        fs::create_dir_all(output).map_err(engine::err)?;
        let temp = tempfile::Builder::new().prefix(".quant-").tempdir_in(output).map_err(engine::err)?;
        let path = temp.path().join(format!("{}.{ext}", super::stem_of(src)));
        fs::write(&path, &out_text).map_err(engine::err)?;
        files.push(engine::publish(&path, output)?);
    }
    Ok(Out {
        text: out_text,
        note: format!("{} {} ({src_fmt:?} → {target:?})", cues.len(), tr(en, "titulků", "cues")),
        extension: ext,
        files,
    })
}
