//! The Markdown files of an opened folder and of the folders below it, as the sidebar
//! lists them. Pure UI-independent logic; synchronous IO.

use std::cmp::Ordering;
use std::fs::{self, ReadDir};
use std::io;
use std::path::{Path, PathBuf};

/// The most files a listing holds. A folder with more, a home folder opened by mistake,
/// is listed in part rather than walked for minutes.
pub const MAX_FILES: usize = 5000;

/// The most folders walked in one scan so trees full of non-Markdown directories stay bounded.
pub const MAX_FOLDERS: usize = 5000;

/// Folders never walked into besides hidden ones: what package managers and build tools
/// fill with files nobody writes by hand.
const SKIPPED_FOLDERS: &[&str] = &["node_modules", "target"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    /// What a folder holds, folders first; `None` for a file.
    pub children: Option<Vec<Entry>>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Listing {
    pub entries: Vec<Entry>,
    /// Files past [`MAX_FILES`] were left out.
    pub truncated: bool,
    /// Every folder walked, the root first: where a file that appears could be listed.
    pub folders: Vec<PathBuf>,
}

#[cfg(test)]
impl Listing {
    /// Whether a file or folder appearing at `path` could change the listing: a Markdown
    /// file not listed yet, or a folder that would be walked.
    pub fn would_change_with(&self, path: &Path) -> bool {
        let Some(name) = path.file_name().map(|name| name.to_string_lossy()) else {
            return false;
        };
        if name.starts_with('.') {
            return false;
        }
        if path.is_dir() {
            return !SKIPPED_FOLDERS.contains(&name.as_ref());
        }
        is_markdown(path) && !self.lists(path)
    }

    /// Whether `path` is a file or folder the listing holds or walked, whose going away
    /// changes it.
    pub fn would_change_without(&self, path: &Path) -> bool {
        self.lists(path) || self.folders.iter().any(|folder| folder == path)
    }

    fn lists(&self, path: &Path) -> bool {
        fn find(entries: &[Entry], path: &Path) -> bool {
            entries.iter().any(|entry| {
                entry.path == path
                    || entry.children.as_deref().is_some_and(|children| {
                        path.starts_with(&entry.path) && find(children, path)
                    })
            })
        }
        find(&self.entries, path)
    }
}

/// The Markdown files in `root` and below it, and the folders that lead to them. Hidden
/// files and folders are left out, and so are folders reached through a symbolic link,
/// which could lead back up; a link to a file is listed. Unreadable subdirectories are
/// skipped, while failing to read `root` itself returns an error.
pub fn scan_checked(root: &Path, max_files: usize) -> io::Result<Listing> {
    scan_checked_bounded(root, max_files, MAX_FOLDERS)
}

fn scan_checked_bounded(root: &Path, max_files: usize, max_folders: usize) -> io::Result<Listing> {
    let read = fs::read_dir(root)?;
    let mut listing = Listing::default();
    if max_folders == 0 {
        listing.truncated = true;
        return Ok(listing);
    }
    let mut count = 0;
    listing.entries = scan_folder_read(
        root,
        read,
        max_files,
        max_folders,
        &mut count,
        &mut listing.truncated,
        &mut listing.folders,
    );
    Ok(listing)
}

#[cfg(test)]
pub fn scan(root: &Path, max_files: usize) -> Listing {
    scan_checked(root, max_files).unwrap_or_default()
}

#[cfg(test)]
pub fn scan_bounded(root: &Path, max_files: usize, max_folders: usize) -> Listing {
    scan_checked_bounded(root, max_files, max_folders).unwrap_or_default()
}

fn scan_folder(
    folder: &Path,
    max_files: usize,
    max_folders: usize,
    count: &mut usize,
    truncated: &mut bool,
    folders: &mut Vec<PathBuf>,
) -> Vec<Entry> {
    if folders.len() >= max_folders {
        *truncated = true;
        return Vec::new();
    }
    let Ok(read) = fs::read_dir(folder) else {
        return Vec::new();
    };
    scan_folder_read(
        folder,
        read,
        max_files,
        max_folders,
        count,
        truncated,
        folders,
    )
}

fn scan_folder_read(
    folder: &Path,
    read: ReadDir,
    max_files: usize,
    max_folders: usize,
    count: &mut usize,
    truncated: &mut bool,
    folders: &mut Vec<PathBuf>,
) -> Vec<Entry> {
    folders.push(folder.to_owned());
    let mut found: Vec<(String, PathBuf, bool)> = read
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                return None;
            }
            let file_type = entry.file_type().ok()?;
            let path = entry.path();
            if file_type.is_dir() {
                (!SKIPPED_FOLDERS.contains(&name.as_str())).then_some((name, path, true))
            } else if is_markdown(&path)
                && (file_type.is_file()
                    || (file_type.is_symlink()
                        && fs::metadata(&path).is_ok_and(|meta| meta.is_file())))
            {
                Some((name, path, false))
            } else {
                None
            }
        })
        .collect();
    found.sort_by(|a, b| order(&a.0, a.2, &b.0, b.2));

    let mut entries = Vec::new();
    for (name, path, is_folder) in found {
        if *truncated {
            break;
        }
        if is_folder {
            let children = scan_folder(&path, max_files, max_folders, count, truncated, folders);
            if !children.is_empty() {
                entries.push(Entry {
                    name,
                    path,
                    children: Some(children),
                });
            }
        } else if *count == max_files {
            *truncated = true;
        } else {
            *count += 1;
            entries.push(Entry {
                name,
                path,
                children: None,
            });
        }
    }
    entries
}

/// The files of `entries` whose names hold `query`, ignoring case, with the folders
/// that lead to them. A folder whose own name holds it keeps all it has.
pub fn filter(entries: &[Entry], query: &str) -> Vec<Entry> {
    let query = query.to_lowercase();
    filter_lowercase(entries, &query)
}

fn filter_lowercase(entries: &[Entry], query: &str) -> Vec<Entry> {
    entries
        .iter()
        .filter_map(|entry| {
            if entry.name.to_lowercase().contains(query) {
                return Some(entry.clone());
            }
            let children = filter_lowercase(entry.children.as_deref()?, query);
            (!children.is_empty()).then(|| Entry {
                children: Some(children),
                ..entry.clone()
            })
        })
        .collect()
}

fn is_markdown(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("markdown")
    })
}

fn cmp_ignore_case(a: &str, b: &str) -> Ordering {
    if a.is_ascii() && b.is_ascii() {
        return a
            .as_bytes()
            .iter()
            .map(u8::to_ascii_lowercase)
            .cmp(b.as_bytes().iter().map(u8::to_ascii_lowercase));
    }
    a.chars()
        .flat_map(char::to_lowercase)
        .cmp(b.chars().flat_map(char::to_lowercase))
}

/// Folders before files, each by name regardless of case.
fn order(a: &str, a_is_folder: bool, b: &str, b_is_folder: bool) -> Ordering {
    b_is_folder
        .cmp(&a_is_folder)
        .then_with(|| cmp_ignore_case(a, b))
        .then_with(|| a.cmp(b))
}

#[cfg(test)]
mod tests;
