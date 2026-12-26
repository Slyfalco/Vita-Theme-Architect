// A GUI app on Windows in every build: no console window. Debug builds attach to
// the terminal they were started from (if any) so log output still shows.
#![windows_subsystem = "windows"]

slint::include_modules!();

mod app_theme;
mod previews;
mod audio;
mod bgm_view;
mod community_view;
mod crashlog;
mod creator_view;
mod icongen_view;
mod ai_storage_view;
mod library_location;
mod dialogs;
mod library_actions;
mod library_view;
mod platform;
mod settings_view;
mod submit_view;
mod tasks;
mod updater_view;
mod wave;
mod music;
mod home3d;
mod sim_art;
mod fx_render;
mod guide;
mod studio_settings;
mod studio_view;

use library_view::{LibraryState, SharedLibrary};
use slint::winit_030::winit::window::ResizeDirection;
use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, Timer, TimerMode};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use vta_core::paths::{self, DataDirs};
use vta_core::settings::Settings;
use vta_core::CURRENT_VERSION;

/// The splash stays up at least this long (as in v2).
const SPLASH_MIN: Duration = Duration::from_secs(2);

pub fn edition_name() -> &'static str {
    if cfg!(feature = "icon-ai") {
        "AI Edition"
    } else {
        "Standard"
    }
}

thread_local! {
    /// The resolved data folders, for controllers that need them outside the App struct.
    pub(crate) static DATA_DIRS: RefCell<Option<DataDirs>> = const { RefCell::new(None) };
}

struct App {
    window: AppWindow,
    dirs: DataDirs,
    settings: Rc<RefCell<Settings>>,
    library: SharedLibrary,
    themes: Vec<app_theme::AppTheme>,
}

pub(crate) fn show_toast(app: &AppWindow, text: &str, error: bool) {
    let shell = app.global::<Shell>();
    shell.set_toast(text.into());
    shell.set_toast_error(error);
    let weak = app.as_weak();
    let text = text.to_string();
    Timer::single_shot(Duration::from_secs(5), move || {
        if let Some(app) = weak.upgrade() {
            if app.global::<Shell>().get_toast() == text.as_str() {
                app.global::<Shell>().set_toast("".into());
            }
        }
    });
}

fn wire_shell(app: &App, ctx: Rc<settings_view::SettingsCtx>) {
    let shell = app.window.global::<Shell>();
    // A blurred private value (the Vita's address) is drawn from this masked
    // copy: every letter/digit the same character, so no part of it is on screen.
    let mask = |s: &str| s.chars().map(|c| if c.is_alphanumeric() { '8' } else { c }).collect::<String>();
    app.window.global::<TextUtil>().on_mask(move |s| mask(&s).into());
    app.window.global::<TextUtil>().on_glyphs(move |s| {
        let chars: Vec<slint::SharedString> = mask(&s).chars().map(|c| c.to_string().into()).collect();
        slint::ModelRc::new(slint::VecModel::from(chars))
    });
    shell.set_version(format!("v{CURRENT_VERSION}").into());
    shell.set_native_frame(cfg!(target_os = "macos"));

    let w = app.window.as_weak();
    shell.on_start_drag(move || {
        if let Some(app) = w.upgrade() {
            app.window().with_winit_window(|win| {
                let _ = win.drag_window();
            });
        }
    });
    let w = app.window.as_weak();
    shell.on_start_resize(move |edge| {
        let dir = match edge.as_str() {
            "n" => ResizeDirection::North,
            "s" => ResizeDirection::South,
            "e" => ResizeDirection::East,
            "w" => ResizeDirection::West,
            "ne" => ResizeDirection::NorthEast,
            "nw" => ResizeDirection::NorthWest,
            "se" => ResizeDirection::SouthEast,
            _ => ResizeDirection::SouthWest,
        };
        if let Some(app) = w.upgrade() {
            app.window().with_winit_window(|win| {
                let _ = win.drag_resize_window(dir);
            });
        }
    });
    let w = app.window.as_weak();
    shell.on_minimize(move || {
        if let Some(app) = w.upgrade() {
            app.window().set_minimized(true);
        }
    });
    let w = app.window.as_weak();
    shell.on_toggle_maximize(move || {
        if let Some(app) = w.upgrade() {
            let max = !app.window().is_maximized();
            app.window().set_maximized(max);
            app.global::<Shell>().set_maximized(max);
        }
    });
    // While a theme is being saved, imported, downloaded or sent, closing asks
    // first (tasks::may_close; Alt+F4 forces it).
    let w = app.window.as_weak();
    shell.on_close(move || {
        if w.upgrade().is_some_and(|app| tasks::may_close(&app)) {
            let _ = slint::quit_event_loop();
        }
    });
    // Closing the window any other way (Alt+F4, the taskbar) must end the app
    // too: by default Slint only hides the window and keeps running, so the
    // simulator's music played on with no window.
    let w = app.window.as_weak();
    app.window.window().on_close_requested(move || {
        if w.upgrade().is_some_and(|app| !tasks::may_close(&app)) {
            return slint::CloseRequestResponse::KeepWindowShown;
        }
        let _ = slint::quit_event_loop();
        slint::CloseRequestResponse::HideWindow
    });
    let w = app.window.as_weak();
    let ctx2 = ctx.clone();
    shell.on_navigate(move |page| {
        let Some(app) = w.upgrade() else { return };
        let current = app.global::<Shell>().get_page();
        if page == current {
            return;
        }
        let ctx = ctx2.clone();
        let go = move |app: &AppWindow| {
            if page == Page::Settings {
                settings_view::load(app, &ctx);
            }
            if page == Page::Community {
                let s = ctx.settings.borrow();
                let extras = ctx.dirs.load_path(&s.str_or("extras_library_path", ""), &ctx.dirs.default_extras_path());
                drop(s);
                community_view::opened(app, extras);
            }
            if page == Page::Creator && !creator_view::is_dirty() && app.global::<Creator>().get_title().is_empty() {
                // Nothing loaded yet: start a new theme.
                creator_view::new_theme(app, &ctx.settings);
                return;
            }
            app.global::<Shell>().set_page(page);
        };
        // Switching pages keeps the creator's work; only New Theme / Edit Theme
        // (which replace it) ask about unsaved changes.
        go(&app);
    });
    let w = app.window.as_weak();
    shell.on_new_theme(move || {
        if let Some(app) = w.upgrade() {
            let settings = ctx.settings.clone();
            creator_view::leave(&app, move |app| creator_view::new_theme(app, &settings));
        }
    });
    let w = app.window.as_weak();
    shell.on_about(move || {
        if let Some(app) = w.upgrade() {
            // v2 AboutDialog: name + version, description, author, GitHub link, shortcuts.
            let text = format!(
                "A tool to create, manage, and download themes for the PS Vita.\n\nCreated by: SlyFalco\n\n\
                 Keyboard Shortcuts (Manager)\n\
                 Ctrl+N    New Theme\n\
                 Ctrl+I    Import Theme (.zip)\n\
                 Ctrl+O    Import Theme (Folder)\n\
                 Ctrl+V    Import from PS Vita\n\
                 Ctrl+D    Download Themes\n\
                 Ctrl+E    Edit Selected Theme\n\
                 Ctrl+P    Play Selected BGM\n\
                 Ctrl+X    Extract Selected BGM\n\
                 Ctrl+S    Send Selected to Vita\n\
                 Delete    Delete Selected Theme"
            );
            dialogs::ask(
                &app,
                DialogIcon::Info,
                &format!("VitaTheme Architect v{CURRENT_VERSION} ({})", edition_name()),
                &text,
                "",
                &[("GitHub Project", dialogs::Kind::Secondary), ("OK", dialogs::Kind::Primary)],
                |_, i| {
                    if i == 0 {
                        platform::open_url("https://github.com/Slyfalco/Vita-Theme-Architect");
                    }
                },
            );
        }
    });
}

