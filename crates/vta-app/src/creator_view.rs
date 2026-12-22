//! Theme Creator controller (v2 `show_creator_ui`, `load_theme_data_into_creator`,
//! `build_theme`). Holds the sources the user picked and pushes them to the UI.

use crate::dialogs;
use crate::library_actions::SharedSettings;
use crate::library_view::{rescan, select, SharedLibrary};
use crate::{AppWindow, AssetSlot, ColorPicker, ColorSlot, Creator, DialogIcon, IconGroup, Library, PageSlot, Shell, SimBubble};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use vta_core::build::{self, BuildInput};
use vta_core::library::LibraryTheme;
use vta_core::theme::{PluginData, XmlNode};
use vta_core::vita_wave::WaveValues;

/// v2's default colours (Colors tab), without the stray '#' v2 kept on untouched
/// defaults: the official format is bare AARRGGBB.
const DEFAULT_COLORS: [(&str, &str, &str, &str); 9] = [
    ("m_dateColor", "Date Color", "Start Screen", "ffffffff"),
    ("m_notifyBgColor", "Notify BG Color", "Start Screen", "ffffffff"),
    ("m_notifyBorderColor", "Notify Border Color", "Start Screen", "ffcccccc"),
    ("m_notifyFontColor", "Notify Font Color", "Start Screen", "ffffffff"),
    ("m_barColor", "Bar Color", "Info Bar", "ff000000"),
    ("m_indicatorColor", "Indicator Color", "Info Bar", "ffffffff"),
    ("m_noticeFontColor", "Notice Font Color", "Info Bar", "ffffffff"),
    ("m_noticeGlowColor", "Notice Glow Color", "Info Bar", "ffca0000"),
    ("m_fontColor", "Global Font Color", "Home", "ffffffff"),
];

/// What a theme must have before it can be built: its title, author, a valid version,
/// the lock wallpaper and home page 1 (the previews are made automatically).
/// Previews always made from the simulator on save (not listed, not replaceable).
const FULLY_AUTO: [&str; 2] = ["preview_livearea.png", "preview_lockscreen.png"];

const REQUIRED_TOTAL: usize = 5;

/// The theme title, author and version, as the build checks them.
fn meta_ok(c: &Creator) -> (bool, bool, bool) {
    let v = c.get_version();
    let b = v.as_bytes();
    let version_ok = b.len() == 5 && b[2] == b'.' && b.iter().enumerate().all(|(i, ch)| i == 2 || ch.is_ascii_digit());
    (!c.get_title().trim().is_empty(), !c.get_author().trim().is_empty(), version_ok)
}

/// Keep the title and author within the character limit, and free of
/// characters the Vita can't show, as they are typed.
fn clamp_names(c: &Creator) {
    let title = build::clean_name(&c.get_title());
    if title != c.get_title().as_str() {
        c.set_title(title.into());
    }
    let author = build::clean_name(&c.get_author());
    if author != c.get_author().as_str() {
        c.set_author(author.into());
    }
    let title = c.get_title();
    if title.chars().count() > build::TITLE_LIMIT {
        c.set_title(title.chars().take(build::TITLE_LIMIT).collect::<String>().into());
    }
    let author = c.get_author();
    if author.chars().count() > build::AUTHOR_LIMIT {
        c.set_author(author.chars().take(build::AUTHOR_LIMIT).collect::<String>().into());
    }
}

/// The essentials checklist (Required Assets Validation): title, version and
/// the required images; automatic previews aren't listed.
fn set_required(c: &Creator, images: &[AssetSlot]) -> usize {
    let (title_ok, author_ok, version_ok) = meta_ok(c);
    let text = |id: &str, label: &str, spec: &str, ok: bool| AssetSlot {
        id: id.into(),
        label: label.into(),
        spec: spec.into(),
        required: true,
        auto: false,
        unsure: false,
        file: if ok { "set".into() } else { "".into() },
        info: "".into(),
        thumb: Image::default(),
        has_thumb: false,
        group: "".into(),
    };
    let mut list = vec![
        text("title", "Theme Title", "text", title_ok),
        text("author", "Author", "text", author_ok),
        text("version", "Version", "01.00", version_ok),
    ];
    let required: Vec<AssetSlot> = images.iter().filter(|s| s.required).cloned().collect();
    c.set_images_ready(required.iter().filter(|s| !s.file.is_empty()).count() as i32);
    c.set_images_total(required.len() as i32);
    list.extend(required);
    let ready = list.iter().filter(|s| !s.file.is_empty()).count();
    c.set_required_list(ModelRc::new(VecModel::from(list)));
    c.set_required_ready(ready as i32);
    c.set_required_total(REQUIRED_TOTAL as i32);
    c.set_title_limit(build::TITLE_LIMIT as i32);
    c.set_author_limit(build::AUTHOR_LIMIT as i32);
    ready
}

const MAIN_SLOTS: [(&str, &str, &str); 5] = [
    ("lockpaper.png", "Lock Screen", "960x512"),
    ("br1.png", "Home Page 1", "960x544"),
    ("preview_livearea.png", "LiveArea Preview", "480x272"),
    ("preview_lockscreen.png", "Lockscreen Preview", "480x272"),
    ("preview_thumbnail.png", "Thumbnail Preview", "226x128"),
];

const UI_SLOTS: [(&str, &str, &str); 4] = [
    ("screen_other.png", "Page Indicator (other)", "22x22"),
    ("screen_current.png", "Current Page (current)", "22x22"),
    ("noNotice.png", "No Notice", "120x110"),
    ("newNotice.png", "New Notice", "120x110"),
];

/// (asset id, display name, group)
const ICON_INFO: [(&str, &str, &str); 17] = [
    ("icon_settings.png", "Settings", "Core System Apps"),
    ("icon_web.png", "Browser", "Core System Apps"),
    ("icon_music.png", "Music", "Core System Apps"),
    ("icon_photos.png", "Photos", "Core System Apps"),
    ("icon_video.png", "Videos", "Core System Apps"),
    ("icon_calendar.png", "Calendar", "Core System Apps"),
    ("icon_trophy.png", "Trophies", "Gaming & Social"),
    ("icon_friend.png", "Friends", "Gaming & Social"),
    ("icon_message.png", "Messages", "Gaming & Social"),
    ("icon_party.png", "Party", "Gaming & Social"),
    ("icon_near.png", "near", "Gaming & Social"),
    ("icon_cma.png", "Content Manager", "System Utilities & Services"),
    ("icon_email.png", "Email", "System Utilities & Services"),
    ("icon_parental.png", "Parental Controls", "System Utilities & Services"),
    ("icon_power.png", "Power", "System Utilities & Services"),
    ("icon_ps3link.png", "PS3 Link", "System Utilities & Services"),
    ("icon_ps4link.png", "PS4 Link", "System Utilities & Services"),
];

macro_rules! templates {
    ($($name:literal),*) => {
        [$(($name, include_bytes!(concat!("../../../Assets/IconTemplates/", $name)) as &[u8])),*]
    };
}
const TEMPLATE_ICONS: [(&str, &[u8]); 17] = templates!(
    "icon_settings.png", "icon_web.png", "icon_music.png", "icon_photos.png", "icon_video.png", "icon_calendar.png",
    "icon_trophy.png", "icon_friend.png", "icon_message.png", "icon_party.png", "icon_near.png", "icon_cma.png",
    "icon_email.png", "icon_parental.png", "icon_power.png", "icon_ps3link.png", "icon_ps4link.png"
);

#[derive(Clone)]
struct Page {
    src: String,
    wave: i32,
    color: String,
}

#[derive(Default)]
struct State {
    editing: Option<PathBuf>,
    target: String,
    sources: BTreeMap<String, String>,
    pages: Vec<Page>,
    /// Home page 1's wave type (pages 2-10 keep theirs in `pages`).
    page1_wave: i32,
    bgm: String,
    colors: BTreeMap<String, String>,
    use_global: bool,
    dirty: bool,
    picking: Option<String>,
    /// Preview slots the user set their own image for (the rest are made from
    /// the simulator on save).
    custom_previews: BTreeSet<String>,
    /// The theme's current automatic previews (shown in their slots until the
    /// next save remakes them).
    auto_existing: HashMap<String, String>,
    /// Previews that came with the theme, not known to be made by this app (id -> file): kept as
    /// the user's own unless they switch them to automatic for this theme.
    unsure: HashMap<String, String>,
    thumbs: HashMap<String, (Image, String)>,
    templates: HashMap<String, Image>,
    /// The theme's plugin parts (custom waves, effects...), edited in the Home Screen Studio.
    plugin: PluginData,
    /// Pictures the plugin parts got in this session: theme file name -> source file.
    plugin_files: BTreeMap<String, String>,
}

/// Closes the simulator's BGM player before the app exits (while its thread is still running).
pub fn release_audio() {
    SIM_BGM.with(|s| s.borrow_mut().1 = None);
}

/// On quitting: the creator's temporary files go (the simulator's AT9 of the
/// theme's music, the rendered previews). A run that was killed leaves them;
/// the next start clears those (tasks::clear_stale_temp).
pub fn clear_temp() {
    if let Some(t) = SIM_TEMP_AT9.with(|t| t.borrow_mut().take()) {
        let _ = std::fs::remove_file(t);
    }
    let _ = std::fs::remove_dir_all(crate::previews::temp_dir());
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
    /// Keeps the simulator clock ticking.
    static CLOCK_TIMER: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
    /// Drives the simulator's animated background wave.
    static WAVE_TIMER: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
    /// Wave type per simulator page, and the cross-fade between page waves.
    static SIM_WAVES: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) };
    /// The flat theme icon of each simulator bubble (for the 3D launch spin).
    static SIM_FLAT: RefCell<Vec<Image>> = const { RefCell::new(Vec::new()) };
    /// Each bubble's launch-spin frames, rendered ahead of time (bubble index ->
    /// frames), so tapping starts the animation instantly; and the generation
    /// they belong to (a newer theme state discards older work).
    static SIM_SPIN: RefCell<HashMap<usize, Vec<Image>>> = RefCell::new(HashMap::new());
    static SIM_SPIN_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static SIM_SPIN_KEY: RefCell<String> = const { RefCell::new(String::new()) };
    /// The simulator's BGM stream: what it is playing (path + loop start) and
    /// the player, or a preparation in flight.
    static SIM_BGM: RefCell<(String, Option<crate::audio::Player>, bool)> = const { RefCell::new((String::new(), None, false)) };
    /// The loop-start text and when it last changed (to wait for typing to stop).
    static SIM_LOOP_EDIT: RefCell<(String, std::time::Instant)> = RefCell::new((String::new(), std::time::Instant::now()));
    /// The temporary AT9 made for a non-AT9 BGM (deleted when replaced).
    static SIM_TEMP_AT9: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    /// The stock wave across page switches; None: start the next frame without a transition.
    static WAVE_SWITCH: RefCell<Option<crate::wave::Switch>> = const { RefCell::new(None) };
    /// Every simulator page's picture as the theme has it (the plugin can hide some).
    static SIM_PAGE_IMGS: RefCell<Vec<Image>> = const { RefCell::new(Vec::new()) };
    /// The plugin data and look the simulator's pages were last shown with.
    static SIM_LOOK_KEY: std::cell::Cell<Option<(u64, bool)>> = const { std::cell::Cell::new(None) };
}

fn image_from_png(bytes: &[u8]) -> Image {
    match image::load_from_memory(bytes) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(rgba.as_raw(), w, h);
            Image::from_rgba8(buf)
        }
        Err(_) => Image::default(),
    }
}

