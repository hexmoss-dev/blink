use super::*;

#[test]
fn toggle_task_updates_source_and_supports_undo() {
    let mut tab = DocumentTab::new_untitled(1);
    tab.handle.load_text("- [ ] Buy milk\n- [x] Done\n");
    assert!(tab.toggle_task(2));
    assert_eq!(tab.text(), "- [x] Buy milk\n- [x] Done\n");
    assert!(tab.is_modified());
    assert!(tab.handle.undo());
    assert_eq!(tab.text(), "- [ ] Buy milk\n- [x] Done\n");
}

#[test]
fn wrap_selection_adds_markdown_formatting() {
    let mut tab = DocumentTab::new_untitled(1);
    tab.handle.load_text("hello world");
    tab.handle
        .set_selection(CodePos::new(0, 6), CodePos::new(0, 11));
    tab.wrap_selection("**", "**");
    assert_eq!(tab.text(), "hello **world**");
}

#[test]
fn disambiguates_duplicate_tab_filenames_with_parent_folder() {
    let a = DocumentTab::from_file(1, PathBuf::from("/proj/docs/README.md"), None, "", None);
    let b = DocumentTab::from_file(2, PathBuf::from("/proj/api/README.md"), None, "", None);
    let c = DocumentTab::from_file(3, PathBuf::from("/proj/NOTES.md"), None, "", None);
    assert_eq!(
        disambiguated_subtitles(&[a, b, c]),
        vec![Some("docs".to_owned()), Some("api".to_owned()), None]
    );
}

#[test]
fn search_and_replace_updates_source_and_preview_matches() {
    let mut tab = DocumentTab::new_untitled(1);
    tab.handle.load_text("# Foo\n\nFoo bar foo.\n");
    let _ = tab.ensure_preview(false, 15.0, None, None);
    tab.search.open = true;
    tab.search.query = "foo".to_owned();
    tab.search.replacement = "baz".to_owned();
    tab.refresh_search();
    assert_eq!(tab.search.source_matches.len(), 3);
    assert_eq!(tab.search.preview_search.total(), 3);

    let replaced = tab.replace_all();
    assert_eq!(replaced, 3);
    assert_eq!(tab.text(), "# baz\n\nbaz bar baz.\n");
}

#[test]
fn from_recovery_preserves_crlf_undo_and_detects_external_disk_edits() {
    let dir = std::env::temp_dir().join(format!(
        "blink-doc-recovery-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("notes.md");
    std::fs::write(&path, "disk v1\r\nline 2\r\n").unwrap();
    let orig_fp = FileFingerprint::read_from_path(&path).unwrap();
    let record = BackupRecord {
        version: BackupRecord::CURRENT_VERSION,
        backup_id: backup::backup_id_for_path(&path),
        original_path: Some(path.clone()),
        original_mtime_secs: Some(backup::system_time_to_secs(orig_fp.mtime)),
        original_size: Some(orig_fp.size),
        backup_timestamp_secs: backup::now_secs(),
        owner_pid: 999_999,
        display_name: "notes.md".to_owned(),
    };

    // Simulate external edit while Blink was closed.
    std::fs::write(&path, "newer external edit on disk\r\n").unwrap();

    let mut tab = DocumentTab::from_recovery(1, &record, "recovered\r\nline 2\r\n");
    assert_eq!(tab.text(), "recovered\r\nline 2\r\n");
    assert!(tab.is_modified());
    assert!(
        !tab.handle.undo(),
        "first Ctrl+Z on recovered document must not erase all recovered text"
    );
    assert_eq!(tab.disk_conflict, Some(DiskConflict::ModifiedExternally));

    // Undoing back to the recovered snapshot must keep the buffer modified until saved or reloaded.
    tab.handle.insert("extra ");
    assert!(tab.handle.undo());
    assert_eq!(tab.text(), "recovered\r\nline 2\r\n");
    assert!(tab.is_modified());

    tab.mark_saved();
    assert!(!tab.is_modified());

    let mut reloaded = DocumentTab::from_recovery(2, &record, "recovered\r\n");
    assert!(reloaded.is_modified());
    reloaded.load_text("fresh from disk\r\n");
    assert!(!reloaded.is_modified());

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn window_source_highlights_slices_large_lists_and_remaps_active() {
    let matches: Vec<CodeMatch> = (0..1_000)
        .map(|line| CodeMatch {
            start: CodePos::new(line, 0),
            end: CodePos::new(line, 4),
        })
        .collect();
    let (windowed, active) = window_source_highlights(&matches, Some(505), 500..520);
    assert!(windowed.len() < matches.len());
    assert_eq!(windowed.first().map(|m| m.start.line), Some(300));
    assert_eq!(windowed.last().map(|m| m.start.line), Some(719));
    let active_idx = active.expect("active match inside window");
    assert_eq!(windowed[active_idx].start.line, 505);

    let (_, outside) = window_source_highlights(&matches, Some(10), 500..520);
    assert_eq!(outside, None);
}
