use super::{Action::*, *};
use chrono::{Datelike, NaiveDateTime};
use std::sync::atomic::Ordering;

fn field(s: &str, low: usize, high: usize) -> Option<[bool; 61]> {
    let mut allowed = [false; 61];
    for part in s.split(',') {
        let (range, step) = part.split_once('/').unwrap_or((part, "1"));
        let step = step.parse::<usize>().ok()?;
        if step == 0 || step > 60 {
            return None;
        }
        let (from, to) = if range == "*" {
            (low, high)
        } else {
            let (l, h) = range.split_once('-').unwrap_or((range, range));
            (l.parse().ok()?, h.parse().ok()?)
        };
        if from < low || to > high || to < from {
            return None;
        }
        for n in (from..=to).step_by(step) {
            allowed[n] = true
        }
    }
    Some(allowed)
}
fn cron(s: &str, en: bool, cancel: &AtomicBool) -> Option<String> {
    let (schedule, start) = if let Some((x, t)) = s.split_once(';') {
        (x, NaiveDateTime::parse_from_str(t.trim(), "%Y-%m-%d %H:%M").ok()?)
    } else {
        (s, chrono::Utc::now().naive_utc())
    };
    let fields: Vec<_> = schedule.split_whitespace().collect();
    let &[m, h, d, mo, w] = fields.as_slice() else {
        return None;
    };
    let (minutes, hours, days, months, weeks) = (
        field(m, 0, 59)?,
        field(h, 0, 23)?,
        field(d, 1, 31)?,
        field(mo, 1, 12)?,
        field(w, 0, 7)?,
    );
    let mut date = start.date();
    let mut out = if en {
        format!("Minute {m}, hour {h}, day {d}, month {mo}, weekday {w} (0 = Sunday), UTC")
    } else {
        format!("Minuta {m}, hodina {h}, den {d}, měsíc {mo}, den v týdnu {w} (0 = neděle), UTC")
    };
    let mut n = 0;
    for _ in 0..366 * 12 {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let i = date.weekday().num_days_from_sunday() as usize;
        let wd = weeks[i] || i == 0 && weeks[7];
        let day = days[date.day() as usize];
        if months[date.month() as usize] && (if d == "*" || w == "*" { day && wd } else { day || wd }) {
            for hour in 0..24 {
                if !hours[hour] {
                    continue;
                }
                for minute in 0..60 {
                    if !minutes[minute] {
                        continue;
                    }
                    let dt = date.and_hms_opt(hour as u32, minute as u32, 0)?;
                    if dt > start {
                        out += &format!("\n{}", dt.format("%Y-%m-%d %H:%M"));
                        n += 1;
                        if n == 5 {
                            return Some(out);
                        }
                    }
                }
            }
        }
        date = date.succ_opt()?;
    }
    (n > 0).then_some(out)
}
pub fn solve(a: Action, s: &str, en: bool, cancel: &AtomicBool) -> Option<String> {
    match a {
        Cron => cron(s, en, cancel),
        Chmod => {
            let mut bits = 0u32;
            if s.len() == 3 {
                bits = u32::from_str_radix(s, 8).ok()?
            } else if s.len() == 9 && s.is_ascii() {
                for (i, c) in s.chars().enumerate() {
                    bits <<= 1;
                    if c == ['r', 'w', 'x'][i % 3] {
                        bits += 1
                    } else if c != '-' {
                        return None;
                    }
                }
            } else {
                return None;
            }
            let mode: String = "rwxrwxrwx"
                .chars()
                .enumerate()
                .map(|(i, c)| if bits & (1 << (8 - i)) != 0 { c } else { '-' })
                .collect();
            Some(format!("{bits:03o} {mode}"))
        }
        Version => {
            let mut p = s.split(';').map(|x| semver::Version::parse(x.trim()).ok());
            let v = p.next()??;
            if let Some(other) = p.next() {
                let other = other?;
                if p.next().is_some() {
                    return None;
                }
                return Some(format!(
                    "{v} {} {other}",
                    match v.cmp_precedence(&other) {
                        std::cmp::Ordering::Less => "<",
                        std::cmp::Ordering::Equal => "=",
                        _ => ">",
                    }
                ));
            }
            Some(format!(
                "{}  {}.0.0\n{}  {}.{}.0\n{}  {}.{}.{}{}",
                tr(en, "Velká změna, ruší staré", "Major, breaks old use"),
                v.major.checked_add(1)?,
                tr(en, "Novinka", "Minor, a new feature"),
                v.major,
                v.minor.checked_add(1)?,
                tr(en, "Oprava", "Patch, a fix"),
                v.major,
                v.minor,
                v.patch.checked_add(1)?,
                if v.pre.is_empty() { String::new() } else { format!("\n{}  {}", tr(en, "Předběžná verze", "Pre-release"), v.pre) }
            ))
        }
        Ignore => Some(
            match s {
                "rust" => "/target/\n**/*.rs.bk\n*.pdb\nmutants.out*/",
                "node" => "node_modules/\ndist/\nbuild/\ncoverage/\n.cache/\n*.log\n*.tsbuildinfo\n.env\n.env.*\n!.env.example",
                "python" => "__pycache__/\n*.py[cod]\n.venv/\nvenv/\nbuild/\ndist/\n*.egg-info/\n.pytest_cache/\n.mypy_cache/\n.ruff_cache/\n.coverage\n.env",
                "java" => "*.class\n*.jar\nbuild/\ntarget/\nout/\n.gradle/\n.idea/\n*.iml",
                "go" => "*.exe\n*.test\n*.out\nvendor/\nbin/",
                "dotnet" => "bin/\nobj/\n.vs/\n*.user\n*.suo\nTestResults/\npackages/",
                "cpp" => "build/\ncmake-build-*/\nCMakeCache.txt\nCMakeFiles/\n*.o\n*.obj\n*.a\n*.so\n*.dll\n*.exe",
                "unity" => "[Ll]ibrary/\n[Tt]emp/\n[Oo]bj/\n[Bb]uild/\n[Bb]uilds/\n[Ll]ogs/\n[Uu]ser[Ss]ettings/\n*.csproj\n*.sln",
                "system" => ".DS_Store\nThumbs.db\ndesktop.ini\n*~\n*.swp\n.idea/\n.vscode/",
                _ => return None,
            }
            .into(),
        ),
        Commit | Branch => {
            let mut p = s.split(';').map(str::trim);
            let kind = p.next()?;
            if !matches!(
                kind,
                "feat" | "fix" | "docs" | "test" | "chore" | "refactor" | "perf" | "build" | "ci" | "style" | "revert"
            ) {
                return None;
            }
            let scope = p.next()?;
            if a == Branch {
                let slug = scope
                    .to_lowercase()
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|x| !x.is_empty())
                    .collect::<Vec<_>>()
                    .join("-");
                return (!slug.is_empty() && p.next().is_none()).then(|| format!("{kind}/{slug}"));
            }
            let msg = p.next()?;
            if msg.is_empty() || p.next().is_some() || s.contains('\n') {
                return None;
            }
            Some(if scope.is_empty() {
                format!("{kind}: {msg}")
            } else {
                format!("{kind}({scope}): {msg}")
            })
        }
        Git => Some(
            [
                ("init", "Založit repozitář", "Create a repository"),
                ("clone <url>", "Stáhnout repozitář", "Copy a repository"),
                ("status", "Stav souborů", "State of files"),
                ("diff", "Změny, které nejsou připravené", "Changes not staged"),
                ("diff --staged", "Změny připravené k uložení", "Staged changes"),
                ("add <file>", "Připravit soubor k uložení", "Stage a file"),
                ("add -p", "Připravit jen části souborů", "Stage parts of files"),
                ("restore <file>", "Zahodit změny v souboru", "Discard changes in a file"),
                ("restore --staged <file>", "Vyřadit soubor z připravených", "Unstage a file"),
                ("commit -m <text>", "Uložit revizi se zprávou", "Record changes with a message"),
                ("commit --amend", "Opravit poslední revizi", "Change the last commit"),
                ("log --oneline --graph", "Historie jako strom", "History as a tree"),
                ("show <commit>", "Podrobnosti revize", "Details of a commit"),
                ("blame <file>", "Kdo který řádek napsal", "Who wrote each line"),
                ("branch", "Seznam větví", "List branches"),
                ("switch <branch>", "Přepnout větev", "Switch branch"),
                ("switch -c <branch>", "Vytvořit větev a přepnout", "Create and switch to a branch"),
                ("branch -d <branch>", "Smazat sloučenou větev", "Delete a merged branch"),
                ("merge <branch>", "Sloučit větev do této", "Merge a branch into this one"),
                ("rebase <branch>", "Přeskládat revize na jinou větev", "Replay commits on another branch"),
                ("cherry-pick <commit>", "Převzít jednu revizi", "Take one commit"),
                ("revert <commit>", "Novou revizí vrátit starou", "Undo a commit by a new one"),
                ("reset --soft HEAD~1", "Zrušit poslední revizi, změny nechat", "Undo the last commit, keep changes"),
                ("reset --hard <commit>", "Vrátit vše k revizi, změny zmizí", "Return to a commit, changes are lost"),
                ("stash", "Odložit rozdělané změny", "Put changes aside"),
                ("stash pop", "Vrátit odložené změny", "Bring them back"),
                ("remote -v", "Vzdálené repozitáře", "Remotes"),
                ("fetch", "Stáhnout novinky bez sloučení", "Download without merging"),
                ("pull", "Stáhnout a sloučit", "Download and merge"),
                ("push", "Odeslat revize", "Send commits"),
                ("push -u origin <branch>", "Odeslat novou větev", "Send a new branch"),
                ("tag <name>", "Označit verzi", "Mark a version"),
                ("reflog", "Najít ztracené revize", "Find lost commits"),
                ("clean -n", "Co by smazal úklid", "What a clean would delete"),
                ("bisect start", "Najít revizi, která věc rozbila", "Find the commit that broke it"),
            ]
            .into_iter()
            .filter(|(k, c, e)| s == "*" || [k, c, e].iter().any(|t| crate::text_edit::accents(t).to_lowercase().contains(&crate::text_edit::accents(s).to_lowercase())))
            .map(|(k, c, e)| format!("git {k} — {}", tr(en, c, e)))
            .collect::<Vec<_>>()
            .join("\n"),
        ),
        _ => None,
    }
}
