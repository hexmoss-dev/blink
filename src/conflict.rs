//! Save durability and external-change detection.
//!
//! UI-independent logic so it can be unit tested directly. The application layer
//! drives these primitives and runs writes on a worker thread.

use std::fs;
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Cap on the original filename prefix in temporary sibling names so the full
/// temp name stays under Linux's 255-byte `NAME_MAX`.
const MAX_TMP_PREFIX_BYTES: usize = 160;
const MAX_SYMLINK_HOPS: usize = 40;
/// Bounds temporary filename retries on `AlreadyExists` collisions.
const MAX_TMP_ATTEMPTS: usize = 64;

static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

/// Resolves `path` through existing and dangling symlinks so atomic renames
/// write to the symlink's target instead of replacing the link itself.
fn resolve_write_target(path: &Path) -> io::Result<PathBuf> {
    if let Ok(canonical) = fs::canonicalize(path) {
        return Ok(canonical);
    }
    let mut current = path.to_path_buf();
    for _ in 0..MAX_SYMLINK_HOPS {
        let Ok(meta) = fs::symlink_metadata(&current) else {
            return Ok(current);
        };
        if !meta.file_type().is_symlink() {
            return Ok(current);
        }
        let target = fs::read_link(&current)?;
        current = if target.is_absolute() {
            target
        } else {
            current
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."))
                .join(target)
        };
        if let Ok(canonical) = fs::canonicalize(&current) {
            return Ok(canonical);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        "too many levels of symbolic links",
    ))
}

fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Snapshot of a file's identity used to detect external modification.
///
/// `mtime` + `size` is a cheap fingerprint with no false positives. The inode
/// is intentionally excluded: an atomic rename by another program changes the
/// inode without changing content, which would otherwise read as a conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileFingerprint {
    pub mtime: SystemTime,
    pub size: u64,
}

impl FileFingerprint {
    /// Reads the current fingerprint from disk. Follows symlinks (the same
    /// behaviour as a subsequent write through the symlink).
    pub fn read_from_path(path: &Path) -> io::Result<Self> {
        let meta = fs::metadata(path)?;
        Ok(Self {
            mtime: meta.modified()?,
            size: meta.len(),
        })
    }

    /// True when the on-disk file has diverged from this snapshot.
    pub fn conflicts_with(&self, other: &FileFingerprint) -> bool {
        self.mtime != other.mtime || self.size != other.size
    }
}

/// Writes `text` to `path` atomically and durably.
///
/// Temp-file + fsync + permission-copy + rename, then fsyncs the containing
/// directory so the rename itself survives a crash: on Linux a rename is not
/// crash-durable until the directory's metadata is flushed. The directory fsync
/// is best-effort — the rename has already taken effect, so a flush failure does
/// not roll it back.
pub fn write_text_atomically(path: &Path, text: impl AsRef<[u8]>) -> io::Result<()> {
    write_text_atomically_with_mode(path, text.as_ref(), false)
}

/// Writes `text` to `path` atomically and durably with owner-only (`0o600`)
/// permissions from creation time.
pub fn write_text_atomically_private(path: &Path, text: impl AsRef<[u8]>) -> io::Result<()> {
    write_text_atomically_with_mode(path, text.as_ref(), true)
}

fn write_text_atomically_with_mode(path: &Path, text: &[u8], private: bool) -> io::Result<()> {
    // Write through a symbolic link (even a dangling one) rather than over it:
    // renaming onto the link would replace it with a regular file.
    let target = resolve_write_target(path)?;
    let path = target.as_path();
    let existing_perms = match fs::metadata(path) {
        Ok(meta) => {
            if !meta.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "refusing to replace a non-regular file",
                ));
            }
            Some(meta.permissions())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => return Err(err),
    };
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("document");
    let prefix = truncate_utf8(file_name, MAX_TMP_PREFIX_BYTES);
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();

    let (mut file, tmp_path) =
        create_temp_sibling(directory, prefix, suffix, private, existing_perms.as_ref())?;
    let write_result = (|| {
        #[cfg(unix)]
        if private {
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        } else if let Some(perms) = existing_perms {
            file.set_permissions(perms)?;
        }
        #[cfg(not(unix))]
        if let Some(perms) = existing_perms {
            file.set_permissions(perms)?;
        }
        file.write_all(text)?;
        file.sync_all()
    })();
    if let Err(err) = write_result {
        drop(file);
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    drop(file);

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    // Durably commit the rename. Best-effort; the rename is already applied.
    if let Ok(dir) = fs::File::open(directory) {
        let _ = dir.sync_all();
    }

    Ok(())
}

fn create_temp_sibling(
    directory: &Path,
    prefix: &str,
    suffix: u128,
    private: bool,
    existing_perms: Option<&fs::Permissions>,
) -> io::Result<(fs::File, PathBuf)> {
    let pid = std::process::id();
    #[cfg(unix)]
    let open_private =
        private || existing_perms.is_some_and(|perms| perms.mode().trailing_zeros() >= 6);
    #[cfg(not(unix))]
    let _ = (private, existing_perms);

    for _ in 0..MAX_TMP_ATTEMPTS {
        let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_path = directory.join(format!(".{prefix}.blink-tmp-{pid}-{suffix}-{seq}"));
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        if open_private {
            options.mode(0o600);
        }
        match options.open(&tmp_path) {
            Ok(file) => return Ok((file, tmp_path)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "exhausted temporary file names",
    ))
}

/// Result of an autosave that first checks for an external change.
#[derive(Debug)]
pub enum AutosaveOutcome {
    Saved,
    /// The disk file changed since `last_known`; the document was not written.
    ConflictDetected,
    /// The backing file is gone.
    FileDeleted,
    Failed(io::Error),
}

/// Saves only if the backing file still matches `last_known`, so a background
/// autosave can never silently clobber an external edit.
pub fn autosave_with_conflict_check(
    path: &Path,
    text: &str,
    last_known: &FileFingerprint,
) -> AutosaveOutcome {
    match FileFingerprint::read_from_path(path) {
        Ok(current) if current.conflicts_with(last_known) => AutosaveOutcome::ConflictDetected,
        Ok(_) => match write_text_atomically(path, text) {
            Ok(()) => AutosaveOutcome::Saved,
            Err(err) => AutosaveOutcome::Failed(err),
        },
        Err(err) if err.kind() == io::ErrorKind::NotFound => AutosaveOutcome::FileDeleted,
        Err(err) => AutosaveOutcome::Failed(err),
    }
}

#[cfg(test)]
mod tests;
