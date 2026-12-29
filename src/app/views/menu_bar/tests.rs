use std::{fs, path::PathBuf};

use meridian_toolkit::testing::AppDriver;

use crate::{
    about,
    app::{BlinkApp, MAIN_WINDOW, message::Msg},
    doc::ViewMode,
    tr,
    ui_tests::{settle_io, unique_test_dir},
};

fn driven_app(tag: &str) -> (AppDriver<BlinkApp>, PathBuf) {
    let dir = unique_test_dir(tag);
    let backups = dir.join("backups");
    let driver = AppDriver::with_about(about(), 1000.0, 700.0, move |sender| {
        BlinkApp::new_for_test(sender, backups)
    });
    (driver, dir)
}

fn find_item(
    driver: &AppDriver<BlinkApp>,
    menu_label: &str,
    item_label: &str,
) -> (u32, bool, String, Option<String>) {
    let snapshot = driver.app_menu_snapshot().expect("global menu snapshot");
    let menu = snapshot
        .menus
        .iter()
        .find(|menu| menu.label == menu_label)
        .unwrap_or_else(|| panic!("menu {menu_label:?} missing"));
    let item = menu
        .items
        .iter()
        .find(|item| item.label == item_label)
        .unwrap_or_else(|| panic!("item {item_label:?} missing in {menu_label:?}"));
    (
        item.id,
        item.enabled,
        format!("{:?}", item.toggle),
        item.accelerator.clone(),
    )
}