/// Thumbnail + "W×H · N KB" for a source file (cached by path).
fn thumb(st: &mut State, path: &str) -> (Image, String) {
    if let Some(t) = st.thumbs.get(path) {
        return t.clone();
    }
    let img = Image::load_from_path(Path::new(path)).unwrap_or_default();
    let dims = image::image_dimensions(path).map(|(w, h)| format!("{w}×{h}")).unwrap_or_default();
    let kb = std::fs::metadata(path).map(|m| m.len().div_ceil(1024)).unwrap_or(0);
    let info = if dims.is_empty() { format!("{kb} KB") } else { format!("{dims} · {kb} KB") };
    st.thumbs.insert(path.to_string(), (img.clone(), info.clone()));
    (img, info)
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn parse_argb(hex: &str) -> slint::Color {
    let h = hex.trim().trim_start_matches('#');
    let h = if h.len() == 6 { format!("ff{h}") } else { h.to_string() };
    u32::from_str_radix(&h, 16)
        .map(|v| slint::Color::from_argb_u8((v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8, v as u8))
        .unwrap_or(slint::Color::from_rgb_u8(255, 255, 255))
}

/// A theme text colour as the console draws it: its alpha ignored (see where
/// the simulator's colours are set).
fn solid(c: slint::Color) -> slint::Color {
    slint::Color::from_argb_u8(255, c.red(), c.green(), c.blue())
}

fn normalise_hex(hex: &str) -> String {
    let h = hex.trim().trim_start_matches('#').to_lowercase();
    if h.len() == 6 {
        format!("ff{h}")
    } else {
        h
    }
}

fn slot(st: &mut State, id: &str, label: &str, spec: &str, required: bool, group: &str) -> AssetSlot {
    // A preview without the user's own image is made from the simulator on save.
    if crate::previews::is_preview(id) && !st.custom_previews.contains(id) {
        let shown = st.auto_existing.get(id).cloned().unwrap_or_default();
        let (thumb_img, has) = if shown.is_empty() { (Image::default(), false) } else { (thumb(st, &shown).0, true) };
        return AssetSlot {
            id: id.into(),
            label: label.into(),
            spec: spec.into(),
            required: false,
            auto: true,
            unsure: st.unsure.contains_key(id),
            file: "".into(),
            info: "".into(),
            thumb: thumb_img,
            has_thumb: has,
            group: group.into(),
        };
    }
    let path = st.sources.get(id).cloned().unwrap_or_default();
    let (img, info, has) = if path.is_empty() {
        // An unset icon is the console's own system icon (as the simulator shows
        // it; never written into the theme): its system-look stand-in, else the
        // template.
        match default_icon(id).or_else(|| st.templates.get(id).cloned()) {
            Some(t) => (t, String::new(), true),
            None => (Image::default(), String::new(), false),
        }
    } else {
        let (img, info) = thumb(st, &path);
        (img, info, true)
    };
    AssetSlot {
        id: id.into(),
        label: label.into(),
        spec: spec.into(),
        required,
        auto: false,
        unsure: st.unsure.contains_key(id),
        file: file_name(&path).into(),
        info: info.into(),
        thumb: img,
        has_thumb: has,
        group: group.into(),
    }
}

/// Populate the creator's checks panel from the current theme state.
fn set_validation(c: &Creator, st: &State, required_ready: usize) {
    // Accent/text contrast: the global font colour over the info-bar background.
    let font = st.colors.get("m_fontColor").map(String::as_str).unwrap_or("ffffffff");
    let bar = st.colors.get("m_barColor").map(String::as_str).unwrap_or("ff000000");
    let ratio = vta_core::validation::contrast_ratio(font, bar);
    let level = vta_core::validation::contrast_level(ratio);
    let contrast_pass = ratio >= 4.5;
    c.set_contrast_ratio(format!("{ratio:.1}:1").into());
    c.set_contrast_level(level.into());
    c.set_contrast_pass(contrast_pass);

    // UI chrome: the swipeable home-page frames (page 1 + the additional pages).
    let home_frames = (1 + st.pages.iter().filter(|p| !p.src.is_empty()).count()).min(10);
    c.set_chrome_ready(home_frames as i32);
    c.set_chrome_total(10);

    c.set_validation_pass(required_ready == REQUIRED_TOTAL && contrast_pass);
}

/// The console's stock home layout: page 1 as shown in Sony's PS Vita User's
/// Guide ("Using the screens"), page 2 as on a stock console. A stock console
/// has just these two pages. (page, slot, icon, label, kind). Slots run 0-9 over
/// rows of 3, 4, 3. kind 0 = theme icon, 1 = folder, 2 = Welcome Park and
/// 3 = PS Store (neither has a theme icon). The layout is fixed, never edited.
const SIM_HOME: [(i32, i32, &str, &str, i32); 15] = [
    (0, 0, "", "Welcome Park", 2),
    (0, 1, "", "PS Store", 3),
    (0, 2, "icon_web.png", "Browser", 0),
    (0, 3, "icon_trophy.png", "Trophies", 0),
    (0, 4, "icon_friend.png", "Friends", 0),
    (0, 5, "icon_message.png", "Messages", 0),
    (0, 6, "icon_party.png", "Party", 0),
    (0, 7, "icon_ps4link.png", "PS4 Link", 0),
    (0, 8, "", "Folder", 1),
    (0, 9, "icon_parental.png", "Parental Controls", 0),
    (1, 0, "icon_music.png", "Music", 0),
    (1, 1, "icon_video.png", "Videos", 0),
    (1, 2, "icon_ps3link.png", "Remote Play", 0),
    (1, 3, "icon_cma.png", "Content Manager", 0),
    (1, 6, "icon_settings.png", "Settings", 0),
];
/// The apps inside the page-1 folder: the remaining themeable apps.
const SIM_FOLDER: [&str; 4] = ["icon_photos.png", "icon_email.png", "icon_calendar.png", "icon_near.png"];
const SIM_FOLDER_LABELS: [&str; 4] = ["Photos", "Email", "Calendar", "near"];

/// One simulator bubble. (The idle sway is one tilting plane shared by all the
/// bubbles, drawn in the UI; each bubble only gets its own zoom-in stagger.)
fn sim_bubble(page: i32, slot: i32, icon: Image, flat: Image, label: &str, kind: i32, minis: Vec<Image>, mini_labels: Vec<&str>) -> SimBubble {
    // A small deterministic generator, so each bubble keeps its own stagger.
    let mut seed = (page as u32).wrapping_mul(7919) ^ (slot as u32).wrapping_mul(104_729) ^ 0x9e37_79b9;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed % 10_000) as f32 / 10_000.0
    };
    SimBubble {
        page,
        slot,
        icon,
        flat,
        label: label.into(),
        kind,
        minis: ModelRc::new(VecModel::from(minis)),
        mini_labels: ModelRc::new(VecModel::from(mini_labels.into_iter().map(slint::SharedString::from).collect::<Vec<_>>())),
        delay: next() * 150.0,
    }
}
/// The simulator's picture of a system app's own icon (Welcome Park and PS Store; the
/// others have none).
pub(crate) fn stock_system_icon(tag: &str) -> Option<Image> {
    let (welcome, store) = stock_icons();
    match tag {
        "m_welcomePark" => Some(welcome.0),
        "m_store" => Some(store.0),
        _ => None,
    }
}

/// The stand-ins for Welcome Park and PS Store (original art, see
/// scripts/gen_sim_stock_icons.py): ((flat, sphere), (flat, sphere)), made once.
fn stock_icons() -> ((Image, Image), (Image, Image)) {
    thread_local! {
        static STOCK: RefCell<Option<((Image, Image), (Image, Image))>> = const { RefCell::new(None) };
    }
    STOCK.with(|s| {
        s.borrow_mut()
            .get_or_insert_with(|| {
                let make = |bytes: &[u8]| {
                    let flat = image_from_png(bytes);
                    let sphere = crate::sim_art::sphere(&flat);
                    (flat, sphere)
                };
                (
                    make(include_bytes!("../../../Assets/SimIcons/welcome_park.png")),
                    make(include_bytes!("../../../Assets/SimIcons/ps_store.png")),
                )
            })
            .clone()
    })
}

/// Frames in a launch spin (60 over the 450 ms flight: smooth at 120+ fps).
const SPIN_FRAMES: usize = 60;

/// The wave a new theme's pages start with: 0, the console's own stock look
/// (deep blue with the bright band low down).
const DEFAULT_WAVE: i32 = 0;

/// A stock console always has at least this many home pages.
const SIM_MIN_PAGES: usize = 2;

/// Feed the Vita simulator: wallpapers, bubbles, label/bar/date colours and the
/// lock-screen + indicator images, all from the theme being edited.
/// The console's default icon look for an app (original stand-ins, see
/// scripts/gen_sim_default_icons.py), shown for icons a theme leaves unset.
fn default_icon(id: &str) -> Option<Image> {
    thread_local! {
        static CACHE: RefCell<HashMap<String, Image>> = RefCell::new(HashMap::new());
    }
    let bytes = default_icon_bytes(id)?;
    Some(CACHE.with(|c| c.borrow_mut().entry(id.to_string()).or_insert_with(|| image_from_png(bytes)).clone()))
}

/// The PNG bytes of an app's default-look stand-in.
fn default_icon_bytes(id: &str) -> Option<&'static [u8]> {
    macro_rules! defaults {
        ($($name:literal),*) => { [$(($name, include_bytes!(concat!("../../../Assets/SimIcons/", $name)) as &[u8])),*] };
    }
    const DEFAULTS: [(&str, &[u8]); 17] = defaults!(
        "icon_video.png", "icon_music.png", "icon_photos.png", "icon_email.png", "icon_calendar.png",
        "icon_cma.png", "icon_near.png", "icon_ps3link.png", "icon_settings.png", "icon_web.png",
        "icon_trophy.png", "icon_friend.png", "icon_message.png", "icon_party.png", "icon_ps4link.png",
        "icon_parental.png", "icon_power.png"
    );
    DEFAULTS.iter().find(|(n, _)| *n == id).map(|(_, b)| *b)
}

/// An icon's bubble, made again only when its picture changed: every edit refreshes the
/// simulator, and wrapping a picture round the sphere is the slow part. (Images compare by
/// their pixel buffer, which the cache keeps alive, so a match is the same picture.)
fn sphere_of(id: &str, icon: &Image) -> Image {
    thread_local! {
        static SPHERES: RefCell<HashMap<String, (Image, Image)>> = RefCell::new(HashMap::new());
    }
    SPHERES.with(|c| {
        let mut c = c.borrow_mut();
        match c.get(id) {
            Some((src, out)) if src == icon => out.clone(),
            _ => {
                let out = crate::sim_art::sphere(icon);
                c.insert(id.to_string(), (icon.clone(), out.clone()));
                out
            }
        }
    })
}

