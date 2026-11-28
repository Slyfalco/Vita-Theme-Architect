//! Crash-safe changes to theme folders in the library.
//!
//! Nothing writes into a live theme folder directly. New content is made in a
//! working folder beside it (same drive, so the final step is a rename):
//!
//! - `.vta-new-…`: a theme being imported, downloaded or created; renamed to its
//!   library name (`theme`, `theme1`, …) only once complete.
//! - `.vta-stage-<name>`: the next version of the existing theme `<name>` being
//!   saved (a copy of it with the changes written in). Incomplete.
//! - `.vta-ready-<name>`: the same once complete, waiting to replace `<name>`.
//! - `.vta-backup-<name>`: the old `<name>`, kept while the new one moves in.
//! - `.vta-deleting-…`: a theme being deleted.
//!
//! If the app is killed part-way (Task Manager, a crash, power loss), the next
//! start resolves whatever was left ([`recover`]): unfinished new themes and
//! stages are discarded (the library theme is as it was before), a ready save is
//! finished, a backup whose theme went missing is restored, and a half-deleted
//! theme is deleted.

use std::path::{Path, PathBuf};

const PREFIX: &str = ".vta-";
const NEW: &str = ".vta-new-";
const STAGE: &str = ".vta-stage-";
const READY: &str = ".vta-ready-";
const BACKUP: &str = ".vta-backup-";
const DELETING: &str = ".vta-deleting-";

/// True for the working folders above (the library list skips them).
pub fn is_work_dir(name: &str) -> bool {
    name.starts_with(PREFIX)
}

fn unique(base: &Path, prefix: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    (0..)
        .map(|n| base.join(format!("{prefix}{}-{stamp}-{n}", std::process::id())))
        .find(|p| !p.exists())
        .expect("an unused folder name exists")
}

