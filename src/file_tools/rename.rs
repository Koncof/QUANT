//! Safe batch file renaming with live preview, collision checks, two-phase
//! atomic-style swapping (no overwrites), rollback and undo history.
//! Rules and test cases are based on Open Jellykit (MIT), see THIRD_PARTY.md.
use super::{Out, Plan, RenameCase, tr};
use crate::engine;
use regex::{Regex, RegexBuilder};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

const RESERVED_WINDOWS: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedRename {
    pub path: PathBuf,
    pub parent: PathBuf,
    pub from: String,
    pub to: String,
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UndoBatch {
    /// `(current_path_after_rename, original_name)`
    pub items: Vec<(PathBuf, String)>,
}

fn split_name(name: &str) -> (&str, &str) {
    // Dotfiles like `.gitignore` have no extension unless there is a second dot.
    if let Some(pos) = name.rfind('.')
        && pos > 0
    {
        return (&name[..pos], &name[pos..]);
    }
    (name, "")
}

fn title_case(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut cap = true;
    for c in text.chars() {
        if c.is_alphanumeric() {
            if cap {
                out.extend(c.to_uppercase());
            } else {
                out.extend(c.to_lowercase());
            }
            cap = false;
        } else {
            out.push(c);
            cap = true;
        }
    }
    out
}

fn apply_case(stem: &str, mode: RenameCase) -> String {
    match mode {
        RenameCase::Keep => stem.to_owned(),
        RenameCase::Lower => stem.to_lowercase(),
        RenameCase::Upper => stem.to_uppercase(),
        RenameCase::Title => title_case(stem),
    }
}

pub fn validate_file_name(name: &str, en: bool) -> Option<String> {
    if name.trim().is_empty() {
        return Some(tr(en, "Prázdný název.", "Empty name."));
    }
    if name == "." || name == ".." {
        return Some(tr(en, "Rezervovaný název.", "Reserved name."));
    }
    if name.chars().any(|c| {
        matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (c as u32) < 0x20
    }) {
        return Some(tr(en, "Obsahuje nepovolené znaky.", "Contains forbidden characters."));
    }
    if name.ends_with(['.', ' ']) {
        return Some(tr(en, "Název nesmí končit tečkou ani mezerou.", "Name must not end with a dot or space."));
    }
    let stem = split_name(name).0.to_ascii_uppercase();
    if RESERVED_WINDOWS.contains(&stem.as_str()) {
        return Some(tr(en, "Rezervovaný název ve Windows.", "Reserved name on Windows."));
    }
    None
}

fn compile_finder(plan: &Plan, en: bool) -> Result<Option<Regex>, String> {
    if plan.rename_find.is_empty() {
        return Ok(None);
    }
    let pattern = if plan.rename_regex {
        plan.rename_find.clone()
    } else {
        regex::escape(&plan.rename_find)
    };
    RegexBuilder::new(&pattern)
        .case_insensitive(!plan.rename_case_sensitive)
        .build()
        .map(Some)
        .map_err(|e| format!("{}: {e}", tr(en, "Chyba v regulárním výrazu", "Invalid regular expression")))
}

/// Builds a rename preview and flags invalid names and collisions before touching disk.
pub fn build_preview(plan: &Plan, en: bool) -> Result<Vec<PlannedRename>, String> {
    let finder = compile_finder(plan, en)?;
    let mut items = Vec::with_capacity(plan.files.len());
    let mut sources_by_dir: HashMap<PathBuf, HashSet<String>> = HashMap::new();
    for path in &plan.files {
        let Some(parent) = path.parent() else {
            continue;
        };
        let from = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        sources_by_dir
            .entry(parent.to_path_buf())
            .or_default()
            .insert(from.to_lowercase());
    }

    for (idx, path) in plan.files.iter().enumerate() {
        let parent = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let from = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let (orig_stem, orig_ext) = split_name(&from);
        let num_val = plan.rename_start.saturating_add((idx as u32).saturating_mul(plan.rename_step.max(1)));
        let num_str = format!("{num_val:0width$}", width = plan.rename_pad.min(12));

        let mut stem = orig_stem.to_owned();
        if let Some(re) = &finder {
            if plan.rename_regex {
                stem = re.replace_all(&stem, plan.rename_replace.as_str()).into_owned();
            } else {
                stem = re.replace_all(&stem, regex::NoExpand(&plan.rename_replace)).into_owned();
            }
        }
        if plan.rename_strip_accents {
            stem = crate::text_edit::accents(&stem);
        }
        stem = apply_case(&stem, plan.rename_case);

        let to = if !plan.rename_template.trim().is_empty() {
            let ext_no_dot = orig_ext.trim_start_matches('.');
            let rendered = plan
                .rename_template
                .replace("{n}", &num_str)
                .replace("{name}", &stem)
                .replace("{ext}", ext_no_dot);
            if plan.rename_template.contains("{ext}") || orig_ext.is_empty() {
                rendered
            } else {
                format!("{rendered}{orig_ext}")
            }
        } else {
            let mut next = format!("{}{stem}{}", plan.rename_prefix, plan.rename_suffix);
            if plan.rename_number {
                next = format!("{num_str}_{next}");
            }
            format!("{next}{orig_ext}")
        };
        let problem = validate_file_name(&to, en);
        items.push(PlannedRename { path: path.clone(), parent, from, to, problem });
    }

    // Check collisions within each directory (case-insensitive for Windows safety).
    let mut target_counts: HashMap<(PathBuf, String), usize> = HashMap::new();
    for item in &items {
        if item.problem.is_none() {
            *target_counts
                .entry((item.parent.clone(), item.to.to_lowercase()))
                .or_insert(0) += 1;
        }
    }
    for item in &mut items {
        if item.problem.is_some() {
            continue;
        }
        let key = (item.parent.clone(), item.to.to_lowercase());
        if target_counts.get(&key).copied().unwrap_or(0) > 1 {
            item.problem = Some(tr(en, "Kolize: dva soubory by měly stejný název.", "Collision: two files would share this name."));
            continue;
        }
        if item.from != item.to {
            let dest = item.parent.join(&item.to);
            let same_file_case = item.from.to_lowercase() == item.to.to_lowercase();
            let in_batch = sources_by_dir
                .get(&item.parent)
                .is_some_and(|s| s.contains(&item.to.to_lowercase()));
            if !same_file_case && dest.exists() && !in_batch {
                item.problem = Some(tr(en, "Kolize: soubor s tímto názvem už existuje.", "Collision: a file with this name already exists."));
            }
        }
    }
    Ok(items)
}

pub fn preview_action(plan: &Plan, en: bool) -> Result<Out, String> {
    if plan.files.is_empty() {
        return Ok(Out {
            text: tr(en, "Vyber soubory k přejmenování.", "Select files to rename."),
            extension: "txt",
            ..Default::default()
        });
    }
    let items = build_preview(plan, en)?;
    let changed = items.iter().filter(|i| i.from != i.to).count();
    let problems = items.iter().filter(|i| i.problem.is_some()).count();
    let mut lines = Vec::with_capacity(items.len());
    for item in &items {
        let arrow = if item.from == item.to { "=" } else { "→" };
        let warn = item.problem.as_deref().map(|p| format!("  [!] {p}")).unwrap_or_default();
        lines.push(format!("{}  {arrow}  {}{warn}", item.from, item.to));
    }
    let note = if problems > 0 {
        format!("{}: {changed} · {}: {problems}", tr(en, "Změn", "Changes"), tr(en, "problémů", "issues"))
    } else {
        format!("{}: {changed} / {}", tr(en, "Změn", "Changes"), items.len())
    };
    Ok(Out {
        text: lines.join("\n"),
        note,
        extension: "txt",
        rename_preview: items,
        ..Default::default()
    })
}

fn temp_name(dir: &Path, id: u64, idx: usize) -> PathBuf {
    dir.join(format!(".quant-ren-{id}-{idx}.tmp"))
}

/// Applies the rename plan using a two-phase temp rename so swaps like
/// `a -> b, b -> a` never overwrite each other. Rolls back if any step fails.
pub fn execute(plan: &Plan, en: bool, cancel: &AtomicBool) -> Result<UndoBatch, String> {
    let items = build_preview(plan, en)?;
    if let Some(bad) = items.iter().find(|i| i.problem.is_some()) {
        return Err(format!(
            "{}: {}",
            bad.from,
            bad.problem.as_deref().unwrap_or_default()
        ));
    }
    let moves: Vec<(PathBuf, PathBuf, String)> = items
        .into_iter()
        .filter(|i| i.from != i.to)
        .map(|i| (i.path, i.parent.join(&i.to), i.from))
        .collect();
    if moves.is_empty() {
        return Err(tr(en, "Žádný název se nezměnil.", "No file names would change."));
    }
    // Check targets don't suddenly collide with files outside the batch.
    let source_set: HashSet<PathBuf> = moves.iter().map(|(src, _, _)| src.clone()).collect();
    for (src, dst, _) in &moves {
        if dst.exists() && !source_set.contains(dst) && src.file_name().map(|s| s.to_string_lossy().to_lowercase()) != dst.file_name().map(|s| s.to_string_lossy().to_lowercase()) {
            return Err(format!(
                "{}: {}",
                dst.file_name().unwrap_or_default().to_string_lossy(),
                tr(en, "Cílový soubor už existuje.", "Target file already exists.")
            ));
        }
    }
    execute_moves(&moves, en, cancel)
}

pub(super) fn execute_moves(moves: &[(PathBuf, PathBuf, String)], en: bool, cancel: &AtomicBool) -> Result<UndoBatch, String> {
    execute_moves_with(moves, en, cancel, |from, to| fs::rename(from, to))
}

/// Two-phase rename with two-phase rollback so cyclic swaps (`a -> b, b -> a`,
/// `a -> b -> c -> a`) never overwrite or lose data even when any step fails.
pub(super) fn execute_moves_with<F>(
    moves: &[(PathBuf, PathBuf, String)],
    en: bool,
    cancel: &AtomicBool,
    mut rename_op: F,
) -> Result<UndoBatch, String>
where
    F: FnMut(&Path, &Path) -> std::io::Result<()>,
{
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(1)
        ^ u64::from(std::process::id());
    let mut staged: Vec<(PathBuf, PathBuf, PathBuf, String)> = Vec::with_capacity(moves.len());

    let rollback_temp = |staged: &[(PathBuf, PathBuf, PathBuf, String)], failures: &mut Vec<String>, rename_op: &mut F| {
        for (orig_src, tmp, _, _) in staged.iter().rev() {
            if !tmp.exists() {
                continue;
            }
            if orig_src.exists() {
                failures.push(format!(
                    "{} → {} ({})",
                    tmp.display(),
                    orig_src.display(),
                    tr(en, "původní cesta je obsazená", "original path is occupied")
                ));
                continue;
            }
            if let Err(e) = rename_op(tmp, orig_src) {
                failures.push(format!("{} → {} ({})", tmp.display(), orig_src.display(), engine::err(e)));
            }
        }
    };

    // Phase 1: move every source to a unique temp name in the same directory.
    for (idx, (src, dst, orig_name)) in moves.iter().enumerate() {
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            let mut rb_err = Vec::new();
            rollback_temp(&staged, &mut rb_err, &mut rename_op);
            return if rb_err.is_empty() {
                Err(tr(en, "Zrušeno.", "Cancelled."))
            } else {
                Err(format!(
                    "{}\n{}: {}",
                    tr(en, "Zrušeno, ale ne všechny soubory šlo vrátit:", "Cancelled, but some files could not be restored:"),
                    tr(en, "Zůstaly zde", "Left at"),
                    rb_err.join("; ")
                ))
            };
        }
        let parent = src.parent().ok_or_else(|| tr(en, "Chybí složka.", "Missing parent folder."))?;
        let mut tmp = temp_name(parent, nonce, idx);
        let mut tries = 0u64;
        while tmp.exists() && tries < 1000 {
            tries += 1;
            tmp = temp_name(parent, nonce.wrapping_add(tries), idx);
        }
        if let Err(e) = rename_op(src, &tmp) {
            let mut rb_err = Vec::new();
            rollback_temp(&staged, &mut rb_err, &mut rename_op);
            let mut msg = format!("{orig_name}: {}", engine::err(e));
            if !rb_err.is_empty() {
                msg.push_str(&format!(
                    "\n{}: {}",
                    tr(en, "Návrat se nepovedl úplně — soubory zůstaly zde", "Rollback incomplete — files remain at"),
                    rb_err.join("; ")
                ));
            }
            return Err(msg);
        }
        staged.push((src.clone(), tmp, dst.clone(), orig_name.clone()));
    }

    // Phase 2: move each temp name to its final target.
    let mut done_indices: Vec<usize> = Vec::with_capacity(staged.len());
    for (idx, (_, tmp, dst, _)) in staged.iter().enumerate() {
        // A file that appeared here in the meantime must not be overwritten.
        let moved = if fs::symlink_metadata(dst).is_ok() {
            Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists))
        } else {
            rename_op(tmp, dst)
        };
        if let Err(e) = moved {
            let mut rb_err = Vec::new();
            // Two-phase rollback: first move every completed target back to its OWN temp name!
            for &di in done_indices.iter().rev() {
                let (_, ref tpath, ref dpath, _) = staged[di];
                if !dpath.exists() {
                    continue;
                }
                if tpath.exists() {
                    rb_err.push(format!(
                        "{} → {} ({})",
                        dpath.display(),
                        tpath.display(),
                        tr(en, "dočasný název je obsazený", "temp path is occupied")
                    ));
                    continue;
                }
                if let Err(re) = rename_op(dpath, tpath) {
                    rb_err.push(format!("{} → {} ({})", dpath.display(), tpath.display(), engine::err(re)));
                }
            }
            // Only after every completed move is safely back in temp space, restore originals.
            if rb_err.is_empty() {
                rollback_temp(&staged, &mut rb_err, &mut rename_op);
            } else {
                // Some target could not go back. Restore what is possible and name the rest.
                rollback_temp(&staged, &mut rb_err, &mut rename_op);
            }
            let mut msg = format!(
                "{}: {}",
                dst.file_name().unwrap_or_default().to_string_lossy(),
                engine::err(e)
            );
            if !rb_err.is_empty() {
                msg.push_str(&format!(
                    "\n{}: {}",
                    tr(en, "Návrat se nepovedl úplně — zkontroluj tato místa", "Rollback incomplete — check these paths"),
                    rb_err.join("; ")
                ));
            }
            return Err(msg);
        }
        done_indices.push(idx);
    }

    let items = done_indices
        .into_iter()
        .map(|i| (staged[i].2.clone(), staged[i].3.clone()))
        .collect();
    Ok(UndoBatch { items })
}