/// The lock wallpaper's average colour near the peel corner (the folded flap shows the back
/// of the wallpaper in these colours); worked out again only when the file changes.
fn lock_tint(path: &str) -> Option<slint::Color> {
    thread_local! {
        static TINT: RefCell<Option<(String, Option<std::time::SystemTime>, Option<slint::Color>)>> = const { RefCell::new(None) };
    }
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    if let Some(t) = TINT.with(|t| t.borrow().as_ref().filter(|(p, m, _)| p == path && *m == modified).map(|(.., c)| *c)) {
        return t;
    }
    let tint = image::open(path).ok().and_then(|img| {
        let small = img.thumbnail(96, 52).to_rgb8();
        let (w, h) = small.dimensions();
        let (mut sum, mut n) = ([0u64; 3], 0u64);
        for y in 0..(h * 35 / 100).max(1) {
            for x in (w * 75 / 100)..w {
                let px = small.get_pixel(x, y);
                for c in 0..3 {
                    sum[c] += px[c] as u64;
                }
                n += 1;
            }
        }
        (n > 0).then(|| slint::Color::from_rgb_u8((sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8))
    });
    TINT.with(|t| *t.borrow_mut() = Some((path.to_string(), modified, tint)));
    tint
}

fn set_simulator(c: &Creator, st: &mut State, icons: &HashMap<String, Image>) {
    // Icons the theme leaves unset show the console's default look (as a Vita
    // does), where there is a stand-in for it; otherwise the template.
    let icons: HashMap<String, Image> = icons
        .iter()
        .map(|(id, img)| {
            let unset = st.sources.get(id).is_none_or(|p| p.is_empty());
            let img = if unset { default_icon(id).unwrap_or_else(|| img.clone()) } else { img.clone() };
            (id.clone(), img)
        })
        .collect();
    let icons = &icons;
    // The bubbles are drawn as the console draws them: wrapped round a glossy
    // sphere (only in the simulator; the built theme keeps the flat icons).
    let spheres: HashMap<&str, Image> = SIM_HOME
        .iter()
        .map(|(_, _, id, ..)| *id)
        .chain(SIM_FOLDER.iter().copied())
        .filter(|id| !id.is_empty())
        .filter_map(|id| icons.get(id).map(|i| (id, sphere_of(id, i))))
        .collect();
    let img = |id: &str| spheres.get(id).cloned().unwrap_or_default();
    let (welcome, store) = stock_icons();
    let mut bubbles: Vec<SimBubble> = SIM_HOME
        .iter()
        .map(|&(page, slot, id, label, kind)| {
            let (minis, labels) = if kind == 1 {
                (SIM_FOLDER.iter().map(|m| img(m)).collect(), SIM_FOLDER_LABELS.to_vec())
            } else {
                (Vec::new(), Vec::new())
            };
            let (icon, flat) = match kind {
                2 => (welcome.1.clone(), welcome.0.clone()),
                3 => (store.1.clone(), store.0.clone()),
                _ => (img(id), icons.get(id).cloned().unwrap_or_default()),
            };
            sim_bubble(page, slot, icon, flat, label, kind, minis, labels)
        })
        .collect();
    // The folder's apps, as bubbles on page -1 (never shown on the home screen),
    // so they can be launched from inside the folder.
    c.set_sim_folder_first(bubbles.len() as i32);
    for (j, id) in SIM_FOLDER.iter().enumerate() {
        bubbles.push(sim_bubble(-1, j as i32, img(id), icons.get(*id).cloned().unwrap_or_default(), SIM_FOLDER_LABELS[j], 0, Vec::new(), Vec::new()));
    }

    let col = |st: &State, id: &str, def: &str| parse_argb(st.colors.get(id).map(String::as_str).unwrap_or(def));
    // Text is drawn in its colour at full strength: the console ignores the
    // alpha of text colours (themes with m_indicatorColor/m_noticeFontColor
    // 00ffffff show plain white text in their console previews, and a 39%-alpha
    // red status bar shows solid red). Backgrounds, borders and the glow keep
    // their alpha (translucent notification bubbles are common and intended).
    let text = |st: &State, id: &str, def: &str| solid(col(st, id, def));
    c.set_sim_bar_color(col(st, "m_barColor", "ff000000"));
    c.set_sim_indicator_color(text(st, "m_indicatorColor", "ffffffff"));
    c.set_sim_date_color(text(st, "m_dateColor", "ffffffff"));
    c.set_sim_notify_border(col(st, "m_notifyBorderColor", "ffcccccc"));
    c.set_sim_notify_bg(col(st, "m_notifyBgColor", "ffffffff"));
    c.set_sim_notify_font(text(st, "m_notifyFontColor", "ffffffff"));
    c.set_sim_notice_font(text(st, "m_noticeFontColor", "ffffffff"));
    c.set_sim_notice_glow(col(st, "m_noticeGlowColor", "ffca0000"));

    // Page 1 (br1) then every additional page; a page with no wallpaper stays dark.
    // Labels use the global font colour, or each page's own when that is enabled.
    let font = st.colors.get("m_fontColor").cloned().unwrap_or_else(|| "ffffffff".into());
    let mut srcs = vec![st.sources.get("br1.png").cloned().unwrap_or_default()];
    // (label text, so solid like the other text colours)
    let mut fonts = vec![solid(parse_argb(&font))];
    for p in &st.pages {
        srcs.push(p.src.clone());
        fonts.push(solid(parse_argb(if st.use_global || p.color.is_empty() { &font } else { &p.color })));
    }
    // The stock pages exist even without a wallpaper (the wave shows instead).
    while srcs.len() < SIM_MIN_PAGES {
        srcs.push(String::new());
        fonts.push(solid(parse_argb(&font)));
    }
    srcs.truncate(10);
    fonts.truncate(10);
    c.set_page1_wave(st.page1_wave);
    let mut waves: Vec<i32> = std::iter::once(st.page1_wave).chain(st.pages.iter().map(|p| p.wave)).take(10).collect();
    waves.resize(waves.len().max(SIM_MIN_PAGES), DEFAULT_WAVE);
    SIM_WAVES.with(|w| *w.borrow_mut() = waves);
    let pages: Vec<Image> = srcs.iter().map(|p| if p.is_empty() { Image::default() } else { thumb(st, p).0 }).collect();
    let count = pages.len() as i32;
    // Pages past the stock two hold the owner's own games: plain placeholder
    // bubbles (a theme can't restyle game icons), numbered across the pages.
    for page in SIM_MIN_PAGES as i32..count {
        for slot in 0..10 {
            let n = (page - SIM_MIN_PAGES as i32) * 10 + slot + 1;
            bubbles.push(sim_bubble(page, slot, Image::default(), Image::default(), &format!("Game {n}"), 4, Vec::new(), Vec::new()));
        }
    }
    let flat: Vec<Image> = SIM_HOME
        .iter()
        .map(|(_, _, id, _, kind)| match kind {
            2 => welcome.0.clone(),
            3 => store.0.clone(),
            _ => icons.get(*id).cloned().unwrap_or_default(),
        })
        .chain(SIM_FOLDER.iter().map(|id| icons.get(*id).cloned().unwrap_or_default()))
        .chain(std::iter::repeat_n(Image::default(), bubbles.len().saturating_sub(SIM_HOME.len() + SIM_FOLDER.len())))
        .collect();
    // Render every themed bubble's launch spin on a worker thread (only the
    // stock pages; game placeholders spin as plain glass, rendered on demand).
    // Only when the icons actually changed (refresh runs on every edit).
    let spin_key: String = SIM_HOME.iter().map(|(_, _, id, ..)| st.sources.get(*id).map(String::as_str).unwrap_or("-")).collect::<Vec<_>>().join("|");
    let fresh = SIM_SPIN_KEY.with(|k| {
        let mut k = k.borrow_mut();
        let changed = *k != spin_key;
        *k = spin_key;
        changed
    });
    let gen = SIM_SPIN_GEN.with(|g| {
        if fresh {
            g.set(g.get() + 1);
        }
        g.get()
    });
    if fresh {
        SIM_SPIN.with(|s| s.borrow_mut().clear());
    }
    // (the pixels are copied out only when the spin frames are made again)
    let jobs: Vec<(usize, Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>>)> = if fresh {
        flat.iter().enumerate().take(SIM_HOME.len()).map(|(i, img)| (i, img.to_rgba8())).collect()
    } else {
        Vec::new()
    };
    std::thread::spawn(move || {
        for (i, px) in jobs {
            let frames = crate::sim_art::spin_frames_px(px, SPIN_FRAMES, 540.0);
            let _ = slint::invoke_from_event_loop(move || {
                if SIM_SPIN_GEN.with(|g| g.get()) == gen {
                    SIM_SPIN.with(|s| s.borrow_mut().insert(i, frames.into_iter().map(Image::from_rgba8).collect()));
                }
            });
        }
    });
    SIM_FLAT.with(|f| *f.borrow_mut() = flat);
    // The sample notification is a friend request, shown with the Friends bubble.
    if let Some(b) = bubbles.iter().find(|b| b.kind == 0 && b.label == "Friends") {
        c.set_sim_friend_icon(b.icon.clone());
    }
    c.set_sim_bubbles(ModelRc::new(VecModel::from(bubbles)));
    SIM_PAGE_IMGS.with(|p| *p.borrow_mut() = pages);
    SIM_LOOK_KEY.with(|k| k.set(None));
    apply_sim_look(c, st);
    // Labels use the font colour as given (a 4K console recording shows them at
    // full brightness; low-resolution screenshots only look darker because the
    // thin strokes blend with the shadow).
    c.set_sim_font_colors(ModelRc::new(VecModel::from(fonts)));
    if c.get_sim_page() >= count {
        c.set_sim_page(count - 1);
    }

    let src = |st: &mut State, id: &str| st.sources.get(id).cloned().filter(|p| !p.is_empty()).map(|p| thumb(st, &p).0);
    if let Some(tint) = st.sources.get("lockpaper.png").filter(|p| !p.is_empty()).and_then(|p| lock_tint(p)) {
        c.set_sim_lock_tint(tint);
    }
    let lock = src(st, "lockpaper.png");
    c.set_sim_has_lockpaper(lock.is_some());
    c.set_sim_lockpaper(lock.unwrap_or_default());
    // noNotice while there's nothing new; newNotice once a (sample) notification arrives.
    c.set_sim_notice(src(st, "noNotice.png").unwrap_or_default());
    c.set_sim_new_notice(src(st, "newNotice.png").unwrap_or_default());
    let (cur, other) = (src(st, "screen_current.png"), src(st, "screen_other.png"));
    c.set_sim_custom_dots(cur.is_some() && other.is_some());
    c.set_sim_dot_current(cur.unwrap_or_default());
    c.set_sim_dot_other(other.unwrap_or_default());
}

/// Keep the simulator's clock + date on local time (the Vita's 12-hour clock).
fn tick_clock(c: &Creator) {
    let now = chrono::Local::now();
    c.set_sim_clock(now.format("%-I:%M").to_string().into());
    c.set_sim_ampm(now.format("%p").to_string().into());
    c.set_sim_date(now.format("%-d %B (%A)").to_string().into());
}

/// Keep the simulator's BGM in step with the console: it streams (looping)
/// only while unmuted, unlocked and on the Creator. Otherwise the player is
/// dropped, which stops the AT9 stream outright (no decoding, no audio device).
///
/// - An AT9 already in the theme plays as it is, with its own loop points.
/// - Any other format (WAV, OGG, MP3, FLAC...) is decoded to 16-bit PCM (what a
///   WAV holds) and encoded once to a temporary AT9, exactly as a build would,
///   so the preview plays what the Vita will play. With no custom loop start it
///   loops the whole song; when the loop start is changed (and has stopped
///   changing for a moment) it is re-encoded with the new loop and restarts.
/// The simulator's own home-screen music (an original piece, see
/// scripts/gen_sim_default_bgm.py), for themes without BGM: AT9 built into the
/// app and played straight from memory. Never built into a theme.
static DEFAULT_BGM: &[u8] = include_bytes!("../../../Assets/Sounds/sim/default_bgm.at9");
/// Stands for the built-in music in the simulator's BGM key.
const DEFAULT_BGM_KEY: &str = "<built-in>";

fn sync_sim_bgm(app: &AppWindow) {
    let c = app.global::<Creator>();
    // The theme's BGM, or the simulator's default music when it has none.
    let bgm = STATE.with(|s| s.borrow().bgm.clone());
    // No theme BGM: the user's chosen simulator music (Settings), else the built-in piece.
    let own = app.global::<crate::SettingsState>().get_sim_music_path().trim().to_string();
    let fallback = if !own.is_empty() && Path::new(&own).is_file() { own } else { DEFAULT_BGM_KEY.to_string() };
    let bgm = if bgm.is_empty() { fallback } else { bgm };
    let is_at9 = bgm == DEFAULT_BGM_KEY || Path::new(&bgm).extension().is_some_and(|e| e.eq_ignore_ascii_case("at9"));
    // The loop start only matters when the BGM still has to be encoded; wait
    // until it has been stable briefly so typing a number doesn't re-encode
    // on every keystroke.
    let loop_text = c.get_loop_start().trim().to_string();
    let settled = SIM_LOOP_EDIT.with(|l| {
        let mut l = l.borrow_mut();
        if l.0 != loop_text {
            *l = (loop_text.clone(), std::time::Instant::now());
        }
        l.1.elapsed() >= std::time::Duration::from_millis(700)
    });
    let loop_start: Option<u32> = if is_at9 { None } else { loop_text.parse().ok().filter(|v| *v > 0) };
    // (the Studio plays it while its Music button is on)
    let shown = match app.global::<Shell>().get_page() {
        crate::Page::Creator => !c.get_sim_muted() && !c.get_sim_locked(),
        crate::Page::Studio => app.global::<crate::Studio>().get_music(),
        _ => false,
    };
    let want = shown && !bgm.is_empty();
    if want && !is_at9 && !settled {
        return;
    }
    let key = if want { format!("{bgm}|{loop_start:?}") } else { String::new() };
    let start = SIM_BGM.with(|s| {
        let mut s = s.borrow_mut();
        if s.0 == key {
            return false;
        }
        // Stop whatever was playing (dropping the player ends its stream).
        *s = (key.clone(), None, want);
        want
    });
    if !start {
        return;
    }
    let weak = app.as_weak();
    std::thread::spawn(move || {
        let src = std::path::PathBuf::from(&bgm);
        let builtin = bgm == DEFAULT_BGM_KEY;
        let is_at9 = builtin || src.extension().is_some_and(|e| e.eq_ignore_ascii_case("at9"));
        let path = if is_at9 {
            Ok(src)
        } else {
            // Whole-song loop when no custom loop start is set (loop start 0).
            let mut h = std::collections::hash_map::DefaultHasher::new();
            std::hash::Hash::hash(&key, &mut h);
            // (tagged with this run's process id, see tasks::clear_stale_temp)
            let dest = std::env::temp_dir().join(format!("vta-sim-bgm-{}-{:x}.at9", std::process::id(), std::hash::Hasher::finish(&h)));
            if dest.is_file() {
                Ok(dest)
            } else {
                build::convert_to_at9(&src, &dest, loop_start, &|_, _| {}).map(|_| dest)
            }
        };
        let temp = if is_at9 { None } else { path.as_ref().ok().cloned() };
        // AT9 plays as it is (the built-in music straight from memory); only other
        // formats are encoded to a temporary AT9 first, to hear its looping.
        let track = if builtin { crate::audio::decode_bytes(DEFAULT_BGM.to_vec()) } else { path.and_then(|p| crate::audio::decode_file(&p)) };
        let _ = slint::invoke_from_event_loop(move || {
            let Some(_app) = weak.upgrade() else { return };
            SIM_BGM.with(|s| {
                let mut s = s.borrow_mut();
                if s.0 != key {
                    return; // muted, locked or changed meanwhile
                }
                s.2 = false;
                // Remember the temporary AT9 (removing the one it replaces).
                if !is_at9 {
                    let made = temp.clone();
                    SIM_TEMP_AT9.with(|t| {
                        let mut t = t.borrow_mut();
                        if let Some(old) = t.take().filter(|o| Some(o) != made.as_ref()) {
                            let _ = std::fs::remove_file(old);
                        }
                        *t = made;
                    });
                }
                if let Ok(track) = track {
                    if let Ok(p) = crate::audio::Player::new(std::sync::Arc::new(track), true) {
                        // the previews follow it as the plugin follows the theme's BGM
                        p.set_tap(true);
                        p.play();
                        s.1 = Some(p);
                    }
                }
            });
        });
    });
}

/// After an asset is picked, turn the simulator to where that asset shows.
fn show_in_simulator(c: &Creator, id: &str) {
    match id {
        "lockpaper.png" => c.set_sim_locked(true),
        "br1.png" | "noNotice.png" | "newNotice.png" | "screen_current.png" | "screen_other.png" => {
            c.set_sim_locked(false);
            c.set_sim_page(0);
        }
        _ if id.starts_with("icon_") => {
            c.set_sim_locked(false);
            let page = SIM_HOME.iter().find(|(_, _, i, ..)| *i == id).map(|(p, ..)| *p).unwrap_or(0);
            c.set_sim_page(page);
        }
        _ => {}
    }
}

fn refresh(app: &AppWindow) {
    let c = app.global::<Creator>();
    let search = c.get_icon_search().to_lowercase();
    let filter = c.get_icon_filter();
    STATE.with(|s| {
        let st = &mut *s.borrow_mut();
        if st.templates.is_empty() {
            for (name, bytes) in TEMPLATE_ICONS {
                st.templates.insert(name.to_string(), image_from_png(bytes));
            }
        }
        // Only the lock wallpaper and home page 1 are required: the previews are
        // made from the simulator unless the user sets their own.
        let main: Vec<AssetSlot> = MAIN_SLOTS
            .iter()
            .filter(|(id, ..)| !FULLY_AUTO.contains(id))
            .map(|(id, l, sp)| slot(st, id, l, sp, !crate::previews::is_preview(id), ""))
            .collect();
        let ready = set_required(&c, &main);
        let ui: Vec<AssetSlot> = UI_SLOTS.iter().map(|(id, l, sp)| slot(st, id, l, sp, false, "")).collect();
        let icons: Vec<AssetSlot> = ICON_INFO.iter().map(|(id, l, g)| slot(st, id, l, "128x128", false, g)).collect();
        let custom = icons.iter().filter(|s| !s.file.is_empty()).count();
        let mut groups: Vec<IconGroup> = Vec::new();
        for g in ["Core System Apps", "Gaming & Social", "System Utilities & Services"] {
            let items: Vec<AssetSlot> = icons
                .iter()
                .filter(|s| s.group == g)
                .filter(|s| search.is_empty() || s.label.to_lowercase().contains(&search) || s.id.to_lowercase().contains(&search))
                .filter(|s| match filter {
                    1 => !s.file.is_empty(),
                    2 => s.file.is_empty(),
                    _ => true,
                })
                .cloned()
                .collect();
            if !items.is_empty() {
                groups.push(IconGroup { name: g.into(), items: ModelRc::new(VecModel::from(items)) });
            }
        }
        let pages: Vec<PageSlot> = st
            .pages
            .clone()
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let (img, info) = thumb(st, &p.src);
                PageSlot {
                    page: i as i32 + 2,
                    file: file_name(&p.src).into(),
                    info: info.into(),
                    thumb: img,
                    has_thumb: true,
                    wave: p.wave,
                    color: p.color.clone().into(),
                    color_value: parse_argb(&p.color),
                }
            })
            .collect();
        let colors: Vec<ColorSlot> = DEFAULT_COLORS
            .iter()
            .filter(|(id, ..)| *id != "m_fontColor")
            .map(|(id, label, group, def)| {
                let hex = st.colors.get(*id).cloned().unwrap_or_else(|| def.to_string());
                ColorSlot { id: (*id).into(), label: (*label).into(), group: (*group).into(), value: parse_argb(&hex), hex: hex.into() }
            })
            .collect();
        let font = st.colors.get("m_fontColor").cloned().unwrap_or_else(|| "ffffffff".into());

        c.set_main_slots(ModelRc::new(VecModel::from(main)));

        c.set_ui_slots(ModelRc::new(VecModel::from(ui)));
        c.set_icons_custom(custom as i32);
        let icon_imgs: HashMap<String, Image> = icons.iter().map(|s| (s.id.to_string(), s.thumb.clone())).collect();
        c.set_icons(ModelRc::new(VecModel::from(icons)));
        c.set_icon_groups(ModelRc::new(VecModel::from(groups)));
        c.set_pages(ModelRc::new(VecModel::from(pages)));
        let (start, bar): (Vec<ColorSlot>, Vec<ColorSlot>) = colors.into_iter().partition(|c| c.group == "Start Screen");
        c.set_colors(ModelRc::new(VecModel::from(start)));
        c.set_bar_colors(ModelRc::new(VecModel::from(bar)));
        c.set_font_color(font.clone().into());
        c.set_font_color_value(parse_argb(&font));
        c.set_use_global_font(st.use_global);
        c.set_dirty(st.dirty);
        c.set_editing(st.editing.is_some());
        c.set_target(st.target.clone().into());
        set_validation(&c, st, ready);

        set_simulator(&c, st, &icon_imgs);
        let sel = c.get_selected_page();
        if sel >= st.pages.len() as i32 {
            c.set_selected_page(st.pages.len() as i32 - 1);
        }

        c.set_has_bgm(!st.bgm.is_empty());
        c.set_bgm_name(file_name(&st.bgm).into());
        let encodes = build::bgm_needs_encoding(&st.bgm);
        c.set_bgm_encodes(encodes);
        c.set_bgm_info(
            if st.bgm.is_empty() {
                "Most audio formats or .at9. Converted to AT9 when you build.".to_string()
            } else if encodes {
                "Converted to AT9 when you build.".to_string()
            } else {
                "AT9: used as it is.".to_string()
            }
            .into(),
        );
    });
}

