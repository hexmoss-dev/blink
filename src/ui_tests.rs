//! Headless `AppDriver` UI integration tests for Blink.

use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use meridian_toolkit::testing::AppDriver;

use crate::{
    app::{BlinkApp, MAIN_WINDOW, Msg},
    doc::{DiskConflict, ViewMode},
};

fn unique_test_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("blink-ui-{tag}-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn new_driver(tag: &str) -> (AppDriver<BlinkApp>, PathBuf) {
    let dir = unique_test_dir(tag);
    let backups = dir.join("backups");
    let driver = AppDriver::with_size(1000.0, 700.0, |sender| {
        BlinkApp::new_for_test(sender, backups)
    });
    (driver, dir)
}

#[test]
fn switches_between_source_preview_and_split_modes() {
    let (mut driver, dir) = new_driver("modes");
    assert_eq!(
        driver.with(|app| app.main_window.view_mode),
        ViewMode::Split
    );

    driver.press("Edit");
    assert_eq!(
        driver.with(|app| app.main_window.view_mode),
        ViewMode::Source
    );

    driver.press("Preview");
    assert_eq!(
        driver.with(|app| app.main_window.view_mode),
        ViewMode::Preview
    );

    driver.press("Split");
    assert_eq!(
        driver.with(|app| app.main_window.view_mode),
        ViewMode::Split
    );

    driver.send(Msg::ToggleFocusMode(MAIN_WINDOW));
    assert!(driver.with(|app| app.main_window.focus_mode));
    assert_eq!(driver.fullscreen_asked(), Some(true));

    driver.send(Msg::ExitFocusMode(MAIN_WINDOW));
    assert!(!driver.with(|app| app.main_window.focus_mode));
    assert_eq!(driver.fullscreen_asked(), Some(false));

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn preview_renders_markdown_and_toggles_task_and_details() {
    let (mut driver, dir) = new_driver("preview-interact");
    let md_path = dir.join("sample.md");
    fs::write(
        &md_path,
        "# Welcome\n\n> [!NOTE]\n> Important info\n\n- [ ] Ship release\n\n<details>\n<summary>More details</summary>\n\nHidden paragraph.\n\n</details>\n\nMath $x^2$ and:\n\n$$\n\\frac{a}{b}\n$$\n\n```rust\nfn hello() {}\n```\n",
    )
    .unwrap();

    driver.send(Msg::OpenFilePath(MAIN_WINDOW, md_path, false));
    driver.send(Msg::SetViewMode(MAIN_WINDOW, ViewMode::Preview));

    assert!(driver.shows("Welcome"));
    assert!(driver.shows("Important info"));
    assert!(driver.shows("Ship release"));
    assert!(driver.shows("More details"));
    assert!(!driver.shows("Hidden paragraph."));

    // Expand collapsible <details> by clicking its summary.
    driver.press("More details");
    assert!(driver.shows("Hidden paragraph."));

    // Toggle task checkbox in preview and verify source mutates [ ] -> [x].
    driver.press("Incomplete task");
    let source = driver.with(|app| app.main_window.active().unwrap().text());
    assert!(source.contains("- [x] Ship release"));
    assert!(driver.with(|app| app.main_window.active().unwrap().is_modified()));

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn find_works_in_source_and_preview_and_replace_updates_source() {
    let (mut driver, dir) = new_driver("search");
    let md_path = dir.join("find.md");
    fs::write(&md_path, "# Needle\n\nFirst needle and second needle.\n").unwrap();

    driver.send(Msg::OpenFilePath(MAIN_WINDOW, md_path, false));
    driver.send(Msg::OpenFind(MAIN_WINDOW));
    driver.send(Msg::SearchQueryChanged(MAIN_WINDOW, "needle".to_owned()));

    assert!(driver.shows("1 of 3 matches"));
    let (src_count, prev_count) = driver.with(|app| {
        let tab = app.main_window.active().unwrap();
        (
            tab.search.source_matches.len(),
            tab.search.preview_search.total(),
        )
    });
    assert_eq!(src_count, 3);
    assert_eq!(prev_count, 3);

    driver.send(Msg::SetViewMode(MAIN_WINDOW, ViewMode::Preview));
    driver.send(Msg::FindNext(MAIN_WINDOW));
    assert!(driver.shows("2 of 3 matches"));

    driver.send(Msg::SetViewMode(MAIN_WINDOW, ViewMode::Source));
    driver.send(Msg::OpenReplace(MAIN_WINDOW));
    driver.send(Msg::ReplaceTextChanged(MAIN_WINDOW, "target".to_owned()));
    driver.send(Msg::ReplaceAll(MAIN_WINDOW));
    let updated = driver.with(|app| app.main_window.active().unwrap().text());
    assert_eq!(updated, "# target\n\nFirst target and second target.\n");

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn folder_sidebar_lists_filters_and_opens_markdown_files() {
    let (mut driver, dir) = new_driver("folder");
    fs::create_dir_all(dir.join("notes/sub")).unwrap();
    fs::write(dir.join("notes/README.md"), "# Root doc\n").unwrap();
    fs::write(dir.join("notes/sub/guide.md"), "# Guide doc\n").unwrap();
    fs::write(dir.join("notes/ignored.txt"), "not markdown").unwrap();

    driver.send(Msg::OpenFolderPath(MAIN_WINDOW, dir.join("notes")));
    assert!(driver.with(|app| app.main_window.sidebar_open));
    assert!(driver.shows("README.md"));
    assert!(driver.shows("guide.md"));
    assert!(!driver.shows("ignored.txt"));

    driver.send(Msg::FolderSearchChanged(MAIN_WINDOW, "guide".to_owned()));
    assert!(driver.shows("guide.md"));
    assert!(!driver.shows("README.md"));

    driver.press("guide.md");
    let opened = driver.with(|app| app.main_window.active().unwrap().title());
    assert_eq!(opened, "guide.md");

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn tab_management_and_move_to_new_window() {
    let (mut driver, dir) = new_driver("tabs");
    let a = dir.join("a.md");
    let b = dir.join("b.md");
    fs::write(&a, "# A\n").unwrap();
    fs::write(&b, "# B\n").unwrap();

    driver.send(Msg::OpenFilePath(MAIN_WINDOW, a, false));
    driver.send(Msg::OpenFilePath(MAIN_WINDOW, b, false));
    assert_eq!(driver.with(|app| app.main_window.tabs.len()), 2);
    assert_eq!(driver.with(|app| app.main_window.active_tab), 1);
    assert!(driver.shows("a.md"));
    assert!(driver.shows("b.md"));

    driver.send(Msg::SelectTab(MAIN_WINDOW, 0));
    assert_eq!(driver.with(|app| app.main_window.active_tab), 0);

    // Move tab 1 into an independent window.
    driver.send(Msg::MoveTabToNewWindow(MAIN_WINDOW, 1));
    assert_eq!(driver.with(|app| app.main_window.tabs.len()), 1);
    assert_eq!(driver.window_count(), 2);

    // Unsaved changes guard blocks immediate tab close until confirmed.
    driver.with(|app| app.main_window.active().unwrap().handle.insert("edited "));
    driver.send(Msg::CloseTab(MAIN_WINDOW, 0));
    assert!(driver.shows("Unsaved Changes"));
    driver.press("Cancel");
    assert!(driver.with(|app| app.pending_close.is_none()));

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn external_disk_conflict_banner_and_reload() {
    let (mut driver, dir) = new_driver("conflict");
    let path = dir.join("shared.md");
    fs::write(&path, "initial").unwrap();

    driver.send(Msg::OpenFilePath(MAIN_WINDOW, path.clone(), false));
    fs::write(&path, "externally updated content").unwrap();

    driver.send(Msg::PollFingerprints);
    assert_eq!(
        driver.with(|app| app.main_window.active().unwrap().disk_conflict),
        Some(DiskConflict::ModifiedExternally)
    );
    assert!(driver.shows("Reload"));

    driver.press("Reload");
    assert_eq!(
        driver.with(|app| app.main_window.active().unwrap().text()),
        "externally updated content"
    );
    assert_eq!(
        driver.with(|app| app.main_window.active().unwrap().disk_conflict),
        None
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn preferences_dialog_updates_editor_settings() {
    let (mut driver, dir) = new_driver("prefs");
    driver.send(Msg::OpenPreferences);
    assert!(driver.shows("Appearance"));
    assert!(driver.shows("Editor"));

    let before_tabs = driver.with(|app| app.settings.open_in_tabs);
    driver.send(Msg::ToggleOpenInTabs);
    assert_eq!(driver.with(|app| app.settings.open_in_tabs), !before_tabs);

    driver.send(Msg::SetTabWidth(2.0));
    assert_eq!(driver.with(|app| app.settings.tab_width), 2);

    driver.send(Msg::ClosePreferences);
    assert!(!driver.with(|app| app.prefs_open));

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn closing_inactive_modified_tab_saves_that_tab_not_active() {
    let (mut driver, dir) = new_driver("close-inactive-save");
    let first = dir.join("first.md");
    let second = dir.join("second.md");
    fs::write(&first, "first original").unwrap();
    fs::write(&second, "second original").unwrap();

    driver.send(Msg::OpenFilePath(MAIN_WINDOW, first.clone(), false));
    driver.send(Msg::OpenFilePath(MAIN_WINDOW, second.clone(), false));

    // Modify tab 0 (first.md) while tab 1 (second.md) remains active.
    driver.with(|app| {
        app.main_window.tabs[0].handle.insert("edited ");
    });
    assert_eq!(driver.with(|app| app.main_window.active_tab), 1);

    driver.send(Msg::CloseTab(MAIN_WINDOW, 0));
    assert!(driver.shows("Unsaved Changes"));
    driver.press("Save");

    assert_eq!(fs::read_to_string(&first).unwrap(), "edited first original");
    assert_eq!(fs::read_to_string(&second).unwrap(), "second original");
    assert_eq!(driver.with(|app| app.main_window.tabs.len()), 1);
    assert_eq!(
        driver.with(|app| app.main_window.active().unwrap().title()),
        "second.md"
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn details_open_collapses_on_first_click_and_single_tab_shows_modified_title() {
    let (mut driver, dir) = new_driver("details-open");
    let md_path = dir.join("open-details.md");
    fs::write(
        &md_path,
        "<details open>\n<summary>Initially open</summary>\n\nVisible initially.\n\n</details>\n",
    )
    .unwrap();

    driver.send(Msg::OpenFilePath(MAIN_WINDOW, md_path, false));
    driver.send(Msg::SetViewMode(MAIN_WINDOW, ViewMode::Preview));
    assert!(driver.shows("open-details.md"));
    assert!(driver.shows("Visible initially."));

    driver.press("Initially open");
    assert!(!driver.shows("Visible initially."));

    let tab_id = driver.with(|app| {
        let tab = app.main_window.active().unwrap();
        tab.handle.insert("# Edit\n");
        tab.id
    });
    driver.send(Msg::BufferChanged(MAIN_WINDOW, tab_id));
    assert!(driver.shows("• open-details.md"));

    let _ = fs::remove_dir_all(dir);
}
