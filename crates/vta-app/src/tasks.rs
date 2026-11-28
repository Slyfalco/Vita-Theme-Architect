//! Tasks that must not be cut off (saving, importing or downloading a theme,
//! sending to / importing from the PS Vita): while one runs, closing the window
//! asks first (Alt+F4 or Task Manager still force it). If the app was killed
//! part-way anyway, the next start resolves what was left: the library's
//! working folders (`vta_core::txn::recover`) and an unfinished Vita send.

use crate::dialogs::{self, Kind};
use crate::{AppWindow, Dialog, DialogIcon};
use slint::ComponentHandle;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use vta_core::vita::SendRecord;

static RUNNING: Mutex<Vec<(u64, String)>> = Mutex::new(Vec::new());
static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A running task; it ends when this is dropped (also if its thread panics).
pub struct Busy(u64);

/// Mark a task as running (`what` as shown to the user, e.g. "Saving 'X'").
pub fn begin(what: impl Into<String>) -> Busy {
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    RUNNING.lock().unwrap_or_else(|e| e.into_inner()).push((id, what.into()));
    Busy(id)
}

impl Drop for Busy {
    fn drop(&mut self) {
        RUNNING.lock().unwrap_or_else(|e| e.into_inner()).retain(|(id, _)| *id != self.0);
    }
}

fn running() -> Vec<String> {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(_, w)| w.clone()).collect()
}

thread_local! {
    /// The close warning is showing: closing again forces it.
    static WARNED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// What startup recovery did, until it's been shown.
    static NOTES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// True if Alt is held right now (Alt+F4 forces the close, as the user asked).
fn alt_held() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MENU};
        // SAFETY: plain Win32 query with a constant key code.
        unsafe { GetAsyncKeyState(VK_MENU as i32) as u16 & 0x8000 != 0 }
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Closing the window (title bar, taskbar, Alt+F4): quits unless a task is
/// running, in which case it asks. Alt+F4, or closing again while asked,
/// forces it (the next start cleans up). Returns true to quit now.
pub fn may_close(app: &AppWindow) -> bool {
    let tasks = running();
    if tasks.is_empty() || alt_held() || WARNED.with(|w| w.get()) {
        return true;
    }
    let d = app.global::<Dialog>();
    if d.get_open() {
        // (another question is showing: don't replace it; a second close forces)
        WARNED.with(|w| w.set(true));
        crate::show_toast(app, &format!("{} is still running. Close again to quit anyway.", tasks.join(", ")), true);
        return false;
    }
    WARNED.with(|w| w.set(true));
    let list = tasks.join("\n");
    dialogs::ask(
        app,
        DialogIcon::Warning,
        "Still Working",
        &format!(
            "Please wait — this is still in progress:\n\n{list}\n\nClosing now would cut it off. \
             (If you do, it's cleaned up the next time the app starts: your theme is kept as it was before.)"
        ),
        "",
        &[("Close Anyway", Kind::Danger), ("Keep Open", Kind::Primary)],
        |_, i| {
            WARNED.with(|w| w.set(false));
            if i == 0 {
                let _ = slint::quit_event_loop();
            }
        },
    );
    false
}

/// Startup: resolve what a previous run left unfinished in the library (only
/// when no other copy of the app is using it, which could be mid-task). What it
/// did is shown once the window is up ([`report`]).
pub fn recover_library(library: &Path) {
    let notes = recover_locked(library);
    NOTES.with(|n| n.borrow_mut().extend(notes));
}

/// Start of the names of theme downloads in the temp folder.
pub const DOWNLOAD_PREFIX: &str = "vta-dl-";

/// Remove downloads a killed run left in the temp folder (an hour untouched:
/// another running copy's download is written to constantly).
fn clear_old_downloads() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else { return };
    for e in entries.flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() > 3600);
        if old && e.file_name().to_string_lossy().starts_with(DOWNLOAD_PREFIX) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn recover_locked(library: &Path) -> Vec<String> {
    clear_old_downloads();
    static LOCK: std::sync::OnceLock<std::fs::File> = std::sync::OnceLock::new();
    let Ok(file) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(library.join(".vta-instances.lock")) else {
        return Vec::new();
    };
    let notes = if file.try_lock().is_ok() {
        let notes = vta_core::txn::recover(library);
        let _ = file.unlock();
        notes
    } else {
        Vec::new()
    };
    // Held (shared) for as long as this copy runs, so others leave its work alone.
    let _ = file.lock_shared();
    let _ = LOCK.set(file);
    notes
}

