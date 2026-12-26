use super::*;
use std::path::PathBuf;
use std::time::Duration;

fn unique_dir(tag: &str) -> PathBuf {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "blink-conflict-{}-{}-{}",
        tag,
        std::process::id(),
        suffix
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn fingerprint_detects_mtime_change() {
    let base = SystemTime::UNIX_EPOCH;
    let before = FileFingerprint {
        mtime: base,
        size: 100,
    };
    let after = FileFingerprint {
        mtime: base + Duration::from_secs(1),
        size: 100,
    };
    assert!(after.conflicts_with(&before));
}

#[test]
fn fingerprint_detects_size_change() {
    let base = SystemTime::UNIX_EPOCH;
    let before = FileFingerprint {
        mtime: base,
        size: 100,
    };
    let after = FileFingerprint {
        mtime: base,
        size: 101,
    };
    assert!(after.conflicts_with(&before));
}

#[test]
fn fingerprint_identical_is_not_conflict() {
    let fp = FileFingerprint {
        mtime: SystemTime::UNIX_EPOCH,
        size: 100,
    };
    assert!(!fp.conflicts_with(&fp));
}

#[test]
fn atomic_write_replaces_existing_content() {
    let dir = unique_dir("replace");
    let path = dir.join("doc.md");
    fs::write(&path, "old").unwrap();

    write_text_atomically(&path, "new").unwrap();

    assert_eq!(fs::read_to_string(&path).unwrap(), "new");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn atomic_write_leaves_no_temp_file() {
    let dir = unique_dir("notemp");
    let path = dir.join("doc.md");

    write_text_atomically(&path, "content").unwrap();

    let leftover: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().contains("blink-tmp"))
        .collect();
    assert!(leftover.is_empty(), "temp file was left behind");
    let _ = fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn atomic_write_preserves_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let dir = unique_dir("perms");
    let path = dir.join("doc.md");
    fs::write(&path, "old").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();

    write_text_atomically(&path, "new").unwrap();

    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o640);
    let _ = fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn atomic_write_keeps_symlinks() {
    let dir = unique_dir("symlink");
    let target = dir.join("real.md");
    let link = dir.join("link.md");
    fs::write(&target, "old").unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();

    write_text_atomically(&link, "new").unwrap();

    assert!(
        fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_to_string(&target).unwrap(), "new");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn autosave_detects_external_change() {
    let dir = unique_dir("autosave-conflict");
    let path = dir.join("doc.md");
    fs::write(&path, "original").unwrap();
    let snapshot = FileFingerprint::read_from_path(&path).unwrap();

    // External edit changes the size, forcing a conflict regardless of
    // filesystem mtime granularity.
    fs::write(&path, "externally edited content").unwrap();

    let outcome = autosave_with_conflict_check(&path, "our text", &snapshot);
    assert!(matches!(outcome, AutosaveOutcome::ConflictDetected));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "externally edited content"
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn autosave_writes_when_unchanged() {
    let dir = unique_dir("autosave-ok");
    let path = dir.join("doc.md");
    fs::write(&path, "original").unwrap();
    let snapshot = FileFingerprint::read_from_path(&path).unwrap();

    let outcome = autosave_with_conflict_check(&path, "updated", &snapshot);
    assert!(matches!(outcome, AutosaveOutcome::Saved));
    assert_eq!(fs::read_to_string(&path).unwrap(), "updated");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn fingerprint_reads_size_from_disk() {
    let dir = unique_dir("fingerprint");
    let path = dir.join("doc.md");
    fs::write(&path, "12345").unwrap();

    let fingerprint = FileFingerprint::read_from_path(&path).unwrap();
    assert_eq!(fingerprint.size, 5);

    let _ = fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn autosave_reports_write_failure() {
    use std::os::unix::fs::PermissionsExt;
    let dir = unique_dir("autosave-fail");
    let path = dir.join("doc.md");
    fs::write(&path, "original").unwrap();
    let snapshot = FileFingerprint::read_from_path(&path).unwrap();

    // Make the directory non-writable so the temp-file create fails, while
    // the fingerprint read still succeeds (file unchanged) -> Failed, not
    // ConflictDetected or FileDeleted.
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
    // Root writes into a read-only directory regardless, as in a CI container;
    // there is no failure to provoke then.
    if fs::write(dir.join("probe"), "").is_ok() {
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        let _ = fs::remove_dir_all(dir);
        return;
    }
    let outcome = autosave_with_conflict_check(&path, "new text", &snapshot);
    // Restore write permission so cleanup can remove the directory.
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();

    assert!(matches!(outcome, AutosaveOutcome::Failed(_)));
    assert_eq!(fs::read_to_string(&path).unwrap(), "original");

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn autosave_reports_deleted_file() {
    let dir = unique_dir("autosave-deleted");
    let path = dir.join("doc.md");
    let snapshot = FileFingerprint {
        mtime: SystemTime::UNIX_EPOCH,
        size: 0,
    };

    let outcome = autosave_with_conflict_check(&path, "text", &snapshot);
    assert!(matches!(outcome, AutosaveOutcome::FileDeleted));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn atomic_write_handles_long_filename_and_dangling_symlink() {
    let dir = unique_dir("long-and-dangling");
    let long_name = format!("{}.md", "а".repeat(115)); // 233 UTF-8 bytes (< 255 NAME_MAX)
    let long_path = dir.join(&long_name);
    write_text_atomically(&long_path, "long ok").unwrap();
    assert_eq!(fs::read_to_string(&long_path).unwrap(), "long ok");

    #[cfg(unix)]
    {
        let target = dir.join("future-target.md");
        let link = dir.join("dangling.md");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        write_text_atomically(&link, "through dangling link").unwrap();
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink(),
            "dangling symlink must stay a symlink"
        );
        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            "through dangling link"
        );
    }

    let _ = fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn atomic_write_rejects_non_regular_fifo_target() {
    use std::os::unix::fs::PermissionsExt as _;
    use std::process::Command;

    let dir = unique_dir("non-regular-target");
    let fifo = dir.join("pipe.md");
    let status = Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(status.success(), "mkfifo failed");

    let err = write_text_atomically(&fifo, "content")
        .expect_err("atomic write must reject non-regular FIFO target");
    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);

    let secret = dir.join("secret.md");
    write_text_atomically_private(&secret, "private body").unwrap();
    let mode = fs::metadata(&secret).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    write_text_atomically_private(&secret, "updated private").unwrap();
    let mode_after = fs::metadata(&secret).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode_after, 0o600);
    let _ = fs::remove_dir_all(dir);
}
