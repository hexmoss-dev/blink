use super::*;

fn sample_record() -> BackupRecord {
    BackupRecord {
        version: BackupRecord::CURRENT_VERSION,
        backup_id: "abc123".to_string(),
        original_path: Some(PathBuf::from("/home/user/doc.md")),
        original_mtime_secs: Some(1_700_000_000),
        original_size: Some(4096),
        backup_timestamp_secs: 1_700_000_060,
        owner_pid: 12345,
        display_name: "doc.md".to_string(),
    }
}

fn unique_dir(tag: &str) -> PathBuf {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "blink-backup-{}-{}-{}",
        tag,
        std::process::id(),
        suffix
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn record_round_trips_through_toml() {
    let record = sample_record();
    let encoded = toml::to_string(&record).unwrap();
    let decoded: BackupRecord = toml::from_str(&encoded).unwrap();
    assert_eq!(record, decoded);
}

#[test]
fn untitled_record_omits_optional_fields() {
    let record = BackupRecord {
        version: 1,
        backup_id: untitled_backup_id(0x99),
        original_path: None,
        original_mtime_secs: None,
        original_size: None,
        backup_timestamp_secs: 10,
        owner_pid: 99,
        display_name: "Untitled Document".to_string(),
    };
    let encoded = toml::to_string(&record).unwrap();
    assert!(!encoded.contains("original_path"));
    let decoded: BackupRecord = toml::from_str(&encoded).unwrap();
    assert!(decoded.original_path.is_none());
    assert_eq!(record, decoded);
}

/// Records written before the content hash was dropped from them still load. The hash
/// was a u64, which TOML cannot hold above `i64::MAX`, so about half of such records
/// were never written at all.
#[test]
fn record_with_content_hash_still_loads() {
    let encoded = "version = 1\nbackup_id = \"abc\"\nbackup_timestamp_secs = 10\n\
                   owner_pid = 99\ncontent_hash = 3735928559\ndisplay_name = \"doc.md\"\n";
    let decoded: BackupRecord = toml::from_str(encoded).unwrap();
    assert_eq!(decoded.backup_id, "abc");
}

#[test]
fn backup_id_is_stable_and_path_specific() {
    let a1 = backup_id_for_path(Path::new("/tmp/blink-nonexistent-a.md"));
    let a2 = backup_id_for_path(Path::new("/tmp/blink-nonexistent-a.md"));
    let b = backup_id_for_path(Path::new("/tmp/blink-nonexistent-b.md"));
    assert_eq!(a1, a2);
    assert_ne!(a1, b);
}

#[test]
fn content_hash_is_deterministic() {
    assert_eq!(content_hash("hello world"), content_hash("hello world"));
    assert_ne!(content_hash("a"), content_hash("b"));
}

#[test]
fn classify_dead_owner_is_orphan() {
    assert_eq!(classify(111, 222, true, false), OrphanClass::Orphan);
}

#[test]
fn classify_missing_lock_is_orphan() {
    assert_eq!(classify(111, 222, false, true), OrphanClass::Orphan);
}

#[test]
fn classify_live_other_is_skipped() {
    assert_eq!(classify(111, 222, true, true), OrphanClass::LiveOther);
}

#[test]
fn classify_self_owned() {
    assert_eq!(classify(222, 222, false, false), OrphanClass::SelfOwned);
}

#[test]
fn current_process_is_alive() {
    assert!(is_pid_alive(std::process::id()));
}

#[test]
fn implausible_pid_is_not_alive() {
    assert!(!is_pid_alive(u32::MAX));
}

#[test]
fn untitled_backup_id_is_stable_and_prefixed() {
    let id = untitled_backup_id(0x99);
    assert!(id.starts_with("untitled-"));
    assert_eq!(id, untitled_backup_id(0x99));
    assert_ne!(id, untitled_backup_id(0x9A));
}

#[test]
fn write_read_delete_round_trip() {
    let dir = unique_dir("io");
    let record = sample_record();

    write_backup(&dir, &record, "buffer text").unwrap();
    assert_eq!(
        read_content(&dir, &record.backup_id).unwrap(),
        "buffer text"
    );

    let listed = list_records(&dir).unwrap();
    assert_eq!(listed, vec![record.clone()]);

    delete_backup(&dir, &record.backup_id);
    assert!(read_content(&dir, &record.backup_id).is_err());
    assert_eq!(list_records(&dir).unwrap(), Vec::new());

    let _ = fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn backup_files_and_dir_are_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = unique_dir("private");
    let record = sample_record();

    write_backup(&dir, &record, "unsaved secret draft").unwrap();

    let mode = |p: PathBuf| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        mode(dir.join(format!("{}.content", record.backup_id))),
        0o600
    );
    assert_eq!(mode(dir.join(format!("{}.toml", record.backup_id))), 0o600);
    // `unique_dir` created the directory world-default; `write_backup` must
    // tighten it to owner-only.
    assert_eq!(mode(dir.clone()), 0o700);

    let _ = fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn lock_file_and_dir_are_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = unique_dir("lockperms").join("locks");
    create_lock(&dir, 4242).unwrap();

    let mode = |p: PathBuf| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(lock_path(&dir, 4242)), 0o600);
    assert_eq!(mode(dir.clone()), 0o700);

    let _ = fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn list_records_missing_dir_is_empty() {
    let dir = std::env::temp_dir().join(format!("blink-backup-missing-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(list_records(&dir).unwrap(), Vec::new());
}

#[test]
fn lock_of_a_reused_pid_is_not_present() {
    let dir = unique_dir("stale-lock");
    let pid = std::process::id();
    create_lock(&dir, pid).unwrap();
    assert!(process_identity(pid).is_some());
    assert!(lock_present(&dir, pid));

    // Left by a process that ran as this PID before, in an earlier boot.
    fs::write(lock_path(&dir, pid), "an-earlier-boot 12345").unwrap();
    assert!(!lock_present(&dir, pid));

    remove_stale_locks(&dir);
    assert!(!lock_path(&dir, pid).exists());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn stale_lock_removal_keeps_held_locks() {
    let dir = unique_dir("held-lock");
    let pid = std::process::id();
    create_lock(&dir, pid).unwrap();
    // A PID that cannot be running.
    fs::write(lock_path(&dir, u32::MAX), "").unwrap();

    remove_stale_locks(&dir);
    assert!(lock_path(&dir, pid).exists());
    assert!(!lock_path(&dir, u32::MAX).exists());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn lock_lifecycle() {
    let dir = unique_dir("lock");
    let pid = 4242;
    assert!(!lock_present(&dir, pid));
    create_lock(&dir, pid).unwrap();
    assert!(lock_present(&dir, pid));
    remove_lock(&dir, pid);
    assert!(!lock_present(&dir, pid));
    let _ = fs::remove_dir_all(dir);
}