/// Values from settings.json shown in the shell.
pub(crate) fn apply_settings(window: &AppWindow, settings: &Rc<RefCell<Settings>>, library: &SharedLibrary) {
    let s = settings.borrow();
    let shell = window.global::<Shell>();
    let ip = s.str_or("vita_ip", "");
    let port = match s.values.get("vita_port") {
        Some(serde_json::Value::Number(n)) => n.to_string(),
        Some(serde_json::Value::String(p)) if !p.is_empty() => p.clone(),
        _ => "1337".into(),
    };
    shell.set_vita_address(if ip.is_empty() { "".into() } else { format!("{ip}:{port}").into() });
    // (on by default: the address is shown blurred unless the user turns it off)
    shell.set_hide_vita_address(s.flag("hide_vita_address", true));
    let library = library.borrow().root.clone();
    shell.set_library_path(library.to_string_lossy().as_ref().into());
}

/// The theme library folder from settings (v2 `load_paths_from_settings`), creating
/// it and recording defaults in settings.json the same way.
fn library_paths(dirs: &DataDirs, settings: &mut Settings) -> std::path::PathBuf {
    let themes = dirs.load_path(&settings.str_or("theme_library_path", ""), &dirs.default_themes_path());
    let extras = dirs.load_path(&settings.str_or("extras_library_path", ""), &dirs.default_extras_path());
    if !settings.contains("theme_library_path") || !settings.contains("extras_library_path") {
        settings.set("theme_library_path", dirs.store_path(&themes.to_string_lossy()));
        settings.set("extras_library_path", dirs.store_path(&extras.to_string_lossy()));
        let _ = settings.save();
    }
    let _ = std::fs::create_dir_all(&themes);
    let _ = std::fs::create_dir_all(&extras);
    themes
}

/// v2 `play_done_sound`: chime, and flash the taskbar/dock icon when the app
/// isn't in front, after a long task (saving a theme, generating icons).
pub(crate) fn notify_done(app: &AppWindow) {
    audio::play_done_sound();
    app.window().with_winit_window(|w| {
        if !w.has_focus() {
            w.request_user_attention(Some(slint::winit_030::winit::window::UserAttentionType::Informational));
        }
    });
}

/// True for builds made by the packaging tool (it sets VTA_PACKAGED=1 at compile
/// time and embeds the integrity manifest). Plain `cargo` builds are development
/// builds, like v2's runs from source.
const PACKAGED: bool = option_env!("VTA_PACKAGED").is_some();

/// v2 `main`: the install-integrity check (packaged Windows/Linux builds; fails
/// closed) and, on macOS, the "running from Downloads" note.
fn startup_checks() {
    if !PACKAGED {
        return;
    }
    if !cfg!(target_os = "macos") {
        let problems = std::env::current_exe().map(|exe| vta_core::integrity::check(&exe)).unwrap_or_default();
        if !problems.is_empty() {
            let mut list = problems.iter().take(8).cloned().collect::<Vec<_>>().join("\n");
            if problems.len() > 8 {
                list.push_str("\n…");
            }
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("Installation Problem")
                .set_description(format!("VitaTheme Architect's files look corrupted or modified:\n\n{list}\n\nPlease reinstall or re-download the app."))
                .set_buttons(rfd::MessageButtons::Ok)
                .show();
            std::process::exit(1);
        }
    }
    cleanup_v2_leftovers();
    if !cfg!(target_os = "macos") {
        return;
    }
    if let (Ok(exe), Some(home)) = (std::env::current_exe(), std::env::var_os("HOME")) {
        // (an app opened from Downloads without moving it usually runs
        // translocated, from a temporary copy, so that path is checked too)
        if exe.starts_with(std::path::Path::new(&home).join("Downloads")) || vta_core::paths::is_translocated(&exe) {
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Warning)
                .set_title("Move to Applications")
                .set_description(
                    "VitaTheme Architect is running from your Downloads folder.\n\n\
                     macOS will ask for Downloads access on every launch because the app's resources are stored there.\n\n\
                     Move VitaThemeArchitect.app to your Applications folder to avoid this prompt.",
                )
                .show();
        }
    }
}

