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

#[test]
fn load_from_rejects_oversized_settings_file() {
    let path = unique_settings_path("oversized");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let prefix = "zoom = 4\n# ";
    let mut raw = String::with_capacity(256 * 1024 + 32);
    raw.push_str(prefix);
    raw.extend(std::iter::repeat_n('x', 256 * 1024 + 16));
    fs::write(&path, raw).unwrap();

    let loaded = Settings::load_from(&path);
    let _ = fs::remove_dir_all(path.parent().unwrap());
    assert_eq!(
        loaded,
        Settings::default(),
        "oversized settings.toml must fall back to defaults"
    );
}

#[test]
fn load_from_rejects_fifo_without_blocking() {
    use std::{fs::OpenOptions, process::Command, sync::mpsc, thread, time::Duration};

    let path = unique_settings_path("fifo");
    let parent = path.parent().unwrap().to_path_buf();
    fs::create_dir_all(&parent).unwrap();
    let status = Command::new("mkfifo").arg(&path).status().unwrap();
    assert!(status.success(), "mkfifo failed");

    let (tx, rx) = mpsc::channel();
    let fifo_for_thread = path.clone();
    let handle = thread::spawn(move || {
        let loaded = Settings::load_from(&fifo_for_thread);
        let _ = tx.send(loaded);
    });

    if let Ok(loaded) = rx.recv_timeout(Duration::from_millis(500)) {
        handle.join().unwrap();
        let _ = fs::remove_dir_all(&parent);
        assert_eq!(loaded, Settings::default());
    } else {
        drop(OpenOptions::new().write(true).open(&path));
        let _ = handle.join();
        let _ = fs::remove_dir_all(&parent);
        panic!("Settings::load_from blocked on FIFO");
    }
}
