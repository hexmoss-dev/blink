//! Headless `AppDriver` UI integration tests for Blink.

use std::{
    fs,
    path::PathBuf,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use meridian_toolkit::{App, CodePos, DragPhase, OpenTarget, WindowState, testing::AppDriver};

use crate::{
    app::{
        BlinkApp, MAIN_WINDOW,
        message::{
            AutosaveResult, ExportError, FolderOpenError, Msg, PolledConflict, SettingsSaveError,
        },
    },
    conflict::FileFingerprint,
    doc::{DiskConflict, ViewMode},
    folder, markdown,
};

pub(crate) fn unique_test_dir(tag: &str) -> PathBuf {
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

pub(crate) fn settle_io(driver: &mut AppDriver<BlinkApp>) {
    driver.run_until("pending I/O settled", |d| {
        d.with(|app| !app.has_pending_io())
    });
}

fn open_file(driver: &mut AppDriver<BlinkApp>, win_id: u64, path: PathBuf, new_window: bool) {
    driver.send(Msg::OpenFilePath(win_id, path, new_window));
    settle_io(driver);
}

fn open_folder(driver: &mut AppDriver<BlinkApp>, win_id: u64, path: PathBuf) {
    driver.send(Msg::OpenFolderPath(win_id, path));
    settle_io(driver);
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

    open_file(&mut driver, MAIN_WINDOW, md_path, false);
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

    open_file(&mut driver, MAIN_WINDOW, md_path, false);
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

    open_folder(&mut driver, MAIN_WINDOW, dir.join("notes"));
    assert!(driver.with(|app| app.main_window.sidebar_open));
    assert!(driver.shows("README.md"));
    assert!(driver.shows("guide.md"));
    assert!(!driver.shows("ignored.txt"));

    let width_before = driver
        .drawn_background_of_key("sidebar-search")
        .expect("pinned sidebar search pill drawn")
        .rect
        .width;

    driver.send(Msg::FolderSearchChanged(
        MAIN_WINDOW,
        "zzzz-none".to_owned(),
    ));
    assert!(!driver.shows("README.md"));
    driver.send(Msg::FolderSearchChanged(MAIN_WINDOW, String::new()));
    let width_after = driver
        .drawn_background_of_key("sidebar-search")
        .expect("pinned sidebar search pill drawn after clearing filter")
        .rect
        .width;
    assert!(
        (width_after - width_before).abs() < 1.0,
        "clearing folder filter must preserve sidebar width (before={width_before}, after={width_after})"
    );

    driver.send(Msg::FolderSearchChanged(MAIN_WINDOW, "guide".to_owned()));
    assert!(driver.shows("guide.md"));
    assert!(!driver.shows("README.md"));

    driver.press("guide.md");
    settle_io(&mut driver);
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

    open_file(&mut driver, MAIN_WINDOW, a, false);
    open_file(&mut driver, MAIN_WINDOW, b, false);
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

    open_file(&mut driver, MAIN_WINDOW, path.clone(), false);
    fs::write(&path, "externally updated content").unwrap();

    driver.send(Msg::PollFingerprints);
    settle_io(&mut driver);
    assert_eq!(
        driver.with(|app| app.main_window.active().unwrap().disk_conflict),
        Some(DiskConflict::ModifiedExternally)
    );
    assert!(driver.shows("Reload"));

    driver.press("Reload");
    settle_io(&mut driver);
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

    open_file(&mut driver, MAIN_WINDOW, first.clone(), false);
    open_file(&mut driver, MAIN_WINDOW, second.clone(), false);

    // Modify tab 0 (first.md) while tab 1 (second.md) remains active.
    driver.with(|app| {
        app.main_window.tabs[0].handle.insert("edited ");
    });
    assert_eq!(driver.with(|app| app.main_window.active_tab), 1);

    driver.send(Msg::CloseTab(MAIN_WINDOW, 0));
    assert!(driver.shows("Unsaved Changes"));
    driver.press("Save");
    settle_io(&mut driver);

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

    open_file(&mut driver, MAIN_WINDOW, md_path, false);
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

fn tab_titles(driver: &AppDriver<BlinkApp>, win_id: u64) -> Vec<String> {
    driver.with(|app| {
        let win = if win_id == MAIN_WINDOW {
            app.main_window_open.then_some(&app.main_window)
        } else {
            app.extra_windows.iter().find(|w| w.id == win_id)
        };
        win.map(|w| w.tabs.iter().map(crate::doc::DocumentTab::title).collect())
            .unwrap_or_default()
    })
}

fn tab_ids(driver: &AppDriver<BlinkApp>, win_id: u64) -> Vec<u64> {
    driver.with(|app| {
        let win = if win_id == MAIN_WINDOW {
            app.main_window_open.then_some(&app.main_window)
        } else {
            app.extra_windows.iter().find(|w| w.id == win_id)
        };
        win.map(|w| w.tabs.iter().map(|t| t.id).collect())
            .unwrap_or_default()
    })
}

#[test]
fn tab_drag_reorder_within_window_preserves_ids_and_active_tab() {
    let (mut driver, dir) = new_driver("tab-reorder");
    for name in ["a.md", "b.md", "c.md"] {
        let path = dir.join(name);
        fs::write(&path, format!("# {name}\n")).unwrap();
        open_file(&mut driver, MAIN_WINDOW, path, false);
    }
    let ids_before = tab_ids(&driver, MAIN_WINDOW);
    assert_eq!(tab_titles(&driver, MAIN_WINDOW), ["a.md", "b.md", "c.md"]);
    assert_eq!(driver.with(|app| app.main_window.active_tab), 2);

    driver.send(Msg::DragTab(MAIN_WINDOW, 0, DragPhase::Began));
    driver.send(Msg::TabOver(MAIN_WINDOW, 3));
    assert_eq!(tab_titles(&driver, MAIN_WINDOW), ["b.md", "c.md", "a.md"]);
    assert_eq!(driver.with(|app| app.main_window.active_tab), 1);

    driver.send(Msg::TabOver(MAIN_WINDOW, 3));
    assert_eq!(tab_titles(&driver, MAIN_WINDOW), ["b.md", "c.md", "a.md"]);
    driver.send(Msg::DragTab(MAIN_WINDOW, 0, DragPhase::Ended));

    assert!(driver.with(|app| app.tab_drag.is_none()));
    assert_eq!(
        tab_ids(&driver, MAIN_WINDOW),
        [ids_before[1], ids_before[2], ids_before[0]]
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn tab_drag_detach_to_new_window_and_reattach_cleans_up_empty_window() {
    let (mut driver, dir) = new_driver("tab-detach");
    for name in ["first.md", "second.md"] {
        let path = dir.join(name);
        fs::write(&path, format!("# {name}\n")).unwrap();
        open_file(&mut driver, MAIN_WINDOW, path, false);
    }
    assert_eq!(driver.window_count(), 1);

    driver.send(Msg::DragTab(MAIN_WINDOW, 1, DragPhase::Began));
    driver.send(Msg::DetachTab);
    driver.send(Msg::DetachTab);

    assert_eq!(driver.window_count(), 2);
    assert_eq!(tab_titles(&driver, MAIN_WINDOW), ["first.md"]);
    let detached_id = driver.with(|app| app.extra_windows[0].id);
    assert_eq!(tab_titles(&driver, detached_id), ["second.md"]);
    assert_eq!(
        driver.with(|app| app.tab_drag.and_then(|d| d.detached)),
        Some(detached_id)
    );

    driver.send(Msg::TabOver(MAIN_WINDOW, 0));
    assert_eq!(driver.window_count(), 1);
    assert_eq!(tab_titles(&driver, MAIN_WINDOW), ["second.md", "first.md"]);
    assert_eq!(
        driver.with(|app| app.tab_drag.and_then(|d| d.detached)),
        None
    );

    driver.send(Msg::DetachTab);
    driver.send(Msg::DragTab(MAIN_WINDOW, 1, DragPhase::Ended));
    assert_eq!(driver.window_count(), 2);
    assert!(driver.with(|app| app.tab_drag.is_none()));

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn tab_drag_cross_window_move_and_refused_rollback() {
    let (mut driver, dir) = new_driver("tab-cross-rollback");
    for name in ["a.md", "b.md"] {
        let path = dir.join(name);
        fs::write(&path, format!("# {name}\n")).unwrap();
        open_file(&mut driver, MAIN_WINDOW, path, false);
    }
    let c = dir.join("c.md");
    fs::write(&c, "# c\n").unwrap();
    open_file(&mut driver, MAIN_WINDOW, c, true);
    let other_id = driver.with(|app| app.extra_windows[0].id);
    assert_eq!(driver.window_count(), 2);
    assert_eq!(driver.with(|app| app.main_window.active_tab), 1);

    driver.send(Msg::DragTab(MAIN_WINDOW, 0, DragPhase::Began));
    driver.send(Msg::TabOver(other_id, 0));
    assert_eq!(tab_titles(&driver, MAIN_WINDOW), ["b.md"]);
    assert_eq!(tab_titles(&driver, other_id), ["a.md", "c.md"]);

    driver.send(Msg::DragTab(MAIN_WINDOW, 0, DragPhase::Refused));
    assert_eq!(tab_titles(&driver, MAIN_WINDOW), ["a.md", "b.md"]);
    assert_eq!(driver.with(|app| app.main_window.active_tab), 1);
    assert_eq!(tab_titles(&driver, other_id), ["c.md"]);
    assert!(driver.with(|app| app.tab_drag.is_none()));

    driver.send(Msg::DragTab(MAIN_WINDOW, 0, DragPhase::Began));
    driver.send(Msg::DetachTab);
    assert_eq!(driver.window_count(), 3);
    driver.send(Msg::DragTab(MAIN_WINDOW, 0, DragPhase::Refused));
    assert_eq!(driver.window_count(), 2);
    assert_eq!(tab_titles(&driver, MAIN_WINDOW), ["a.md", "b.md"]);
    assert_eq!(driver.with(|app| app.main_window.active_tab), 1);

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn closing_main_window_keeps_secondary_window_working_for_dialogs_and_targets() {
    let (mut driver, dir) = new_driver("multi-win-close-main");
    let a = dir.join("a.md");
    let b = dir.join("b.md");
    let c = dir.join("c.md");
    fs::write(&a, "# A\n").unwrap();
    fs::write(&b, "# B\n").unwrap();
    fs::write(&c, "# C\n").unwrap();

    open_file(&mut driver, MAIN_WINDOW, a.clone(), false);
    open_file(&mut driver, MAIN_WINDOW, b, true);
    let sec_id = driver.with(|app| app.extra_windows[0].id);
    assert_eq!(driver.window_count(), 2);

    driver.send(Msg::RequestCloseWindow(MAIN_WINDOW));
    assert!(!driver.with(|app| app.main_window_open));
    assert_eq!(driver.window_count(), 1);
    assert!(driver.shows("b.md"));

    driver.send(Msg::OpenPreferences);
    assert!(driver.shows("Appearance"));
    driver.send(Msg::ClosePreferences);

    driver.send(Msg::OpenTargets(vec![
        OpenTarget::Path(c),
        OpenTarget::Path(a),
    ]));
    settle_io(&mut driver);
    assert_eq!(tab_titles(&driver, sec_id), ["b.md", "c.md", "a.md"]);

    driver.send(Msg::CloseActiveTab(sec_id));
    assert_eq!(tab_titles(&driver, sec_id), ["b.md", "c.md"]);

    driver.with(|app| app.extra_windows[0].tabs[0].handle.insert("dirty "));
    driver.send(Msg::RequestCloseWindow(sec_id));
    assert!(driver.shows("Unsaved Changes"));
    driver.press("Cancel");
    assert!(driver.with(|app| app.pending_close.is_none()));

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn file_drop_hover_and_drop_open_files_and_folders() {
    let (mut driver, dir) = new_driver("file-drop");
    let doc_path = dir.join("dropped.md");
    let folder_path = dir.join("docs");
    fs::create_dir_all(&folder_path).unwrap();
    fs::write(&doc_path, "# Dropped\n").unwrap();
    fs::write(folder_path.join("guide.md"), "# Guide\n").unwrap();

    driver.send(Msg::DropHover(MAIN_WINDOW, true));
    assert!(driver.with(|app| app.main_window.drop_hover));
    driver.send(Msg::DropHover(MAIN_WINDOW, false));
    assert!(!driver.with(|app| app.main_window.drop_hover));

    let file_uri = meridian_desktop::exec::uri_of_path(&doc_path);
    let folder_uri = meridian_desktop::exec::uri_of_path(&folder_path);
    driver.send(Msg::DropHover(MAIN_WINDOW, true));
    driver.send(Msg::DropFiles(MAIN_WINDOW, vec![file_uri, folder_uri]));
    settle_io(&mut driver);

    assert!(!driver.with(|app| app.main_window.drop_hover));
    assert_eq!(tab_titles(&driver, MAIN_WINDOW), ["dropped.md"]);
    assert!(driver.with(|app| app.main_window.sidebar_open));
    assert!(driver.shows("guide.md"));

    let mut unit = BlinkApp::new_for_test(driver.sender(), dir.join("unit-backups"));
    assert!(App::update_changed(
        &mut unit,
        Msg::DropHover(MAIN_WINDOW, true)
    ));
    assert!(!App::update_changed(
        &mut unit,
        Msg::DropHover(MAIN_WINDOW, true)
    ));
    assert!(!App::update_changed(
        &mut unit,
        Msg::DragTab(MAIN_WINDOW, 0, DragPhase::Moved)
    ));

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn autosave_completion_does_not_clear_modified_when_newer_edit_landed() {
    let (mut driver, dir) = new_driver("autosave-race");
    let path = dir.join("race.md");
    fs::write(&path, "initial").unwrap();

    open_file(&mut driver, MAIN_WINDOW, path.clone(), false);
    let (tab_id, v1, v2) = driver.with(|app| {
        let tab = app.main_window.active().unwrap();
        tab.handle.insert("v1 ");
        let v1 = tab.handle.version();
        tab.handle.insert("v2 ");
        let v2 = tab.handle.version();
        (tab.id, v1, v2)
    });
    let fp = FileFingerprint::read_from_path(&path).ok();

    driver.send(Msg::AutosaveFinished {
        tab_id,
        path: path.clone(),
        saved_version: v1,
        generation: 0,
        outcome: AutosaveResult::Saved(fp),
    });
    assert!(
        driver.with(|app| app.main_window.active().unwrap().is_modified()),
        "stale autosave completion must keep newer edits marked modified"
    );

    driver.send(Msg::AutosaveFinished {
        tab_id,
        path,
        saved_version: v2,
        generation: 0,
        outcome: AutosaveResult::Saved(fp),
    });
    assert!(!driver.with(|app| app.main_window.active().unwrap().is_modified()));

    let _ = fs::remove_dir_all(dir);
}

fn large_sample_markdown() -> String {
    use std::fmt::Write;
    let mut content =
        String::from("# Large Doc\n\nMath $x^2 + y^2$.\n\n```rust\nfn demo() {}\n```\n\n");
    for idx in 0..200 {
        let _ = writeln!(content, "Paragraph line {idx} with several words.");
    }
    content
}

#[test]
fn cached_preview_and_subtitles_skip_work_on_cursor_moves() {
    let (mut driver, dir) = new_driver("perf-cache-cursor");
    let path = dir.join("large.md");
    fs::write(&path, large_sample_markdown()).unwrap();

    open_file(&mut driver, MAIN_WINDOW, path, false);
    let (tab_id, initial_compiles, initial_subtitles, initial_scans) = driver.with(|app| {
        let tab = app.main_window.active().unwrap();
        (
            tab.id,
            tab.preview_compile_count(),
            app.main_window.subtitle_compute_count(),
            tab.stats_lines_scanned(),
        )
    });
    let initial_renders = crate::app::views::panes::preview_render_count();
    assert_eq!(initial_compiles, 1);

    for col in 1..6 {
        driver.with(|app| {
            app.main_window.active().unwrap().handle.set_cursor(10, col);
        });
        driver.send(Msg::CursorMoved(tab_id));
    }
    driver.send(Msg::DropHover(MAIN_WINDOW, true));
    driver.send(Msg::DropHover(MAIN_WINDOW, false));

    let (scans, compiles, subtitles) = driver.with(|app| {
        let tab = app.main_window.active().unwrap();
        (
            tab.stats_lines_scanned(),
            tab.preview_compile_count(),
            app.main_window.subtitle_compute_count(),
        )
    });
    assert_eq!(scans - initial_scans, 0);
    assert_eq!(compiles, initial_compiles);
    assert_eq!(subtitles, initial_subtitles);
    assert_eq!(
        crate::app::views::panes::preview_render_count(),
        initial_renders
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn incremental_stats_scans_only_edited_lines_and_copies_code() {
    let (mut driver, dir) = new_driver("perf-cache-edit");
    let path = dir.join("large.md");
    fs::write(&path, large_sample_markdown()).unwrap();

    open_file(&mut driver, MAIN_WINDOW, path, false);
    let (tab_id, initial_subtitles, initial_scans) = driver.with(|app| {
        let tab = app.main_window.active().unwrap();
        (
            tab.id,
            app.main_window.subtitle_compute_count(),
            tab.stats_lines_scanned(),
        )
    });
    let initial_renders = crate::app::views::panes::preview_render_count();

    driver.with(|app| {
        let tab = app.main_window.active().unwrap();
        tab.handle
            .replace_range(CodePos::new(100, 0), CodePos::new(100, 0), "extra word ");
    });
    driver.send(Msg::BufferChanged(MAIN_WINDOW, tab_id));
    let (scans_after_one, counts, exact_words, exact_chars, subtitles_after) = driver.with(|app| {
        let tab = app.main_window.active().unwrap();
        let text = tab.text();
        (
            tab.stats_lines_scanned(),
            tab.word_and_char_counts(),
            markdown::word_count(&text),
            text.chars().count(),
            app.main_window.subtitle_compute_count(),
        )
    });
    assert_eq!(scans_after_one - initial_scans, 1);
    assert_eq!(counts, (exact_words, exact_chars));
    assert_eq!(subtitles_after, initial_subtitles);
    assert_eq!(
        crate::app::views::panes::preview_render_count(),
        initial_renders + 1
    );

    driver.with(|app| {
        let tab = app.main_window.active().unwrap();
        tab.handle
            .replace_range(CodePos::new(50, 4), CodePos::new(50, 4), "\n");
    });
    driver.send(Msg::BufferChanged(MAIN_WINDOW, tab_id));
    let (scans_after_split, counts, exact_words, exact_chars) = driver.with(|app| {
        let tab = app.main_window.active().unwrap();
        let text = tab.text();
        (
            tab.stats_lines_scanned(),
            tab.word_and_char_counts(),
            markdown::word_count(&text),
            text.chars().count(),
        )
    });
    let split_delta = scans_after_split - scans_after_one;
    assert!(
        (1..=2).contains(&split_delta),
        "scanned {split_delta} lines"
    );
    assert_eq!(counts, (exact_words, exact_chars));

    driver.press("Copy Code");
    assert_eq!(driver.clipboard_text(), Some("fn demo() {}"));

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn manual_save_and_close_save_refuse_to_overwrite_external_disk_edits() {
    let (mut driver, dir) = new_driver("manual-save-conflict");
    let path = dir.join("shared.md");
    fs::write(&path, "initial").unwrap();

    open_file(&mut driver, MAIN_WINDOW, path.clone(), false);
    driver.with(|app| app.main_window.active().unwrap().handle.insert("local "));
    fs::write(&path, "external edit from another tool").unwrap();

    driver.send(Msg::Save(MAIN_WINDOW));
    settle_io(&mut driver);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "external edit from another tool",
        "manual Save must not overwrite newer external disk edits"
    );
    assert_eq!(
        driver.with(|app| app.main_window.active().unwrap().disk_conflict),
        Some(DiskConflict::ModifiedExternally)
    );

    driver.send(Msg::CloseTab(MAIN_WINDOW, 0));
    driver.press("Save");
    settle_io(&mut driver);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "external edit from another tool",
        "ConfirmCloseSave must not overwrite newer external disk edits"
    );

    driver.send(Msg::OverwriteDisk(MAIN_WINDOW));
    settle_io(&mut driver);
    assert_eq!(fs::read_to_string(&path).unwrap(), "local initial");

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn closing_window_with_multiple_dirty_tabs_and_save_as_on_close() {
    let (mut driver, dir) = new_driver("multi-dirty-close");
    let a = dir.join("a.md");
    let b = dir.join("b.md");
    fs::write(&a, "a").unwrap();
    fs::write(&b, "b").unwrap();

    open_file(&mut driver, MAIN_WINDOW, a, false);
    open_file(&mut driver, MAIN_WINDOW, b, false);
    driver.with(|app| {
        app.main_window.tabs[0].handle.insert("1 ");
        app.main_window.tabs[1].handle.insert("2 ");
    });

    driver.send(Msg::RequestCloseWindow(MAIN_WINDOW));
    assert!(
        driver.shows(
            "“a.md” and 1 other document have unsaved changes. Do you want to close without saving?"
        ),
        "window close prompt must account for additional dirty tabs: {:?}",
        driver.texts()
    );
    driver.press("Cancel");

    // Closing an untitled dirty tab via Save + SaveAsChosen must finish closing the tab.
    driver.send(Msg::NewTab(MAIN_WINDOW));
    let untitled_id = driver.with(|app| {
        let tab = app.main_window.active().unwrap();
        tab.handle.insert("draft");
        tab.id
    });
    let saved_path = dir.join("saved-draft.md");
    driver.send(Msg::CloseTab(MAIN_WINDOW, 2));
    driver.press("Save");
    driver.send(Msg::SaveAsChosen(MAIN_WINDOW, untitled_id, saved_path));
    settle_io(&mut driver);
    assert_eq!(
        driver.with(|app| app.main_window.tabs.len()),
        2,
        "Save As initiated from close confirmation must close the tab once saved"
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn refusing_cross_window_drag_of_sole_tab_restores_source_window() {
    let (mut driver, dir) = new_driver("sole-tab-drag-refused");
    let a = dir.join("a.md");
    let b = dir.join("b.md");
    fs::write(&a, "# A\n").unwrap();
    fs::write(&b, "# B\n").unwrap();

    open_file(&mut driver, MAIN_WINDOW, a, false);
    open_file(&mut driver, MAIN_WINDOW, b, true);
    let other_id = driver.with(|app| app.extra_windows[0].id);
    assert_eq!(driver.window_count(), 2);

    driver.send(Msg::DragTab(other_id, 0, DragPhase::Began));
    driver.send(Msg::TabOver(MAIN_WINDOW, 0));
    assert_eq!(driver.window_count(), 1);

    driver.send(Msg::DragTab(other_id, 0, DragPhase::Refused));
    assert_eq!(
        driver.window_count(),
        2,
        "canceling a drag that emptied the source window must restore that window"
    );
    assert_eq!(tab_titles(&driver, MAIN_WINDOW), ["a.md"]);
    assert_eq!(tab_titles(&driver, other_id), ["b.md"]);

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn poll_fingerprints_detects_inactive_tab_changes_and_save_as_blocks_duplicates() {
    let (mut driver, dir) = new_driver("inactive-poll-dup-saveas");
    let a = dir.join("a.md");
    let b = dir.join("b.md");
    fs::write(&a, "a1").unwrap();
    fs::write(&b, "b1").unwrap();

    open_file(&mut driver, MAIN_WINDOW, a.clone(), false);
    open_file(&mut driver, MAIN_WINDOW, b, false);
    assert_eq!(driver.with(|app| app.main_window.active_tab), 1);

    fs::write(&a, "a externally changed").unwrap();
    driver.send(Msg::PollFingerprints);
    settle_io(&mut driver);
    assert_eq!(
        driver.with(|app| app.main_window.tabs[0].disk_conflict),
        Some(DiskConflict::ModifiedExternally),
        "inactive backed tabs must also detect external disk edits"
    );

    let tab_b_id = driver.with(|app| app.main_window.tabs[1].id);
    driver.send(Msg::SaveAsChosen(MAIN_WINDOW, tab_b_id, a.clone()));
    settle_io(&mut driver);
    assert_ne!(
        driver.with(|app| app.main_window.tabs[1].path.clone()),
        Some(a),
        "Save As must not allow two open tabs to share the same file path"
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn recovery_alert_preserves_backup_on_defer_restore_and_read_failure() {
    use crate::backup::{self, BackupRecord};

    let dir = unique_test_dir("recovery-preserve");
    let backups = dir.join("backups");
    let record = BackupRecord {
        version: BackupRecord::CURRENT_VERSION,
        backup_id: "recover-test-1".to_owned(),
        original_path: None,
        original_mtime_secs: None,
        original_size: None,
        backup_timestamp_secs: backup::now_secs(),
        owner_pid: 999_999,
        display_name: "draft.md".to_owned(),
    };
    backup::write_backup(&backups, &record, "recovered text\r\n").unwrap();

    // Deferring recovery (Escape) clears the prompt without deleting the backup.
    let mut driver = AppDriver::with_size(1000.0, 700.0, |sender| {
        let mut app = BlinkApp::new_for_test(sender, backups.clone());
        app.recovery_queue.push_back(record.clone());
        app
    });
    assert!(driver.shows("Recover Unsaved Document?"));
    driver.send(Msg::DeferRecovery);
    assert!(driver.with(|app| app.recovery_queue.is_empty()));
    assert!(backup::read_content(&backups, &record.backup_id).is_ok());

    // Restoring opens the document and keeps the backup file until explicitly saved/closed.
    let mut driver2 = AppDriver::with_size(1000.0, 700.0, |sender| {
        let mut app = BlinkApp::new_for_test(sender, backups.clone());
        app.recovery_queue.push_back(record.clone());
        app
    });
    driver2.press("Restore");
    assert_eq!(
        driver2.with(|app| app.main_window.active().unwrap().text()),
        "recovered text\r\n"
    );
    assert!(backup::read_content(&backups, &record.backup_id).is_ok());

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn portal_error_close_others_notice_and_save_refreshes_folder_sidebar() {
    let (mut driver, dir) = new_driver("portal-close-refresh");
    let notes = dir.join("notes");
    fs::create_dir_all(&notes).unwrap();
    let existing = notes.join("one.md");
    fs::write(&existing, "# One\n").unwrap();

    open_folder(&mut driver, MAIN_WINDOW, notes.clone());
    assert!(driver.shows("one.md"));

    // Portal errors surface as user-visible toasts.
    driver.send(Msg::PortalError(MAIN_WINDOW, "portal busy".to_owned()));
    assert!(driver.shows("Could not open file dialog: portal busy"));

    // Saving a new file inside the open folder refreshes the sidebar listing off-thread.
    let tab_id = driver.with(|app| {
        let tab = app.main_window.active().unwrap();
        tab.handle.insert("# Added\n");
        tab.id
    });
    driver.send(Msg::SaveAsChosen(
        MAIN_WINDOW,
        tab_id,
        notes.join("added.md"),
    ));
    settle_io(&mut driver);
    assert!(driver.shows("added.md"));

    // Close Others notifies the user when modified tabs are kept open.
    open_file(&mut driver, MAIN_WINDOW, existing, false);
    driver.with(|app| app.main_window.tabs[0].handle.insert("unsaved "));
    driver.send(Msg::CloseOtherTabs(MAIN_WINDOW, 1));
    assert!(driver.shows("Kept 1 unsaved tab open"));

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn focus_mode_keeps_conflict_banner_and_search_visible_and_escape_closes_search_first() {
    let (mut driver, dir) = new_driver("focus-banner-search");
    let path = dir.join("doc.md");
    fs::write(&path, "# Hello\n\nSome text.\n").unwrap();

    open_file(&mut driver, MAIN_WINDOW, path.clone(), false);
    driver.send(Msg::ToggleFocusMode(MAIN_WINDOW));
    assert!(driver.with(|app| app.main_window.focus_mode));

    fs::write(&path, "# Externally changed\n").unwrap();
    driver.send(Msg::PollFingerprints);
    settle_io(&mut driver);
    assert!(
        driver.shows("Reload"),
        "conflict banner must remain visible in Focus Mode: {:?}",
        driver.texts()
    );

    driver.send(Msg::OpenFind(MAIN_WINDOW));
    assert!(
        driver.shows("Close Search"),
        "explicitly opened search bar must remain visible in Focus Mode: {:?}",
        driver.texts()
    );

    driver.shortcut("Escape");
    assert!(
        driver.with(
            |app| app.main_window.focus_mode && !app.main_window.active().unwrap().search.open
        ),
        "first Escape in Focus Mode must close search before exiting Focus Mode"
    );
    driver.shortcut("Escape");
    assert!(
        driver.with(|app| !app.main_window.focus_mode),
        "second Escape should exit Focus Mode"
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn preview_mode_hides_cursor_position_and_window_menu_content_width_persists() {
    let (mut driver, dir) = new_driver("preview-status-width");
    let path = dir.join("doc.md");
    fs::write(&path, "# Preview\n").unwrap();

    open_file(&mut driver, MAIN_WINDOW, path, false);
    driver.send(Msg::SetViewMode(MAIN_WINDOW, ViewMode::Preview));
    assert!(
        !driver.shows("Ln 1, Col 1"),
        "Preview-only mode must not display hidden editor cursor coordinates"
    );

    driver.send(Msg::SetContentWidth(MAIN_WINDOW, 800));
    assert_eq!(
        driver.with(|app| app.settings.content_width),
        800,
        "changing content width from window menu should keep settings in sync"
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn stale_toggle_task_version_does_not_mutate_edited_document() {
    let (mut driver, dir) = new_driver("stale-toggle-task");
    let path = dir.join("tasks.md");
    fs::write(&path, "- [ ] First\n").unwrap();

    open_file(&mut driver, MAIN_WINDOW, path, false);
    let (tab_id, old_version) = driver.with(|app| {
        let tab = app.main_window.active().unwrap();
        let old = tab.handle.version();
        tab.handle.insert("# Prefix\n\n");
        (tab.id, old)
    });
    driver.send(Msg::ToggleTask(MAIN_WINDOW, tab_id, 2, old_version));
    assert_eq!(
        driver.with(|app| app.main_window.active().unwrap().text()),
        "# Prefix\n\n- [ ] First\n",
        "stale task checkbox click must be ignored after buffer version advances"
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn vertical_split_balances_editor_and_preview_heights() {
    let dir = unique_test_dir("vertical-split-balance");
    let backups = dir.join("backups");
    let md_path = dir.join("doc.md");
    fs::write(
        &md_path,
        "# Heading\n\nSome **bold** text and `code`.\n\n```rust\nfn main() {}\n```\n",
    )
    .unwrap();

    let mut driver = AppDriver::with_size(580.0, 520.0, |sender| {
        BlinkApp::new_for_test(sender, backups)
    });
    open_file(&mut driver, MAIN_WINDOW, md_path, false);
    driver.send(Msg::SetViewMode(MAIN_WINDOW, ViewMode::Split));

    let ((src_w, src_h), (prev_w, prev_h)) = crate::app::views::panes::last_split_pane_sizes();
    let total_h = src_h + prev_h;
    assert!(
        total_h > 300.0,
        "expected usable split height, got source={src_w}x{src_h}, preview={prev_w}x{prev_h}"
    );
    assert!(
        src_h >= 150.0 && prev_h >= 150.0,
        "vertical split must not starve either pane: source={src_w}x{src_h}, preview={prev_w}x{prev_h}"
    );
    let src_ratio = src_h / total_h;
    let prev_ratio = prev_h / total_h;
    assert!(
        (0.45..=0.55).contains(&src_ratio) && (0.45..=0.55).contains(&prev_ratio),
        "vertical split heights must be balanced (~50/50): source={src_h} ({src_ratio:.2}), preview={prev_h} ({prev_ratio:.2})"
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn horizontal_split_balances_editor_and_preview_widths() {
    let dir = unique_test_dir("horizontal-split-balance");
    let backups = dir.join("backups");
    let md_path = dir.join("short.md");
    fs::write(&md_path, "# Hi\n").unwrap();

    let mut driver = AppDriver::with_size(960.0, 720.0, |sender| {
        BlinkApp::new_for_test(sender, backups)
    });
    open_file(&mut driver, MAIN_WINDOW, md_path, false);
    driver.send(Msg::SetViewMode(MAIN_WINDOW, ViewMode::Split));

    let ((src_w, src_h), (prev_w, prev_h)) = crate::app::views::panes::last_split_pane_sizes();
    let total_w = src_w + prev_w;
    assert!(
        total_w > 700.0,
        "expected usable split width, got source={src_w}x{src_h}, preview={prev_w}x{prev_h}"
    );
    let src_ratio = src_w / total_w;
    let prev_ratio = prev_w / total_w;
    assert!(
        (0.45..=0.55).contains(&src_ratio) && (0.45..=0.55).contains(&prev_ratio),
        "horizontal split widths must be balanced (~50/50): source={src_w} ({src_ratio:.2}), preview={prev_w} ({prev_ratio:.2})"
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn source_and_preview_panes_fill_content_width() {
    let dir = unique_test_dir("content-width-fill");
    let backups = dir.join("backups");
    let md_path = dir.join("short.md");
    fs::write(&md_path, "# Hi\n").unwrap();

    let mut driver = AppDriver::with_size(1100.0, 720.0, |sender| {
        BlinkApp::new_for_test(sender, backups.clone())
    });
    open_file(&mut driver, MAIN_WINDOW, md_path.clone(), false);

    let (_, preview_w) = crate::app::views::panes::last_content_column_widths();
    assert!(
        (preview_w - 900.0).abs() <= 2.0,
        "preview column must fill content_width=900, got {preview_w}"
    );

    driver.send(Msg::SetViewMode(MAIN_WINDOW, ViewMode::Source));
    let (editor_w, _) = crate::app::views::panes::last_content_column_widths();
    assert!(
        (editor_w - 900.0).abs() <= 2.0,
        "source editor must fill content_width=900, got {editor_w}"
    );

    driver.send(Msg::SetContentWidth(MAIN_WINDOW, 1000));
    let (editor_w, _) = crate::app::views::panes::last_content_column_widths();
    assert!(
        (editor_w - 1000.0).abs() <= 2.0,
        "source editor must widen to content_width=1000, got {editor_w}"
    );

    driver.send(Msg::SetContentWidth(MAIN_WINDOW, 700));
    let (editor_w, _) = crate::app::views::panes::last_content_column_widths();
    assert!(
        (editor_w - 700.0).abs() <= 2.0,
        "source editor must narrow to content_width=700, got {editor_w}"
    );

    let mut narrow = AppDriver::with_size(640.0, 600.0, |sender| {
        BlinkApp::new_for_test(sender, backups)
    });
    open_file(&mut narrow, MAIN_WINDOW, md_path, false);
    let (_, narrow_preview_w) = crate::app::views::panes::last_content_column_widths();
    assert!(
        (narrow_preview_w - 584.0).abs() <= 2.0,
        "preview column must fill narrow viewport minus margins, got {narrow_preview_w}"
    );
    narrow.send(Msg::SetViewMode(MAIN_WINDOW, ViewMode::Source));
    let (narrow_editor_w, _) = crate::app::views::panes::last_content_column_widths();
    assert!(
        (narrow_editor_w - 640.0).abs() <= 2.0,
        "source editor must fill narrow viewport width, got {narrow_editor_w}"
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn default_window_size_fits_horizontal_split() {
    let defaults = crate::config::Settings::default();
    assert!(
        defaults.window_width >= 960,
        "default window width {} should comfortably fit horizontal split",
        defaults.window_width
    );
    assert!(
        defaults.window_height >= 680,
        "default window height {} should comfortably fit document editing",
        defaults.window_height
    );
}

#[test]
fn untitled_starts_in_split_and_opening_file_switches_empty_window_to_preview() {
    let (mut driver, dir) = new_driver("default-view-mode-empty");
    let cli_doc = dir.join("cli.md");
    let dialog_doc = dir.join("dialog.md");
    fs::write(&cli_doc, "# CLI\n").unwrap();
    fs::write(&dialog_doc, "# Dialog\n").unwrap();

    assert_eq!(
        driver.with(|app| app.main_window.view_mode),
        ViewMode::Split
    );

    driver.send(Msg::OpenTargets(vec![OpenTarget::Path(cli_doc)]));
    settle_io(&mut driver);
    assert_eq!(
        driver.with(|app| app.main_window.view_mode),
        ViewMode::Preview
    );

    driver.send(Msg::ToggleOpenInTabs);
    driver.send(Msg::NewTab(MAIN_WINDOW));
    let untitled_win = driver.with(|app| app.extra_windows[0].id);
    assert_eq!(
        driver.with(|app| app.extra_windows[0].view_mode),
        ViewMode::Split
    );

    open_file(&mut driver, untitled_win, dialog_doc, false);
    assert_eq!(
        driver.with(|app| app.extra_windows[0].view_mode),
        ViewMode::Preview
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn opening_file_in_new_window_defaults_to_preview() {
    let (mut driver, dir) = new_driver("default-view-mode-new-win");
    let a = dir.join("a.md");
    let b = dir.join("b.md");
    let c = dir.join("c.md");
    fs::write(&a, "# A\n").unwrap();
    fs::write(&b, "# B\n").unwrap();
    fs::write(&c, "# C\n").unwrap();

    open_file(&mut driver, MAIN_WINDOW, a, false);
    driver.send(Msg::SetViewMode(MAIN_WINDOW, ViewMode::Source));

    open_file(&mut driver, MAIN_WINDOW, b, true);
    assert_eq!(
        driver.with(|app| app.main_window.view_mode),
        ViewMode::Source
    );
    assert_eq!(
        driver.with(|app| app.extra_windows[0].view_mode),
        ViewMode::Preview
    );

    driver.send(Msg::ToggleOpenInTabs);
    open_file(&mut driver, MAIN_WINDOW, c, false);
    assert_eq!(
        driver.with(|app| app.extra_windows[1].view_mode),
        ViewMode::Preview
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn opening_additional_tab_preserves_active_window_view_mode() {
    let (mut driver, dir) = new_driver("default-view-mode-preserve");
    let a = dir.join("a.md");
    let b = dir.join("b.md");
    let c = dir.join("c.md");
    fs::write(&a, "# A\n").unwrap();
    fs::write(&b, "# B\n").unwrap();
    fs::write(&c, "# C\n").unwrap();

    open_file(&mut driver, MAIN_WINDOW, a, false);
    assert_eq!(
        driver.with(|app| app.main_window.view_mode),
        ViewMode::Preview
    );

    driver.send(Msg::SetViewMode(MAIN_WINDOW, ViewMode::Source));
    open_file(&mut driver, MAIN_WINDOW, b, false);
    assert_eq!(
        driver.with(|app| app.main_window.view_mode),
        ViewMode::Source
    );

    driver.send(Msg::SetViewMode(MAIN_WINDOW, ViewMode::Split));
    open_file(&mut driver, MAIN_WINDOW, c, false);
    assert_eq!(
        driver.with(|app| app.main_window.view_mode),
        ViewMode::Split
    );

    let (mut driver2, dir2) = new_driver("default-view-mode-dirty-untitled");
    let d = dir2.join("d.md");
    fs::write(&d, "# D\n").unwrap();
    driver2.with(|app| app.main_window.active().unwrap().handle.insert("draft"));
    open_file(&mut driver2, MAIN_WINDOW, d, false);
    assert_eq!(driver2.with(|app| app.main_window.tabs.len()), 2);
    assert_eq!(
        driver2.with(|app| app.main_window.view_mode),
        ViewMode::Split
    );

    let _ = fs::remove_dir_all(dir);
    let _ = fs::remove_dir_all(dir2);
}

#[test]
fn tab_detach_and_refused_drag_restore_preserve_view_mode() {
    let (mut driver, dir) = new_driver("default-view-mode-detach");
    for name in ["a.md", "b.md", "c.md"] {
        let path = dir.join(name);
        fs::write(&path, format!("# {name}\n")).unwrap();
        open_file(&mut driver, MAIN_WINDOW, path, false);
    }
    driver.send(Msg::SetViewMode(MAIN_WINDOW, ViewMode::Source));

    driver.send(Msg::MoveTabToNewWindow(MAIN_WINDOW, 2));
    assert_eq!(
        driver.with(|app| app.extra_windows[0].view_mode),
        ViewMode::Source
    );

    driver.send(Msg::DragTab(MAIN_WINDOW, 1, DragPhase::Began));
    driver.send(Msg::DetachTab);
    driver.send(Msg::DragTab(MAIN_WINDOW, 1, DragPhase::Ended));
    let detached_id = driver.with(|app| app.extra_windows[1].id);
    assert_eq!(
        driver.with(|app| app.extra_windows[1].view_mode),
        ViewMode::Source
    );

    driver.send(Msg::SetViewMode(detached_id, ViewMode::Split));
    driver.send(Msg::DragTab(detached_id, 0, DragPhase::Began));
    driver.send(Msg::TabOver(MAIN_WINDOW, 0));
    driver.send(Msg::DragTab(detached_id, 0, DragPhase::Refused));
    assert_eq!(
        driver.with(|app| app
            .extra_windows
            .iter()
            .find(|w| w.id == detached_id)
            .unwrap()
            .view_mode),
        ViewMode::Split
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn closing_last_preview_tab_resets_fresh_untitled_to_split() {
    let (mut driver, dir) = new_driver("close-last-preview-resets-split");
    let a = dir.join("a.md");
    fs::write(&a, "# A\n").unwrap();

    open_file(&mut driver, MAIN_WINDOW, a, false);
    assert_eq!(
        driver.with(|app| app.main_window.view_mode),
        ViewMode::Preview
    );

    driver.send(Msg::CloseTab(MAIN_WINDOW, 0));
    assert_eq!(driver.with(|app| app.main_window.tabs.len()), 1);
    assert!(driver.with(|app| app.main_window.tabs[0].is_empty_untitled()));
    assert_eq!(
        driver.with(|app| app.main_window.view_mode),
        ViewMode::Split
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn opening_file_in_emptied_folder_window_switches_to_preview_and_reuses_window() {
    let (mut driver, dir) = new_driver("emptied-folder-window-open");
    let folder = dir.join("notes");
    fs::create_dir_all(&folder).unwrap();
    let a = folder.join("a.md");
    let b = folder.join("b.md");
    fs::write(&a, "# A\n").unwrap();
    fs::write(&b, "# B\n").unwrap();

    open_folder(&mut driver, MAIN_WINDOW, folder);
    open_file(&mut driver, MAIN_WINDOW, a.clone(), false);
    driver.send(Msg::SetViewMode(MAIN_WINDOW, ViewMode::Source));
    driver.send(Msg::CloseTab(MAIN_WINDOW, 0));
    assert!(driver.with(|app| app.main_window.tabs.is_empty()));

    open_file(&mut driver, MAIN_WINDOW, b, false);
    assert_eq!(driver.window_count(), 1);
    assert_eq!(driver.with(|app| app.main_window.tabs.len()), 1);
    assert_eq!(
        driver.with(|app| app.main_window.view_mode),
        ViewMode::Preview
    );

    driver.send(Msg::SetViewMode(MAIN_WINDOW, ViewMode::Source));
    driver.send(Msg::CloseTab(MAIN_WINDOW, 0));
    assert!(driver.with(|app| app.main_window.tabs.is_empty()));

    driver.send(Msg::ToggleOpenInTabs);
    assert!(!driver.with(|app| app.settings.open_in_tabs));
    open_file(&mut driver, MAIN_WINDOW, a, false);
    assert_eq!(driver.window_count(), 1);
    assert_eq!(driver.with(|app| app.main_window.tabs.len()), 1);
    assert_eq!(
        driver.with(|app| app.main_window.active().unwrap().title()),
        "a.md"
    );
    assert_eq!(
        driver.with(|app| app.main_window.view_mode),
        ViewMode::Preview
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn preview_renders_local_svg_as_picture_instead_of_alt_text() {
    let (mut driver, dir) = new_driver("preview-local-svg");
    fs::write(
        dir.join("diagram.svg"),
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 200 100\"><rect width=\"200\" height=\"100\" fill=\"#2266cc\"/></svg>",
    )
    .expect("write svg");
    let md_path = dir.join("doc.md");
    fs::write(&md_path, "# Images\n\n![Fallback Alt](diagram.svg)\n").expect("write md");

    open_file(&mut driver, MAIN_WINDOW, md_path, false);
    driver.send(Msg::SetViewMode(MAIN_WINDOW, ViewMode::Preview));

    assert!(driver.shows("Images"));
    assert!(
        driver.shows("Fallback Alt"),
        "expected picture accessible name to be exposed"
    );
    assert!(
        !driver.texts().iter().any(|text| text == "Fallback Alt"),
        "local SVG fell back to alt-text label instead of rendering a picture: {:?}",
        driver.texts()
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn narrow_view_switcher_floats_at_bottom_and_hides_in_focus_mode() {
    let (mut driver, dir) = new_driver("narrow-view-switcher");
    let path = dir.join("narrow.md");
    fs::write(&path, "# Narrow\n\nBody text.\n").unwrap();
    let bottom_switcher = |driver: &AppDriver<BlinkApp>| {
        driver.drawn_backgrounds().into_iter().find(|bg| {
            bg.rect.y > 500.0
                && bg.rect.height < 64.0
                && bg.rect.width < 320.0
                && bg.radii[0] >= 12.0
        })
    };

    open_file(&mut driver, MAIN_WINDOW, path, false);
    assert!(bottom_switcher(&driver).is_none());

    driver.resize(360.0, 600.0);
    let bottom = bottom_switcher(&driver).expect("narrow view switcher should float at the bottom");
    assert!(
        bottom.rect.y > 500.0,
        "floating bottom view switcher should sit near the bottom edge: {bottom:?}"
    );

    driver.press("Edit");
    assert_eq!(
        driver.with(|app| app.main_window.view_mode),
        ViewMode::Source
    );
    driver.press("Split");
    assert_eq!(
        driver.with(|app| app.main_window.view_mode),
        ViewMode::Split
    );
    driver.press("Preview");
    assert_eq!(
        driver.with(|app| app.main_window.view_mode),
        ViewMode::Preview
    );

    driver.send(Msg::ToggleFocusMode(MAIN_WINDOW));
    assert!(bottom_switcher(&driver).is_none());
    assert!(!driver.shows("Edit"));

    driver.send(Msg::ExitFocusMode(MAIN_WINDOW));
    assert!(bottom_switcher(&driver).is_some());

    driver.resize(1000.0, 700.0);
    assert!(bottom_switcher(&driver).is_none());
    driver.press("Edit");
    assert_eq!(
        driver.with(|app| app.main_window.view_mode),
        ViewMode::Source
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn toolbar_find_button_toggles_search_and_reports_active_state() {
    use meridian_toolkit::{CheckState, Role};

    let (mut driver, dir) = new_driver("toolbar-find-toggle");
    let path = dir.join("find.md");
    fs::write(&path, "alpha beta\n").unwrap();
    open_file(&mut driver, MAIN_WINDOW, path, false);

    assert_eq!(driver.check_state("Find"), Some(CheckState::Unchecked));
    assert!(
        driver
            .drawn_background_of_key(("find-toggle", MAIN_WINDOW))
            .is_none()
    );

    driver.press_as(Role::Button, "Find");
    assert!(driver.with(|app| app.main_window.active().unwrap().search.open));
    assert!(
        driver
            .drawn_background_of_key(("find-toggle", MAIN_WINDOW))
            .is_some()
    );

    driver.press_as(Role::Button, "Find");
    assert!(!driver.with(|app| app.main_window.active().unwrap().search.open));
    assert_eq!(driver.check_state("Find"), Some(CheckState::Unchecked));
    assert!(
        driver
            .drawn_background_of_key(("find-toggle", MAIN_WINDOW))
            .is_none()
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn preview_image_scales_to_narrow_split_pane_via_aspect_fit() {
    let dir = unique_test_dir("aspect-fit-narrow-split");
    let img_path = dir.join("wide.png");
    fs::write(&img_path, crate::preview::png_bytes(1600, 800)).unwrap();
    let md_path = dir.join("doc.md");
    fs::write(&md_path, "![Wide banner](wide.png)\n").unwrap();

    let backups = dir.join("backups");
    let mut driver = AppDriver::with_size(1000.0, 700.0, |sender| {
        BlinkApp::new_for_test(sender, backups)
    });
    open_file(&mut driver, MAIN_WINDOW, md_path, false);
    driver.send(Msg::SetViewMode(MAIN_WINDOW, ViewMode::Split));
    driver.resize(800.0, 700.0);

    let (_, (prev_w, _)) = crate::app::views::panes::last_split_pane_sizes();
    let (_, col_w) = crate::app::views::panes::last_content_column_widths();
    assert!(
        prev_w < 500.0 && col_w <= prev_w + 1.0,
        "split preview column ({col_w}) must fit narrow pane ({prev_w}) without horizontal overflow"
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn editor_and_preview_scroll_under_floating_toolbar() {
    let (mut driver, dir) = new_driver("under-toolbar-scroll");
    let path = dir.join("long.md");
    let mut content = String::new();
    for idx in 1..=80 {
        use std::fmt::Write as _;
        let _ = write!(content, "Paragraph {idx} with enough text to scroll.\n\n");
    }
    fs::write(&path, &content).unwrap();
    open_file(&mut driver, MAIN_WINDOW, path, false);
    driver.resize(900.0, 480.0);

    assert!(
        driver
            .drawn_background_of_key("scrolled-header-band")
            .is_none(),
        "unscrolled preview must not mount scrolled-header-band"
    );
    driver.scroll(160.0);
    assert!(
        driver
            .drawn_background_of_key("scrolled-header-band")
            .is_some(),
        "scrolled preview under_toolbar must mount frosted scrolled-header-band"
    );

    driver.send(Msg::SetViewMode(MAIN_WINDOW, ViewMode::Source));
    assert!(
        driver
            .drawn_background_of_key("scrolled-header-band")
            .is_none(),
        "unscrolled source editor must not mount scrolled-header-band"
    );
    driver.scroll(160.0);
    assert!(
        driver
            .drawn_background_of_key("scrolled-header-band")
            .is_some(),
        "scrolled source editor under_toolbar must mount frosted scrolled-header-band"
    );

    driver.shortcut("<Control>f");
    assert!(
        driver
            .drawn_background_of_key("scrolled-header-band")
            .is_none(),
        "opening pinned search bar must suppress toolbar scrolled-header-band"
    );
    driver.send(Msg::CloseSearch(MAIN_WINDOW));
    assert!(
        driver
            .drawn_background_of_key("scrolled-header-band")
            .is_some(),
        "closing search bar must restore scrolled-header-band while scrolled"
    );

    // Narrow stacked split mode drives scrolled-header-band from the top source pane only.
    driver.send(Msg::SetViewMode(MAIN_WINDOW, ViewMode::Split));
    driver.resize(520.0, 600.0);
    driver.scroll(-400.0);
    assert!(
        driver
            .drawn_background_of_key("scrolled-header-band")
            .is_none(),
        "unscrolled top source pane in stacked split must not mount header band"
    );
    driver.scroll_in("Paragraph 1 with enough text to scroll.", 200.0);
    assert!(
        driver
            .drawn_background_of_key("scrolled-header-band")
            .is_none(),
        "scrolling bottom preview pane in stacked split must not mount top header band"
    );
    driver.scroll(160.0);
    assert!(
        driver
            .drawn_background_of_key("scrolled-header-band")
            .is_some(),
        "scrolling top source pane in stacked split must mount top header band"
    );

    // Multi-tab pinned tab bar suppresses toolbar scrolled-header-band.
    driver.send(Msg::NewTab(MAIN_WINDOW));
    driver.send(Msg::SelectTab(MAIN_WINDOW, 0));
    assert!(
        driver
            .drawn_background_of_key("scrolled-header-band")
            .is_none(),
        "pinned tab bar must suppress toolbar scrolled-header-band"
    );

    // Focus mode hides the toolbar and its scrolled-header-band.
    driver.send(Msg::ToggleFocusMode(MAIN_WINDOW));
    assert!(
        driver
            .drawn_background_of_key("scrolled-header-band")
            .is_none(),
        "focus mode must hide toolbar scrolled-header-band"
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn fingerprint_poll_pauses_while_suspended_and_resumes_when_unsuspended() {
    let dir = unique_test_dir("suspend-poll");
    let backups = dir.join("backups");
    let path = dir.join("shared.md");
    fs::write(&path, "initial").unwrap();

    let mut driver = AppDriver::with_size(1000.0, 700.0, |sender| {
        BlinkApp::new_for_test(sender, backups)
            .with_fingerprint_poll_interval(Duration::from_millis(30))
    });
    open_file(&mut driver, MAIN_WINDOW, path.clone(), false);

    let mut suspended = WindowState::default();
    suspended.suspended = true;
    driver.set_window_state(suspended);

    thread::sleep(Duration::from_millis(20));
    fs::write(&path, "externally updated content").unwrap();

    let deadline = Instant::now() + Duration::from_millis(180);
    while Instant::now() < deadline {
        thread::sleep(Duration::from_millis(15));
        driver.settle();
    }
    assert_eq!(
        driver.with(|app| app.main_window.active().unwrap().disk_conflict),
        None,
        "fingerprint poll timer must not fire while suspended"
    );

    driver.set_window_state(WindowState::default());
    driver.run_until("fingerprint poll after resume", |d| {
        d.with(|app| app.main_window.active().unwrap().disk_conflict)
            == Some(DiskConflict::ModifiedExternally)
    });

    driver.press("Reload");
    settle_io(&mut driver);
    assert_eq!(
        driver.with(|app| app.main_window.active().unwrap().text()),
        "externally updated content"
    );

    thread::sleep(Duration::from_millis(20));
    fs::write(&path, "third external revision on disk").unwrap();
    driver.run_until("periodic fingerprint poll after resume", |d| {
        d.with(|app| app.main_window.active().unwrap().disk_conflict)
            == Some(DiskConflict::ModifiedExternally)
    });

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn recovery_queue_processes_multiple_backups_in_fifo_order() {
    use crate::backup::{self, BackupRecord};

    let dir = unique_test_dir("recovery-fifo");
    let backups = dir.join("backups");
    let make_record = |id: &str, name: &str| BackupRecord {
        version: BackupRecord::CURRENT_VERSION,
        backup_id: id.to_owned(),
        original_path: None,
        original_mtime_secs: None,
        original_size: None,
        backup_timestamp_secs: backup::now_secs(),
        owner_pid: 999_999,
        display_name: name.to_owned(),
    };
    let first = make_record("fifo-1", "first.md");
    let second = make_record("fifo-2", "second.md");
    let third = make_record("fifo-3", "third.md");
    backup::write_backup(&backups, &first, "first body").unwrap();
    backup::write_backup(&backups, &second, "second body").unwrap();
    backup::write_backup(&backups, &third, "third body").unwrap();

    let mut driver = AppDriver::with_size(1000.0, 700.0, |sender| {
        let mut app = BlinkApp::new_for_test(sender, backups.clone());
        app.recovery_queue.push_back(first.clone());
        app.recovery_queue.push_back(second.clone());
        app.recovery_queue.push_back(third.clone());
        app
    });

    assert!(driver.shows("Unsaved changes to “first.md” were found from a previous session."));
    driver.press("Restore");
    assert_eq!(
        driver.with(|app| app.main_window.active().unwrap().text()),
        "first body"
    );

    assert!(driver.shows("Unsaved changes to “second.md” were found from a previous session."));
    driver.send(Msg::DiscardRecovery);
    assert!(backup::read_content(&backups, &second.backup_id).is_err());

    assert!(driver.shows("Unsaved changes to “third.md” were found from a previous session."));
    driver.send(Msg::DeferRecovery);
    assert!(driver.with(|app| app.recovery_queue.is_empty()));
    assert!(backup::read_content(&backups, &third.backup_id).is_ok());

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn typed_background_error_messages_format_and_toast() {
    assert_eq!(
        SettingsSaveError::Io("disk full".to_owned()).to_string(),
        "disk full"
    );
    assert_eq!(
        ExportError::PdfRender("cairo error".to_owned()).to_string(),
        "cairo error"
    );
    assert_eq!(
        ExportError::Write("permission denied".to_owned()).to_string(),
        "permission denied"
    );

    let (mut driver, dir) = new_driver("typed-errors");
    driver.send(Msg::SettingsSaved(Err(SettingsSaveError::Io(
        "read-only fs".to_owned(),
    ))));
    driver.send(Msg::ExportFinished(
        MAIN_WINDOW,
        Err(ExportError::Write("permission denied".to_owned())),
    ));
    assert!(driver.shows("Could not export the file: permission denied"));

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn concurrent_edit_during_save_keeps_persistence_timers_armed() {
    let (mut driver, dir) = new_driver("concurrent-save");
    let md_path = dir.join("note.md");
    fs::write(&md_path, "initial").unwrap();
    open_file(&mut driver, MAIN_WINDOW, md_path.clone(), false);

    let (tab_id, saved_version, generation, backup_id) = driver.with(|app| {
        let tab = app.main_window.active().unwrap();
        (
            tab.id,
            tab.handle.version(),
            tab.save_generation,
            tab.backup_id.clone(),
        )
    });
    // Edit after the save snapshot was taken so `tab.handle.version() > saved_version`.
    driver.with(|app| {
        let tab = app.main_window.active().unwrap();
        tab.handle.insert(" more text");
    });
    driver.send(Msg::SaveFinished {
        win_id: MAIN_WINDOW,
        tab_id,
        path: md_path,
        canonical: None,
        fallback_name: "note.md".to_owned(),
        saved_version,
        generation,
        result: Ok((None, backup_id)),
    });

    assert!(
        driver.with(|app| app.has_backup_timer(tab_id)),
        "backup timer must stay armed when edits arrived during an in-flight save"
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn stale_fingerprint_poll_after_save_does_not_flag_conflict() {
    let (mut driver, dir) = new_driver("stale-poll-save");
    let path = dir.join("note.md");
    fs::write(&path, "v1").unwrap();

    open_file(&mut driver, MAIN_WINDOW, path.clone(), false);
    let (tab_id, old_fp, old_gen) = driver.with(|app| {
        let tab = app.main_window.active().unwrap();
        (tab.id, tab.fingerprint.unwrap(), tab.save_generation)
    });

    driver.with(|app| {
        app.main_window.active().unwrap().handle.insert(" updated");
    });
    driver.send(Msg::Save(MAIN_WINDOW));
    settle_io(&mut driver);

    driver.send(Msg::FingerprintsPolled(vec![PolledConflict {
        tab_id,
        path,
        expected: old_fp,
        save_generation: old_gen,
        conflict: DiskConflict::ModifiedExternally,
    }]));

    assert_eq!(
        driver.with(|app| app.main_window.active().unwrap().disk_conflict),
        None,
        "stale fingerprint poll from before save must not flag ModifiedExternally"
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn stale_fingerprint_poll_after_save_as_does_not_flag_conflict() {
    let (mut driver, dir) = new_driver("stale-poll-save-as");
    let first = dir.join("first.md");
    let second = dir.join("second.md");
    fs::write(&first, "alpha").unwrap();

    open_file(&mut driver, MAIN_WINDOW, first.clone(), false);
    let (tab_id, old_fp, old_gen) = driver.with(|app| {
        let tab = app.main_window.active().unwrap();
        (tab.id, tab.fingerprint.unwrap(), tab.save_generation)
    });

    driver.send(Msg::SaveAsChosen(MAIN_WINDOW, tab_id, second));
    settle_io(&mut driver);

    driver.send(Msg::FingerprintsPolled(vec![PolledConflict {
        tab_id,
        path: first,
        expected: old_fp,
        save_generation: old_gen,
        conflict: DiskConflict::DeletedOnDisk,
    }]));

    assert_eq!(
        driver.with(|app| app.main_window.active().unwrap().disk_conflict),
        None,
        "stale fingerprint poll for previous Save As path must be ignored"
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn overlapping_fingerprint_polls_do_not_pile_up_and_live_conflict_still_flags() {
    let (driver, dir) = new_driver("poll-pileup");
    let path = dir.join("watched.md");
    fs::write(&path, "initial").unwrap();
    let fp = FileFingerprint::read_from_path(&path).unwrap();

    let mut app = BlinkApp::new_for_test(driver.sender(), dir.join("backups-direct"));
    let tab = app.main_window.active_mut().unwrap();
    let tab_id = tab.id;
    tab.path = Some(path.clone());
    tab.fingerprint = Some(fp);
    let save_generation = tab.save_generation;

    app.update(Msg::PollFingerprints);
    app.update(Msg::PollFingerprints);
    assert_eq!(
        app.pending_io_count(),
        1,
        "overlapping PollFingerprints while one is in flight must not stack blocking polls"
    );

    app.update(Msg::FingerprintsPolled(vec![PolledConflict {
        tab_id,
        path,
        expected: fp,
        save_generation,
        conflict: DiskConflict::ModifiedExternally,
    }]));
    assert_eq!(app.pending_io_count(), 0);
    assert_eq!(
        app.main_window.active().unwrap().disk_conflict,
        Some(DiskConflict::ModifiedExternally)
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn unreadable_folder_shows_error_toast_and_keeps_sidebar_closed() {
    use std::os::unix::fs::PermissionsExt;

    let (mut driver, dir) = new_driver("unreadable-folder");
    let file_not_dir = dir.join("not-a-dir.md");
    fs::write(&file_not_dir, "hi").unwrap();
    assert!(
        folder::scan_checked(&file_not_dir, folder::MAX_FILES).is_err(),
        "scan_checked must return an error when reading root fails"
    );

    let locked = dir.join("locked");
    fs::create_dir_all(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();

    let expected_toast = if let Err(error) = fs::read_dir(&locked) {
        open_folder(&mut driver, MAIN_WINDOW, locked.clone());
        crate::tr!(
            "error-open-file",
            name = locked.display().to_string(),
            reason = error.to_string()
        )
    } else {
        // Privileged environments with CAP_DAC_OVERRIDE bypass mode 000 on read_dir.
        driver.send(Msg::FolderScanned {
            win_id: MAIN_WINDOW,
            root: locked.clone(),
            result: Err(FolderOpenError::Unreadable("permission denied".to_owned())),
            refresh_only: false,
        });
        crate::tr!(
            "error-open-file",
            name = locked.display().to_string(),
            reason = "permission denied"
        )
    };

    let sidebar_open = driver.with(|app| app.main_window.sidebar_open);
    let recorded_recent = driver.with(|app| app.settings.recent_folders.contains(&locked));
    let showed_error = driver.shows(&expected_toast);

    let _ = fs::set_permissions(&locked, fs::Permissions::from_mode(0o700));
    let _ = fs::remove_dir_all(dir);

    assert!(
        showed_error,
        "unreadable folder must surface an error toast naming the folder"
    );
    assert!(
        !sidebar_open,
        "unreadable folder must not open sidebar with No Markdown Files"
    );
    assert!(
        !recorded_recent,
        "unreadable folder must not be saved to recent_folders"
    );
}

#[test]
fn folder_search_escape_clears_query_and_find_shift_enter_steps_backward() {
    let (mut driver, dir) = new_driver("search-keys");
    let folder = dir.join("notes");
    fs::create_dir_all(&folder).unwrap();
    let doc = folder.join("alpha.md");
    fs::write(&doc, "needle one\nneedle two\nneedle three\n").unwrap();

    open_folder(&mut driver, MAIN_WINDOW, folder);
    driver.type_into_key(("folder-search", MAIN_WINDOW), "alp");
    assert_eq!(
        driver.with(|app| app.main_window.folder.as_ref().unwrap().search.clone()),
        "alp"
    );
    driver.focus("Search Files");
    driver.shortcut("Escape");
    assert_eq!(
        driver.with(|app| app.main_window.folder.as_ref().unwrap().search.clone()),
        "",
        "Escape inside non-empty folder search must clear the filter query"
    );

    open_file(&mut driver, MAIN_WINDOW, doc, false);
    driver.send(Msg::SetViewMode(MAIN_WINDOW, ViewMode::Source));
    driver.send(Msg::OpenFind(MAIN_WINDOW));
    driver.type_into_key(("find-entry", MAIN_WINDOW), "needle");
    driver.focus("Search");
    driver.shortcut("Return");
    assert_eq!(
        driver.with(|app| app.main_window.active().unwrap().search.source_active),
        Some(1),
        "Enter in find entry must step to next match"
    );
    driver.shortcut("<Shift>Return");
    assert_eq!(
        driver.with(|app| app.main_window.active().unwrap().search.source_active),
        Some(0),
        "Shift+Enter in find entry must step to previous match"
    );

    let _ = fs::remove_dir_all(dir);
}