/// After an in-place update from v2, remove the v2 runtime left in the install
/// folder (never anything v3 ships, nor data). On macOS there is no overlay, so
/// nothing is treated as shipped beyond the patterns' own exclusions.
fn cleanup_v2_leftovers() {
    let Ok(exe) = std::env::current_exe() else { return };
    let (Some(dir), Some(name)) = (exe.parent(), exe.file_name()) else { return };
    let manifest = vta_core::integrity::read_manifest(&exe).unwrap_or_default();
    let shipped = vta_core::legacy::shipped_top_level(manifest.keys());
    vta_core::legacy::cleanup(dir, &name.to_string_lossy(), &shipped);
}

/// Centre a window on the monitor it opened on (falls back to the primary one).
/// Returns false while the native window doesn't exist yet.
pub(crate) fn center_on_screen(window: &slint::Window) -> bool {
    let target = window.with_winit_window(|win| {
        let monitor = win.current_monitor().or_else(|| win.primary_monitor())?;
        let (pos, size) = (monitor.position(), monitor.size());
        let outer = win.outer_size();
        let x = pos.x + (size.width as i32 - outer.width as i32) / 2;
        let y = pos.y + (size.height as i32 - outer.height as i32) / 2;
        Some((x, y))
    });
    match target {
        Some(Some((x, y))) => {
            window.set_position(slint::PhysicalPosition::new(x, y));
            true
        }
        // Window exists but no monitor info: nothing to centre on.
        Some(None) => true,
        None => false,
    }
}

/// The size the pages are laid out for (logical px). A smaller window (a 4K screen at 300% is
/// 1280x720, the smallest window 1200x620) draws the whole interface smaller to get this much
/// room, so every page fits the same way; never below `MIN_ZOOM`, so text stays readable.
const DESIGN_W: f32 = 1440.0;
const DESIGN_H: f32 = 820.0;
const MIN_ZOOM: f32 = 0.75;

/// Keeps the interface's scale fitted to the window: checked a few times a second (a resize, or
/// the window moved to another screen), changed only when the fit changes.
fn fit_to_window(window: &AppWindow) {
    let w = window.as_weak();
    let timer = Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(250), move || {
        let Some(app) = w.upgrade() else { return };
        let win = app.window();
        // the screen's own scale (Windows' display scaling), not the one set here
        let Some(screen) = win.with_winit_window(|ww| ww.scale_factor() as f32) else { return };
        let size = win.size();
        if size.width == 0 || size.height == 0 || win.is_minimized() {
            return;
        }
        let (lw, lh) = (size.width as f32 / screen, size.height as f32 / screen);
        let zoom = (lw / DESIGN_W).min(lh / DESIGN_H).clamp(MIN_ZOOM, 1.0);
        let want = screen * zoom;
        if (win.scale_factor() - want).abs() > 0.005 {
            win.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: want });
        }
        // the layout's size at that scale: the same window, more room in it (Slint keeps the
        // old logical size after a scale change unless told)
        let fit = slint::LogicalSize::new(size.width as f32 / want, size.height as f32 / want);
        let now = size.to_logical(win.scale_factor());
        let laid = app.get_layout_w();
        if (laid - fit.width).abs() > 0.5 || (now.width - fit.width).abs() > 0.5 {
            win.dispatch_event(slint::platform::WindowEvent::Resized { size: fit });
        }
    });
    // (runs for as long as the app does)
    std::mem::forget(timer);
}

