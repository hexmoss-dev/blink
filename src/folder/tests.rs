use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn unique_dir(tag: &str) -> PathBuf {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "blink-folder-{}-{}-{}",
        tag,
        std::process::id(),
        suffix
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn touch(root: &Path, relative: &str) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "").unwrap();
}

/// The listing as indented names, to compare whole trees at once.
fn outline(entries: &[Entry]) -> Vec<String> {
    fn walk(entries: &[Entry], depth: usize, lines: &mut Vec<String>) {
        for entry in entries {
            let slash = if entry.children.is_some() { "/" } else { "" };
            lines.push(format!("{}{}{slash}", "  ".repeat(depth), entry.name));
            if let Some(children) = &entry.children {
                walk(children, depth + 1, lines);
            }
        }
    }
    let mut lines = Vec::new();
    walk(entries, 0, &mut lines);
    lines
}

#[test]
fn lists_markdown_below_the_root_folders_first() {
    let root = unique_dir("tree");
    touch(&root, "README.md");
    touch(&root, "CONTRIBUTING.md");
    touch(&root, "Cargo.toml");
    touch(&root, "docs/usage.md");
    touch(&root, "docs/Install.MARKDOWN");
    touch(&root, "docs/api/index.md");
    touch(&root, "src/main.rs");

    let listing = scan(&root, MAX_FILES);
    assert!(!listing.truncated);
    assert_eq!(
        outline(&listing.entries),
        [
            "docs/",
            "  api/",
            "    index.md",
            "  Install.MARKDOWN",
            "  usage.md",
            "CONTRIBUTING.md",
            "README.md",
        ]
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn skips_hidden_and_tool_folders() {
    let root = unique_dir("skipped");
    touch(&root, "notes.md");
    touch(&root, ".hidden.md");
    touch(&root, ".git/description.md");
    touch(&root, ".github/pull_request_template.md");
    touch(&root, "node_modules/left-pad/README.md");
    touch(&root, "target/doc/index.md");

    let listing = scan(&root, MAX_FILES);
    assert_eq!(outline(&listing.entries), ["notes.md"]);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn follows_links_to_files_but_not_to_folders() {
    let root = unique_dir("links");
    touch(&root, "real/page.md");
    std::os::unix::fs::symlink(root.join("real/page.md"), root.join("linked.md")).unwrap();
    // A link back up would otherwise be walked without end.
    std::os::unix::fs::symlink(&root, root.join("real/loop")).unwrap();
    std::os::unix::fs::symlink(root.join("missing.md"), root.join("broken.md")).unwrap();

    let listing = scan(&root, MAX_FILES);
    assert_eq!(
        outline(&listing.entries),
        ["real/", "  page.md", "linked.md"]
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn leaves_out_folders_without_markdown() {
    let root = unique_dir("empty");
    touch(&root, "src/lib.rs");
    fs::create_dir_all(root.join("empty/deeper")).unwrap();

    let listing = scan(&root, MAX_FILES);
    assert_eq!(listing.entries, Vec::new());
    assert_eq!(listing.folders.len(), 4);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn stops_at_the_limit_and_says_so() {
    let root = unique_dir("limit");
    for name in ["a.md", "b.md", "c.md", "sub/d.md"] {
        touch(&root, name);
    }

    let listing = scan(&root, 3);
    assert!(listing.truncated);
    assert_eq!(
        outline(&listing.entries),
        ["sub/", "  d.md", "a.md", "b.md"]
    );

    let listing = scan(&root, 4);
    assert!(!listing.truncated);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn stops_at_folder_limit_when_tree_has_no_markdown() {
    let root = unique_dir("folder-limit");
    for idx in 0..12 {
        fs::create_dir_all(root.join(format!("dir-{idx:02}"))).unwrap();
    }

    let listing = scan_bounded(&root, MAX_FILES, 5);
    assert!(
        listing.truncated,
        "exceeding max_folders must mark listing as truncated"
    );
    assert_eq!(
        listing.folders.len(),
        5,
        "folder scan must stop once max_folders is reached"
    );
    let exact = scan_bounded(&root, MAX_FILES, 13);
    assert!(!exact.truncated);
    assert_eq!(exact.folders.len(), 13);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn filter_keeps_matches_and_the_folders_to_them() {
    let root = unique_dir("filter");
    for name in [
        "README.md",
        "docs/usage.md",
        "docs/install.md",
        "docs/api/Usage-notes.md",
        "guides/intro.md",
        "notes/todo.md",
    ] {
        touch(&root, name);
    }
    let listing = scan(&root, MAX_FILES);

    assert_eq!(
        outline(&filter(&listing.entries, "USAGE")),
        ["docs/", "  api/", "    Usage-notes.md", "  usage.md"]
    );
    // A folder that matches by name keeps its files, matching or not.
    assert_eq!(
        outline(&filter(&listing.entries, "guide")),
        ["guides/", "  intro.md"]
    );
    assert_eq!(filter(&listing.entries, "missing"), Vec::new());
    assert_eq!(filter(&listing.entries, ""), listing.entries);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn missing_root_is_empty() {
    let root = unique_dir("missing").join("gone");
    assert_eq!(scan(&root, MAX_FILES), Listing::default());
}

#[test]
fn tells_which_changes_matter() {
    let root = unique_dir("changes");
    touch(&root, "README.md");
    touch(&root, "src/main.rs");
    let listing = scan(&root, MAX_FILES);

    touch(&root, "new.md");
    assert!(listing.would_change_with(&root.join("new.md")));
    // Saving writes a hidden file and renames it over the listed one.
    touch(&root, ".README.md.blink-tmp-1");
    assert!(!listing.would_change_with(&root.join(".README.md.blink-tmp-1")));
    assert!(!listing.would_change_with(&root.join("README.md")));
    assert!(!listing.would_change_with(&root.join("notes.txt")));
    fs::create_dir_all(root.join("docs")).unwrap();
    assert!(listing.would_change_with(&root.join("docs")));
    fs::create_dir_all(root.join("node_modules")).unwrap();
    assert!(!listing.would_change_with(&root.join("node_modules")));

    assert!(listing.would_change_without(&root.join("README.md")));
    // A folder walked may hold the next file listed.
    assert!(listing.would_change_without(&root.join("src")));
    assert!(!listing.would_change_without(&root.join("src/main.rs")));
    fs::remove_dir_all(&root).unwrap();
}