/// Where an unfinished Vita send is recorded.
fn send_file(app_support: &Path) -> PathBuf {
    app_support.join("vita_send.json")
}

#[derive(serde::Serialize, serde::Deserialize)]
struct PendingSend {
    ip: String,
    port: u16,
    title: String,
    record: SendRecord,
}

/// Keeps the record of what a Vita send has put on the console (written as it
/// goes; removed when the send ends, however it ends).
pub struct SendLog {
    file: PathBuf,
    ip: String,
    port: u16,
    title: String,
}

impl SendLog {
    pub fn new(app_support: &Path, ip: &str, port: u16, title: &str) -> Self {
        SendLog { file: send_file(app_support), ip: ip.into(), port, title: title.into() }
    }

    pub fn note(&self, record: Option<&SendRecord>) {
        match record {
            Some(r) => {
                let p = PendingSend { ip: self.ip.clone(), port: self.port, title: self.title.clone(), record: r.clone() };
                if let Ok(text) = serde_json::to_string(&p) {
                    let tmp = self.file.with_extension("json.part");
                    if std::fs::write(&tmp, text).is_ok() {
                        let _ = std::fs::rename(&tmp, &self.file);
                    }
                }
            }
            None => {
                let _ = std::fs::remove_file(&self.file);
            }
        }
    }
}

/// After startup: tell the user what was resolved, and offer to clean up a Vita
/// send that was cut off.
pub fn report(app: &AppWindow, app_support: PathBuf) {
    let pending: Option<PendingSend> =
        std::fs::read_to_string(send_file(&app_support)).ok().and_then(|t| serde_json::from_str(&t).ok());
    // (wait for any other startup question to be answered first)
    if app.global::<Dialog>().get_open() {
        let w = app.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(500), move || {
            if let Some(app) = w.upgrade() {
                report(&app, app_support);
            }
        });
        return;
    }
    let notes = NOTES.with(|n| std::mem::take(&mut *n.borrow_mut()));
    let then = move |app: &AppWindow| {
        if let Some(p) = pending {
            offer_send_clean_up(app, app_support, p);
        }
    };
    if notes.is_empty() {
        return then(app);
    }
    dialogs::ask(
        app,
        DialogIcon::Info,
        "Unfinished Tasks Resolved",
        &format!("The app was closed while it was still working. This was sorted out:\n\n• {}", notes.join("\n• ")),
        "",
        &[("OK", Kind::Primary)],
        move |app, _| then(app),
    );
}

fn offer_send_clean_up(app: &AppWindow, app_support: PathBuf, p: PendingSend) {
    let where_ = format!("{}/{}", vta_core::vita::REMOTE_BASE, p.record.folder);
    let n = p.record.files.len();
    dialogs::ask(
        app,
        DialogIcon::Warning,
        "Unfinished Send to PS Vita",
        &format!(
            "Sending '{}' to the PS Vita was cut off, so {where_} on the Vita is incomplete.\n\n\
             Remove what was sent ({n} file(s){})? Nothing else on the Vita is touched. \
             The Vita must be on with VitaShell's FTP running.",
            p.title,
            if p.record.created { ", and the folder it made" } else { "" }
        ),
        "",
        &[("Forget It", Kind::Secondary), ("Remove", Kind::Primary)],
        move |app, i| {
            if i == 0 {
                let _ = std::fs::remove_file(send_file(&app_support));
                return;
            }
            let cancel = dialogs::progress_start(app, "Removing the unfinished send from the PS Vita…", false);
            drop(cancel);
            let weak = app.as_weak();
            std::thread::spawn(move || {
                let _busy = begin("Cleaning up on the PS Vita");
                let result = vta_core::vita::clean_up_send(&p.ip, p.port, &p.record);
                if result.is_ok() {
                    let _ = std::fs::remove_file(send_file(&app_support));
                }
                let _ = weak.upgrade_in_event_loop(move |app| {
                    dialogs::progress_close(&app);
                    match result {
                        Ok(()) => crate::show_toast(&app, "The unfinished send was removed from the PS Vita.", false),
                        Err(e) => dialogs::message(
                            &app,
                            DialogIcon::Error,
                            "PS Vita",
                            &format!("Couldn't reach the PS Vita ({e}). You'll be asked again next time."),
                        ),
                    }
                });
            });
        },
    );
}