// ------------------------------------------------- the Home Screen Studio's view of the theme

thread_local! {
    /// Counts plugin edits, so the previews know to pick them up.
    static PLUGIN_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The simulator page's effects.
    static SIM_FX: RefCell<(crate::fx_render::FxStage, i32, u64)> = RefCell::new((Default::default(), -1, 0));
}

/// The theme music's loop as the Vita plays it (None: the theme has no music, or it isn't an AT9
/// yet and the preview hasn't played it).
/// The theme's music file, when it's an AT9 (the timeline shows and plays it).
pub(crate) fn theme_bgm_at9() -> Option<std::path::PathBuf> {
    let bgm = STATE.with(|s| s.borrow().bgm.clone());
    let p = Path::new(&bgm);
    (!bgm.is_empty() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("at9")) && p.is_file()).then(|| p.to_path_buf())
}

pub(crate) fn theme_song_loop() -> Option<vta_core::anim::SongLoop> {
    let bgm = STATE.with(|s| s.borrow().bgm.clone());
    if bgm.is_empty() {
        return None;
    }
    if Path::new(&bgm).extension().is_some_and(|e| e.eq_ignore_ascii_case("at9")) {
        use std::io::Read;
        let mut head = Vec::new();
        std::fs::File::open(&bgm).ok()?.take(64 * 1024).read_to_end(&mut head).ok()?;
        return vta_core::anim::song_loop(&head);
    }
    // (another format: the copy the preview made of it, while it's the one playing)
    SIM_BGM.with(|s| {
        let s = s.borrow();
        s.0.starts_with(&format!("{bgm}|")).then(|| s.1.as_ref().map(|p| p.song_loop())).flatten()
    })
}

/// Where the simulator's music is (seconds, in its loop), while it plays.
pub(crate) fn sim_song_secs() -> Option<f32> {
    SIM_BGM.with(|s| s.borrow().1.as_ref().filter(|p| p.is_playing()).map(|p| p.song_secs() as f32))
}

fn bump_plugin() {
    PLUGIN_GEN.with(|g| g.set(g.get() + 1));
}

pub(crate) fn plugin_gen() -> u64 {
    PLUGIN_GEN.with(|g| g.get())
}

/// The theme's home pages: (page 1..=10, wallpaper file or "", stock wave).
pub(crate) fn home_pages() -> Vec<(u32, String, i32)> {
    STATE.with(|s| {
        let st = s.borrow();
        let first = (1, st.sources.get("br1.png").cloned().unwrap_or_default(), st.page1_wave);
        std::iter::once(first)
            .chain(st.pages.iter().enumerate().map(|(i, p)| (i as u32 + 2, p.src.clone(), p.wave)))
            .collect()
    })
}

/// The theme's own system icon pictures (icon_*.png the user picked): the home screen loads them
/// all at once, for every page.
pub(crate) fn theme_icon_files() -> Vec<String> {
    STATE.with(|s| {
        s.borrow()
            .sources
            .iter()
            .filter(|(k, v)| k.starts_with("icon_") && !v.is_empty())
            .map(|(_, v)| v.clone())
            .collect()
    })
}

pub(crate) fn theme_title(app: &AppWindow) -> String {
    app.global::<Creator>().get_title().to_string()
}

pub(crate) fn plugin<R>(f: impl FnOnce(&PluginData) -> R) -> R {
    STATE.with(|s| f(&s.borrow().plugin))
}

/// Changes the plugin parts (and the pictures they got); the theme is then unsaved.
pub(crate) fn edit_plugin<R>(app: &AppWindow, f: impl FnOnce(&mut PluginData, &mut BTreeMap<String, String>) -> R) -> R {
    let r = STATE.with(|s| {
        let mut st = s.borrow_mut();
        let st = &mut *st;
        f(&mut st.plugin, &mut st.plugin_files)
    });
    bump_plugin();
    mark_dirty(app);
    r
}

/// The plugin parts and the pictures they got, as they are now (the Studio's undo keeps these).
pub(crate) fn plugin_state() -> (PluginData, BTreeMap<String, String>) {
    STATE.with(|s| {
        let s = s.borrow();
        (s.plugin.clone(), s.plugin_files.clone())
    })
}

/// The plugin parts and their pictures put back as they were.
pub(crate) fn set_plugin_state(app: &AppWindow, state: (PluginData, BTreeMap<String, String>)) {
    edit_plugin(app, |p, files| (*p, *files) = state);
}