/// Debug builds only: put the UI in a given state for screenshots
/// (`VTA_DEV_PAGE=library|creator|community|settings`, `VTA_DEV_SELECT=<index>`,
/// `VTA_DEV_STAGE=0|1|2`).
#[cfg(debug_assertions)]
fn dev_preselect(app: &App) {
    // (VTA_DEV_FPS: also log any slow draw of the window)
    if let Some(path) = std::env::var_os("VTA_DEV_FPS") {
        let t = std::cell::Cell::new(None::<std::time::Instant>);
        let _ = app.window.window().set_rendering_notifier(move |state, _| {
            use slint::RenderingState::*;
            match state {
                BeforeRendering => t.set(Some(std::time::Instant::now())),
                AfterRendering => {
                    if let Some(t0) = t.take() {
                        let ms = t0.elapsed().as_secs_f32() * 1000.0;
                        if ms > 20.0 {
                            use std::io::Write;
                            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                                let _ = writeln!(f, "slow draw {ms:.0} ms");
                            }
                        }
                    }
                }
                _ => {}
            }
        });
    }
    if let Ok(page) = std::env::var("VTA_DEV_PAGE") {
        let page = match page.as_str() {
            "creator" => Page::Creator,
            "community" => Page::Community,
            "settings" => Page::Settings,
            _ => Page::Library,
        };
        app.window.global::<Shell>().invoke_navigate(page);
    }
    // (VTA_DEV_CSELECT=<index>: that community theme selected once the list has loaded, 6 s in)
    if let Some(i) = std::env::var("VTA_DEV_CSELECT").ok().and_then(|v| v.parse::<i32>().ok()) {
        let w = app.window.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_secs(6), move || {
            if let Some(app) = w.upgrade() {
                app.global::<Community>().invoke_select(i);
            }
        });
    }
    // (VTA_DEV_CLOSE=<seconds>: the title bar's close button is pressed then, the same call)
    if let Some(secs) = std::env::var("VTA_DEV_CLOSE").ok().and_then(|v| v.parse::<u64>().ok()) {
        let w = app.window.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_secs(secs), move || {
            if let Some(app) = w.upgrade() {
                eprintln!("dev: close pressed");
                app.global::<Shell>().invoke_close();
            }
        });
    }
    // (VTA_DEV_DIRTY=1: the creator holds unsaved work, to try the close warning)
    if std::env::var("VTA_DEV_DIRTY").is_ok() {
        app.window.global::<Creator>().invoke_edited();
    }
    if let Some(t) = std::env::var("VTA_DEV_TAB").ok().and_then(|v| v.parse().ok()) {
        app.window.global::<SettingsState>().set_tab(t);
    }
    if let Some(i) = std::env::var("VTA_DEV_SELECT").ok().and_then(|v| v.parse().ok()) {
        library_view::select(&app.window, &app.library, i);
    }
    if let Some(i) = std::env::var("VTA_DEV_SUBMIT").ok().and_then(|v| v.parse().ok()) {
        app.window.global::<Library>().invoke_submit(i);
    }
    if let Some(i) = std::env::var("VTA_DEV_EDIT").ok().and_then(|v| v.parse().ok()) {
        app.window.global::<Library>().invoke_edit(i);
    }
    if let Some(t) = std::env::var("VTA_DEV_CTAB").ok().and_then(|v| v.parse().ok()) {
        app.window.global::<Creator>().set_tab(t);
    }
    // (VTA_DEV_STUDIO=<page>: the Home Screen Studio on that page, after VTA_DEV_EDIT)
    // (VTA_DEV_GUIDE=<topic>: the Guide page on that topic)
    if let Some(t) = std::env::var("VTA_DEV_GUIDE").ok().and_then(|v| v.parse::<i32>().ok()) {
        app.window.global::<Guide>().invoke_show(t);
        app.window.global::<Shell>().set_page(Page::Guide);
    }
    if let Some(p) = std::env::var("VTA_DEV_STUDIO").ok().and_then(|v| v.parse::<i32>().ok()) {
        app.window.global::<Studio>().invoke_open();
        app.window.global::<Studio>().invoke_select_page(p.max(1) - 1);
        // (VTA_DEV_STUDIO_ADD="<kind>[:<option>]": the Add picker on that kind, or that option added,
        // e.g. "render:ps3", "custom:stock:12", "particles"; "open" for the first step)
        if let Ok(w) = std::env::var("VTA_DEV_STUDIO_ADD") {
            let st = app.window.global::<Studio>();
            st.invoke_open_add();
            if let Some((kind, opt)) = w.split_once(':') {
                st.invoke_pick_kind(kind.into());
                st.invoke_add_option(opt.into());
            } else if w != "open" {
                st.invoke_pick_kind(w.into());
            }
        }
        // (VTA_DEV_STUDIO_HIDE=<layer rows>: hide those preview layers, e.g. "0,3")
        if let Ok(rows) = std::env::var("VTA_DEV_STUDIO_HIDE") {
            for r in rows.split(',').filter_map(|r| r.trim().parse::<i32>().ok()) {
                app.window.global::<Studio>().invoke_toggle_layer(r);
            }
        }
        // (VTA_DEV_STUDIO_DO="layer=2;l.style=4;wave.add=1;...": select a layer row / set a field;
        // VTA_DEV_STUDIO_LATER: more steps 3 s later, once the Studio has drawn)
        if let Ok(steps) = std::env::var("VTA_DEV_STUDIO_DO") {
            dev_studio_steps(&app.window, &steps);
        }
        if let Ok(steps) = std::env::var("VTA_DEV_STUDIO_LATER") {
            let w = app.window.as_weak();
            Timer::single_shot(Duration::from_secs(3), move || {
                if let Some(app) = w.upgrade() {
                    dev_studio_steps(&app, &steps);
                }
            });
        }
        // (VTA_DEV_DEMO=<file>: a timed walk-through, one "<seconds> <command>" per line, see
        // dev_demo_line)
        if let Some(lines) = std::env::var_os("VTA_DEV_DEMO").and_then(|f| std::fs::read_to_string(f).ok()) {
            let mut todo: Vec<(f32, String)> = lines
                .lines()
                .filter_map(|l| l.trim().split_once(' ').and_then(|(t, c)| Some((t.parse().ok()?, c.trim().to_string()))))
                .collect();
            todo.reverse();
            let start = std::time::Instant::now();
            let w = app.window.as_weak();
            let t = Box::leak(Box::new(Timer::default()));
            t.start(slint::TimerMode::Repeated, Duration::from_millis(50), move || {
                let Some(app) = w.upgrade() else { return };
                while todo.last().is_some_and(|(at, _)| start.elapsed().as_secs_f32() >= *at) {
                    let (_, cmd) = todo.pop().unwrap();
                    dev_demo_line(&app, &cmd);
                }
            });
        }
    }
    // (VTA_DEV_SIM_CYCLE=ms: the Creator's simulator goes to the next page every ms; with
    // VTA_DEV_FPS, every gap over 34 ms between 16 ms ticks is logged)
    if let Some(ms) = std::env::var("VTA_DEV_SIM_CYCLE").ok().and_then(|v| v.parse::<u64>().ok()) {
        let w = app.window.as_weak();
        let t = Box::leak(Box::new(Timer::default()));
        t.start(slint::TimerMode::Repeated, Duration::from_millis(ms), move || {
            if let Some(app) = w.upgrade() {
                let c = app.global::<Creator>();
                let n = slint::Model::row_count(&c.get_sim_pages()).max(1) as i32;
                c.set_sim_page((c.get_sim_page() + 1) % n);
            }
        });
        if let Some(path) = std::env::var_os("VTA_DEV_FPS") {
            let last = std::cell::Cell::new(std::time::Instant::now());
            let g = Box::leak(Box::new(Timer::default()));
            g.start(slint::TimerMode::Repeated, Duration::from_millis(16), move || {
                let now = std::time::Instant::now();
                let gap = (now - last.replace(now)).as_secs_f32() * 1000.0;
                if gap > 34.0 {
                    use std::io::Write;
                    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                        let _ = writeln!(f, "gap {gap:.0} ms");
                    }
                }
            });
        }
    }
    // (VTA_DEV_STUDIO_CYCLE=ms: the Studio picks the next page every ms, to time page switches)
    if let Some(ms) = std::env::var("VTA_DEV_STUDIO_CYCLE").ok().and_then(|v| v.parse::<u64>().ok()) {
        let w = app.window.as_weak();
        let t = Box::leak(Box::new(Timer::default()));
        t.start(slint::TimerMode::Repeated, Duration::from_millis(ms), move || {
            if let Some(app) = w.upgrade() {
                let st = app.global::<Studio>();
                thread_local!(static AT: std::cell::Cell<i32> = const { std::cell::Cell::new(0) });
                let next = AT.with(|c| {
                    c.set((c.get() + 1) % 10);
                    c.get()
                });
                st.invoke_select_page(next);
            }
        });
    }
    if std::env::var("VTA_DEV_ICONGEN").is_ok() {
        app.window.global::<Creator>().invoke_open_icon_generator();
    }
    if let Some(p) = std::env::var("VTA_DEV_SIMPAGE").ok().and_then(|v| v.parse().ok()) {
        app.window.global::<Creator>().set_sim_page(p);
    }
    // (VTA_DEV_STOCKLOOK: the simulator shows the theme without the plugin)
    if std::env::var("VTA_DEV_STOCKLOOK").is_ok() {
        app.window.global::<Creator>().set_sim_plugin_look(false);
    }
    if std::env::var("VTA_DEV_SIMLOCK").is_ok() {
        app.window.global::<Creator>().set_sim_locked(true);
    }
    // (VTA_DEV_UNLOCK: start on the home screen; VTA_DEV_NOTIFY=n: n unread
    // notifications, to see the count over the notice image)
    if std::env::var("VTA_DEV_UNLOCK").is_ok() {
        app.window.global::<Creator>().set_sim_locked(false);
    }
    if let Some(n) = std::env::var("VTA_DEV_NOTIFY").ok().and_then(|v| v.parse().ok()) {
        app.window.global::<Creator>().set_sim_notifications(n);
    }
    if std::env::var("VTA_DEV_BGM").is_ok() {
        // Select a theme, then play its BGM once decoded (smoke-tests streaming).
        let w = app.window.as_weak();
        Timer::single_shot(Duration::from_secs(3), move || {
            if let Some(app) = w.upgrade() {
                app.global::<Library>().invoke_bgm_toggle_play();
            }
        });
    }
    if let Some(i) = std::env::var("VTA_DEV_CSELECT").ok().and_then(|v| v.parse::<i32>().ok()) {
        // Community data loads asynchronously; select after it has arrived.
        let w = app.window.as_weak();
        Timer::single_shot(Duration::from_secs(10), move || {
            if let Some(app) = w.upgrade() {
                app.global::<Community>().invoke_select(i);
            }
        });
    }
    if let Some(t) = std::env::var("VTA_DEV_STAGE").ok().and_then(|v| v.parse().ok()) {
        app.window.global::<Library>().set_stage_tab(t);
    }
}

