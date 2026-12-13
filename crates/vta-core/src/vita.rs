//! PS Vita transfers over FTP (VitaShell's FTP server): send a theme to
//! `ux0:customtheme/`, list and download themes from it. Port of v2's
//! `send_to_vita` (main_window.py) and `VitaImporterDialog` (vita_importer.py).
//!
//! The functions here are blocking; run them off the UI thread. Questions for the
//! user (overwrite? use another folder?) are handled by the caller between
//! [`probe_destination`] and [`upload_theme`].

use crate::theme::{parse_theme_xml_str, ThemeData};
use std::net::{SocketAddr, ToSocketAddrs};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use suppaftp::types::FileType;
use suppaftp::FtpStream;

pub const REMOTE_BASE: &str = "ux0:customtheme";
pub const DEFAULT_PORT: u16 = 1337;

pub type Result<T> = std::result::Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Connect, log in anonymously (like Python's ftplib) and switch to binary mode.
pub fn connect(ip: &str, port: u16, timeout: Duration) -> Result<FtpStream> {
    let addr: SocketAddr = (ip.trim(), port)
        .to_socket_addrs()
        .map_err(|e| format!("Invalid PS Vita address {ip}:{port}: {e}"))?
        .next()
        .ok_or_else(|| format!("Invalid PS Vita address {ip}:{port}"))?;
    let mut ftp = FtpStream::connect_timeout(addr, timeout).map_err(|e| format!("Could not connect to {ip}:{port}: {e}"))?;
    let _ = ftp.get_ref().set_read_timeout(Some(timeout));
    ftp.login("anonymous", "anonymous@").map_err(|e| format!("FTP login failed: {e}"))?;
    ftp.transfer_type(FileType::Binary).map_err(err)?;
    Ok(ftp)
}

/// Entry names of a directory listing (v2 parsed `LIST` lines the same way:
/// 9 whitespace-separated fields, the last is the name).
fn list_names(ftp: &mut FtpStream) -> Result<Vec<String>> {
    let lines = ftp.list(None).map_err(err)?;
    Ok(lines
        .iter()
        .filter_map(|line| {
            if line.split_whitespace().count() < 9 {
                return None;
            }
            // The name is everything after the 8th field (it may contain spaces).
            let mut rest = line.trim_start();
            for _ in 0..8 {
                rest = rest[rest.find(char::is_whitespace).unwrap_or(rest.len())..].trim_start();
            }
            let name = rest.trim_end().to_string();
            (name != "." && name != ".." && !name.is_empty()).then_some(name)
        })
        .collect())
}

/// Test the connection: connect, open `ux0:customtheme`, count its folders.
pub fn test_connection(ip: &str, port: u16) -> Result<(usize, Duration)> {
    let start = std::time::Instant::now();
    let mut ftp = connect(ip, port, Duration::from_secs(10))?;
    let latency = start.elapsed();
    let count = match ftp.cwd(REMOTE_BASE) {
        Ok(()) => list_names(&mut ftp)?.len(),
        Err(_) => 0,
    };
    let _ = ftp.quit();
    Ok((count, latency))
}

/// What's at a candidate destination folder on the Vita.
#[derive(Debug, Clone, PartialEq)]
pub enum Destination {
    /// The folder doesn't exist: it will be created.
    New { folder: String },
    /// The same theme (same title) is there; `remote_version` compared to local.
    SameTheme { folder: String, remote_version: String, order: std::cmp::Ordering },
    /// The folder exists but its theme.xml couldn't be read.
    Unreadable { folder: String, error: String },
}

impl Destination {
    pub fn folder(&self) -> &str {
        match self {
            Destination::New { folder } | Destination::SameTheme { folder, .. } | Destination::Unreadable { folder, .. } => folder,
        }
    }
}

/// v2 compared versions as floats ("01.10" -> 1.1).
fn version_number(v: &str) -> f64 {
    v.trim().parse::<f64>().unwrap_or(0.0)
}

/// Folder name for slot `n`: `theme`, `theme1`, `theme2`, … (as v2).
pub fn slot_name(n: u32) -> String {
    if n == 0 {
        "theme".into()
    } else {
        format!("theme{n}")
    }
}

/// Find where to send a theme: walk `theme`, `theme1`, … from slot `start` and stop at
/// the first free folder, the first folder holding the same theme (by title), or the
/// first folder whose theme.xml can't be read. Returns the destination and its slot.
pub fn probe_destination(ip: &str, port: u16, local: &ThemeData, start: u32) -> Result<(Destination, u32)> {
    let mut ftp = connect(ip, port, Duration::from_secs(20))?;
    if ftp.cwd(REMOTE_BASE).is_err() {
        ftp.mkdir(REMOTE_BASE).map_err(err)?;
        ftp.cwd(REMOTE_BASE).map_err(err)?;
    }
    let existing = list_names(&mut ftp)?;
    let local_version = local.version.clone().unwrap_or_else(|| "00.00".into());
    let mut slot = start;
    let result = loop {
        let folder = slot_name(slot);
        if !existing.iter().any(|n| n == &folder) {
            break Destination::New { folder };
        }
        let read = ftp
            .cwd(&folder)
            .map_err(err)
            .and_then(|_| ftp.retr_as_buffer("theme.xml").map_err(err));
        let _ = ftp.cwd("..");
        match read {
            Ok(buf) => {
                let text = String::from_utf8_lossy(buf.get_ref()).into_owned();
                let remote = parse_theme_xml_str(&text).unwrap_or_else(crate::theme::invalid_theme);
                if remote.title == local.title {
                    let remote_version = remote.version.unwrap_or_else(|| "00.00".into());
                    let order = version_number(&local_version)
                        .partial_cmp(&version_number(&remote_version))
                        .unwrap_or(std::cmp::Ordering::Equal);
                    break Destination::SameTheme { folder, remote_version, order };
                }
            }
            Err(error) => break Destination::Unreadable { folder, error },
        }
        slot += 1;
    };
    let _ = ftp.quit();
    Ok((result, slot))
}

/// What an upload has put on the Vita so far, reported as it goes so an
/// interrupted send (the app killed) can be cleaned up later with [`clean_up_send`].
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SendRecord {
    /// The folder (in `ux0:customtheme`) being written.
    pub folder: String,
    /// True if this send created that folder (so it may be removed again).
    pub created: bool,
    /// Files sent into it so far.
    pub files: Vec<String>,
}

/// Name of the temporary folder an overwrite is sent into before it replaces
/// the theme in `folder`.
fn upload_folder(folder: &str) -> String {
    format!("{folder}_vta_upload")
}

/// Remove what a send put on the Vita: exactly the files it sent, then the
/// folder only if the send created it. Removing a folder over FTP only works
/// when it's empty, so nothing else is ever deleted.
pub fn remove_sent(ftp: &mut FtpStream, record: &SendRecord) {
    if ftp.cwd(REMOTE_BASE).is_err() || ftp.cwd(&record.folder).is_err() {
        return;
    }
    for name in &record.files {
        let _ = ftp.rm(name);
    }
    let _ = ftp.cwd("..");
    if record.created {
        let _ = ftp.rmdir(&record.folder);
    }
}

/// Clean up after a send the app didn't finish (see [`SendRecord`]).
pub fn clean_up_send(ip: &str, port: u16, record: &SendRecord) -> Result<()> {
    let mut ftp = connect(ip, port, Duration::from_secs(20))?;
    remove_sent(&mut ftp, record);
    let _ = ftp.quit();
    Ok(())
}

/// Upload a theme folder's files into `ux0:customtheme/<folder>`.
///
/// `progress(done, total, file)`; `record` gets what's on the Vita after each
/// step. Cancelling (polled between files, so the file being sent finishes)
/// removes what this send put there and returns `Ok(false)`: the files it sent
/// and the folder if it made it. With `overwrite` the new files go into a
/// temporary folder first and replace the old theme only once all are sent, so
/// a cancelled or failed overwrite leaves the theme that was there as it was.
#[allow(clippy::too_many_arguments)]
pub fn upload_theme(
    ip: &str,
    port: u16,
    local_dir: &Path,
    folder: &str,
    overwrite: bool,
    cancel: &AtomicBool,
    mut progress: impl FnMut(usize, usize, &str),
    mut record: impl FnMut(Option<&SendRecord>),
) -> Result<bool> {
    let mut files: Vec<_> = std::fs::read_dir(local_dir)
        .map_err(err)?
        .flatten()
        .map(|e| e.path())
        // (not .DS_Store, ._* and the like: see library::is_junk)
        .filter(|p| p.is_file() && !p.file_name().is_some_and(|n| crate::library::is_junk(&n.to_string_lossy())))
        .collect();
    files.sort();
    let mut ftp = connect(ip, port, Duration::from_secs(20))?;
    if ftp.cwd(REMOTE_BASE).is_err() {
        ftp.mkdir(REMOTE_BASE).map_err(err)?;
        ftp.cwd(REMOTE_BASE).map_err(err)?;
    }
    let existing = list_names(&mut ftp)?;
    let replacing = overwrite && existing.iter().any(|n| n == folder);
    let target = if replacing { upload_folder(folder) } else { folder.to_string() };
    let mut sent = SendRecord { folder: target.clone(), created: false, files: Vec::new() };
    if ftp.cwd(&target).is_err() {
        ftp.mkdir(&target).map_err(err)?;
        sent.created = true;
        record(Some(&sent));
        ftp.cwd(&target).map_err(err)?;
    }
    let total = files.len();
    let outcome: Result<bool> = (|| {
        for (i, path) in files.iter().enumerate() {
            if cancel.load(Ordering::SeqCst) {
                return Ok(false);
            }
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            progress(i, total, &name);
            let mut f = std::fs::File::open(path).map_err(err)?;
            // (recorded before sending: a send cut off mid-file is cleaned up too)
            if !sent.files.contains(&name) {
                sent.files.push(name.clone());
                record(Some(&sent));
            }
            ftp.put_file(&name, &mut f).map_err(|e| format!("Uploading {name} failed: {e}"))?;
        }
        Ok(true)
    })();
    match outcome {
        Ok(true) => {}
        Ok(false) | Err(_) => {
            progress(total, total, "Removing the files sent…");
            remove_sent(&mut ftp, &sent);
            record(None);
            let _ = ftp.quit();
            return outcome;
        }
    }
    if replacing {
        progress(total, total, "Replacing the old theme…");
        if let Err(e) = replace_folder(&mut ftp, folder, &sent) {
            remove_sent(&mut ftp, &sent);
            record(None);
            let _ = ftp.quit();
            return Err(e);
        }
    }
    record(None);
    progress(total, total, "");
    let _ = ftp.quit();
    Ok(true)
}

/// Swap the fully sent upload folder in for the theme in `folder` (then delete
/// the old theme's files, which the user chose to overwrite). If the Vita can't
/// rename folders, the files are written over the old ones instead.
fn replace_folder(ftp: &mut FtpStream, folder: &str, sent: &SendRecord) -> Result<()> {
    ftp.cwd(REMOTE_BASE).map_err(err)?;
    let old = format!("{folder}_vta_old");
    if ftp.rename(folder, old.as_str()).is_ok() {
        if ftp.rename(sent.folder.as_str(), folder).is_ok() {
            if ftp.cwd(&old).is_ok() {
                for name in list_names(ftp).unwrap_or_default() {
                    let _ = ftp.rm(&name);
                }
                let _ = ftp.cwd("..");
            }
            let _ = ftp.rmdir(&old);
            return Ok(());
        }
        // (put the old theme back and fall through to copying)
        ftp.rename(old.as_str(), folder).map_err(err)?;
    }
    // Copy each sent file across on the Vita (download from the upload folder,
    // write into the theme folder), then remove the upload folder.
    for name in &sent.files {
        ftp.cwd(REMOTE_BASE).map_err(err)?;
        ftp.cwd(&sent.folder).map_err(err)?;
        let data = ftp.retr_as_buffer(name).map_err(|e| format!("{name}: {e}"))?.into_inner();
        ftp.cwd("..").map_err(err)?;
        ftp.cwd(folder).map_err(err)?;
        ftp.put_file(name, &mut std::io::Cursor::new(data)).map_err(|e| format!("Writing {name} failed: {e}"))?;
    }
    // Old files the new version doesn't have (as v2's overwrite cleared them).
    ftp.cwd(REMOTE_BASE).map_err(err)?;
    ftp.cwd(folder).map_err(err)?;
    for name in list_names(ftp).unwrap_or_default() {
        if !sent.files.contains(&name) {
            let _ = ftp.rm(&name);
        }
    }
    let _ = ftp.cwd("..");
    remove_sent(ftp, sent);
    Ok(())
}

/// Theme folder names in `ux0:customtheme`.
pub fn list_remote_themes(ip: &str, port: u16) -> Result<Vec<String>> {
    let mut ftp = connect(ip, port, Duration::from_secs(10))?;
    ftp.cwd(REMOTE_BASE).map_err(|e| format!("Could not open {REMOTE_BASE} on the PS Vita: {e}"))?;
    let mut names = list_names(&mut ftp)?;
    names.sort();
    let _ = ftp.quit();
    Ok(names)
}

/// Download remote theme folders into new library folders: each into a working
/// folder in `library`, added to the library only once all its files arrived
/// (a theme cut off by an error or Cancel is thrown away, never left half there).
/// `progress(done, total, label)`. Returns the folders imported and per-theme
/// errors; stops early if cancelled.
pub fn download_themes(
    ip: &str,
    port: u16,
    names: &[String],
    library: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(usize, usize, &str),
) -> Result<(Vec<std::path::PathBuf>, Vec<String>)> {
    let mut ftp = connect(ip, port, Duration::from_secs(10))?;
    ftp.cwd(REMOTE_BASE).map_err(err)?;
    // Count files first for an accurate progress bar.
    let mut plan: Vec<(String, Vec<String>)> = Vec::new();
    for name in names {
        if ftp.cwd(name).is_ok() {
            plan.push((name.clone(), list_names(&mut ftp).unwrap_or_default()));
            let _ = ftp.cwd("..");
        } else {
            plan.push((name.clone(), Vec::new()));
        }
    }
    let total: usize = plan.iter().map(|(_, f)| f.len()).sum();
    let (mut done, mut imported, mut errors) = (0usize, Vec::new(), Vec::new());
    for (name, files) in plan {
        if cancel.load(Ordering::SeqCst) {
            break;
        }
        let local = match crate::txn::new_dir(library) {
            Ok(d) => d,
            Err(e) => {
                errors.push(format!("{name}: {e}"));
                continue;
            }
        };
        let mut cancelled = false;
        let result: Result<()> = (|| {
            ftp.cwd(&name).map_err(err)?;
            for file in &files {
                if cancel.load(Ordering::SeqCst) {
                    cancelled = true;
                    break;
                }
                progress(done, total, &format!("Importing '{name}'…"));
                let buf = ftp.retr_as_buffer(file).map_err(|e| format!("{file}: {e}"))?;
                std::fs::write(local.join(file), buf.into_inner()).map_err(err)?;
                done += 1;
            }
            ftp.cwd("..").map_err(err)?;
            Ok(())
        })();
        match result {
            Ok(()) if cancelled => {
                crate::txn::discard(&local);
                break;
            }
            Ok(()) => match {
                // (names to the case theme.xml uses, see library::fix_name_case)
                crate::library::fix_name_case(&local);
                crate::txn::commit_new(library, &local)
            } {
                Ok(dir) => imported.push(dir),
                Err(e) => {
                    crate::txn::discard(&local);
                    errors.push(format!("{name}: {e}"));
                }
            },
            Err(e) => {
                crate::txn::discard(&local);
                errors.push(format!("{name}: {e}"));
                let _ = ftp.cwd(REMOTE_BASE);
            }
        }
    }
    progress(total, total, "");
    let _ = ftp.quit();
    Ok((imported, errors))
}

// ------------------------------------------------------------------ the vtatheme plugin

/// Where the plugin goes and the taiHEN sections that load it: `main` is the home screen,
/// NPXS10015/NPXS10016 the Settings app.
pub const PLUGIN_PATH: &str = "ur0:tai/vtatheme.suprx";
pub const PLUGIN_SECTIONS: [&str; 3] = ["main", "NPXS10015", "NPXS10016"];
const TAI_DIR: &str = "ur0:tai";
const CONFIG: &str = "config.txt";
/// The copy of config.txt kept from before the app first changed it.
pub const CONFIG_BACKUP: &str = "config_before_vtatheme.txt";

/// The plugin's state on a Vita.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PluginState {
    /// `ur0:tai/vtatheme.suprx` is there.
    pub file: bool,
    /// It's the same as the one the app has.
    pub same: bool,
    /// config.txt loads it in every section it needs.
    pub loaded: bool,
}

