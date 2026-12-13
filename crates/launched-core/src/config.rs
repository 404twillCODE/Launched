//! User settings, stored as one JSON blob in the database. Every field has a
//! default so old/partial blobs always load.

use crate::db::Db;
use crate::model::Platform;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    Dark,
    Light,
    /// See-through window; how clear is `Settings::glass_clarity`.
    Glass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewMode {
    Grid,
    List,
    Compact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScanSpeed {
    /// Gentle on the disk: one worker, longer pauses.
    Low,
    Normal,
    /// Faster, more concurrent.
    High,
}

impl ScanSpeed {
    pub fn workers(self) -> usize {
        match self {
            ScanSpeed::Low => 1,
            ScanSpeed::Normal => 2,
            ScanSpeed::High => 4,
        }
    }
    /// Sleep applied every `batch` directory entries.
    pub fn pause(self) -> std::time::Duration {
        match self {
            ScanSpeed::Low => std::time::Duration::from_millis(8),
            ScanSpeed::Normal => std::time::Duration::from_millis(2),
            ScanSpeed::High => std::time::Duration::from_millis(0),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmulatorConfig {
    pub name: String,
    pub exe: String,
    pub rom_dir: String,
    /// Space/comma separated extensions, e.g. "iso cue chd".
    pub extensions: String,
    /// Arguments; `{rom}` is replaced with the quoted ROM path.
    pub args: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub emulators: Vec<EmulatorConfig>,
    pub theme: Theme,
    /// Index into the accent palette.
    pub accent: usize,
    pub reduce_motion: bool,
    pub ui_scale: f32,
    pub view_mode: ViewMode,
    pub card_size: f32,
    pub library_platform_order: Vec<Platform>,
    pub start_with_windows: bool,
    pub start_minimized: bool,
    pub close_to_tray: bool,
    pub minimize_on_launch: bool,
    pub auto_scan_on_start: bool,
    pub watch_filesystem: bool,
    pub pause_scans_while_playing: bool,
    pub scan_speed: ScanSpeed,
    pub online_metadata: bool,
    pub steamgriddb_key: String,
    pub disabled_platforms: Vec<String>,
    pub auto_backup: bool,
    pub backups_to_keep: usize,
    pub last_backup: i64,
    pub check_updates_on_start: bool,
    pub import_launcher_playtime: bool,
    pub first_run_done: bool,
    /// How see-through the Glass theme is: 0 = nearly solid, 1 = as clear as is readable.
    pub glass_clarity: f32,
    /// Whether the guided first-run setup (theme + library search) has been completed.
    pub setup_done: bool,
    /// Name used in the Home greeting; empty means the Windows account name.
    pub display_name: String,
    /// Last window placement (x, y, width, height in points); zeros mean never saved.
    pub win_rect: [f32; 4],
    pub win_maximized: bool,
    /// Optional custom accent as hex (`#RRGGBB`); overrides `accent` when valid.
    pub accent_hex: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            emulators: Vec::new(),
            theme: Theme::Dark,
            accent: 3,
            reduce_motion: false,
            ui_scale: 1.0,
            view_mode: ViewMode::Grid,
            card_size: 1.0,
            library_platform_order: Vec::new(),
            start_with_windows: false,
            start_minimized: false,
            close_to_tray: false,
            minimize_on_launch: true,
            auto_scan_on_start: true,
            watch_filesystem: true,
            pause_scans_while_playing: true,
            scan_speed: ScanSpeed::Normal,
            online_metadata: true,
            steamgriddb_key: String::new(),
            disabled_platforms: Vec::new(),
            auto_backup: true,
            backups_to_keep: 5,
            last_backup: 0,
            check_updates_on_start: true,
            import_launcher_playtime: true,
            first_run_done: false,
            glass_clarity: 0.5,
            setup_done: false,
            display_name: String::new(),
            win_rect: [0.0; 4],
            win_maximized: false,
            accent_hex: String::new(),
        }
    }
}

impl Settings {
    pub fn ordered_library_platforms(&self) -> Vec<Platform> {
        let first = [
            Platform::Steam,
            Platform::Epic,
            Platform::Xbox,
            Platform::Standalone,
        ];
        let mut remaining = Platform::ALL;
        remaining.sort_by_key(|platform| platform.label());
        let mut order = Vec::with_capacity(Platform::ALL.len());
        for platform in self
            .library_platform_order
            .iter()
            .copied()
            .chain(first)
            .chain(remaining)
        {
            if !order.contains(&platform) {
                order.push(platform);
            }
        }
        order
    }

    pub fn load(db: &Db) -> Settings {
        db.setting_get("settings")
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, db: &Db) {
        match serde_json::to_string(self) {
            Ok(s) => {
                if let Err(e) = db.setting_set("settings", &s) {
                    tracing::warn!("saving settings failed: {e}");
                }
            }
            Err(e) => tracing::warn!("serialising settings failed: {e}"),
        }
    }
    pub fn platform_enabled(&self, p: crate::model::Platform) -> bool {
        !self.disabled_platforms.iter().any(|d| d == p.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_blob_loads_with_defaults() {
        let db = Db::open_memory().unwrap();
        db.setting_set("settings", r#"{"accent":3,"theme":"Light"}"#)
            .unwrap();
        let s = Settings::load(&db);
        assert_eq!(s.accent, 3);
        assert_eq!(s.theme, Theme::Light);
        assert!(s.auto_scan_on_start);
        assert!(s.check_updates_on_start);
        // settings saved before the glass theme and setup page existed still load
        assert!(!s.setup_done);
        assert!((s.glass_clarity - 0.5).abs() < f32::EPSILON);
    }
    #[test]
    fn glass_theme_round_trips() {
        let db = Db::open_memory().unwrap();
        let s = Settings {
            theme: Theme::Glass,
            glass_clarity: 0.8,
            ..Settings::default()
        };
        s.save(&db);
        let l = Settings::load(&db);
        assert_eq!(l.theme, Theme::Glass);
        assert!((l.glass_clarity - 0.8).abs() < f32::EPSILON);
    }
    #[test]
    fn garbage_blob_falls_back() {
        let db = Db::open_memory().unwrap();
        db.setting_set("settings", "{{{").unwrap();
        assert_eq!(Settings::load(&db).accent, 3);
    }

    #[test]
    fn startup_update_checks_can_be_disabled_and_persisted() {
        let db = Db::open_memory().unwrap();
        db.setting_set("settings", r#"{"check_updates_on_start":false}"#)
            .unwrap();
        assert!(!Settings::load(&db).check_updates_on_start);
        Settings::load(&db).save(&db);
        assert!(!Settings::load(&db).check_updates_on_start);
    }
}
