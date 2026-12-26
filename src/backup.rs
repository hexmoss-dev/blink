//! Crash / unsaved-change recovery.
//!
//! Each open document with unsaved changes is mirrored to a backup pair under
//! `$XDG_STATE_HOME/blink/backups/`: `{id}.toml` (metadata) and `{id}.content`
//! (raw text). A per-process lockfile under `locks/`, which names the process that wrote
//! it, distinguishes a crashed session's orphaned backup from one owned by another
//! running instance. UI-independent logic; synchronous IO.

use crate::conflict::write_text_atomically;
use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Upper bound on per-process lock files, which store only a boot ID and start tick.
const MAX_LOCK_BYTES: u64 = 4 * 1024;
/// Upper bound on backup metadata `.toml` records read on startup.
const MAX_BACKUP_RECORD_BYTES: u64 = 64 * 1024;
#[cfg(target_os = "linux")]
const O_NONBLOCK: i32 = 0o4000;

pub(crate) fn read_regular_text(path: &Path, max_bytes: u64) -> io::Result<String> {
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.custom_flags(O_NONBLOCK);
    }
    let file = opts.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a regular file", path.display()),
        ));
    }
    if meta.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} exceeds {max_bytes} bytes", path.display()),
        ));
    }
    let mut bytes = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} exceeds {max_bytes} bytes", path.display()),
        ));
    }
    String::from_utf8(bytes).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
}

/// Metadata describing one backed-up document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupRecord {
    /// Schema version for forward-compatible migration.
    pub version: u8,
    /// Stable, filesystem-safe id; also the backup filename stem.
    pub backup_id: String,
    /// Absolute path of the original file, absent for untitled documents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_path: Option<PathBuf>,
    /// mtime (seconds since epoch) of the original at last load/save.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_mtime_secs: Option<u64>,
    /// Size of the original at last load/save.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_size: Option<u64>,
    /// When this record was written (seconds since epoch).
    pub backup_timestamp_secs: u64,
    /// PID of the process that wrote this backup.
    pub owner_pid: u32,
    /// Human-readable name shown in the recovery dialog.
    pub display_name: String,
}

impl BackupRecord {
    pub const CURRENT_VERSION: u8 = 1;
}

/// Classification of a discovered backup record relative to this process.
#[derive(Debug, PartialEq, Eq)]
pub enum OrphanClass {
    /// Owner is gone; safe to offer for recovery.
    Orphan,
    /// Owner is another live instance; leave it alone.
    LiveOther,
    /// Record belongs to the current process.
    SelfOwned,
}

/// Decide whether a record is recoverable.
///
/// Biased toward recovery (no data loss) when the signal is ambiguous: a
/// missing lockfile is treated as orphaned even if some process happens to be
/// alive at that PID, because the lockfile is the authoritative owner marker
/// and an unrelated process may have reused the PID. [`lock_present`] also
/// reports a lock left by a crashed process whose PID was reused as missing.
pub fn classify(
    record_pid: u32,
    current_pid: u32,
    lock_present: bool,
    pid_alive: bool,
) -> OrphanClass {
    if record_pid == current_pid {
        return OrphanClass::SelfOwned;
    }
    if !lock_present {
        return OrphanClass::Orphan;
    }
    if pid_alive {
        OrphanClass::LiveOther
    } else {
        OrphanClass::Orphan
    }
}

pub fn state_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("XDG_STATE_HOME")
        && !dir.is_empty()
    {
        return PathBuf::from(dir).join("blink");
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".local/state/blink")
}

pub fn backups_dir() -> PathBuf {
    state_dir().join("backups")
}

pub fn locks_dir() -> PathBuf {
    state_dir().join("locks")
}