/// Where a picture the plugin parts name is: one added in this session, else the theme's own.
pub(crate) fn plugin_file(name: &str) -> Option<PathBuf> {
    STATE.with(|s| plugin_file_in(&s.borrow(), name))
}

fn plugin_file_in(st: &State, name: &str) -> Option<PathBuf> {
    if let Some(p) = st.plugin_files.get(name) {
        return Some(PathBuf::from(p));
    }
    st.editing.as_ref().map(|d| d.join(name)).filter(|p| p.is_file())
}

/// What page `page`'s effects take of the Vita's memory (1-based page).
pub(crate) fn page_memory(page: u32) -> vta_core::plugin_memory::PageUse {
    plugin(|p| vta_core::plugin_memory::page_use(p, page, &plugin_file))
}

/// Whether a swipe from page `from` to `to` (1-based) runs short of the Vita's memory (the two
/// pages' pictures don't fit together).
pub(crate) fn swipe_short(from: u32, to: u32) -> bool {
    from != to && !vta_core::plugin_memory::swipe_fits(&page_memory(from), &page_memory(to))
}

/// Page `page`'s effects as the previews show them (`hidden`: effect ids left out). As on the
/// Vita, effects that don't fit in its memory don't show.
pub(crate) fn page_effects_preview(page: u32, hidden: &BTreeSet<i32>) -> Vec<crate::fx_render::StageFx> {
    use crate::fx_render::StageFx;
    let fit = vta_core::plugin_memory::fits(&page_memory(page));
    plugin(|p| {
        vta_core::effects::page_effects(p, page)
            .into_iter()
            .filter(|id| !hidden.contains(id) && fit.contains(id))
            .filter_map(|id| {
                let node = vta_core::effects::effect(p, id)?;
                if let Some(e) = vta_core::effects::Emitter::read(node) {
                    return plugin_file(&e.image).map(|f| StageFx::Particles(e, f));
                }
                if let Some(a) = vta_core::anim::Anim::read(node) {
                    return plugin_file(&a.image).map(|f| StageFx::Anim(a, f));
                }
                if let Some(b) = vta_core::anim::Bars::read(node) {
                    return plugin_file(&b.image).map(|f| StageFx::Bars(b, f));
                }
                let wr = vta_core::effects::child_element(node, "WaveRender")?;
                let fx = vta_core::waverender::read(wr)?;
                Some(StageFx::Wave { id, fx, sky: vta_core::waverender::read_sky(wr) })
            })
            .collect()
    })
}

/// The simulator's effects for this frame (pages are 0-based there). True when they hide the
/// page's stock wave.
/// One frame of the simulator's wave layer: the page's effects and the stock wave, through a
/// page switch as the plugin runs one (fx_render::FxStage, wave::Switch). The stock wave's frame.
fn sim_wave_frame(c: &Creator, dt: f32, target: WaveValues, secs: f32) -> Image {
    let page = c.get_sim_page().max(0);
    // (the stock look has none: a gen no plugin data has)
    let gen = if sim_plugin_look(c) { plugin_gen() } else { u64::MAX };
    let fresh = WAVE_SWITCH.with(|w| w.borrow().is_none());
    SIM_FX.with(|s| {
        let mut s = s.borrow_mut();
        let (stage, at_page, at_gen) = &mut *s;
        if *at_page != page || *at_gen != gen {
            let fx = if gen == u64::MAX { Vec::new() } else { page_effects_preview(page as u32 + 1, &BTreeSet::new()) };
            let short = gen != u64::MAX && *at_page >= 0 && swipe_short(*at_page as u32 + 1, page as u32 + 1);
            stage.set(page, fx, *at_page != page && !fresh, short);
            *at_page = page;
            *at_gen = gen;
        }
        if fresh {
            stage.settle();
        }
        stage.step(dt);
        let hides = stage.hides_wave();
        let (shown, values, gate) = WAVE_SWITCH.with(|w| {
            let mut w = w.borrow_mut();
            let sw = w.get_or_insert_with(|| crate::wave::Switch::new(target, hides));
            sw.step(target, hides, dt);
            (sw.shown(), sw.values(), sw.gate())
        });
        if stage.is_empty() {
            if c.get_sim_fx_on() {
                c.set_sim_fx_on(false);
            }
        } else {
            let f = stage.render(gate);
            c.set_sim_fx_behind_picture(f.behind_picture);
            c.set_sim_fx_behind_icons(f.behind_icons);
            c.set_sim_fx_front(f.front);
            c.set_sim_fx_on(true);
        }
        if shown {
            crate::wave::frame_values(crate::wave::Sim::Creator, values, secs)
        } else {
            Image::default()
        }
    })
}

/// Whether the simulator shows the theme as the plugin draws it (otherwise as a Vita without it).
fn sim_plugin_look(c: &Creator) -> bool {
    c.get_sim_plugin_look() && c.get_sim_uses_plugin()
}

/// The wave values simulator page `page` (0-based) shows: its custom wave with the plugin look,
/// otherwise its stock wave.
fn sim_page_wave(c: &Creator, page: usize) -> WaveValues {
    let custom = if sim_plugin_look(c) { plugin(|p| vta_core::custom_waves::page_values(p, page as u32 + 1)) } else { None };
    custom.unwrap_or_else(|| crate::wave::stock(SIM_WAVES.with(|w| w.borrow().get(page).copied().unwrap_or(DEFAULT_WAVE))))
}

thread_local! {
    /// The music smoothed for the simulator's icon pulse.
    static ICON_SMOOTH: RefCell<crate::music::Smooth> = RefCell::new(crate::music::Smooth::default());
}

/// Shows the simulator's pages with the plugin look or the stock look: with the plugin, a page
/// that hides its picture (`m_hideImage`) shows only its wave and effects.
/// The theme's MusicUI this frame, as the plugin applies it: the icons' size, and the colours the
/// icons and the status bar are multiplied by (white: unchanged).
fn music_ui(p: &PluginData, bands: &crate::music::Bands, smooth: &crate::music::Smooth) -> (f32, [f32; 3], [f32; 3]) {
    use vta_core::plugin_settings as ps;
    // (band, numbers clamped as the plugin's band_attr: -1..10)
    let get = |key: &str| {
        let (band, nums) = ps::music_ui(p, key)?;
        let b = crate::music::Bands::index(&band)?;
        let nums: Vec<f32> = nums.iter().map(|v| v.clamp(-1.0, 10.0)).collect();
        Some((bands.band(b), nums))
    };
    let scale = ps::music_ui(p, "iconPulse")
        .and_then(|(band, n)| Some((crate::music::Bands::index(&band)?, n)))
        .map(|(b, n)| {
            let v = if bands.playing { smooth.band(b) } else { 0.0 };
            1.0 + n.first().copied().unwrap_or(0.0).clamp(-1.0, 10.0).clamp(-0.3, 0.3) * v
        })
        .unwrap_or(1.0);
    let tint = |key: &str| {
        get(key)
            .map(|(v, n)| {
                let k = n.first().copied().unwrap_or(0.0).clamp(0.0, 1.0) * v;
                let c = |i: usize| n.get(i).copied().unwrap_or(1.0).clamp(0.0, 1.0);
                [1.0 + (c(1) - 1.0) * k, 1.0 + (c(2) - 1.0) * k, 1.0 + (c(3) - 1.0) * k]
            })
            .unwrap_or([1.0; 3])
    };
    (scale, tint("iconTint"), tint("statusTint"))
}

/// The theme's MusicUI screenShake at `t` seconds, as the plugin moves the icons: (x, y) in Vita
/// screen pixels. The plugin's rumble: four sines, up to 16 px at full music and sensitivity 1.
fn screen_shake(p: &PluginData, bands: &crate::music::Bands, t: f32) -> (f32, f32) {
    use vta_core::plugin_settings as ps;
    let Some((band, nums)) = ps::music_ui(p, "screenShake") else { return (0.0, 0.0) };
    let Some(b) = crate::music::Bands::index(&band) else { return (0.0, 0.0) };
    let sens = nums.first().copied().unwrap_or(0.5).clamp(0.0, 1.0);
    let a = 16.0 * sens * bands.band(b);
    let t = t % 60.0;
    let tau = std::f32::consts::TAU;
    let x = a * (0.6 * (tau * 13.1 * t).sin() + 0.4 * (tau * 21.7 * t + 1.3).sin());
    let y = a * (0.6 * (tau * 15.3 * t + 0.7).sin() + 0.4 * (tau * 19.9 * t + 2.1).sin());
    (x, y)
}

fn rgb(c: [f32; 3]) -> slint::Color {
    let u = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    slint::Color::from_rgb_u8(u(c[0]), u(c[1]), u(c[2]))
}

/// The theme's MotionDepth: (style 0 off / 1 float / 2 turn / 3 both, strength 0..3).
fn motion_depth(p: &PluginData) -> (i32, i32) {
    use vta_core::plugin_settings as ps;
    let word = |attr: &str, words: &[&str]| {
        ps::setting(p, "MotionDepth", attr).and_then(|v| {
            let v = v.trim().to_string();
            words.iter().position(|w| w.eq_ignore_ascii_case(&v)).or_else(|| v.parse::<usize>().ok().filter(|&n| n < 4))
        })
    };
    // (the element without a style is float, as the plugin reads it)
    let present = ps::setting(p, "MotionDepth", "strength").is_some();
    let style = word("style", &["off", "float", "turn", "both"]).unwrap_or(if present { 1 } else { 0 });
    let strength = word("strength", &["subtle", "normal", "strong", "max"]).unwrap_or(1);
    (style as i32, strength as i32)
}

fn apply_sim_look(c: &Creator, st: &State) {
    let p = &st.plugin;
    let uses = !p.is_empty();
    let (style, strength) = motion_depth(p);
    c.set_sim_depth_style(style);
    c.set_sim_depth_strength(strength);
    if c.get_sim_uses_plugin() != uses {
        c.set_sim_uses_plugin(uses);
    }
    let look = c.get_sim_plugin_look() && uses;
    let (pages, bubbles) = look_models(c, st, look);
    c.set_sim_pages(pages);
    c.set_sim_bubbles(bubbles);
    crate::home3d::set_anims(vta_core::home_anim::HomeAnims::from(p));
    c.set_sim_app_anim(crate::home3d::has_app_anim());
    SIM_LOOK_KEY.with(|k| k.set(Some((plugin_gen(), look))));
}

/// The simulator's pages and bubbles in the stock look or the plugin's (`look`): with the plugin,
/// a page that hides its picture shows only its wave and effects, and the system apps show the
/// theme's own icons. New models; the simulator's own are left as they are.
fn look_models(c: &Creator, st: &State, look: bool) -> (ModelRc<Image>, ModelRc<SimBubble>) {
    let p = &st.plugin;
    let pages: Vec<Image> = SIM_PAGE_IMGS.with(|imgs| {
        imgs.borrow()
            .iter()
            .enumerate()
            .map(|(i, img)| if look && hides_picture(p, i as u32 + 1) { Image::default() } else { img.clone() })
            .collect()
    });
    // the theme's own Welcome Park and PS Store icons (system icons, with the plugin)
    let (welcome, store) = stock_icons();
    let src = c.get_sim_bubbles();
    let mut bubbles: Vec<SimBubble> = src.iter().collect();
    for b in bubbles.iter_mut() {
        let (tag, stock) = match b.kind {
            2 => ("m_welcomePark", &welcome),
            3 => ("m_store", &store),
            _ => continue,
        };
        let own = look
            .then(|| vta_core::plugin_settings::system_icon(p, tag))
            .flatten()
            .and_then(|f| plugin_file_in(st, &f))
            .and_then(|f| image::open(f).ok())
            .map(|img| {
                let rgba = img.to_rgba8();
                let flat = Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(rgba.as_raw(), rgba.width(), rgba.height()));
                (crate::sim_art::sphere(&flat), flat)
            });
        (b.icon, b.flat) = own.unwrap_or_else(|| (stock.1.clone(), stock.0.clone()));
    }
    (ModelRc::new(VecModel::from(pages)), ModelRc::new(VecModel::from(bubbles)))
}

