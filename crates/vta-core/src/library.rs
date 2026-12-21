//! The local theme library: scanning, validity checks, sorting and filtering
//! (v2's `load_themes_from_library`, `find_theme_problem`, `sort_and_display_local_themes`).

use crate::theme::{parse_theme_xml, ThemeData};
use std::path::{Path, PathBuf};

/// The immediate sub-folders of `dir` (v2 counts these as "existing themes" when
/// relocating the library).
pub fn theme_folder_names(dir: &Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = rd
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !crate::txn::is_work_dir(n))
        .collect();
    names.sort();
    names
}

/// Ensure `new_dir` exists and is writable (v2's makedirs + `os.W_OK` check).
/// `Err(message)` matches v2's "Cannot use this folder" text source.
pub fn ensure_writable_dir(new_dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(new_dir).map_err(|e| e.to_string())?;
    // Probe writability by creating and removing a temp file (no std W_OK check).
    let probe = new_dir.join(".vta_write_test");
    match std::fs::File::create(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            Ok(())
        }
        Err(_) => Err("folder is not writable".into()),
    }
}

/// Move every theme sub-folder of `old_dir` into `new_dir`, renaming on collision
/// (`name`, `name1`, `name2`, …), exactly like v2's `change_theme_library_location`.
/// Returns the list of `"name: error"` strings for any that could not be moved.
pub fn move_themes(old_dir: &Path, new_dir: &Path) -> Vec<String> {
    let mut failed = Vec::new();
    for name in theme_folder_names(old_dir) {
        let mut target = new_dir.join(&name);
        let mut counter = 1;
        while target.exists() {
            target = new_dir.join(format!("{name}{counter}"));
            counter += 1;
        }
        if let Err(e) = std::fs::rename(old_dir.join(&name), &target) {
            // rename fails across volumes; fall back to a recursive copy + remove.
            // The copy goes into a working folder and is renamed into place only
            // once complete, and the original is removed only after that, so a
            // move cut off part-way leaves no half theme (see txn).
            let moved = crate::txn::new_dir(new_dir).and_then(|work| {
                let r = copy_dir_all(&old_dir.join(&name), &work).and_then(|_| std::fs::rename(&work, &target));
                if r.is_err() {
                    crate::txn::discard(&work);
                }
                r
            });
            match moved.and_then(|_| crate::txn::delete(&old_dir.join(&name))) {
                Ok(()) => {}
                Err(_) => failed.push(format!("{name}: {e}")),
            }
        }
    }
    failed
}

fn copy_dir_all(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let to = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_all(&entry.path(), &to)?;
        } else {
            std::fs::copy(entry.path(), &to)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod relocate_tests {
    use super::*;

    #[test]
    fn move_themes_renames_on_collision() {
        let base = std::env::temp_dir().join(format!("vta_reloc_{}", std::process::id()));
        let (old, new) = (base.join("old"), base.join("new"));
        let _ = std::fs::remove_dir_all(&base);
        for t in ["ThemeA", "ThemeB"] {
            std::fs::create_dir_all(old.join(t)).unwrap();
            std::fs::write(old.join(t).join("theme.xml"), b"<x/>").unwrap();
        }
        // A name collision already present in the destination.
        std::fs::create_dir_all(new.join("ThemeA")).unwrap();
        assert!(ensure_writable_dir(&new).is_ok());
        assert_eq!(theme_folder_names(&old), ["ThemeA", "ThemeB"]);
        let failed = move_themes(&old, &new);
        assert!(failed.is_empty(), "{failed:?}");
        assert!(new.join("ThemeA").is_dir()); // pre-existing one untouched
        assert!(new.join("ThemeA1").join("theme.xml").is_file()); // moved, renamed
        assert!(new.join("ThemeB").join("theme.xml").is_file());
        assert!(!old.join("ThemeA").exists() && !old.join("ThemeB").exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}

/// One theme folder in the library.
#[derive(Debug, Clone)]
pub struct LibraryTheme {
    pub path: PathBuf,
    pub folder_name: String,
    pub data: ThemeData,
    /// Total size of the theme folder in bytes.
    pub size_bytes: u64,
}

impl LibraryTheme {
    pub fn title(&self) -> &str {
        self.data.title.as_deref().unwrap_or(&self.folder_name)
    }
    pub fn author(&self) -> &str {
        self.data.author.as_deref().unwrap_or("Unknown")
    }
    pub fn version(&self) -> &str {
        self.data.version.as_deref().unwrap_or("00.00")
    }
    /// Absolute path of an asset, if the theme lists it.
    pub fn asset_path(&self, id: &str) -> Option<PathBuf> {
        self.data.assets.get(id).filter(|p| !p.is_empty()).map(|p| self.path.join(p))
    }
    pub fn has_bgm(&self) -> bool {
        self.asset_path("bgm.at9").is_some_and(|p| p.is_file())
    }
    /// Number of home pages (br1..br10 present).
    pub fn page_count(&self) -> usize {
        (1..=10).filter(|i| self.data.assets.contains_key(&format!("br{i}.png"))).count()
    }
    /// Number of custom system icons.
    pub fn icon_count(&self) -> usize {
        crate::theme::ICONS.iter().filter(|(_, id)| self.data.assets.contains_key(*id)).count()
    }
}

/// Why a theme folder was left out of the library (v2 showed these as error dialogs).
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeProblem {
    pub folder: PathBuf,
    pub title: String,
    pub message: String,
}

/// System clutter that isn't part of a theme: macOS Finder's `.DS_Store`, the
/// `._*` resource-fork files macOS leaves on FAT/exFAT drives and in zips (and
/// their `__MACOSX` folder), Windows' `Thumbs.db`/`desktop.ini`. Kept out of the
/// library, uploads to the Vita and submissions.
pub fn is_junk(name: &str) -> bool {
    name == ".DS_Store" || name.starts_with("._") || name == "__MACOSX" || name.eq_ignore_ascii_case("Thumbs.db") || name.eq_ignore_ascii_case("desktop.ini")
}

/// The entry in `dir` whose name matches `name` ignoring case, if the exact name
/// isn't there.
fn find_ignoring_case(dir: &Path, name: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name)))
}

