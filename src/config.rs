//! Application identity, constants, and persistent user settings.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use meridian_toolkit::style::Scheme;
use serde::{Deserialize, Serialize};

use crate::conflict::write_text_atomically;

pub const APP_ID: &str = "org.hexmoss.Blink";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Content column widths offered in menus and Preferences, in logical pixels.
pub const CONTENT_WIDTHS: [i32; 4] = [700, 800, 900, 1000];

/// Base editor and preview text size in points at zoom level 0.
pub const BASE_FONT_SIZE: f32 = 11.0;
pub const MIN_ZOOM: i32 = -5;
pub const MAX_ZOOM: i32 = 21;
pub const MAX_RECENT_FILES: usize = 10;
pub const MAX_RECENT_FOLDERS: usize = 5;
/// Settings TOML with bounded recent-path lists stays well under a few KiB;
/// 256 KiB caps reads on tampered files.
const MAX_SETTINGS_BYTES: u64 = 256 * 1024;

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
        let text = match crate::backup::read_regular_text(path, MAX_SETTINGS_BYTES) {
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
mod tests;
