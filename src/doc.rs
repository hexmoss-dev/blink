//! Per-tab document state: buffer handle, file identity, external disk conflict,
//! crash-recovery metadata, search state, and cached live preview.

use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
};

use meridian_toolkit::{CodeEditorHandle, CodeMatch, CodePos, SearchOptions, SyntaxHighlighter};

use crate::{
    backup::{self, BackupRecord},
    conflict::FileFingerprint,
    markdown,
    preview::{PreviewDoc, PreviewSearch, PreviewStyle},
    syntax::MarkdownHighlighter,
};

/// Active view mode for a Blink window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ViewMode {
    Source,
    #[default]
    Split,
    Preview,
}

impl ViewMode {
    pub const fn index(self) -> usize {
        match self {
            Self::Source => 0,
            Self::Preview => 1,
            Self::Split => 2,
        }
    }

    pub const fn shows_source(self) -> bool {
        matches!(self, Self::Source | Self::Split)
    }

    pub const fn shows_preview(self) -> bool {
        matches!(self, Self::Preview | Self::Split)
    }
}

/// External filesystem conflict detected on an open document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskConflict {
    ModifiedExternally,
    DeletedOnDisk,
}

/// Find & replace state owned by a single document tab.
#[derive(Debug, Clone, Default)]
pub struct SearchState {
    pub open: bool,
    pub replace_open: bool,
    pub query: String,
    pub replacement: String,
    pub case_sensitive: bool,
    pub source_matches: Vec<CodeMatch>,
    pub source_active: Option<usize>,
    pub preview_search: PreviewSearch,
    pub preview_active: Option<usize>,
}

impl SearchState {
    pub fn total_for(&self, mode: ViewMode) -> usize {
        if mode == ViewMode::Preview {
            self.preview_search.total()
        } else {
            self.source_matches.len()
        }
    }

    pub fn active_for(&self, mode: ViewMode) -> Option<usize> {
        if mode == ViewMode::Preview {
            self.preview_active
        } else {
            self.source_active
        }
    }

    pub fn status_text(&self, mode: ViewMode) -> String {
        if self.query.is_empty() {
            return String::new();
        }
        let total = self.total_for(mode);
        if total == 0 {
            return crate::tr!("no-matches");
        }
        let current = self.active_for(mode).map_or(1, |idx| idx + 1);
        crate::tr!("match-of-total", current = current, total = total)
    }
}

#[derive(Debug, Clone, PartialEq)]
struct PreviewKey {
    buffer_version: u64,
    dark_mode: bool,
    font_size_bits: u32,
    text_font: Option<String>,
    monospace_font: Option<String>,
    base_dir: Option<PathBuf>,
}

struct CachedPreview {
    key: PreviewKey,
    doc: Rc<PreviewDoc>,
}

/// State of one open Markdown document tab.
pub struct DocumentTab {
    pub id: u64,
    pub handle: CodeEditorHandle,
    pub highlighter: Rc<dyn SyntaxHighlighter>,
    pub path: Option<PathBuf>,
    pub fingerprint: Option<FileFingerprint>,
    pub disk_conflict: Option<DiskConflict>,
    pub backup_id: String,
    pub last_backup_hash: Option<u64>,
    pub details_open: HashMap<usize, bool>,
    pub search: SearchState,
    pub cursor_line: usize,
    pub cursor_col: usize,
    pub preview_deferred: bool,
    word_count: usize,
    char_count: usize,
    counted_version: u64,
    preview_cache: RefCell<Option<CachedPreview>>,
}

impl DocumentTab {
    fn from_parts(
        id: u64,
        handle: CodeEditorHandle,
        path: Option<PathBuf>,
        fingerprint: Option<FileFingerprint>,
        backup_id: String,
        text: &str,
    ) -> Self {
        let words = markdown::word_count(text);
        let chars = text.chars().count();
        let version = handle.version();
        Self {
            id,
            handle,
            highlighter: Rc::new(MarkdownHighlighter::new()),
            path,
            fingerprint,
            disk_conflict: None,
            backup_id,
            last_backup_hash: None,
            details_open: HashMap::new(),
            search: SearchState::default(),
            cursor_line: 1,
            cursor_col: 1,
            preview_deferred: false,
            word_count: words,
            char_count: chars,
            counted_version: version,
            preview_cache: RefCell::new(None),
        }
    }

