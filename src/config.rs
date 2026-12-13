//! Application identity, constants, and persistent user settings.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use meridian_toolkit::style::Scheme;
use serde::{Deserialize, Serialize};

use crate::conflict::write_text_atomically;

pub const APP_ID: &str = "io.github.meridian_de.blink";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Content column widths offered in menus and Preferences, in logical pixels.
pub const CONTENT_WIDTHS: [i32; 4] = [700, 800, 900, 1000];

/// Base editor and preview text size in points at zoom level 0.
pub const BASE_FONT_SIZE: f32 = 11.0;
pub const MIN_ZOOM: i32 = -5;
pub const MAX_ZOOM: i32 = 21;
pub const MAX_RECENT_FILES: usize = 10;
pub const MAX_RECENT_FOLDERS: usize = 5;

/// Appearance override stored in settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorScheme {
    #[default]
    System,
    Light,
    Dark,
}

impl ColorScheme {
    pub const fn index(self) -> usize {
        match self {
            Self::System => 0,
            Self::Light => 1,
            Self::Dark => 2,
        }
    }

    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Light,
            2 => Self::Dark,
            _ => Self::System,
        }
    }

    pub const fn resolve(self, session: Scheme) -> Scheme {
        match self {
            Self::System => session,
            Self::Light => Scheme::Light,
            Self::Dark => Scheme::Dark,
        }
    }
}

/// Persistent application settings saved as TOML under `$XDG_CONFIG_HOME/blink/settings.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub color_scheme: ColorScheme,
    pub open_in_tabs: bool,
    pub content_width: i32,
    pub wrap_text: bool,
    pub show_line_numbers: bool,
    pub highlight_current_line: bool,
    pub shade_alternate_lines: bool,
    pub tab_width: usize,
    pub zoom: i32,
    pub text_font: String,
    pub monospace_font: String,
    pub recent_files: Vec<PathBuf>,
    pub recent_folders: Vec<PathBuf>,
    pub window_width: u32,
    pub window_height: u32,
    pub window_maximized: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            color_scheme: ColorScheme::System,
            open_in_tabs: true,
            content_width: 900,
            wrap_text: true,
            show_line_numbers: true,
            highlight_current_line: true,
            shade_alternate_lines: true,
            tab_width: 4,
            zoom: 0,
            text_font: String::new(),
            monospace_font: String::new(),
            recent_files: Vec::new(),
            recent_folders: Vec::new(),
            window_width: 960,
            window_height: 720,
            window_maximized: false,
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        Self::load_from(&settings_path())
    }

    pub fn load_from(path: &Path) -> Self {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Self::default(),
            Err(err) => {
                tracing::warn!("failed to read settings {}: {err}", path.display());
                return Self::default();
            }
        };
        let mut settings: Self = match toml::from_str(&text) {
            Ok(settings) => settings,
            Err(err) => {
                tracing::warn!("failed to parse settings {}: {err}", path.display());
                return Self::default();
            }
        };
        settings.clamp();
        settings
    }

    pub fn save(&self) -> io::Result<()> {
        self.save_to(&settings_path())
    }

    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let encoded = toml::to_string_pretty(self)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        write_text_atomically(path, encoded)
    }

    pub fn clamp(&mut self) {
        let min_width = CONTENT_WIDTHS[0];
        let max_width = CONTENT_WIDTHS[CONTENT_WIDTHS.len() - 1];
        self.content_width = self.content_width.clamp(min_width, max_width);
        self.tab_width = self.tab_width.clamp(1, 16);
        self.zoom = self.zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        self.window_width = self.window_width.max(360);
        self.window_height = self.window_height.max(294);
        self.recent_files.truncate(MAX_RECENT_FILES);
        self.recent_folders.truncate(MAX_RECENT_FOLDERS);
    }

    pub fn editor_font_size(&self) -> f32 {
        (BASE_FONT_SIZE + self.zoom as f32).clamp(6.0, 32.0)
    }

    pub fn preview_font_size(&self) -> f32 {
        (15.0 + self.zoom as f32).clamp(9.0, 40.0)
    }

    pub fn optional_text_font(&self) -> Option<&str> {
        (!self.text_font.trim().is_empty()).then_some(self.text_font.trim())
    }

    pub fn optional_monospace_font(&self) -> Option<&str> {
        (!self.monospace_font.trim().is_empty()).then_some(self.monospace_font.trim())
    }

    pub fn export_text_font(&self) -> String {
        self.optional_text_font()
            .map_or_else(|| String::from("Sans"), str::to_owned)
    }

    pub fn export_monospace_font(&self) -> String {
        self.optional_monospace_font()
            .map_or_else(|| String::from("Monospace"), str::to_owned)
    }

    pub fn record_recent_file(&mut self, path: &Path) {
        record_recent(&mut self.recent_files, path, MAX_RECENT_FILES);
    }

    pub fn record_recent_folder(&mut self, path: &Path) {
        record_recent(&mut self.recent_folders, path, MAX_RECENT_FOLDERS);
    }

    pub fn content_width_index(&self) -> usize {
        CONTENT_WIDTHS
            .iter()
            .position(|&width| width == self.content_width)
            .unwrap_or(2)
    }
}