#[test]
fn snapshot_publishes_app_menu_and_four_top_menus_with_mnemonics() {
    let (driver, dir) = driven_app("headers");
    let snapshot = driver.app_menu_snapshot().expect("global menu snapshot");

    let headers: Vec<(&str, Option<char>)> = snapshot
        .menus
        .iter()
        .map(|menu| (menu.label.as_str(), menu.mnemonic))
        .collect();
    let expected = [
        (tr!("app-title"), None),
        (tr!("menu-file"), Some('f')),
        (tr!("menu-edit"), Some('e')),
        (tr!("menu-view"), Some('v')),
        (tr!("menu-window"), Some('w')),
    ];
    let expected_refs: Vec<(&str, Option<char>)> = expected
        .iter()
        .map(|(label, mnemonic)| (label.as_str(), *mnemonic))
        .collect();
    assert_eq!(headers, expected_refs);

    let (_, prefs_enabled, _, prefs_accel) =
        find_item(&driver, &tr!("app-title"), &tr!("preferences"));
    assert!(prefs_enabled);
    assert_eq!(prefs_accel.as_deref(), Some("Ctrl+,"));

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn edit_menu_tracks_selection_and_dispatches_clipboard_actions() {
    let (mut driver, dir) = driven_app("edit-clipboard");
    driver.set_global_menu_active(true);

    assert!(!find_item(&driver, &tr!("menu-edit"), &tr!("undo")).1);
    assert!(!find_item(&driver, &tr!("menu-edit"), &tr!("cut")).1);
    assert!(!find_item(&driver, &tr!("menu-edit"), &tr!("select-all")).1);

    driver.set_clipboard_text(Some("hello"));
    let paste_id = find_item(&driver, &tr!("menu-edit"), &tr!("paste")).0;
    assert!(driver.activate_global_menu_item(paste_id));
    assert_eq!(
        driver.with(|app| app.main_window.active().unwrap().text()),
        "hello"
    );
    assert!(find_item(&driver, &tr!("menu-edit"), &tr!("select-all")).1);

    let select_all_id = find_item(&driver, &tr!("menu-edit"), &tr!("select-all")).0;
    assert!(driver.activate_global_menu_item(select_all_id));
    assert!(find_item(&driver, &tr!("menu-edit"), &tr!("cut")).1);
    assert!(find_item(&driver, &tr!("menu-edit"), &tr!("copy")).1);

    let copy_id = find_item(&driver, &tr!("menu-edit"), &tr!("copy")).0;
    assert!(driver.activate_global_menu_item(copy_id));
    assert_eq!(driver.clipboard_text(), Some("hello"));

    let cut_id = find_item(&driver, &tr!("menu-edit"), &tr!("cut")).0;
    assert!(driver.activate_global_menu_item(cut_id));
    assert_eq!(driver.clipboard_text(), Some("hello"));
    assert_eq!(
        driver.with(|app| app.main_window.active().unwrap().text()),
        ""
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn edit_menu_dispatches_format_undo_and_redo() {
    let (mut driver, dir) = driven_app("edit-undo-redo");
    driver.set_global_menu_active(true);

    driver.set_clipboard_text(Some("hello"));
    let paste_id = find_item(&driver, &tr!("menu-edit"), &tr!("paste")).0;
    assert!(driver.activate_global_menu_item(paste_id));
    let select_all_id = find_item(&driver, &tr!("menu-edit"), &tr!("select-all")).0;
    assert!(driver.activate_global_menu_item(select_all_id));

    let bold_id = find_item(&driver, &tr!("menu-edit"), &tr!("shortcut-bold")).0;
    assert!(driver.activate_global_menu_item(bold_id));
    assert_eq!(
        driver.with(|app| app.main_window.active().unwrap().text()),
        "**hello**"
    );
    assert!(find_item(&driver, &tr!("menu-edit"), &tr!("undo")).1);

    let undo_id = find_item(&driver, &tr!("menu-edit"), &tr!("undo")).0;
    assert!(driver.activate_global_menu_item(undo_id));
    assert_eq!(
        driver.with(|app| app.main_window.active().unwrap().text()),
        "hello"
    );
    assert!(find_item(&driver, &tr!("menu-edit"), &tr!("redo")).1);

    let redo_id = find_item(&driver, &tr!("menu-edit"), &tr!("redo")).0;
    assert!(driver.activate_global_menu_item(redo_id));
    assert_eq!(
        driver.with(|app| app.main_window.active().unwrap().text()),
        "**hello**"
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn preview_mode_disables_source_edit_actions_and_view_menu_drives_modes_and_toggles() {
    let (mut driver, dir) = driven_app("view-actions");
    driver.set_global_menu_active(true);

    let folder = dir.join("notes");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("doc.md"), "alpha alpha\n").unwrap();
    driver.send(Msg::OpenFolderPath(MAIN_WINDOW, folder));
    settle_io(&mut driver);
    assert!(find_item(&driver, &tr!("menu-view"), &tr!("sidebar")).1);
    assert_eq!(
        find_item(&driver, &tr!("menu-view"), &tr!("sidebar")).2,
        "Checkbox(true)"
    );

    let preview_id = find_item(&driver, &tr!("menu-view"), &tr!("mode-preview")).0;
    assert!(driver.activate_global_menu_item(preview_id));
    assert_eq!(
        driver.with(|app| app.main_window.view_mode),
        ViewMode::Preview
    );
    assert_eq!(
        find_item(&driver, &tr!("menu-view"), &tr!("mode-preview")).2,
        "Radio(true)"
    );
    assert!(!find_item(&driver, &tr!("menu-edit"), &tr!("paste")).1);
    assert!(!find_item(&driver, &tr!("menu-edit"), &tr!("shortcut-bold")).1);
    assert!(!find_item(&driver, &tr!("menu-edit"), &tr!("find-replace")).1);
    assert!(find_item(&driver, &tr!("menu-edit"), &tr!("find")).1);

    assert!(!find_item(&driver, &tr!("menu-view"), &tr!("shortcut-zoom-reset")).1);
    let zoom_in_id = find_item(&driver, &tr!("menu-view"), &tr!("shortcut-zoom-in")).0;
    assert!(driver.activate_global_menu_item(zoom_in_id));
    assert_eq!(driver.with(|app| app.settings.zoom), 1);
    assert!(find_item(&driver, &tr!("menu-view"), &tr!("shortcut-zoom-reset")).1);

    let wrap_id = find_item(&driver, &tr!("menu-view"), &tr!("prefs-wrap-text")).0;
    assert!(driver.activate_global_menu_item(wrap_id));
    assert!(!driver.with(|app| app.settings.wrap_text));
    assert_eq!(
        find_item(&driver, &tr!("menu-view"), &tr!("prefs-wrap-text")).2,
        "Checkbox(false)"
    );

    let focus_id = find_item(&driver, &tr!("menu-view"), &tr!("focus-mode")).0;
    assert!(driver.activate_global_menu_item(focus_id));
    assert!(driver.with(|app| app.main_window.focus_mode));
    assert!(!find_item(&driver, &tr!("menu-view"), &tr!("sidebar")).1);

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn window_file_and_app_menus_drive_tabs_and_preferences() {
    let (mut driver, dir) = driven_app("window-actions");
    driver.set_global_menu_active(true);

    assert!(!find_item(&driver, &tr!("menu-window"), &tr!("shortcut-next-tab")).1);
    assert!(!find_item(&driver, &tr!("menu-window"), &tr!("move-to-new-window")).1);

    let new_doc_id = find_item(&driver, &tr!("menu-file"), &tr!("new-document")).0;
    assert!(driver.activate_global_menu_item(new_doc_id));
    assert_eq!(driver.with(|app| app.main_window.tabs.len()), 2);
    assert_eq!(driver.with(|app| app.main_window.active_tab), 1);
    assert!(find_item(&driver, &tr!("menu-window"), &tr!("shortcut-next-tab")).1);
    assert!(find_item(&driver, &tr!("menu-window"), &tr!("move-to-new-window")).1);

    let prev_tab_id = find_item(&driver, &tr!("menu-window"), &tr!("shortcut-prev-tab")).0;
    assert!(driver.activate_global_menu_item(prev_tab_id));
    assert_eq!(driver.with(|app| app.main_window.active_tab), 0);

    let prefs_id = find_item(&driver, &tr!("app-title"), &tr!("preferences")).0;
    assert!(driver.activate_global_menu_item(prefs_id));
    assert!(driver.with(|app| app.prefs_open));

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn fallback_window_menu_keeps_compact_actions_without_duplicating_preferences() {
    let (mut driver, dir) = driven_app("fallback");

    let before = driver.texts();
    driver.press("Window Menu");
    let after = driver.texts();
    for expected in [
        tr!("new-document"),
        tr!("open-folder"),
        tr!("save-as"),
        tr!("content-width"),
        tr!("menu-file"),
        tr!("menu-edit"),
        tr!("menu-view"),
        tr!("menu-window"),
        tr!("preferences"),
    ] {
        let added = after.iter().filter(|t| *t == &expected).count()
            - before.iter().filter(|t| *t == &expected).count();
        assert_eq!(
            added, 1,
            "expected exactly one {expected:?} entry in fallback window menu"
        );
    }
    driver.shortcut("Escape");

    driver.set_global_menu_active(true);
    driver.press("Window Menu");
    assert!(driver.shows(&tr!("new-document")));
    assert!(driver.shows(&tr!("content-width")));
    assert!(!driver.shows(&tr!("menu-file")));
    assert!(!driver.shows(&tr!("menu-view")));
    assert!(!driver.shows(&tr!("preferences")));

    let _ = fs::remove_dir_all(dir);
}