/// What the previews are made from in one look: the simulator's pages and bubbles, and with the
/// plugin, home page 1's effects and wave (None: the theme doesn't use the plugin).
pub(crate) struct PreviewLook {
    pub pages: ModelRc<Image>,
    pub bubbles: ModelRc<SimBubble>,
    pub plugin: Option<(Vec<crate::fx_render::StageFx>, WaveValues)>,
    pub depth: (i32, i32),
}

pub(crate) fn preview_look(c: &Creator, look: bool) -> Option<PreviewLook> {
    STATE.with(|s| {
        let st = s.borrow();
        let uses = !st.plugin.is_empty();
        if look && !uses {
            return None;
        }
        let (pages, bubbles) = look_models(c, &st, look);
        let plugin = look.then(|| {
            let wave = vta_core::custom_waves::page_values(&st.plugin, 1).unwrap_or_else(|| crate::wave::stock(st.page1_wave));
            (page_effects_preview(1, &BTreeSet::new()), wave)
        });
        let depth = if look { motion_depth(&st.plugin) } else { (0, 0) };
        Some(PreviewLook { pages, bubbles, plugin, depth })
    })
}

/// Background `page` (1..=10) has `m_hideImage` on.
pub(crate) fn hides_picture(p: &PluginData, page: u32) -> bool {
    p.backgrounds.get(&page).is_some_and(|kids| {
        kids.iter().any(|k| matches!(k, XmlNode::Element { name, text, .. } if name == "m_hideImage" && text.trim().parse::<i32>().is_ok_and(|v| v != 0)))
    })
}

pub(crate) fn mark_dirty(app: &AppWindow) {
    STATE.with(|s| s.borrow_mut().dirty = true);
    app.global::<Creator>().set_dirty(true);
}

fn reset(app: &AppWindow) {
    STATE.with(|s| {
        let mut st = s.borrow_mut();
        let templates = std::mem::take(&mut st.templates);
        *st = State { use_global: true, page1_wave: DEFAULT_WAVE, templates, ..Default::default() };
        st.colors = DEFAULT_COLORS.iter().map(|(id, _, _, v)| (id.to_string(), v.to_string())).collect();
    });
    bump_plugin();
    let c = app.global::<Creator>();
    c.set_tab(0);
    // Like the console, the simulator wakes on the lock screen.
    c.set_sim_page(0);
    c.set_sim_locked(true);
    c.set_sim_open_apps(ModelRc::default());
    c.set_selected_page(-1);
    c.set_icon_search("".into());
    c.set_icon_filter(0);
    c.set_ai_available(cfg!(feature = "icon-ai"));
}

/// Start a new theme (v2: title "My New Theme", author from settings).
pub fn new_theme(app: &AppWindow, settings: &SharedSettings) {
    reset(app);
    STATE.with(|s| s.borrow_mut().target = "a new folder in your theme library".into());
    let c = app.global::<Creator>();
    c.set_title("My New Theme".into());
    c.set_author(settings.borrow().str_or("default_author", "Your Name").into());
    c.set_version("01.00".into());
    c.set_loop_start("0".into());
    refresh(app);
    app.global::<Shell>().set_page(crate::Page::Creator);
}

/// Load a library theme into the creator (v2 `load_theme_data_into_creator`).
pub fn edit_theme(app: &AppWindow, theme: &LibraryTheme) {
    reset(app);
    let data = &theme.data;
    STATE.with(|s| {
        let mut st = s.borrow_mut();
        st.editing = Some(theme.path.clone());
        st.target = theme.path.display().to_string();
        for (id, rel) in &data.assets {
            let full = theme.path.join(rel);
            if !full.exists() {
                continue;
            }
            let full = full.to_string_lossy().into_owned();
            if id == "bgm.at9" {
                st.bgm = full;
            } else if crate::previews::is_preview(id) {
                // The user's own preview stays (one they picked, or one that came
                // with the theme); one this app made from the simulator is remade.
                let made = crate::previews::made_by_app(Path::new(&full));
                if !FULLY_AUTO.contains(&id.as_str()) && made != Some(true) {
                    if made.is_none() {
                        st.unsure.insert(id.clone(), full.clone());
                    }
                    st.custom_previews.insert(id.clone());
                    st.sources.insert(id.clone(), full);
                } else {
                    st.auto_existing.insert(id.clone(), full);
                }
            } else if !id.starts_with("tbr") && !(id.starts_with("br") && id != "br1.png") {
                st.sources.insert(id.clone(), full);
            }
        }
        // Colours: v2 took page 1's font colour as the global/page-1 colour.
        for (id, hex) in &data.colors {
            st.colors.insert(id.clone(), normalise_hex(hex));
        }
        let first = data
            .page_colors
            .get("br1_color")
            .map(|c| normalise_hex(c))
            .unwrap_or_else(|| st.colors.get("m_fontColor").cloned().unwrap_or_else(|| "ffffffff".into()));
        st.colors.insert("m_fontColor".into(), first.clone());
        let mut all_same = true;
        // Pages 2..10 must be contiguous (v2 cascade-cleared after a gap).
        for i in 2..=10 {
            let Some(rel) = data.assets.get(&format!("br{i}.png")) else { break };
            let full = theme.path.join(rel);
            if !full.exists() {
                break;
            }
            let wave = data.page_waves.get(&format!("br{i}_wave")).and_then(|w| w.trim().parse().ok()).unwrap_or(12);
            let color = data.page_colors.get(&format!("br{i}_color")).map(|c| normalise_hex(c)).unwrap_or_else(|| first.clone());
            if color != first {
                all_same = false;
            }
            st.pages.push(Page { src: full.to_string_lossy().into_owned(), wave, color });
        }
        st.use_global = all_same;
        st.page1_wave = data.page_waves.get("br1_wave").and_then(|w| w.trim().parse().ok()).unwrap_or(12);
        st.plugin = data.plugin.clone();
    });
    bump_plugin();
    let c = app.global::<Creator>();
    c.set_title(data.title.clone().unwrap_or_default().into());
    c.set_author(data.author.clone().unwrap_or_default().into());
    c.set_version(data.version.clone().unwrap_or_else(|| "01.00".into()).into());
    c.set_loop_start("0".into());
    refresh(app);
    app.global::<Shell>().set_page(crate::Page::Creator);
}

pub(crate) fn pick_image(title: &str) -> Option<String> {
    rfd::FileDialog::new()
        .set_title(title)
        .add_filter("Images", &crate::platform::any_case(&["png", "jpg", "jpeg"]))
        .pick_file()
        .map(|p| p.to_string_lossy().into_owned())
}

fn build(app: &AppWindow, library: &SharedLibrary) {
    // Previews without the user's own image are made from the simulator first.
    let page1_wave = STATE.with(|s| s.borrow().page1_wave);
    let (weak, library) = (app.as_weak(), library.clone());
    crate::previews::render(app, page1_wave, move |result| {
        let Some(app) = weak.upgrade() else { return };
        match result {
            Ok(r) => build_with(&app, &library, Some(r)),
            Err(e) => dialogs::message(&app, DialogIcon::Error, "Build Error", &e),
        }
    });
}

fn build_with(app: &AppWindow, library: &SharedLibrary, rendered: Option<crate::previews::Rendered>) {
    let c = app.global::<Creator>();
    let mut thumb_err: Option<String> = None;
    let input = STATE.with(|s| {
        let st = s.borrow();
        let mut input = BuildInput {
            title: c.get_title().to_string(),
            author: c.get_author().to_string(),
            version: c.get_version().to_string(),
            sources: st.sources.clone(),
            bgm: st.bgm.clone(),
            bgm_loop_start: c.get_loop_start().trim().parse().ok(),
            colors: st.colors.clone(),
            use_global_font_color: st.use_global,
            plugin: Some(st.plugin.clone()),
            ..Default::default()
        };
        // The theme's pictures with the plugin's look, which Settings shows when the plugin is
        // on (the stock ones above stay for a Vita without it). Remade with every save; a theme
        // that no longer uses the plugin drops them.
        let mut plugin = st.plugin.clone();
        let mut made: BTreeMap<String, String> = BTreeMap::new();
        // The icons on the made thumbnails: six of the theme's own (where set, else the
        // default look), loaded once for the stock and the plugin-look thumbnail.
        let auto_thumb = !st.custom_previews.contains("preview_thumbnail.png");
        let icons: Vec<image::DynamicImage> = if auto_thumb {
            crate::previews::THUMB_ICONS
                .iter()
                .filter_map(|id| match st.sources.get(*id).filter(|p| !p.is_empty()) {
                    Some(p) => image::open(p).ok(),
                    None => default_icon_bytes(id).and_then(|b| image::load_from_memory(b).ok()),
                })
                .collect()
        } else {
            Vec::new()
        };
        if let Some(pr) = rendered.as_ref().and_then(|r| r.plugin.as_ref()).filter(|_| !plugin.is_empty()) {
            use vta_core::plugin_settings::PREVIEW_FILES;
            let [(thumb_tag, thumb_file), (home_tag, home_file), (lock_tag, lock_file)] = PREVIEW_FILES;
            // (made the way the stock ones are: their sizes, as palette PNGs)
            let mut conv = |src: &Path, file: &str, size: (u32, u32)| {
                let out = crate::previews::temp_dir().join(file);
                match build::convert_image(src, &out, size) {
                    Ok(()) => {
                        made.insert(file.into(), out.to_string_lossy().into_owned());
                        true
                    }
                    Err(e) => {
                        thumb_err = Some(e);
                        false
                    }
                }
            };
            let mut files: Vec<(&str, &str)> = Vec::new();
            if conv(&pr.home, home_file, (480, 272)) {
                files.push((home_tag, home_file));
            }
            if conv(&pr.lock, lock_file, (480, 272)) {
                files.push((lock_tag, lock_file));
            }
            // (a thumbnail the user set themselves already stands for the theme: Settings keeps
            // showing it, plugin or not; only the automatic one gets a plugin-look copy)
            if auto_thumb {
                match crate::previews::thumbnail_named(Some(&pr.page), &icons, "plugin_thumb.png") {
                    Ok(t) => {
                        if conv(&t, thumb_file, (226, 128)) {
                            files.insert(0, (thumb_tag, thumb_file));
                        }
                    }
                    Err(e) => thumb_err = Some(e),
                }
            }
            vta_core::plugin_settings::set_previews(&mut plugin, &files);
        } else {
            vta_core::plugin_settings::set_previews(&mut plugin, &[]);
        }
        // (only the pictures the plugin parts still use)
        let used: BTreeSet<String> = vta_core::plugin_settings::used_files(&plugin).into_iter().collect();
        input.plugin_files = st.plugin_files.iter().chain(made.iter()).filter(|(k, _)| used.contains(*k)).map(|(k, v)| (k.clone(), v.clone())).collect();
        input.plugin = Some(plugin);
        if let Some(r) = &rendered {
            for (id, src) in [("preview_livearea.png", &r.home), ("preview_lockscreen.png", &r.lock)] {
                input.sources.insert(id.to_string(), src.to_string_lossy().into_owned());
            }
        }
        // The thumbnail: home page 1 with those six icons.
        if auto_thumb {
            let wall = st.sources.get("br1.png").filter(|p| !p.is_empty()).map(PathBuf::from);
            match crate::previews::thumbnail(wall.as_deref(), &icons) {
                Ok(t) => {
                    input.sources.insert("preview_thumbnail.png".into(), t.to_string_lossy().into_owned());
                }
                Err(e) => thumb_err = Some(e),
            }
        }
        input.page_waves.insert(1, st.page1_wave.to_string());
        for (i, p) in st.pages.iter().enumerate() {
            let n = i as u32 + 2;
            input.sources.insert(format!("br{n}.png"), p.src.clone());
            input.page_waves.insert(n, p.wave.to_string());
            input.page_colors.insert(n, p.color.clone());
        }
        input
    });
    if let Some(e) = thumb_err {
        return dialogs::message(app, DialogIcon::Error, "Build Error", &e);
    }
    let errors = build::validate(&input);
    if !errors.is_empty() {
        return dialogs::message(app, DialogIcon::Warning, "Validation Error", &errors.join("\n\n"));
    }
    let editing = STATE.with(|s| s.borrow().editing.clone());
    let root = library.borrow().root.clone();
    let title = input.title.clone();
    let cancel = dialogs::progress_start(app, &format!("Building '{title}'…"), false);
    let _ = cancel;
    let weak = app.as_weak();
    let busy = crate::tasks::begin(format!("Saving '{title}'"));
    std::thread::spawn(move || {
        let _busy = busy;
        let w2 = weak.clone();
        let progress = move |done: usize, total: usize, label: &str| {
            dialogs::progress_update(&w2, done as f32 / total.max(1) as f32, label.to_string());
        };
        // Written into a working folder and only then put in place (vta_core::txn),
        // so a save cut off part-way never leaves a half-written theme: the
        // theme stays as it was before, or the next start finishes the save.
        let result = (|| -> Result<(Vec<String>, PathBuf), String> {
            match &editing {
                Some(dest) => {
                    let stage = vta_core::txn::begin_replace(dest)?;
                    // The stage is a copy of the theme: its own files are used from
                    // there, so the build sees them as the theme's own (e.g. keeps
                    // the BGM's name) exactly as when it wrote in place.
                    let mut input = input;
                    let to_stage = |p: &mut String| {
                        if let Ok(rel) = Path::new(p.as_str()).strip_prefix(dest) {
                            *p = stage.join(rel).to_string_lossy().into_owned();
                        }
                    };
                    input.sources.values_mut().for_each(to_stage);
                    to_stage(&mut input.bgm);
                    let warnings = build::build_theme(&stage, &input, &progress).inspect_err(|_| vta_core::txn::discard(&stage))?;
                    vta_core::txn::commit_replace(dest, &stage)?;
                    Ok((warnings, dest.clone()))
                }
                None => {
                    let work = vta_core::txn::new_dir(&root).map_err(|e| e.to_string())?;
                    let warnings = build::build_theme(&work, &input, &progress).inspect_err(|_| vta_core::txn::discard(&work))?;
                    let dest = vta_core::txn::commit_new(&root, &work).inspect_err(|_| vta_core::txn::discard(&work))?;
                    Ok((warnings, dest))
                }
            }
        })();
        let _ = weak.upgrade_in_event_loop(move |app| {
            dialogs::progress_close(&app);
            match result {
                Ok((warnings, dest)) => {
                    STATE.with(|s| {
                        let mut st = s.borrow_mut();
                        st.dirty = false;
                        st.editing = Some(dest.clone());
                        st.thumbs.clear();
                        // Files of the theme now go by the names the saved
                        // theme.xml gives them (an imported theme's notice2.png is
                        // newNotice.png now, and the old name is gone): point the
                        // creator's sources at those, so the next save finds them.
                        let saved = vta_core::theme::parse_theme_xml(&dest.join("theme.xml"));
                        let now_at = |id: &str| saved.assets.get(id).map(|rel| dest.join(rel)).filter(|p| p.is_file());
                        let inside = |p: &str| !p.is_empty() && Path::new(p).starts_with(&dest);
                        let ids: Vec<String> = st.sources.iter().filter(|(_, p)| inside(p)).map(|(id, _)| id.clone()).collect();
                        for id in ids {
                            if let Some(p) = now_at(&id) {
                                st.sources.insert(id, p.to_string_lossy().into_owned());
                            }
                        }
                        if inside(&st.bgm) {
                            if let Some(p) = now_at("bgm.at9") {
                                st.bgm = p.to_string_lossy().into_owned();
                            }
                        }
                        for (i, page) in st.pages.iter_mut().enumerate() {
                            if inside(&page.src) {
                                if let Some(p) = now_at(&format!("br{}.png", i + 2)) {
                                    page.src = p.to_string_lossy().into_owned();
                                }
                            }
                        }
                        crate::previews::record(&dest, &st.custom_previews);
                        for id in crate::previews::PREVIEW_IDS {
                            if !st.custom_previews.contains(id) {
                                st.auto_existing.insert(id.to_string(), dest.join(id).to_string_lossy().into_owned());
                            }
                        }
                    });
                    crate::library_actions::with_state(|lib| {
                        rescan(&app, lib);
                        let idx = lib.borrow().visible.iter().position(|&i| lib.borrow().all[i].path == dest);
                        if let Some(i) = idx {
                            select(&app, lib, i as i32);
                        }
                    });
                    app.global::<Shell>().set_page(crate::Page::Library);
                    let mut text = format!("Theme '{title}' saved successfully!");
                    if !warnings.is_empty() {
                        text.push_str(&format!("\n\n{}", warnings.join("\n\n")));
                    }
                    crate::notify_done(&app);
                    let icon = if warnings.is_empty() { DialogIcon::Success } else { DialogIcon::Warning };
                    dialogs::message(&app, icon, "Success", &text);
                }
                Err(e) => dialogs::message(&app, DialogIcon::Error, "Build Error", &e),
            }
        });
    });
}