fn record_recent(list: &mut Vec<PathBuf>, path: &Path, limit: usize) {
    let entry = path.to_path_buf();
    list.retain(|existing| existing != &entry);
    list.insert(0, entry);
    list.truncate(limit);
}

pub fn config_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("XDG_CONFIG_HOME")
        && !dir.is_empty()
    {
        return PathBuf::from(dir).join("blink");
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".config/blink")
}

pub fn settings_path() -> PathBuf {
    config_dir().join("settings.toml")
}

/// A content width as shown in menus and Preferences.
pub fn content_width_label(width: i32) -> String {
    crate::tr!("content-width-px", width = width)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_settings_path(tag: &str) -> PathBuf {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir()
            .join(format!("blink-cfg-{tag}-{}-{suffix}", std::process::id()))
            .join("settings.toml")
    }

    #[test]
    fn settings_round_trip_and_clamp() {
        let path = unique_settings_path("roundtrip");
        let mut settings = Settings {
            color_scheme: ColorScheme::Dark,
            open_in_tabs: false,
            content_width: 1000,
            wrap_text: false,
            show_line_numbers: false,
            highlight_current_line: false,
            shade_alternate_lines: false,
            tab_width: 2,
            zoom: 4,
            text_font: "Inter".to_owned(),
            monospace_font: "JetBrains Mono".to_owned(),
            recent_files: vec![PathBuf::from("/tmp/a.md")],
            recent_folders: vec![PathBuf::from("/tmp/docs")],
            window_width: 1200,
            window_height: 800,
            window_maximized: true,
        };
        settings.save_to(&path).unwrap();
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded, settings);

        settings.content_width = 5000;
        settings.tab_width = 99;
        settings.zoom = -99;
        settings.clamp();
        assert_eq!(settings.content_width, CONTENT_WIDTHS[3]);
        assert_eq!(settings.tab_width, 16);
        assert_eq!(settings.zoom, MIN_ZOOM);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn default_content_width_is_in_offered_widths() {
        let default = Settings::default().content_width;
        assert!(CONTENT_WIDTHS.contains(&default));
    }

    #[test]
    fn recent_lists_deduplicate_and_cap() {
        let mut settings = Settings::default();
        for idx in 0..15 {
            settings.record_recent_file(&PathBuf::from(format!("/docs/{idx}.md")));
        }
        assert_eq!(settings.recent_files.len(), MAX_RECENT_FILES);
        assert_eq!(settings.recent_files[0], PathBuf::from("/docs/14.md"));

        settings.record_recent_file(Path::new("/docs/10.md"));
        assert_eq!(settings.recent_files[0], PathBuf::from("/docs/10.md"));
        assert_eq!(settings.recent_files.len(), MAX_RECENT_FILES);
    }
}
