//! Small OS helpers.

use std::path::Path;

/// Start a helper program and reap it when it exits (on Linux/macOS a child
/// that is never waited on stays as a defunct process until the app quits).
pub fn launch(cmd: &mut std::process::Command) {
    if let Ok(mut child) = cmd.spawn() {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

/// File-picker extensions in lower and upper case: Linux pickers match them
/// case-sensitively, so `png` alone hid `PHOTO.PNG` (Windows/macOS ignore case).
pub fn any_case(exts: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = exts.iter().map(|e| e.to_lowercase()).collect();
    out.extend(exts.iter().map(|e| e.to_uppercase()));
    out.dedup();
    out
}

thread_local! {
    /// Kept for the app's lifetime: on Linux the copied text is only served
    /// while a clipboard exists (unless a clipboard manager takes it over), so
    /// a clipboard dropped right after copying could paste as nothing.
    static CLIPBOARD: std::cell::RefCell<Option<arboard::Clipboard>> = const { std::cell::RefCell::new(None) };
}

/// Put text on the system clipboard. False if the clipboard can't be used.
pub fn copy_text(text: &str) -> bool {
    CLIPBOARD.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_none() {
            *c = arboard::Clipboard::new().ok();
        }
        c.as_mut().is_some_and(|c| c.set_text(text.to_string()).is_ok())
    })
}

/// Open a folder or file with the system's default handler.
pub fn open_path(path: &Path) {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    launch(std::process::Command::new(program).arg(path));
}

/// Open a web page in the default browser.
pub fn open_url(url: &str) {
    #[cfg(windows)]
    launch(std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]));
    #[cfg(target_os = "macos")]
    launch(std::process::Command::new("open").arg(url));
    #[cfg(all(unix, not(target_os = "macos")))]
    launch(std::process::Command::new("xdg-open").arg(url));
}