pub fn undo(batch: &UndoBatch, en: bool, cancel: &AtomicBool) -> Result<usize, String> {
    if batch.items.is_empty() {
        return Err(tr(en, "Není co vrátit zpět.", "Nothing to undo."));
    }
    let mut moves = Vec::with_capacity(batch.items.len());
    let current_set: HashSet<PathBuf> = batch.items.iter().map(|(p, _)| p.clone()).collect();
    for (current, orig_name) in &batch.items {
        if !current.exists() {
            return Err(format!(
                "{}: {}",
                current.file_name().unwrap_or_default().to_string_lossy(),
                tr(en, "Soubor už neexistuje.", "File no longer exists.")
            ));
        }
        let parent = current.parent().ok_or_else(|| tr(en, "Chybí složka.", "Missing parent folder."))?;
        let target = parent.join(orig_name);
        if target.exists() && !current_set.contains(&target) {
            return Err(format!(
                "{orig_name}: {}",
                tr(en, "Nelze vrátit, název už zabírá jiný soubor.", "Cannot undo, another file already uses this name.")
            ));
        }
        let cur_name = current.file_name().unwrap_or_default().to_string_lossy().into_owned();
        moves.push((current.clone(), target, cur_name));
    }
    let count = moves.len();
    execute_moves(&moves, en, cancel)?;
    Ok(count)
}