/// The sections of `config` that are missing `plugin` (by trimmed line, comments ignored).
fn sections_missing(config: &[u8], plugin: &str) -> Vec<&'static str> {
    let text = String::from_utf8_lossy(config);
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    PLUGIN_SECTIONS
        .iter()
        .copied()
        .filter(|sec| {
            let header = format!("*{sec}");
            let Some(start) = lines.iter().position(|l| *l == header) else { return true };
            !lines[start + 1..].iter().take_while(|l| !l.starts_with('*')).any(|l| l.eq_ignore_ascii_case(plugin))
        })
        .collect()
}

/// `config` with `plugin` added to each section in `sections`, changing nothing else: the line
/// goes straight after the section's last plugin line, the file's own line endings are kept, and
/// a section that isn't there is added at the end.
pub fn add_plugin_lines(config: &[u8], plugin: &str, sections: &[&str]) -> Vec<u8> {
    let nl: &[u8] = if config.windows(2).any(|w| w == b"\r\n") { b"\r\n" } else { b"\n" };
    let ends_nl = config.is_empty() || config.ends_with(nl);
    let mut lines: Vec<Vec<u8>> = config.split(|b| *b == b'\n').map(|l| l.strip_suffix(b"\r").unwrap_or(l).to_vec()).collect();
    if config.ends_with(b"\n") || config.is_empty() {
        lines.pop();
    }
    let trim = |l: &[u8]| String::from_utf8_lossy(l).trim().to_string();
    for sec in sections {
        let header = format!("*{sec}");
        let start = lines.iter().position(|l| trim(l) == header);
        let Some(start) = start else {
            lines.push(header.into_bytes());
            lines.push(plugin.as_bytes().to_vec());
            continue;
        };
        let end = (start + 1..lines.len()).find(|&i| trim(&lines[i]).starts_with('*')).unwrap_or(lines.len());
        if lines[start + 1..end].iter().any(|l| trim(l).eq_ignore_ascii_case(plugin)) {
            continue;
        }
        let last = (start + 1..end).rev().find(|&i| !trim(&lines[i]).is_empty() && !trim(&lines[i]).starts_with('#')).unwrap_or(start);
        lines.insert(last + 1, plugin.as_bytes().to_vec());
    }
    let mut out = lines.join(nl);
    if ends_nl {
        out.extend_from_slice(nl);
    }
    out
}