#[cfg(not(debug_assertions))]
fn dev_preselect(_: &App) {}

fn main() -> Result<(), slint::PlatformError> {
    crashlog::install();
    startup_checks();
    // (MP4 clips: Cisco's H.264 decoder lives here once downloaded)
    vta_core::video_import::set_codec_dir(vta_core::paths::base_support_dir().join("codecs"));
    #[cfg(all(windows, debug_assertions))]
    // SAFETY: plain Win32 call with a constant argument; failure just means no console.
    unsafe {
        windows_sys::Win32::System::Console::AttachConsole(windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS);
    }
    let splash = Splash::new()?;
    splash.set_version(format!("v{CURRENT_VERSION}").into());
    splash.set_edition(edition_name().into());
    splash.show()?;
    // The native window only exists once the event loop runs, so centre it then.
    // Poll until the native window exists, centre it, then fade the (still
    // transparent) splash in, so it never visibly jumps.
    let sw = splash.as_weak();
    let reveal = Rc::new(Timer::default());
    let reveal2 = reveal.clone();
    let tries = std::cell::Cell::new(0);
    reveal.start(TimerMode::Repeated, Duration::from_millis(10), move || {
        let Some(s) = sw.upgrade() else { return };
        tries.set(tries.get() + 1);
        if center_on_screen(s.window()) || tries.get() > 50 {
            s.set_revealed(true);
            reveal2.stop();
        }
    });
    let started = Instant::now();

    // Startup work runs step by step on timers so the splash keeps animating.
    type Step = Box<dyn FnOnce(&mut Option<App>) -> Option<String>>;
    let steps: Vec<(&str, Step)> = vec![
        ("Locating data folders…", Box::new(|_| None)),
        (
            "Loading settings…",
            Box::new(|slot| {
                let dirs = paths::resolve(CURRENT_VERSION);
                vta_core::migrations::run(&dirs.app_support, CURRENT_VERSION);
                let mut settings = Settings::load(&dirs.settings_file());
                let root = library_paths(&dirs, &mut settings);
                let window = AppWindow::new().ok()?;
                let theme_id = settings.str_or("app_theme", app_theme::DEFAULT_ID);
                let themes = app_theme::available(&dirs.app_support.join("app_themes"));
                let theme = themes.iter().find(|t| t.id == theme_id).or(themes.first()).cloned();
                if let Some(t) = theme {
                    app_theme::apply(&window, &t);
                }
                let library = Rc::new(RefCell::new(LibraryState { root, ..Default::default() }));
                *slot = Some(App { window, dirs, settings: Rc::new(RefCell::new(settings)), library, themes });
                None
            }),
        ),
        (
            "Scanning theme library…",
            Box::new(|slot| {
                let app = slot.as_ref()?;
                let ctx = Rc::new(settings_view::SettingsCtx {
                    dirs: app.dirs.clone(),
                    settings: app.settings.clone(),
                    library: app.library.clone(),
                    themes: app.themes.clone(),
                });
                wire_shell(app, ctx.clone());
                settings_view::wire(&app.window, ctx);
                apply_settings(&app.window, &app.settings, &app.library);
                if app.dirs.is_portable() {
                    updater_view::PORTABLE_DATA.with(|p| *p.borrow_mut() = Some(app.dirs.app_support.clone()));
                }
                library_view::wire(&app.window, &app.library);
                bgm_view::wire(&app.window, &app.library);
                dialogs::wire(&app.window);
                library_actions::wire(&app.window, &app.library, &app.settings);
                creator_view::wire(&app.window, &app.library, &app.settings);
                community_view::wire(&app.window, &app.settings);
                submit_view::wire(&app.window, &app.library, &app.settings);
                DATA_DIRS.with(|d| *d.borrow_mut() = Some(app.dirs.clone()));
                icongen_view::wire(&app.window);
                studio_view::wire(&app.window);
                guide::init(&app.window);
                ai_storage_view::wire(&app.window, &app.dirs);
                // Saves/imports a previous run didn't finish, before listing.
                tasks::recover_library(&app.library.borrow().root.clone());
                library_view::rescan(&app.window, &app.library);
                let problems = app.library.borrow().problems.len();
                (problems > 0).then(|| format!("{problems} theme folder(s) skipped (invalid theme.xml or missing files)"))
            }),
        ),
        ("Ready", Box::new(|_| None)),
    ];

    let app_slot: Rc<RefCell<Option<App>>> = Rc::new(RefCell::new(None));
    let steps = Rc::new(RefCell::new(steps.into_iter()));
    let notices: Rc<RefCell<Vec<String>>> = Rc::default();
    let timer = Rc::new(Timer::default());
    let total = 4.0;
    let done = Rc::new(RefCell::new(0.0f32));
    let splash_weak = splash.as_weak();
    let (slot, t2) = (app_slot.clone(), timer.clone());
    timer.start(TimerMode::Repeated, Duration::from_millis(180), move || {
        let splash = splash_weak.unwrap();
        let next = steps.borrow_mut().next();
        match next {
            Some((label, step)) => {
                splash.set_status(label.into());
                if let Some(note) = step(&mut slot.borrow_mut()) {
                    notices.borrow_mut().push(note);
                }
                *done.borrow_mut() += 1.0;
                splash.set_progress(*done.borrow() / total);
            }
            None => {
                if started.elapsed() < SPLASH_MIN {
                    return;
                }
                t2.stop();
                let slot = slot.borrow();
                let Some(app) = slot.as_ref() else {
                    splash.set_status("Could not start the main window.".into());
                    return;
                };
                let _ = app.window.show();
                // On screens smaller than the preferred size, open maximised.
                let small = app
                    .window
                    .window()
                    .with_winit_window(|win| {
                        win.current_monitor().map(|m| {
                            let size = m.size().to_logical::<f64>(m.scale_factor());
                            size.width < 1700.0 || size.height < 1050.0
                        })
                    })
                    .flatten()
                    .unwrap_or(false);
                let dev_size = cfg!(debug_assertions) && std::env::var("VTA_DEV_SIZE").is_ok();
                if dev_size {
                    if let Some((w, h)) = std::env::var("VTA_DEV_SIZE").ok().and_then(|v| {
                        let (w, h) = v.split_once('x')?;
                        Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?))
                    }) {
                        app.window.window().set_size(slint::LogicalSize::new(w, h));
                        app.window.window().set_position(slint::PhysicalPosition::new(0, 0));
                    }
                } else if small {
                    app.window.window().set_maximized(true);
                    app.window.global::<Shell>().set_maximized(true);
                } else {
                    center_on_screen(app.window.window());
                }
                let _ = splash.hide();
                fit_to_window(&app.window);
                for n in notices.borrow().iter() {
                    show_toast(&app.window, n, true);
                }
                dev_preselect(app);
                // First-run: recommend moving the library out of the hidden data
                // folder (v2 recommend_library_location, deferred to after show).
                {
                    let ctx = Rc::new(settings_view::SettingsCtx {
                        dirs: app.dirs.clone(),
                        settings: app.settings.clone(),
                        library: app.library.clone(),
                        themes: app.themes.clone(),
                    });
                    let w = app.window.as_weak();
                    Timer::single_shot(Duration::from_millis(400), move || {
                        if let Some(app) = w.upgrade() {
                            library_location::recommend_on_first_run(&app, ctx);
                        }
                    });
                }
                // What startup recovery sorted out, and a cut-off Vita send.
                let (w, support) = (app.window.as_weak(), app.dirs.app_support.clone());
                Timer::single_shot(Duration::from_millis(900), move || {
                    if let Some(app) = w.upgrade() {
                        tasks::report(&app, support);
                    }
                });
                // Silent startup update check (official builds, if enabled).
                if settings_view::official_build() && app.settings.borrow().flag("auto_update_check", true) {
                    let w = app.window.as_weak();
                    Timer::single_shot(Duration::from_secs(2), move || {
                        if let Some(app) = w.upgrade() {
                            updater_view::check(&app, false);
                        }
                    });
                }
                // Keep the maximise button icon in sync with OS snaps / double-clicks.
                let w = app.window.as_weak();
                let sync = Timer::default();
                sync.start(TimerMode::Repeated, Duration::from_millis(300), move || {
                    if let Some(app) = w.upgrade() {
                        let max = app.window().is_maximized();
                        if app.global::<Shell>().get_maximized() != max {
                            app.global::<Shell>().set_maximized(max);
                        }
                    }
                });
                std::mem::forget(sync);
            }
        }
    });

    slint::run_event_loop_until_quit()?;
    creator_view::release_audio();
    bgm_view::release();
    audio::stop_all();
    // (a generation or AI install still running stops with the app)
    vta_core::iconai::proc::stop_all();
    icongen_view::cleanup();
    creator_view::clear_temp();
    drop(app_slot);
    Ok(())
}