/// Make file names match what the theme expects, ignoring case: `Theme.xml` →
/// `theme.xml`, and an asset theme.xml names `BGM.at9` stored as `bgm.at9` gets
/// that name. Windows, macOS and the Vita's own drive ignore case, so such themes
/// work there; on Linux (case-sensitive) they'd be rejected. Returns true if
/// anything was renamed.
pub fn fix_name_case(dir: &Path) -> bool {
    let mut changed = false;
    let mut rename = |from: PathBuf, to: PathBuf| {
        // (via a temporary name: a case-only rename isn't reliable everywhere)
        let tmp = to.with_extension("vta-case-tmp");
        if std::fs::rename(&from, &tmp).is_ok() {
            if std::fs::rename(&tmp, &to).is_ok() {
                changed = true;
            } else {
                let _ = std::fs::rename(&tmp, &from);
            }
        }
    };
    let xml = dir.join("theme.xml");
    if !xml.is_file() {
        if let Some(found) = find_ignoring_case(dir, "theme.xml").filter(|p| p.is_file()) {
            rename(found, xml.clone());
        }
    }
    if !xml.is_file() {
        return changed;
    }
    // Every file theme.xml points to (all `…FilePath` tags, page thumbnails too).
    for name in crate::theme::referenced_files(&xml) {
        // (plain file names in the theme folder)
        if name.contains(['/', '\\']) || dir.join(&name).exists() {
            continue;
        }
        if let Some(found) = find_ignoring_case(dir, &name).filter(|p| p.is_file()) {
            rename(found, dir.join(&name));
        }
    }
    changed
}

/// v2 `find_theme_problem`: required metadata/assets present and every listed asset exists.
pub fn find_theme_problem(theme_path: &Path, data: &ThemeData) -> Option<ThemeProblem> {
    let name = theme_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let problem = |title: &str, message: String| {
        Some(ThemeProblem { folder: theme_path.to_path_buf(), title: title.into(), message })
    };
    const REQUIRED: [&str; 5] =
        ["preview_thumbnail.png", "preview_livearea.png", "preview_lockscreen.png", "br1.png", "lockpaper.png"];
    let required: Vec<Option<&String>> = REQUIRED.iter().map(|id| data.assets.get(*id)).collect();
    if required.iter().any(Option::is_none)
        || data.title.is_none()
        || data.version.is_none()
        || data.author.is_none()
    {
        return problem("Theme XML Error", format!("The xml file in {name} is invalid."));
    }
    let missing: Vec<&str> = required
        .iter()
        .flatten()
        .filter(|f| !theme_path.join(f.as_str()).exists())
        .map(|f| f.as_str())
        .collect();
    if !missing.is_empty() {
        return problem(
            "Theme Required Assets Error",
            format!("Assets in theme xml for {name} are missing:\n{}", missing.join("\n ")),
        );
    }
    let missing: Vec<&str> = data
        .assets
        .values()
        .filter(|f| !theme_path.join(f.as_str()).exists())
        .map(String::as_str)
        .collect();
    if !missing.is_empty() {
        return problem(
            "Theme Assets Error",
            format!("Assets in theme xml for {name} are missing:\n{}", missing.join("\n ")),
        );
    }
    None
}