/// `config` without any `plugin` line (to uninstall).
pub fn remove_plugin_lines(config: &[u8], plugin: &str) -> Vec<u8> {
    let nl: &[u8] = if config.windows(2).any(|w| w == b"\r\n") { b"\r\n" } else { b"\n" };
    let ends_nl = config.ends_with(b"\n");
    let mut lines: Vec<&[u8]> = config.split(|b| *b == b'\n').map(|l| l.strip_suffix(b"\r").unwrap_or(l)).collect();
    if ends_nl {
        lines.pop();
    }
    lines.retain(|l| !String::from_utf8_lossy(l).trim().eq_ignore_ascii_case(plugin));
    let mut out = lines.join(nl);
    if ends_nl {
        out.extend_from_slice(nl);
    }
    out
}

fn read_file(ftp: &mut FtpStream, name: &str) -> Option<Vec<u8>> {
    ftp.retr_as_buffer(name).ok().map(|b| b.into_inner())
}

/// Writes `data` and reads it back; an error if the Vita didn't keep it exactly.
fn write_checked(ftp: &mut FtpStream, name: &str, data: &[u8]) -> Result<()> {
    ftp.put_file(name, &mut std::io::Cursor::new(data)).map_err(|e| format!("Writing {name} failed: {e}"))?;
    match read_file(ftp, name) {
        Some(back) if back == data => Ok(()),
        _ => Err(format!("{name} didn't arrive intact on the PS Vita")),
    }
}

