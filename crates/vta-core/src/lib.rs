//! Core (UI-independent) logic for VitaTheme Architect v3.

pub mod anim;
pub mod motions;
pub mod build;
pub mod effects;
pub mod iconai;
pub mod iconai_net;
pub mod import;
pub mod integrity;
pub mod legacy;
pub mod library;
pub mod migrations;
pub mod paths;
pub mod settings;
pub mod theme;
pub mod txn;
pub mod updater;
pub mod plugin_memory;
pub mod plugin_rules;
pub mod plugin_settings;
pub mod validation;
pub mod custom_waves;
pub mod page_presets;
pub mod vita_wave;
pub mod home_anim;
pub mod vita_wave_stock;
pub mod waverender;
pub mod vtv;
pub mod vtl;
pub mod bend;
pub mod puppet;
pub mod rig;
pub mod video_import;
mod xml_util;
pub mod vita;

/// The app version (the v2 `CURRENT_VERSION`): must match the release tag and the
/// exe's version resource.
pub const CURRENT_VERSION: &str = "4.0";