fn folder_name(dir: &Path) -> String {
    dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// A fresh working folder in `library` for a new theme (not yet in the list).
pub fn new_dir(library: &Path) -> std::io::Result<PathBuf> {
    let dir = unique(library, NEW);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Move a finished new theme (from [`new_dir`]) to its library name. Returns
/// where it went.
pub fn commit_new(library: &Path, dir: &Path) -> Result<PathBuf, String> {
    for _ in 0..50 {
        let target = crate::import::unique_theme_path(library);
        match std::fs::rename(dir, &target) {
            Ok(()) => return Ok(target),
            // (another import took that name in the meantime: try the next)
            Err(_) if target.exists() => continue,
            Err(e) => return Err(format!("Could not move the theme into the library: {e}")),
        }
    }
    Err("Could not find a free folder name in the library.".into())
}

/// Throw away a working folder (a failed or cancelled task).
pub fn discard(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
}

/// Start saving a new version of `target` (an existing theme folder, or a new
/// one): returns the stage folder to write it into, holding a copy of the
/// current theme so files the save doesn't touch are kept.
pub fn begin_replace(target: &Path) -> Result<PathBuf, String> {
    let (parent, name) = (target.parent().unwrap_or(Path::new(".")), folder_name(target));
    let stage = parent.join(format!("{STAGE}{name}"));
    let _ = std::fs::remove_dir_all(&stage);
    if target.is_dir() {
        crate::import::copy_dir(target, &stage).map_err(|e| {
            discard(&stage);
            format!("Could not prepare the save: {e}")
        })?;
    } else {
        std::fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    }
    Ok(stage)
}

/// Finish a save started with [`begin_replace`]: the complete stage replaces
/// `target`. Safe at every step: until the stage is marked ready the old theme
/// is untouched; after that a restart finishes the swap.
pub fn commit_replace(target: &Path, stage: &Path) -> Result<(), String> {
    let (parent, name) = (target.parent().unwrap_or(Path::new(".")), folder_name(target));
    let ready = parent.join(format!("{READY}{name}"));
    let _ = std::fs::remove_dir_all(&ready);
    std::fs::rename(stage, &ready).map_err(|e| format!("Could not finish the save: {e}"))?;
    swap_in(target, &ready)
}

/// Put a complete `ready` folder in place of `target`.
fn swap_in(target: &Path, ready: &Path) -> Result<(), String> {
    let (parent, name) = (target.parent().unwrap_or(Path::new(".")), folder_name(target));
    if !target.exists() {
        return std::fs::rename(ready, target).map_err(|e| format!("Could not finish the save: {e}"));
    }
    let backup = parent.join(format!("{BACKUP}{name}"));
    let _ = std::fs::remove_dir_all(&backup);
    match std::fs::rename(target, &backup) {
        Ok(()) => {
            if let Err(e) = std::fs::rename(ready, target) {
                // Put the old theme back; the ready copy stays for the next start.
                let _ = std::fs::rename(&backup, target);
                return Err(format!("Could not finish the save: {e}"));
            }
            let _ = std::fs::remove_dir_all(&backup);
            Ok(())
        }
        Err(_) => {
            // The folder can't be moved (a file in it is open elsewhere): copy
            // the new version over it instead. The ready copy is removed only
            // once that's done, so an interruption is finished on the next start.
            crate::import::copy_dir(ready, target).map_err(|e| format!("Could not write the theme: {e}"))?;
            let _ = std::fs::remove_dir_all(ready);
            Ok(())
        }
    }
}

/// Delete a library theme: moved aside first (one step), so an interruption
/// never leaves a half-deleted theme in the list.
pub fn delete(dir: &Path) -> std::io::Result<()> {
    let parent = dir.parent().unwrap_or(Path::new("."));
    let aside = unique(parent, DELETING);
    match std::fs::rename(dir, &aside) {
        Ok(()) => std::fs::remove_dir_all(&aside),
        Err(_) => std::fs::remove_dir_all(dir),
    }
}

fn title_in(dir: &Path) -> Option<String> {
    let xml = dir.join("theme.xml");
    xml.is_file().then(|| crate::theme::parse_theme_xml(&xml).title).flatten().filter(|t| !t.is_empty())
}

fn named(title: Option<String>, fallback: &str) -> String {
    title.map(|t| format!("'{t}'")).unwrap_or_else(|| format!("the theme in folder '{fallback}'"))
}

/// Resolve tasks a previous run left unfinished in `library`. Returns a line per
/// thing it did, for telling the user.
pub fn recover(library: &Path) -> Vec<String> {
    let mut notes = Vec::new();
    let Ok(entries) = std::fs::read_dir(library) else { return notes };
    let mut names: Vec<String> =
        entries.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| is_work_dir(n)).collect();
    names.sort();
    // Completed saves first: they decide what the backups are for.
    for n in names.iter().filter(|n| n.starts_with(READY)) {
        let target = library.join(&n[READY.len()..]);
        let ready = library.join(n);
        let title = named(title_in(&ready), &n[READY.len()..]);
        match swap_in(&target, &ready) {
            Ok(()) => notes.push(format!("Finished saving {title}: the save was complete when the app closed.")),
            Err(e) => notes.push(format!("Could not finish saving {title} ({e}); it will be tried again next time.")),
        }
    }
    for n in names.iter().filter(|n| n.starts_with(BACKUP)) {
        let backup = library.join(n);
        if !backup.exists() {
            continue;
        }
        let target = library.join(&n[BACKUP.len()..]);
        if target.join("theme.xml").is_file() {
            let _ = std::fs::remove_dir_all(&backup);
        } else {
            let title = named(title_in(&backup), &n[BACKUP.len()..]);
            let _ = std::fs::remove_dir_all(&target);
            match std::fs::rename(&backup, &target) {
                Ok(()) => notes.push(format!("Restored {title} to how it was before the interrupted save.")),
                Err(e) => notes.push(format!("Could not restore {title} ({e}); its previous version is kept in '{n}'.")),
            }
        }
    }
    for n in &names {
        let dir = library.join(n);
        if !dir.exists() {
            continue;
        }
        if let Some(name) = n.strip_prefix(STAGE) {
            let title = named(title_in(&library.join(name)).or_else(|| title_in(&dir)), name);
            discard(&dir);
            notes.push(if library.join(name).exists() {
                format!("A save of {title} didn't finish; the theme is unchanged (as it was before that save).")
            } else {
                format!("Saving the new theme {title} didn't finish, so it wasn't added.")
            });
        } else if n.starts_with(NEW) {
            let title = title_in(&dir);
            discard(&dir);
            notes.push(match title {
                Some(t) => format!("Adding '{t}' (an import, download or new theme) didn't finish, so it wasn't added."),
                None => "An unfinished import or download was discarded.".into(),
            });
        } else if n.starts_with(DELETING) {
            // (the user already chose to delete it)
            discard(&dir);
        }
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vta-txn-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn theme(dir: &Path, title: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("theme.xml"), format!("<theme><InfomationProperty><m_title><m_default>{title}</m_default></m_title></InfomationProperty></theme>")).unwrap();
    }

    #[test]
    fn save_replaces_and_keeps_untouched_files() {
        let l = lib("save");
        let t = l.join("theme");
        theme(&t, "Old");
        std::fs::write(t.join("extra.txt"), "keep").unwrap();
        let stage = begin_replace(&t).unwrap();
        std::fs::write(stage.join("br1.png"), "new").unwrap();
        commit_replace(&t, &stage).unwrap();
        assert!(t.join("extra.txt").exists() && t.join("br1.png").exists());
        assert_eq!(std::fs::read_dir(&l).unwrap().count(), 1);
        std::fs::remove_dir_all(&l).ok();
    }

    #[test]
    fn recovery_resolves_each_case() {
        let l = lib("recover");
        // Interrupted while writing: the stage goes, the theme stays as it was.
        theme(&l.join("theme"), "A");
        theme(&l.join(".vta-stage-theme"), "A");
        // Killed mid-swap: the old theme moved aside, the new one ready.
        theme(&l.join(".vta-backup-theme1"), "B old");
        theme(&l.join(".vta-ready-theme1"), "B new");
        // Killed right after moving aside, before the ready copy existed: restore.
        theme(&l.join(".vta-backup-theme2"), "C");
        // Unfinished import and delete.
        theme(&l.join(".vta-new-1-2-0"), "D");
        theme(&l.join(".vta-deleting-1-2-0"), "E");
        let notes = recover(&l);
        assert_eq!(notes.len(), 4, "{notes:?}");
        let mut left: Vec<String> = std::fs::read_dir(&l).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["theme", "theme1", "theme2"]);
        assert_eq!(title_in(&l.join("theme1")).as_deref(), Some("B new"));
        assert_eq!(title_in(&l.join("theme2")).as_deref(), Some("C"));
        std::fs::remove_dir_all(&l).ok();
    }
}