    pub fn new_untitled(id: u64) -> Self {
        let backup_id = backup::untitled_backup_id(backup::new_instance_id().wrapping_add(id));
        Self::from_parts(id, CodeEditorHandle::new(), None, None, backup_id, "")
    }

    pub fn from_file(
        id: u64,
        path: PathBuf,
        text: &str,
        fingerprint: Option<FileFingerprint>,
    ) -> Self {
        let handle = CodeEditorHandle::from_str(text);
        let backup_id = backup::backup_id_for_path(&path);
        Self::from_parts(id, handle, Some(path), fingerprint, backup_id, text)
    }

    pub fn from_recovery(id: u64, record: &BackupRecord, text: &str) -> Self {
        let handle = CodeEditorHandle::new();
        handle.insert(text);
        let path = record.original_path.clone();
        let fingerprint = path
            .as_deref()
            .and_then(|p| FileFingerprint::read_from_path(p).ok());
        let backup_id = path.as_deref().map_or_else(
            || backup::untitled_backup_id(backup::new_instance_id().wrapping_add(id)),
            backup::backup_id_for_path,
        );
        Self::from_parts(id, handle, path, fingerprint, backup_id, text)
    }

    pub fn title(&self) -> String {
        self.path.as_deref().and_then(Path::file_name).map_or_else(
            || crate::tr!("untitled-document"),
            |name| name.to_string_lossy().into_owned(),
        )
    }

    pub fn base_dir(&self) -> Option<&Path> {
        self.path.as_deref().and_then(Path::parent)
    }

    pub fn is_modified(&self) -> bool {
        self.handle.is_modified()
    }

    pub fn is_empty_untitled(&self) -> bool {
        self.path.is_none() && !self.is_modified() && self.handle.is_empty()
    }

    pub fn text(&self) -> String {
        self.handle.text()
    }

    pub fn sync_stats(&mut self) {
        let version = self.handle.version();
        let (line, col) = self.handle.cursor_line_col();
        self.cursor_line = line;
        self.cursor_col = col;
        if version != self.counted_version {
            let (words, chars) = self.handle.with_buffer(|buffer| {
                let line_count = buffer.line_count();
                let mut words = 0usize;
                let mut chars = 0usize;
                let newline_chars = match buffer.line_ending() {
                    meridian_toolkit::LineEnding::Lf => 1,
                    meridian_toolkit::LineEnding::CrLf => 2,
                };
                for idx in 0..line_count {
                    if let Some(line_text) = buffer.line(idx) {
                        words += markdown::word_count(line_text);
                        chars += line_text.chars().count();
                    }
                    if idx + 1 < line_count {
                        chars += newline_chars;
                    }
                }
                (words, chars)
            });
            self.word_count = words;
            self.char_count = chars;
            self.counted_version = version;
        }
    }

    pub fn word_and_char_counts(&self) -> (usize, usize) {
        (self.word_count, self.char_count)
    }

    pub fn export_stem(&self) -> String {
        self.path.as_deref().and_then(Path::file_stem).map_or_else(
            || crate::tr!("untitled-stem"),
            |s| s.to_string_lossy().into_owned(),
        )
    }