fn dir_size(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else { return 0 };
    entries
        .flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => dir_size(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

/// Scan the library folder. Folders without a `theme.xml` are ignored; invalid
/// themes are left out and reported.
pub fn scan(library: &Path) -> (Vec<LibraryTheme>, Vec<ThemeProblem>) {
    let mut themes = Vec::new();
    let mut problems = Vec::new();
    let Ok(entries) = std::fs::read_dir(library) else { return (themes, problems) };
    // (working folders of saves/imports in progress, see `txn`, aren't themes)
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| !crate::txn::is_work_dir(&e.file_name().to_string_lossy()))
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    for path in dirs {
        let xml = path.join("theme.xml");
        if !xml.exists() && !fix_name_case(&path) {
            continue;
        }
        let mut data = parse_theme_xml(&xml);
        let mut problem = find_theme_problem(&path, &data);
        // (names differing only in case are fixed first, see fix_name_case)
        if problem.is_some() && fix_name_case(&path) {
            data = parse_theme_xml(&xml);
            problem = find_theme_problem(&path, &data);
        }
        if let Some(p) = problem {
            problems.push(p);
            continue;
        }
        let folder_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let size_bytes = dir_size(&path);
        themes.push(LibraryTheme { path, folder_name, data, size_bytes });
    }
    (themes, problems)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortMode {
    TitleAsc,
    TitleDesc,
    AuthorAsc,
    AuthorDesc,
    VersionDesc,
    VersionAsc,
}

impl SortMode {
    pub const ALL: [SortMode; 6] = [
        SortMode::TitleAsc,
        SortMode::TitleDesc,
        SortMode::AuthorAsc,
        SortMode::AuthorDesc,
        SortMode::VersionDesc,
        SortMode::VersionAsc,
    ];
    /// The v2 combo-box labels.
    pub fn label(self) -> &'static str {
        match self {
            SortMode::TitleAsc => "Alphabetical (A-Z)",
            SortMode::TitleDesc => "Alphabetical (Z-A)",
            SortMode::AuthorAsc => "Author (A-Z)",
            SortMode::AuthorDesc => "Author (Z-A)",
            SortMode::VersionDesc => "Version (High-Low)",
            SortMode::VersionAsc => "Version (Low-High)",
        }
    }
}

/// v2 `version_sort_key`: integer parts, or `[0, 0]` if any part isn't a number.
fn version_key(v: &str) -> Vec<i64> {
    let parts: Result<Vec<i64>, _> = v.split('.').map(|p| p.trim().parse::<i64>()).collect();
    parts.unwrap_or_else(|_| vec![0, 0])
}

/// Stable sort, like Python's `list.sort` (reverse=True keeps equal items in order).
pub fn sort(themes: &mut [LibraryTheme], mode: SortMode) {
    // (each key is worked out once per theme, not once per comparison)
    use std::cmp::Reverse;
    let lower = |s: &str| s.to_lowercase();
    match mode {
        SortMode::TitleAsc => themes.sort_by_cached_key(|t| lower(t.title())),
        SortMode::TitleDesc => themes.sort_by_cached_key(|t| Reverse(lower(t.title()))),
        SortMode::AuthorAsc => themes.sort_by_cached_key(|t| lower(t.author())),
        SortMode::AuthorDesc => themes.sort_by_cached_key(|t| Reverse(lower(t.author()))),
        SortMode::VersionDesc => themes.sort_by_cached_key(|t| Reverse(version_key(t.version()))),
        SortMode::VersionAsc => themes.sort_by_cached_key(|t| version_key(t.version())),
    }
}

/// v2 `filter_local_themes`: case-insensitive substring search on the title
/// (`by_author` false) or the author.
pub fn matches(theme: &LibraryTheme, search: &str, by_author: bool) -> bool {
    let s = search.to_lowercase();
    let target = if by_author { theme.author() } else { theme.title() };
    target.to_lowercase().contains(&s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_keys() {
        assert!(version_key("01.10") > version_key("01.02"));
        assert_eq!(version_key("x.1"), vec![0, 0]);
    }

    /// A theme whose file names differ from theme.xml only in case (works on
    /// Windows/macOS/the Vita): after the fix every file theme.xml points to,
    /// page thumbnails included, is found by its exact name on any OS.
    #[test]
    fn name_case_follows_theme_xml() {
        let d = std::env::temp_dir().join(format!("vta-case-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join("Theme.xml"),
            "<theme><HomeProperty><m_bgmFilePath>BGM.at9</m_bgmFilePath><m_bgParam><BackgroundParam>\
             <m_imageFilePath>br1.png</m_imageFilePath><m_thumbnailFilePath>tbr1.png</m_thumbnailFilePath>\
             </BackgroundParam></m_bgParam></HomeProperty></theme>",
        )
        .unwrap();
        for f in ["bgm.at9", "BR1.PNG", "TBR1.png", "extra.TXT"] {
            std::fs::write(d.join(f), f).unwrap();
        }
        fix_name_case(&d);
        assert!(d.join("theme.xml").is_file());
        let mut refs = crate::theme::referenced_files(&d.join("theme.xml"));
        refs.sort();
        assert_eq!(refs, ["BGM.at9", "br1.png", "tbr1.png"]);
        for f in &refs {
            assert!(d.join(f).is_file(), "{f}");
        }
        // Contents moved with their names; files theme.xml doesn't name are untouched.
        assert_eq!(std::fs::read_to_string(d.join("tbr1.png")).unwrap(), "TBR1.png");
        assert!(d.join("extra.TXT").is_file());
        std::fs::remove_dir_all(&d).ok();
    }
}
