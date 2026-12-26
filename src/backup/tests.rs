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

#[cfg(unix)]
fn run_without_blocking<T: Send + 'static>(
    fifo: &Path,
    action: impl FnOnce() -> T + Send + 'static,
) -> T {
    use std::{sync::mpsc, thread, time::Duration};

    let (tx, rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        let _ = tx.send(action());
    });
    if let Ok(value) = rx.recv_timeout(Duration::from_millis(500)) {
        handle.join().expect("reader thread joined");
        value
    } else {
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            let _ = fs::OpenOptions::new()
                .write(true)
                .custom_flags(0o4000)
                .open(fifo);
        }
        let _ = handle.join();
        panic!("operation blocked on FIFO {}", fifo.display());
    }
}

#[cfg(unix)]
#[test]
fn lock_present_rejects_fifo_without_blocking() {
    use std::process::Command;

    let dir = unique_dir("fifo-lock");
    let pid = 4243;
    let fifo = lock_path(&dir, pid);
    let status = Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("run mkfifo");
    assert!(status.success());

    let dir_clone = dir.clone();
    let present = run_without_blocking(&fifo, move || lock_present(&dir_clone, pid));
    assert!(
        !present,
        "FIFO lock file must not be treated as a held lock"
    );

    let oversized_pid = 4244;
    let oversized_path = lock_path(&dir, oversized_pid);
    fs::write(&oversized_path, "x".repeat(MAX_LOCK_BYTES as usize + 1))
        .expect("write oversized lock");
    assert!(
        read_regular_text(&oversized_path, MAX_LOCK_BYTES).is_err(),
        "oversized lock file must be rejected"
    );
    assert!(!lock_present(&dir, oversized_pid));

    // Preexisting wider lock file is tightened back to 0o600 on create_lock.
    let loose_pid = 4245;
    let loose_path = lock_path(&dir, loose_pid);
    fs::write(&loose_path, "stale").expect("seed loose lock");
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&loose_path, fs::Permissions::from_mode(0o644)).expect("set 0644");
        create_lock(&dir, loose_pid).expect("create lock");
        let mode = fs::metadata(&loose_path)
            .expect("lock metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn read_content_rejects_fifo_and_oversized_files() {
    let dir = unique_dir("bounded-content");
    let oversized_id = "oversized";
    let oversized_path = dir.join(format!("{oversized_id}.content"));
    let file = fs::File::create(&oversized_path).expect("create oversized content");
    file.set_len(crate::app::MAX_DOCUMENT_BYTES + 1)
        .expect("set oversized length");
    drop(file);
    assert!(
        read_content(&dir, oversized_id).is_err(),
        "oversized backup content must be rejected"
    );

    #[cfg(unix)]
    {
        use std::process::Command;

        let fifo_id = "pipe";
        let fifo = dir.join(format!("{fifo_id}.content"));
        let status = Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .expect("run mkfifo");
        assert!(status.success());

        let dir_clone = dir.clone();
        let result = run_without_blocking(&fifo, move || read_content(&dir_clone, fifo_id));
        assert!(result.is_err(), "FIFO backup content must be rejected");
    }

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn list_records_skips_fifo_and_oversized_records() {
    let dir = unique_dir("bounded-records");
    let valid = sample_record();
    write_backup(&dir, &valid, "draft").expect("write valid backup");

    let mut oversized_toml = toml::to_string(&BackupRecord {
        backup_id: "huge".to_string(),
        ..sample_record()
    })
    .expect("serialize record");
    oversized_toml.push('\n');
    while oversized_toml.len() <= 64 * 1024 {
        oversized_toml.push_str("# padding line to exceed backup record byte limit\n");
    }
    fs::write(dir.join("huge.toml"), oversized_toml).expect("write oversized record");

    #[cfg(unix)]
    {
        use std::process::Command;

        let fifo = dir.join("pipe.toml");
        let status = Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .expect("run mkfifo");
        assert!(status.success());

        let dir_clone = dir.clone();
        let listed = run_without_blocking(&fifo, move || list_records(&dir_clone))
            .expect("list records succeeds");
        assert_eq!(
            listed,
            vec![valid],
            "FIFO and oversized .toml records must be skipped"
        );
    }

    #[cfg(not(unix))]
    {
        let listed = list_records(&dir).expect("list records succeeds");
        assert_eq!(listed, vec![valid]);
    }

    let _ = fs::remove_dir_all(dir);
}