    /// Compiles or returns the cached live preview document.
    ///
    /// When `preview_deferred` is set and a cached preview already exists for
    /// the same theme/font/base directory, returns the cached preview while the
    /// typing debounce timer is pending.
    pub fn ensure_preview(
        &self,
        dark_mode: bool,
        font_size: f32,
        text_font: Option<&str>,
        monospace_font: Option<&str>,
    ) -> Rc<PreviewDoc> {
        let key = PreviewKey {
            buffer_version: self.handle.version(),
            dark_mode,
            font_size_bits: font_size.to_bits(),
            text_font: text_font.map(str::to_owned),
            monospace_font: monospace_font.map(str::to_owned),
            base_dir: self.base_dir().map(Path::to_path_buf),
        };
        let mut cache = self.preview_cache.borrow_mut();
        if let Some(cached) = cache.as_ref() {
            let style_same = cached.key.dark_mode == key.dark_mode
                && cached.key.font_size_bits == key.font_size_bits
                && cached.key.text_font == key.text_font
                && cached.key.monospace_font == key.monospace_font
                && cached.key.base_dir == key.base_dir;
            if style_same
                && (cached.key.buffer_version == key.buffer_version || self.preview_deferred)
            {
                return Rc::clone(&cached.doc);
            }
        }
        let text = self.handle.text();
        let style = PreviewStyle {
            base_dir: key.base_dir.as_deref(),
            dark_mode,
            font_size,
            text_font,
            monospace_font,
        };
        let doc = Rc::new(PreviewDoc::compile(&text, &style));
        *cache = Some(CachedPreview {
            key,
            doc: Rc::clone(&doc),
        });
        doc
    }

    pub fn cached_preview(&self) -> Option<Rc<PreviewDoc>> {
        self.preview_cache
            .borrow()
            .as_ref()
            .map(|c| Rc::clone(&c.doc))
    }

    /// Toggles the Markdown task marker `[ ]` <-> `[x]` at `source_offset` as an undoable edit.
    pub fn toggle_task(&mut self, source_offset: usize) -> bool {
        let text = self.handle.text();
        let Some((range, replacement)) = markdown::toggle_task_range(&text, source_offset) else {
            return false;
        };
        let Some(start) = byte_offset_to_code_pos(&text, range.start) else {
            return false;
        };
        let Some(end) = byte_offset_to_code_pos(&text, range.end) else {
            return false;
        };
        self.handle.replace_range(start, end, replacement);
        self.sync_stats();
        true
    }

    /// Wraps the current selection (or inserts markers at the caret) with `prefix` and `suffix`.
    pub fn wrap_selection(&mut self, prefix: &str, suffix: &str) {
        if let Some((start, end)) = self.handle.selection() {
            let selected = self.handle.selected_text().unwrap_or_default();
            let replacement = format!("{prefix}{selected}{suffix}");
            self.handle.replace_range(start, end, &replacement);
        } else {
            let pos = self.handle.cursor();
            let inserted = format!("{prefix}{suffix}");
            self.handle.insert(&inserted);
            self.handle.set_cursor(pos.line, pos.col + prefix.len());
        }
        self.sync_stats();
    }

    /// Refreshes both source and preview match lists against `search.query`.
    pub fn refresh_search(&mut self) {
        if !self.search.open || self.search.query.is_empty() {
            self.search.source_matches.clear();
            self.search.source_active = None;
            self.search.preview_search = PreviewSearch::default();
            self.search.preview_active = None;
            return;
        }
        let opts = SearchOptions::new().case_sensitive(self.search.case_sensitive);
        self.search.source_matches = self.handle.find_matches(&self.search.query, opts);
        if self.search.source_matches.is_empty() {
            self.search.source_active = None;
        } else {
            let clamped = self
                .search
                .source_active
                .map_or(0, |idx| idx.min(self.search.source_matches.len() - 1));
            self.search.source_active = Some(clamped);
        }
        if let Some(doc) = self.cached_preview() {
            self.search.preview_search = doc.search(
                &self.search.query,
                &self.details_open,
                self.search.case_sensitive,
            );
            if self.search.preview_search.total() == 0 {
                self.search.preview_active = None;
            } else {
                let clamped = self
                    .search
                    .preview_active
                    .map_or(0, |idx| idx.min(self.search.preview_search.total() - 1));
                self.search.preview_active = Some(clamped);
            }
        }
    }

