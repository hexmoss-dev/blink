use std::{
    fs,
    path::PathBuf,
    sync::mpsc,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use super::*;

fn unique_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system time")
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("blink-files-{tag}-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).expect("create test dir");
    dir
}

#[test]
fn read_document_bounded_rejects_oversized_file() {
    let dir = unique_dir("oversized");
    let path = dir.join("huge.md");
    let file = fs::File::create(&path).expect("create file");
    file.set_len(MAX_DOCUMENT_BYTES + 1).expect("set len");
    drop(file);

    assert!(matches!(
        read_document_bounded(&path),
        Err(FileOpenError::TooLarge)
    ));
    let small = dir.join("small.md");
    fs::write(&small, "0123456789").expect("write small");
    let (text, fp) = read_document_with_limit(&small, 10).expect("exact limit ok");
    assert_eq!(text, "0123456789");
    assert_eq!(fp.expect("fingerprint").size, 10);
    assert!(matches!(
        read_document_with_limit(&small, 9),
        Err(FileOpenError::TooLarge)
    ));
    #[cfg(target_os = "linux")]
    assert!(matches!(
        read_document_with_limit(Path::new("/proc/self/cmdline"), 1),
        Err(FileOpenError::TooLarge)
    ));
    let _ = fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn read_document_bounded_rejects_non_regular_device() {
    let res = read_document_bounded(Path::new("/dev/null"));
    assert!(
        matches!(res, Err(FileOpenError::Io(_))),
        "/dev/null must be rejected as non-regular file, got {res:?}"
    );
}

#[cfg(unix)]
#[test]
fn read_document_bounded_rejects_fifo_without_blocking() {
    use std::process::Command;

    let dir = unique_dir("fifo");
    let fifo = dir.join("pipe.md");
    let status = Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("run mkfifo");
    assert!(status.success(), "mkfifo failed");

    let fifo_for_thread = fifo.clone();
    let (tx, rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        let _ = tx.send(read_document_bounded(&fifo_for_thread));
    });

    if let Ok(result) = rx.recv_timeout(Duration::from_millis(500)) {
        let _ = handle.join();
        let _ = fs::remove_dir_all(&dir);
        assert!(
            matches!(result, Err(FileOpenError::Io(_))),
            "FIFO must be rejected as non-regular file, got {result:?}"
        );
    } else {
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::OpenOptionsExt;
            let _ = fs::OpenOptions::new()
                .write(true)
                .custom_flags(0o4000)
                .open(&fifo);
        }
        let _ = handle.join();
        let _ = fs::remove_dir_all(&dir);
        panic!("read_document_bounded blocked on FIFO");
    }
}