/// Before something replaces what is in the creator (New Theme, Edit Theme):
/// asks first when it has unsaved changes - a new theme in progress, or edits
/// to an existing theme not yet saved. (Just switching pages keeps the work.)
pub fn leave(app: &AppWindow, then: impl FnOnce(&AppWindow) + 'static) {
    if let Some(what) = unsaved(app) {
        let text = format!("{what} Continuing will discard {}.", if STATE.with(|s| s.borrow().editing.is_some()) { "them" } else { "it" });
        dialogs::confirm(app, DialogIcon::Warning, "Discard unsaved changes?", &text, "Discard", true, move |app| {
            STATE.with(|s| s.borrow_mut().dirty = false);
            then(app);
        });
    } else {
        then(app);
    }
}

/// What the AI icon generator needs (v2 `open_icon_generator`): the title, the
/// theme's wallpapers (lock screen + home pages, each picture once) and every
/// colour set in the creator (AARRGGBB).
pub fn icon_generator_inputs(app: &AppWindow) -> (String, Vec<PathBuf>, Vec<String>) {
    let title = app.global::<Creator>().get_title().to_string();
    STATE.with(|s| {
        let st = s.borrow();
        let mut paths: Vec<String> = Vec::new();
        for id in ["lockpaper.png", "br1.png"] {
            if let Some(p) = st.sources.get(id).filter(|p| !p.is_empty()) {
                paths.push(p.clone());
            }
        }
        paths.extend(st.pages.iter().map(|p| p.src.clone()));
        let mut seen = std::collections::HashSet::new();
        let wallpapers: Vec<PathBuf> = paths
            .into_iter()
            .filter(|p| Path::new(p).is_file())
            .filter(|p| seen.insert(vta_core::paths::normcase(&vta_core::paths::normpath(Path::new(p)))))
            .map(PathBuf::from)
            .collect();
        let mut colors: Vec<String> = st.colors.values().cloned().collect();
        colors.extend(st.pages.iter().map(|p| p.color.clone()));
        (title, wallpapers, colors)
    })
}

/// "Use Generated Icons": put the generated icons into the icon slots.
pub fn use_generated_icons(app: &AppWindow, icons: &BTreeMap<String, PathBuf>) {
    STATE.with(|s| {
        let mut st = s.borrow_mut();
        for (name, path) in icons {
            st.sources.insert(name.clone(), path.to_string_lossy().into_owned());
        }
        st.dirty = true;
    });
    refresh(app);
}

/// Source files currently used by the creator (to know which generated sets are still needed).
pub fn used_sources() -> Vec<PathBuf> {
    STATE.with(|s| s.borrow().sources.values().map(PathBuf::from).collect())
}

pub fn is_dirty() -> bool {
    STATE.with(|s| s.borrow().dirty)
}

/// What unsaved work the creator holds, in a sentence (None if nothing): a new
/// theme in progress, or edits to an existing theme not yet saved.
pub fn unsaved(app: &AppWindow) -> Option<String> {
    let (dirty, editing) = STATE.with(|s| (s.borrow().dirty, s.borrow().editing.is_some()));
    if !dirty {
        return None;
    }
    let title = app.global::<Creator>().get_title().to_string();
    let name = if title.trim().is_empty() { String::new() } else { format!(" '{title}'") };
    Some(if editing {
        format!("Your changes to{name} haven't been saved.")
    } else {
        format!("The new theme{name} hasn't been saved.")
    })
}

fn open_color_picker(app: &AppWindow, id: &str) {
    let (hex, label) = STATE.with(|s| {
        let st = s.borrow();
        if let Some(n) = id.strip_prefix("br").and_then(|r| r.strip_suffix("_color")).and_then(|n| n.parse::<usize>().ok()) {
            (st.pages.get(n - 2).map(|p| p.color.clone()).unwrap_or_else(|| "ffffffff".into()), format!("Home Page {n} Font Color"))
        } else {
            let label = DEFAULT_COLORS.iter().find(|(c, ..)| *c == id).map(|(_, l, ..)| l.to_string()).unwrap_or_default();
            (st.colors.get(id).cloned().unwrap_or_else(|| "ffffffff".into()), label)
        }
    });
    STATE.with(|s| s.borrow_mut().picking = Some(id.to_string()));
    let p = app.global::<ColorPicker>();
    set_picker_hex(app, &hex);
    p.set_title(label.into());
    p.set_has_alpha(true);
    p.set_open(true);
}