/// The plugin's state on the Vita, compared with `plugin` (the app's copy).
pub fn plugin_state(ip: &str, port: u16, plugin: &[u8]) -> Result<PluginState> {
    let mut ftp = connect(ip, port, Duration::from_secs(10))?;
    ftp.cwd(TAI_DIR).map_err(|_| "ur0:tai wasn't found: is HENkaku / taiHEN set up on this PS Vita?".to_string())?;
    let file = read_file(&mut ftp, "vtatheme.suprx");
    let config = read_file(&mut ftp, CONFIG).unwrap_or_default();
    let _ = ftp.quit();
    Ok(PluginState {
        file: file.is_some(),
        same: file.as_deref() == Some(plugin),
        loaded: sections_missing(&config, PLUGIN_PATH).is_empty(),
    })
}

/// Puts the plugin on the Vita and makes taiHEN load it. config.txt is copied to
/// [`CONFIG_BACKUP`] first (once: an older backup is the user's original and is kept), and
/// everything written is read back. True when config.txt changed (the Vita needs a reboot).
pub fn install_plugin(ip: &str, port: u16, plugin: &[u8]) -> Result<bool> {
    let mut ftp = connect(ip, port, Duration::from_secs(20))?;
    let out: Result<bool> = (|| {
        ftp.cwd(TAI_DIR).map_err(|_| "ur0:tai wasn't found: is HENkaku / taiHEN set up on this PS Vita?".to_string())?;
        let config = read_file(&mut ftp, CONFIG).ok_or("ur0:tai/config.txt wasn't found: is taiHEN set up on this PS Vita?")?;
        if read_file(&mut ftp, "vtatheme.suprx").as_deref() != Some(plugin) {
            write_checked(&mut ftp, "vtatheme.suprx", plugin)?;
        }
        let missing = sections_missing(&config, PLUGIN_PATH);
        if missing.is_empty() {
            return Ok(false);
        }
        if read_file(&mut ftp, CONFIG_BACKUP).is_none() {
            write_checked(&mut ftp, CONFIG_BACKUP, &config)?;
        }
        write_checked(&mut ftp, CONFIG, &add_plugin_lines(&config, PLUGIN_PATH, &missing))?;
        Ok(true)
    })();
    let _ = ftp.quit();
    out
}