/// Debug builds: one VTA_DEV_DEMO command: "say <text>" (a caption), "add <kind>:<option>",
/// "pick <kind>" (the Add window on that kind), "hover <option>", "endadd", "mute", "name <preset
/// name>", "tick <part>", "target <page>", "closepreset", "sysicon <tag> <picture>", "row <kind
/// or look> <n>", "col <key> <title>" (the colour picker), "hex <rrggbb>", "coldone", "answer
/// <button>" (a dialog), "particlepic <picture>", "review <clip>|<from s>|<.vtl>" (the review of
/// layers taken apart, then "rshow <step>", "rpick <x>,<y>", "rlook <n>", "rhide", "rnudge <dx>,<dy>",
/// "rundo", "rkeep"), or Studio steps.
#[cfg(debug_assertions)]
fn dev_demo_line(app: &AppWindow, cmd: &str) {
    let st = app.global::<Studio>();
    let (verb, rest) = cmd.split_once(' ').unwrap_or((cmd, ""));
    match verb {
        "say" => show_toast(app, rest, false),
        "add" => {
            if let Some((kind, opt)) = rest.split_once(':') {
                st.invoke_open_add();
                st.invoke_pick_kind(kind.into());
                st.invoke_add_option(opt.into());
            }
        }
        "pick" => {
            st.invoke_open_add();
            st.invoke_pick_kind(rest.into());
        }
        "hover" => st.invoke_hover_option(rest.into()),
        // (files the next file picker returns, "|" between them)
        "files" => std::env::set_var("VTA_DEV_PICK", rest),
        "videogo" => st.invoke_video_go(),
        // ("videoset <start> <end>": the part of the clip used)
        "videoset" => {
            let v: Vec<f32> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            if v.len() >= 2 {
                st.set_video_start(v[0]);
                st.set_video_end(v[1]);
                st.invoke_video_changed();
            }
        }
        "videoadd" => st.invoke_video_add(),
        "videofollow" => {
            st.set_video_fit(rest != "0");
            st.invoke_video_changed();
        }
        // videokey <0-5> [tolerance softness]; videoplace <moves 0|1> <layer 0|1>
        "videokey" => {
            let n = rest.split_whitespace();
            // (a colour after the number: `videokey 5 #ff00ff`)
            let mut n = n.peekable();
            st.set_video_key(n.next().and_then(|v| v.parse().ok()).unwrap_or(0));
            if let Some(hex) = n.next_if(|v| v.starts_with('#')) {
                st.set_video_key_hex(hex.into());
            }
            if let (Some(t), Some(s)) = (n.next().and_then(|v| v.parse().ok()), n.next().and_then(|v| v.parse().ok())) {
                st.set_video_key_tol(t);
                st.set_video_key_soft(s);
            }
            if let Some(v) = n.next().and_then(|v| v.parse().ok()) {
                st.set_video_key_strength(v);
            }
            st.invoke_video_changed();
        }
        // the video timeline through its own callbacks: tlclick x y, tldrag x0 y0 x1 y1, tlcut,
        // tladd, tlzoom k, tlplay
        "tlclick" | "tldrag" => {
            let v: Vec<f32> = rest.split_whitespace().filter_map(|v| v.parse().ok()).collect();
            if v.len() >= 2 {
                st.invoke_tl_down(v[0], v[1], 0.0);
                if v.len() >= 4 {
                    for k in 1..=8 {
                        let f = k as f32 / 8.0;
                        st.invoke_tl_move(v[0] + (v[2] - v[0]) * f, v[1] + (v[3] - v[1]) * f, 0.0);
                    }
                }
                st.invoke_tl_up();
            }
        }
        "tlcut" => st.invoke_tl_cut(),
        "tlsplit" => st.invoke_tl_split_repeats(),
        "tlcopy" => st.invoke_tl_copy(),
        "tlpaste" => st.invoke_tl_paste(),
        "tldelete" => st.invoke_tl_delete(),
        "tladd" => st.invoke_tl_add(),
        "tlplay" => st.invoke_tl_play(),
        "tlzoom" => st.invoke_tl_zoom(rest.trim().parse().unwrap_or(1.0)),
        "videoplace" => {
            let mut n = rest.split_whitespace();
            st.set_video_moves(n.next() == Some("1"));
            st.set_video_layer(n.next().and_then(|v| v.parse().ok()).unwrap_or(0));
            st.invoke_video_changed();
        }
        // ("videoreact <n> [grows] [fades]": its music reaction, 0 off)
        "videoreact" => {
            let mut n = rest.split_whitespace().map(|v| v.parse::<f32>().unwrap_or(0.0));
            st.set_video_react(n.next().unwrap_or(0.0) as i32);
            st.set_video_react_size(n.next().unwrap_or(0.3));
            st.set_video_react_alpha(n.next().unwrap_or(0.0));
            st.invoke_video_changed();
        }
        "mute" => st.set_music(false),
        "name" => st.set_preset_name(rest.into()),
        "closepreset" => st.set_preset_window(0),
        "tick" => st.invoke_toggle_preset_part(rest.parse().unwrap_or(0)),
        "target" => st.invoke_toggle_preset_target(rest.parse().unwrap_or(0)),
        "sysicon" => {
            if let Some((tag, file)) = rest.split_once(' ') {
                crate::studio_settings::system_icon_from(app, tag, file);
            }
        }
        "endadd" => {
            st.invoke_hover_option("".into());
            st.set_adding(false);
        }
        "row" => {
            // the n-th row on the left of a kind or look ("wrlayer 1", "particles 0")
            let (what, n) = rest.split_once(' ').unwrap_or((rest, "0"));
            let n: usize = n.parse().unwrap_or(0);
            use slint::Model;
            let rows = st.get_layers();
            if let Some(i) = (0..rows.row_count()).filter(|&i| rows.row_data(i).is_some_and(|l| l.kind == what || l.look == what)).nth(n) {
                if st.get_layer() != i as i32 {
                    st.invoke_select_layer(i as i32);
                }
            }
        }
        "col" => {
            let (key, title) = rest.split_once(' ').unwrap_or((rest, "Colour"));
            st.invoke_pick_color(key.into(), title.into(), slint::Color::from_rgb_u8(255, 255, 255));
        }
        "hex" => app.global::<crate::ColorPicker>().invoke_hex_edited(format!("ff{rest}").into()),
        "coldone" => app.global::<crate::ColorPicker>().invoke_done(true),
        "answer" => app.global::<crate::Dialog>().invoke_answer(rest.parse().unwrap_or(0)),
        "particlepic" => studio_view::change_picture_from(app, rest),
        "review" => studio_view::dev_review(app, rest),
        "rshow" => st.invoke_review_show(rest.parse().unwrap_or(0)),
        "rpick" => {
            if let Some((x, y)) = rest.split_once(',') {
                st.invoke_review_pick(x.parse().unwrap_or(0.5), y.parse().unwrap_or(0.5));
            }
        }
        "rlook" => st.invoke_review_set_look(rest.parse().unwrap_or(0)),
        "rhide" => st.invoke_review_hide(true),
        "rnudge" => {
            if let Some((x, y)) = rest.split_once(',') {
                st.invoke_review_nudge(x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0));
            }
        }
        "rundo" => st.invoke_review_undo(),
        "rkeep" => st.invoke_review_close(true),
        _ => dev_studio_steps(app, cmd),
    }
}

