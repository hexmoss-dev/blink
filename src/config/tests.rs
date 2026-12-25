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