/// Stops taiHEN loading the plugin (the file stays). True when config.txt changed.
pub fn uninstall_plugin(ip: &str, port: u16) -> Result<bool> {
    let mut ftp = connect(ip, port, Duration::from_secs(20))?;
    let out: Result<bool> = (|| {
        ftp.cwd(TAI_DIR).map_err(err)?;
        let config = read_file(&mut ftp, CONFIG).ok_or("ur0:tai/config.txt wasn't found")?;
        let new = remove_plugin_lines(&config, PLUGIN_PATH);
        if new == config {
            return Ok(false);
        }
        write_checked(&mut ftp, CONFIG, &new)?;
        Ok(true)
    })();
    let _ = ftp.quit();
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn list_line_names() {
        let line = "drwxrwxrwx   1 0        0          0 Jan 01 00:00 My Theme 2";
        let mut rest = line.trim_start();
        for _ in 0..8 {
            rest = rest[rest.find(char::is_whitespace).unwrap_or(rest.len())..].trim_start();
        }
        assert_eq!(rest.trim_end(), "My Theme 2");
        assert_eq!(super::slot_name(0), "theme");
        assert_eq!(super::slot_name(3), "theme3");
    }

    const HENKAKU: &str = "*KERNEL\r\n# henkaku.skprx is hard-coded\r\n*main\r\n# main is SceShell\r\nur0:tai/henkaku.suprx\r\n\r\n*NPXS10015\r\nur0:tai/henkaku.suprx\r\n*NPXS10016\r\nur0:tai/henkaku.suprx\r\n";

    #[test]
    fn plugin_lines() {
        use super::*;
        let cfg = HENKAKU.as_bytes();
        assert_eq!(sections_missing(cfg, PLUGIN_PATH), PLUGIN_SECTIONS.to_vec());
        let added = add_plugin_lines(cfg, PLUGIN_PATH, &PLUGIN_SECTIONS);
        let text = String::from_utf8(added.clone()).unwrap();
        assert!(text.contains("ur0:tai/henkaku.suprx\r\nur0:tai/vtatheme.suprx\r\n\r\n*NPXS10015"));
        assert!(text.ends_with("ur0:tai/henkaku.suprx\r\nur0:tai/vtatheme.suprx\r\n"));
        assert!(sections_missing(&added, PLUGIN_PATH).is_empty());
        // (again: nothing changes)
        assert_eq!(add_plugin_lines(&added, PLUGIN_PATH, &PLUGIN_SECTIONS), added);
        assert_eq!(remove_plugin_lines(&added, PLUGIN_PATH), cfg);
        // a missing section is added at the end
        let small = add_plugin_lines(b"*main\nux0:a.suprx\n", PLUGIN_PATH, &["main", "NPXS10015"]);
        assert_eq!(small, b"*main\nux0:a.suprx\nur0:tai/vtatheme.suprx\n*NPXS10015\nur0:tai/vtatheme.suprx\n");
    }
}