/// Debug builds: runs Studio steps ("key=value;...") as if clicked (see VTA_DEV_STUDIO_DO).
#[cfg(debug_assertions)]
fn dev_studio_steps(app: &AppWindow, steps: &str) {
        let st = app.global::<Studio>();
        for step in steps.split(';') {
            let Some((k, v)) = step.split_once('=') else { continue };
            match (k.trim(), v.trim().parse::<f32>()) {
                ("layer", Ok(v)) => st.invoke_select_layer(v as i32),
                ("remove", Ok(v)) => st.invoke_remove_layer(v as i32),
                ("scope", Ok(v)) => st.invoke_set_scope(v as i32),
                ("colour", _) => st.invoke_pick_color(v.into(), "Colour".into(), slint::Color::from_rgb_u8(200, 40, 40)),
                ("move", _) => {
                    if let Some((x, y)) = v.split_once(',') {
                        st.invoke_move_area(x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0));
                    }
                }
                ("music", _) => st.set_music(true),
                ("undo", _) => st.invoke_undo(),
                ("hover", _) => st.invoke_hover_option(v.into()),
                ("group", _) => st.invoke_toggle_group(v.into()),
                ("vary", _) => st.invoke_vary(),
                ("savepreset", _) => studio_view::dev_save_preset(app, v),
                ("colours", _) => st.invoke_set_use_page_colors(v.trim() == "1"),
                ("redo", _) => st.invoke_redo(),
                ("savepage", _) => st.invoke_save_page_preset(v.into()),
                ("applypage", _) => st.invoke_apply_page_preset(0),
                ("targets", Ok(v)) => st.invoke_preset_targets_all(v != 0.0),
                ("page", Ok(v)) => st.invoke_select_page(v as i32),
                ("intro", _) => st.invoke_play_intro(),
                ("pause", _) => st.set_playing(false),
                ("add", _) => st.invoke_open_add(),
                ("save", _) => app.global::<crate::Creator>().invoke_build(),
                (k, Ok(v)) => st.invoke_set_field(k.into(), v),
                _ => {}
            }
        }
}