    /// Steps to the next or previous match; selects in source and returns preview `rich_id` to reveal.
    pub fn step_match(&mut self, forward: bool, mode: ViewMode) -> Option<usize> {
        if !self.search.source_matches.is_empty() && mode.shows_source() {
            let len = self.search.source_matches.len();
            let next = step_index(self.search.source_active, len, forward);
            self.search.source_active = Some(next);
            let m = self.search.source_matches[next];
            self.handle.set_selection(m.start, m.end);
        }
        let preview_len = self.search.preview_search.total();
        if preview_len > 0 && mode.shows_preview() {
            let next = step_index(self.search.preview_active, preview_len, forward);
            self.search.preview_active = Some(next);
            return self.search.preview_search.active_rich_id(Some(next));
        }
        None
    }

    /// Replaces the currently active match in the source buffer.
    pub fn replace_current(&mut self) -> bool {
        let Some(active) = self.search.source_active else {
            return false;
        };
        let Some(&m) = self.search.source_matches.get(active) else {
            return false;
        };
        let replacement = self.search.replacement.clone();
        self.handle.replace_range(m.start, m.end, &replacement);
        self.sync_stats();
        self.refresh_search();
        if let Some(next_idx) = self.search.source_active
            && let Some(&next) = self.search.source_matches.get(next_idx)
        {
            self.handle.set_selection(next.start, next.end);
        }
        true
    }

    /// Replaces all matches in the source buffer in a single undoable transaction.
    pub fn replace_all(&mut self) -> usize {
        if self.search.query.is_empty() {
            return 0;
        }
        let opts = SearchOptions::new().case_sensitive(self.search.case_sensitive);
        let count =
            self.handle
                .replace_all_query(&self.search.query, &self.search.replacement, opts);
        if count > 0 {
            self.sync_stats();
            self.refresh_search();
        }
        count
    }

    pub fn build_backup_record(&self) -> BackupRecord {
        BackupRecord {
            version: BackupRecord::CURRENT_VERSION,
            backup_id: self.backup_id.clone(),
            original_path: self.path.clone(),
            original_mtime_secs: self
                .fingerprint
                .map(|fp| backup::system_time_to_secs(fp.mtime)),
            original_size: self.fingerprint.map(|fp| fp.size),
            backup_timestamp_secs: backup::now_secs(),
            owner_pid: std::process::id(),
            display_name: self.title(),
        }
    }
}

fn step_index(current: Option<usize>, len: usize, forward: bool) -> usize {
    match (current, forward) {
        (None, true) => 0,
        (None, false) => len - 1,
        (Some(idx), true) => (idx + 1) % len,
        (Some(idx), false) => (idx + len - 1) % len,
    }
}

/// Converts a UTF-8 byte offset in `text` (LF or CRLF) to a 0-based `CodePos`.
pub fn byte_offset_to_code_pos(text: &str, offset: usize) -> Option<CodePos> {
    if offset > text.len() || !text.is_char_boundary(offset) {
        return None;
    }
    let mut line = 0usize;
    let mut line_start = 0usize;
    for (idx, byte) in text.as_bytes()[..offset].iter().enumerate() {
        if *byte == b'\n' {
            line += 1;
            line_start = idx + 1;
        }
    }
    let col = offset - line_start;
    Some(CodePos::new(line, col))
}

/// Returns parent folder subtitles for tabs that share a filename with another tab.
pub fn disambiguated_subtitles(tabs: &[DocumentTab]) -> Vec<Option<String>> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for tab in tabs {
        *counts.entry(tab.title()).or_default() += 1;
    }
    tabs.iter()
        .map(|tab| {
            let duplicated = counts.get(&tab.title()).copied().unwrap_or(0) > 1;
            if !duplicated {
                return None;
            }
            tab.base_dir()
                .and_then(Path::file_name)
                .map(|name| name.to_string_lossy().into_owned())
        })
        .collect()
}

#[cfg(test)]
mod tests {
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
        let a = DocumentTab::from_file(1, PathBuf::from("/proj/docs/README.md"), "", None);
        let b = DocumentTab::from_file(2, PathBuf::from("/proj/api/README.md"), "", None);
        let c = DocumentTab::from_file(3, PathBuf::from("/proj/NOTES.md"), "", None);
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
}