/// Stable id derived from a file's canonical path. Not cryptographic — only a
/// short, collision-resistant, filesystem-safe name.
pub fn backup_id_for_path(path: &Path) -> String {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut hasher = DefaultHasher::new();
    canonical.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

pub fn untitled_backup_id(instance_id: u64) -> String {
    format!("untitled-{instance_id:016x}")
}

pub fn content_hash(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

pub fn system_time_to_secs(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

pub fn now_secs() -> u64 {
    system_time_to_secs(SystemTime::now())
}

/// Id unique to this process run, used for untitled-document backups.
pub fn new_instance_id() -> u64 {
    let pid = u64::from(std::process::id());
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos() as u64);
    pid.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(nanos)
}

/// Linux PID liveness via `/proc`.
pub fn is_pid_alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

/// Create `path` (recursively) owner-only. Backup and lock files hold the user's
/// unsaved draft content and the paths they are editing; on a shared machine the
/// containing directories must not be listable or readable by other users.
#[cfg(unix)]
fn ensure_private_dir(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    if path.is_dir() {
        // Tighten a directory left world-readable by an older version.
        if let Err(err) = fs::set_permissions(path, fs::Permissions::from_mode(0o700)) {
            tracing::warn!("could not tighten permissions on {}: {err}", path.display());
        }
        return Ok(());
    }
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
}

#[cfg(not(unix))]
fn ensure_private_dir(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)
}

/// Restrict an already-written file to owner-only (best effort).
#[cfg(unix)]
fn set_file_private(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Err(err) = fs::set_permissions(path, fs::Permissions::from_mode(0o600)) {
        tracing::warn!(
            "could not set private permissions on {}: {err}",
            path.display()
        );
    }
}

#[cfg(not(unix))]
fn set_file_private(_path: &Path) {}

pub fn lock_path(locks: &Path, pid: u32) -> PathBuf {
    locks.join(format!("{pid}.lock"))
}

/// What tells the process running as `pid` apart from a later one given the same PID:
/// the boot it runs in and when it started, in clock ticks after boot. `None` where
/// `/proc` does not tell.
pub fn process_identity(pid: u32) -> Option<String> {
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The command name, in parentheses, can hold spaces and parentheses; the fields after
    // it, from the third on, cannot. The start time is the 22nd.
    let start_time = stat.rsplit_once(')')?.1.split_whitespace().nth(19)?;
    Some(format!("{} {start_time}", boot.trim()))
}

/// Whether `pid` holds its lock: the lock is there, and was written by the process that
/// runs as `pid` now rather than by one that crashed before the PID was reused. A lock
/// that names no process, from an older version or a system without `/proc`, holds.
pub fn lock_present(locks: &Path, pid: u32) -> bool {
    read_regular_text(&lock_path(locks, pid), MAX_LOCK_BYTES).is_ok_and(|identity| {
        identity.is_empty() || process_identity(pid).as_deref() == Some(identity.as_str())
    })
}

pub fn create_lock(locks: &Path, pid: u32) -> io::Result<()> {
    ensure_private_dir(locks)?;
    let path = lock_path(locks, pid);
    let identity = process_identity(pid).unwrap_or_default();
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    let mut file = opts.open(&path)?;
    file.write_all(identity.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if let Err(err) = file.set_permissions(fs::Permissions::from_mode(0o600)) {
            tracing::warn!(
                "could not set private permissions on {}: {err}",
                path.display()
            );
        }
    }
    Ok(())
}

/// Remove the locks of processes that are gone, or whose PID another process took.
pub fn remove_stale_locks(locks: &Path) {
    let Ok(entries) = fs::read_dir(locks) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(pid) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".lock"))
            .and_then(|pid| pid.parse::<u32>().ok())
        else {
            continue;
        };
        if !is_pid_alive(pid) || !lock_present(locks, pid) {
            let _ = fs::remove_file(&path);
        }
    }
}

pub fn remove_lock(locks: &Path, pid: u32) {
    let _ = fs::remove_file(lock_path(locks, pid));
}

fn content_path(backups: &Path, id: &str) -> PathBuf {
    backups.join(format!("{id}.content"))
}

fn record_path(backups: &Path, id: &str) -> PathBuf {
    backups.join(format!("{id}.toml"))
}

/// Atomically write the content and metadata pair for a backup, owner-only.
pub fn write_backup(backups: &Path, record: &BackupRecord, content: &str) -> io::Result<()> {
    ensure_private_dir(backups)?;
    let content_p = content_path(backups, &record.backup_id);
    write_text_atomically(&content_p, content)?;
    set_file_private(&content_p);
    let toml_str =
        toml::to_string(record).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    let record_p = record_path(backups, &record.backup_id);
    write_text_atomically(&record_p, &toml_str)?;
    set_file_private(&record_p);
    Ok(())
}

pub fn delete_backup(backups: &Path, id: &str) {
    let _ = fs::remove_file(content_path(backups, id));
    let _ = fs::remove_file(record_path(backups, id));
}

pub fn read_content(backups: &Path, id: &str) -> io::Result<String> {
    read_regular_text(&content_path(backups, id), crate::app::MAX_DOCUMENT_BYTES)
}

/// All readable backup records in `backups`. A missing directory yields an
/// empty list; individually corrupt records are skipped, not fatal.
pub fn list_records(backups: &Path) -> io::Result<Vec<BackupRecord>> {
    let mut records = Vec::new();
    let entries = match fs::read_dir(backups) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(records),
        Err(err) => return Err(err),
    };
    for entry in entries {
        let path = entry?.path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("toml")
            && let Ok(text) = read_regular_text(&path, MAX_BACKUP_RECORD_BYTES)
            && let Ok(record) = toml::from_str::<BackupRecord>(&text)
        {
            records.push(record);
        }
    }
    Ok(records)
}

#[cfg(test)]
mod tests;