/// Opens the colour picker for a studio colour (no alpha); Apply hands it to
/// `studio_view::colour_picked` with `key`.
pub fn pick_studio_colour(app: &AppWindow, key: &str, title: &str, c: slint::Color) {
    STATE.with(|s| s.borrow_mut().picking = Some(format!("{STUDIO_PICK}{key}")));
    let p = app.global::<ColorPicker>();
    set_picker_hex(app, &format!("ff{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue()));
    p.set_title(title.into());
    p.set_has_alpha(false);
    p.set_open(true);
}

/// What a studio colour's picking id starts with.
const STUDIO_PICK: &str = "studio:";

fn set_picker_hex(app: &AppWindow, hex: &str) {
    let p = app.global::<ColorPicker>();
    let h = normalise_hex(hex);
    if let Ok(v) = u32::from_str_radix(&h, 16) {
        if h.len() == 8 {
            p.set_a((v >> 24) as f32);
            p.set_r(((v >> 16) & 0xff) as f32);
            p.set_g(((v >> 8) & 0xff) as f32);
            p.set_b((v & 0xff) as f32);
        }
    }
    p.set_hex(h.into());
}

fn picker_hex(app: &AppWindow) -> String {
    let p = app.global::<ColorPicker>();
    let c = |v: f32| v.round().clamp(0.0, 255.0) as u8;
    format!("{:02x}{:02x}{:02x}{:02x}", c(p.get_a()), c(p.get_r()), c(p.get_g()), c(p.get_b()))
}

pub fn wire(app: &AppWindow, library: &SharedLibrary, settings: &SharedSettings) {
    let c = app.global::<Creator>();
    let a = app.as_weak();
    c.on_edited(move || {
        let app = a.unwrap();
        mark_dirty(&app);
        // Title, author and version count toward the essentials as they are typed.
        let c = app.global::<Creator>();
        clamp_names(&c);
        let main: Vec<AssetSlot> = c.get_main_slots().iter().collect();
        let ready = set_required(&c, &main);
        STATE.with(|s| set_validation(&c, &s.borrow(), ready));
    });

    crate::home3d::install(&c);
    c.on_sim_tilt(|hover, x, y| crate::wave::set_tilt(crate::wave::Sim::Creator, hover.then_some((x, y))));
    let a = app.as_weak();
    // (the creator's sim sounds unless muted; the Studio's while its Music button is on, as its BGM)
    c.on_sim_sound(move |name| {
        let Some(app) = a.upgrade() else { return };
        let on = match app.global::<Shell>().get_page() {
            crate::Page::Studio => app.global::<crate::Studio>().get_music(),
            _ => !app.global::<Creator>().get_sim_muted(),
        };
        if on {
            crate::audio::play_sim_sound(&name);
        }
    });
    // Open apps in the simulator (shown in its info bar), oldest first. Like the
    // console, at most 6 stay open: opening a 7th closes the oldest.
    const MAX_OPEN_APPS: usize = 6;
    let a = app.as_weak();
    c.on_sim_app_opened(move |i| {
        let Some(app) = a.upgrade() else { return };
        let c = app.global::<Creator>();
        let mut open: Vec<i32> = c.get_sim_open_apps().iter().filter(|&x| x != i).collect();
        open.push(i);
        while open.len() > MAX_OPEN_APPS {
            open.remove(0);
        }
        c.set_sim_open_apps(ModelRc::new(VecModel::from(open)));
    });
    let a = app.as_weak();
    c.on_sim_app_closed(move |i| {
        let Some(app) = a.upgrade() else { return };
        let c = app.global::<Creator>();
        let open: Vec<i32> = c.get_sim_open_apps().iter().filter(|&x| x != i).collect();
        c.set_sim_open_apps(ModelRc::new(VecModel::from(open)));
    });
    // A tapped bubble spins into its LiveArea: render its 3D spin frames now.
    let a = app.as_weak();
    c.on_sim_launch(move |i| {
        let Some(app) = a.upgrade() else { return };
        let c = app.global::<Creator>();
        // Pre-rendered in the background when the theme loaded; only if that
        // hasn't finished yet is it rendered here.
        let frames = SIM_SPIN.with(|s| s.borrow().get(&(i as usize)).cloned()).unwrap_or_else(|| {
            let icon = SIM_FLAT.with(|f| f.borrow().get(i.max(0) as usize).cloned().unwrap_or_default());
            crate::sim_art::spin_frames(&icon, SPIN_FRAMES, 540.0)
        });
        c.set_sim_spin_frames(ModelRc::new(VecModel::from(frames)));
    });

    // The simulator's background wave and effects: 60 fps, like the Vita's home screen, while
    // the creator shows it; switches page as the Vita does with the plugin (sim_wave_frame).
    let a = app.as_weak();
    let started = std::time::Instant::now();
    let last = std::cell::Cell::new(std::time::Instant::now());
    let wave_timer = slint::Timer::default();
    wave_timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(16), move || {
        let Some(app) = a.upgrade() else { return };
        let now = std::time::Instant::now();
        let dt = (now - last.replace(now)).as_secs_f32().min(0.1);
        sync_sim_bgm(&app);
        let c = app.global::<Creator>();
        let (mx, my) = crate::wave::motion(crate::wave::Sim::Creator);
        c.set_sim_motion_x(mx);
        c.set_sim_motion_y(my);
        // MusicUI: the icons and the status bar follow the music (either preview's)
        let bands = crate::music::bands();
        // (the icons' size follows the music smoothed, as the plugin: no jitter)
        let smooth = ICON_SMOOTH.with(|m| {
            let mut m = m.borrow_mut();
            m.update(bands.playing.then_some(&bands), dt);
            *m
        });
        let (scale, icon, status) = STATE.with(|s| music_ui(&s.borrow().plugin, &bands, &smooth));
        c.set_sim_mu_scale(scale);
        c.set_sim_mu_icon(rgb(icon));
        c.set_sim_mu_status(rgb(status));
        let (sx, sy) = STATE.with(|s| screen_shake(&s.borrow().plugin, &bands, started.elapsed().as_secs_f32()));
        c.set_sim_shake_x(sx);
        c.set_sim_shake_y(sy);
        let look = (plugin_gen(), sim_plugin_look(&c));
        if SIM_LOOK_KEY.with(|k| k.get()) != Some(look) {
            STATE.with(|s| apply_sim_look(&c, &s.borrow()));
        }
        let target = sim_page_wave(&c, c.get_sim_page().max(0) as usize);
        let page = c.get_sim_page().max(0) as u32 + 1;
        let binds = if sim_plugin_look(&c) { plugin(|p| vta_core::custom_waves::page_music(p, page)) } else { Vec::new() };
        crate::wave::set_music(crate::wave::Sim::Creator, binds);
        if app.global::<Shell>().get_page() != crate::Page::Creator || c.get_sim_locked() {
            // Behind the lock screen (or away from the creator) the home wave is
            // simply the page's wave: unlocking or coming back shows it as it
            // is, not morphing in from another one.
            WAVE_SWITCH.with(|w| *w.borrow_mut() = None);
            return;
        }
        let wave = sim_wave_frame(&c, dt, target, started.elapsed().as_secs_f32());
        c.set_sim_wave(wave);
    });
    WAVE_TIMER.with(|slot| *slot.borrow_mut() = Some(wave_timer));

    // The simulator's clock follows local time.
    tick_clock(&c);
    let a = app.as_weak();
    let clock = slint::Timer::default();
    clock.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(10), move || {
        if let Some(app) = a.upgrade() {
            tick_clock(&app.global::<Creator>());
        }
    });
    CLOCK_TIMER.with(|slot| *slot.borrow_mut() = Some(clock));
    let a = app.as_weak();
    c.on_browse(move |id| {
        let app = a.unwrap();
        if let Some(p) = pick_image(&format!("Select {id}")) {
            STATE.with(|s| {
                let mut st = s.borrow_mut();
                // A preview the user picks is theirs: it is kept, not remade.
                if crate::previews::is_preview(&id) {
                    st.custom_previews.insert(id.to_string());
                    st.unsure.remove(id.as_str());
                }
                st.sources.insert(id.to_string(), p);
            });
            show_in_simulator(&app.global::<Creator>(), &id);
            mark_dirty(&app);
            refresh(&app);
        }
    });
    let a = app.as_weak();
    c.on_set_preview_auto(move |id, auto| {
        // A preview that came with the theme (not known to be made here): made from the
        // simulator for this theme after all, or kept as the user's own again.
        let app = a.unwrap();
        STATE.with(|s| {
            let mut st = s.borrow_mut();
            let Some(file) = st.unsure.get(id.as_str()).cloned() else { return };
            if auto {
                st.custom_previews.remove(id.as_str());
                st.sources.remove(id.as_str());
                st.auto_existing.insert(id.to_string(), file);
            } else {
                st.custom_previews.insert(id.to_string());
                st.sources.insert(id.to_string(), file);
            }
        });
        mark_dirty(&app);
        refresh(&app);
    });
    let a = app.as_weak();
    c.on_clear(move |id| {
        let app = a.unwrap();
        STATE.with(|s| {
            let mut st = s.borrow_mut();
            st.sources.remove(id.as_str());
            // Clearing a preview hands it back to the simulator.
            st.custom_previews.remove(id.as_str());
            st.unsure.remove(id.as_str());
        });
        mark_dirty(&app);
        refresh(&app);
    });
    let a = app.as_weak();
    c.on_add_page(move || {
        let app = a.unwrap();
        let n = STATE.with(|s| s.borrow().pages.len()) + 2;
        if n > 10 {
            return;
        }
        if let Some(p) = pick_image(&format!("Select Home Page {n}")) {
            STATE.with(|s| {
                let mut st = s.borrow_mut();
                let color = st.colors.get("m_fontColor").cloned().unwrap_or_else(|| "ffffffff".into());
                st.pages.push(Page { src: p, wave: DEFAULT_WAVE, color });
            });
            app.global::<Creator>().set_selected_page(n as i32 - 2);
            mark_dirty(&app);
            refresh(&app);
            let c = app.global::<Creator>();
            c.set_sim_locked(false);
            c.set_sim_page(n as i32 - 1);
        }
    });
    let a = app.as_weak();
    c.on_browse_page(move |page| {
        let app = a.unwrap();
        if let Some(p) = pick_image(&format!("Select Home Page {page}")) {
            STATE.with(|s| {
                if let Some(pg) = s.borrow_mut().pages.get_mut(page as usize - 2) {
                    pg.src = p;
                }
            });
            mark_dirty(&app);
            refresh(&app);
            let c = app.global::<Creator>();
            c.set_sim_locked(false);
            c.set_sim_page(page - 1);
        }
    });
    let a = app.as_weak();
    c.on_remove_page(move |page| {
        let app = a.unwrap();
        // As in v2: clearing a page also clears every page after it (pages must
        // stay contiguous; v2 cascade-cleared the later page inputs).
        STATE.with(|s| {
            let mut st = s.borrow_mut();
            st.pages.truncate(page as usize - 2);
            // the removed pages' plugin parts go with them
            for n in page as u32..=10 {
                for id in vta_core::effects::page_effects(&st.plugin, n) {
                    vta_core::effects::remove_effect(&mut st.plugin, n, id);
                }
                st.plugin.backgrounds.remove(&n);
            }
        });
        bump_plugin();
        mark_dirty(&app);
        refresh(&app);
    });
    let a = app.as_weak();
    c.on_set_wave(move |page, wave| {
        let app = a.unwrap();
        STATE.with(|s| {
            let mut st = s.borrow_mut();
            if page == 1 {
                st.page1_wave = wave;
            } else if let Some(pg) = st.pages.get_mut(page as usize - 2) {
                pg.wave = wave;
            }
        });
        mark_dirty(&app);
        refresh(&app);
        // Show the page whose wave changed, so the new wave is visible.
        let c = app.global::<Creator>();
        c.set_sim_locked(false);
        c.set_sim_page(page - 1);
    });
    let a = app.as_weak();
    c.on_global_font_toggled(move |on| {
        let app = a.unwrap();
        STATE.with(|s| s.borrow_mut().use_global = on);
        mark_dirty(&app);
        refresh(&app);
    });
    let a = app.as_weak();
    c.on_icon_filter_changed(move || refresh(&a.unwrap()));
    let a = app.as_weak();
    c.on_pick_color(move |id| open_color_picker(&a.unwrap(), &id));
    let a = app.as_weak();
    c.on_browse_bgm(move || {
        let app = a.unwrap();
        if let Some(p) = crate::platform::pick_audio("Select Audio File") {
            STATE.with(|s| s.borrow_mut().bgm = p.to_string_lossy().into_owned());
            mark_dirty(&app);
            refresh(&app);
        }
    });
    let a = app.as_weak();
    c.on_clear_bgm(move || {
        let app = a.unwrap();
        STATE.with(|s| s.borrow_mut().bgm.clear());
        mark_dirty(&app);
        refresh(&app);
    });
    let (a, l) = (app.as_weak(), library.clone());
    c.on_build(move || build(&a.unwrap(), &l));
    let a = app.as_weak();
    c.on_cancel(move || {
        // Going back keeps the work in progress (Theme Creator shows it again).
        a.unwrap().global::<Shell>().set_page(crate::Page::Library);
    });
    let a = app.as_weak();
    c.on_open_icon_generator(move || {
        let app = a.unwrap();
        crate::icongen_view::open(&app);
    });
    let _ = settings;

    // Colour picker
    let p = app.global::<ColorPicker>();
    let a = app.as_weak();
    p.on_channels_changed(move || {
        let app = a.unwrap();
        let hex = picker_hex(&app);
        app.global::<ColorPicker>().set_hex(hex.into());
    });
    let a = app.as_weak();
    p.on_hex_edited(move |text| {
        let app = a.unwrap();
        let h = normalise_hex(&text);
        if h.len() == 8 && u32::from_str_radix(&h, 16).is_ok() {
            set_picker_hex(&app, &h);
        }
    });
    let a = app.as_weak();
    p.on_done(move |ok| {
        let app = a.unwrap();
        app.global::<ColorPicker>().set_open(false);
        let Some(id) = STATE.with(|s| s.borrow_mut().picking.take()) else { return };
        if !ok {
            return;
        }
        if let Some(key) = id.strip_prefix(STUDIO_PICK) {
            let p = app.global::<ColorPicker>();
            let rgb = [p.get_r(), p.get_g(), p.get_b()].map(|v| v.round().clamp(0.0, 255.0) / 255.0);
            crate::studio_view::colour_picked(&app, key, rgb);
            return;
        }
        let hex = picker_hex(&app);
        STATE.with(|s| {
            let mut st = s.borrow_mut();
            if let Some(n) = id.strip_prefix("br").and_then(|r| r.strip_suffix("_color")).and_then(|n| n.parse::<usize>().ok()) {
                if let Some(pg) = st.pages.get_mut(n - 2) {
                    pg.color = hex.clone();
                }
            } else {
                st.colors.insert(id.clone(), hex.clone());
            }
        });
        mark_dirty(&app);
        refresh(&app);
    });

    // Library "Edit" opens the creator on that theme.
    let (a, l) = (app.as_weak(), library.clone());
    app.global::<Library>().on_edit(move |i| {
        let app = a.unwrap();
        if let Some(t) = crate::library_view::theme_at(&l, i) {
            let t2 = t.clone();
            leave(&app, move |app| edit_theme(app, &t2));
        }
    });
}
