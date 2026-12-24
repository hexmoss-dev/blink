//! Per-tab document state: buffer handle, file identity, external disk conflict,
//! crash-recovery metadata, search state, and cached live preview.

#[cfg(test)]
use std::cell::Cell;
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

    pub const fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Source,
            1 => Self::Preview,
            _ => Self::Split,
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
#[derive(Debug, Clone)]
pub struct SearchState {
    pub open: bool,
    pub replace_open: bool,
    pub query: String,
    pub replacement: String,
    pub case_sensitive: bool,
    pub source_matches: Vec<CodeMatch>,
    pub source_active: Option<usize>,
    pub preview_search: Rc<PreviewSearch>,
    pub preview_active: Option<usize>,
}

impl Default for SearchState {
    fn default() -> Self {
        Self {
            open: false,
            replace_open: false,
            query: String::new(),
            replacement: String::new(),
            case_sensitive: false,
            source_matches: Vec::new(),
            source_active: None,
            preview_search: Rc::new(PreviewSearch::default()),
            preview_active: None,
        }
    }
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

#[derive(Clone, Copy, Default)]
struct LineStat {
    version: u64,
    words: usize,
    chars: usize,
}

/// State of one open Markdown document tab.
pub struct DocumentTab {
    pub id: u64,
    pub handle: CodeEditorHandle,
    pub highlighter: Rc<dyn SyntaxHighlighter>,
    pub path: Option<PathBuf>,
    pub canonical_path: Option<PathBuf>,
    cached_title: Rc<str>,
    pub fingerprint: Option<FileFingerprint>,
    pub disk_conflict: Option<DiskConflict>,
    pub backup_id: String,
    pub last_backup_hash: Option<u64>,
    pub save_generation: u64,
    pub autosave_in_flight: Option<u64>,
    pub details_open: Rc<HashMap<usize, bool>>,
    pub details_rev: u64,
    pub search: SearchState,
    pub cursor_line: usize,
    pub cursor_col: usize,
    pub source_scrolled_past_top: bool,
    pub preview_deferred: bool,
    line_stats: Vec<LineStat>,
    line_chars_sum: usize,
    word_count: usize,
    char_count: usize,
    counted_version: u64,
    preview_cache: RefCell<Option<CachedPreview>>,
    #[cfg(test)]
    stats_lines_scanned: usize,
    #[cfg(test)]
    preview_compiles: Cell<usize>,
}

fn compute_title(path: Option<&Path>) -> Rc<str> {
    let owned = path.and_then(Path::file_name).map_or_else(
        || crate::tr!("untitled-document"),
        |name| name.to_string_lossy().into_owned(),
    );
    Rc::from(owned)
}

fn newline_char_count(ending: meridian_toolkit::LineEnding) -> usize {
    match ending {
        meridian_toolkit::LineEnding::Lf => 1,
        meridian_toolkit::LineEnding::CrLf => 2,
    }
}

fn measure_line(buffer: &meridian_toolkit::CodeBuffer, idx: usize) -> LineStat {
    let text = buffer.line(idx).unwrap_or("");
    LineStat {
        version: buffer.line_version(idx).unwrap_or(0),
        words: markdown::word_count(text),
        chars: text.chars().count(),
    }
}

impl DocumentTab {
    fn from_parts(
        id: u64,
        handle: CodeEditorHandle,
        path: Option<PathBuf>,
        canonical_path: Option<PathBuf>,
        fingerprint: Option<FileFingerprint>,
        backup_id: String,
    ) -> Self {
        let cached_title = compute_title(path.as_deref());
        let (line_stats, word_count, line_chars_sum, char_count) = handle.with_buffer(|buffer| {
            let line_count = buffer.line_count();
            let mut stats = Vec::with_capacity(line_count);
            let mut words = 0usize;
            let mut line_chars = 0usize;
            for idx in 0..line_count {
                let stat = measure_line(buffer, idx);
                words += stat.words;
                line_chars += stat.chars;
                stats.push(stat);
            }
            let total_chars = line_chars
                + line_count.saturating_sub(1) * newline_char_count(buffer.line_ending());
            (stats, words, line_chars, total_chars)
        });
        let version = handle.version();
        Self {
            id,
            handle,
            highlighter: Rc::new(MarkdownHighlighter::new()),
            path,
            canonical_path,
            cached_title,
            fingerprint,
            disk_conflict: None,
            backup_id,
            last_backup_hash: None,
            save_generation: 0,
            autosave_in_flight: None,
            details_open: Rc::new(HashMap::new()),
            details_rev: 0,
            search: SearchState::default(),
            cursor_line: 1,
            cursor_col: 1,
            source_scrolled_past_top: false,
            preview_deferred: false,
            line_stats,
            line_chars_sum,
            word_count,
            char_count,
            counted_version: version,
            preview_cache: RefCell::new(None),
            #[cfg(test)]
            stats_lines_scanned: 0,
            #[cfg(test)]
            preview_compiles: Cell::new(0),
        }
    }

    pub fn new_untitled(id: u64) -> Self {
        let backup_id = backup::untitled_backup_id(backup::new_instance_id().wrapping_add(id));
        Self::from_parts(id, CodeEditorHandle::new(), None, None, None, backup_id)
    }

    pub fn from_file(
        id: u64,
        path: PathBuf,
        canonical_path: Option<PathBuf>,
        text: &str,
        fingerprint: Option<FileFingerprint>,
    ) -> Self {
        let handle = CodeEditorHandle::from_str(text);
        let backup_id = backup::backup_id_for_path(canonical_path.as_deref().unwrap_or(&path));
        Self::from_parts(
            id,
            handle,
            Some(path),
            canonical_path,
            fingerprint,
            backup_id,
        )
    }

    pub fn from_recovery(id: u64, record: &BackupRecord, text: &str) -> Self {
        let handle = CodeEditorHandle::from_str(text);
        handle.mark_modified();
        let path = record.original_path.clone();
        let (fingerprint, disk_conflict) = match path.as_deref() {
            Some(p) => match FileFingerprint::read_from_path(p) {
                Ok(disk_fp) => {
                    let mtime_changed = record
                        .original_mtime_secs
                        .is_some_and(|orig| orig != backup::system_time_to_secs(disk_fp.mtime));
                    let size_changed = record
                        .original_size
                        .is_some_and(|orig| orig != disk_fp.size);
                    let conflict =
                        (mtime_changed || size_changed).then_some(DiskConflict::ModifiedExternally);
                    (Some(disk_fp), conflict)
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    (None, Some(DiskConflict::DeletedOnDisk))
                }
                Err(_) => (None, Some(DiskConflict::ModifiedExternally)),
            },
            None => (None, None),
        };
        let canonical_path = path.as_deref().and_then(|p| std::fs::canonicalize(p).ok());
        let mut tab = Self::from_parts(
            id,
            handle,
            path,
            canonical_path,
            fingerprint,
            record.backup_id.clone(),
        );
        tab.disk_conflict = disk_conflict;
        tab
    }

    pub fn mark_saved(&mut self) {
        self.handle.mark_saved();
    }

    pub fn load_text(&mut self, text: &str) {
        self.handle.load_text(text);
    }

    pub fn set_path(&mut self, path: Option<PathBuf>, canonical_path: Option<PathBuf>) {
        self.cached_title = compute_title(path.as_deref());
        self.path = path;
        self.canonical_path = canonical_path;
    }

    pub fn set_details_open(&mut self, id: usize, open: bool) {
        Rc::make_mut(&mut self.details_open).insert(id, open);
        self.details_rev = self.details_rev.wrapping_add(1);
    }

    pub fn title(&self) -> String {
        self.cached_title.to_string()
    }

    pub fn title_str(&self) -> &str {
        &self.cached_title
    }

    pub fn title_rc(&self) -> Rc<str> {
        Rc::clone(&self.cached_title)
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

    pub fn sync_stats(&mut self) -> bool {
        let version = self.handle.version();
        let (line, col) = self.handle.cursor_line_col();
        let cursor_changed = (line, col) != (self.cursor_line, self.cursor_col);
        self.cursor_line = line;
        self.cursor_col = col;
        if version == self.counted_version {
            return cursor_changed;
        }
        self.recount_incremental();
        self.counted_version = version;
        true
    }

    fn recount_incremental(&mut self) {
        let stats = &mut self.line_stats;
        let word_count = &mut self.word_count;
        let line_chars_sum = &mut self.line_chars_sum;
        let (total_chars, scanned) = self.handle.with_buffer(|buffer| {
            let new_len = buffer.line_count();
            let old_len = stats.len();
            let prefix = (0..old_len.min(new_len))
                .take_while(|&i| buffer.line_version(i) == Some(stats[i].version))
                .count();
            let max_suffix = (old_len - prefix).min(new_len - prefix);
            let suffix = (0..max_suffix)
                .take_while(|&k| {
                    buffer.line_version(new_len - 1 - k) == Some(stats[old_len - 1 - k].version)
                })
                .count();
            let old_end = old_len - suffix;
            let new_end = new_len - suffix;
            for old in &stats[prefix..old_end] {
                *word_count -= old.words;
                *line_chars_sum -= old.chars;
            }
            let mut replacement = Vec::with_capacity(new_end - prefix);
            for idx in prefix..new_end {
                let measured = measure_line(buffer, idx);
                *word_count += measured.words;
                *line_chars_sum += measured.chars;
                replacement.push(measured);
            }
            let scanned = replacement.len();
            stats.splice(prefix..old_end, replacement);
            let total_chars = *line_chars_sum
                + new_len.saturating_sub(1) * newline_char_count(buffer.line_ending());
            (total_chars, scanned)
        });
        self.char_count = total_chars;
        #[cfg(test)]
        {
            self.stats_lines_scanned += scanned;
        }
        #[cfg(not(test))]
        let _ = scanned;
    }

    #[cfg(test)]
    pub fn stats_lines_scanned(&self) -> usize {
        self.stats_lines_scanned
    }

    #[cfg(test)]
    pub fn preview_compile_count(&self) -> usize {
        self.preview_compiles.get()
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
    ) -> (Rc<PreviewDoc>, u64) {
        let buffer_version = self.handle.version();
        let font_size_bits = font_size.to_bits();
        let base_dir = self.base_dir();
        let mut cache = self.preview_cache.borrow_mut();
        if let Some(cached) = cache.as_ref() {
            let style_same = cached.key.dark_mode == dark_mode
                && cached.key.font_size_bits == font_size_bits
                && cached.key.text_font.as_deref() == text_font
                && cached.key.monospace_font.as_deref() == monospace_font
                && cached.key.base_dir.as_deref() == base_dir;
            if style_same && (cached.key.buffer_version == buffer_version || self.preview_deferred)
            {
                return (Rc::clone(&cached.doc), cached.key.buffer_version);
            }
        }
        let key = PreviewKey {
            buffer_version,
            dark_mode,
            font_size_bits,
            text_font: text_font.map(str::to_owned),
            monospace_font: monospace_font.map(str::to_owned),
            base_dir: base_dir.map(Path::to_path_buf),
        };
        let text = self.handle.text();
        let style = PreviewStyle {
            base_dir: key.base_dir.as_deref(),
            dark_mode,
            font_size,
            text_font,
            monospace_font,
        };
        let doc = Rc::new(PreviewDoc::compile(&text, &style));
        #[cfg(test)]
        self.preview_compiles
            .set(self.preview_compiles.get().saturating_add(1));
        *cache = Some(CachedPreview {
            key,
            doc: Rc::clone(&doc),
        });
        (doc, buffer_version)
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
            if self.search.preview_search.total() > 0 {
                self.search.preview_search = Rc::new(PreviewSearch::default());
            }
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
            let next = doc.search(
                &self.search.query,
                &self.details_open,
                self.search.case_sensitive,
            );
            if *self.search.preview_search != next {
                self.search.preview_search = Rc::new(next);
            }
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
        let source_len = self.search.source_matches.len();
        let preview_len = self.search.preview_search.total();
        if source_len > 0 && mode.shows_source() {
            let next = step_index(self.search.source_active, source_len, forward);
            self.search.source_active = Some(next);
            let m = self.search.source_matches[next];
            self.handle.set_selection(m.start, m.end);
            if preview_len > 0 && mode.shows_preview() {
                let mapped = (next * preview_len) / source_len;
                self.search.preview_active = Some(mapped);
                return self.search.preview_search.active_rich_id(Some(mapped));
            }
            return None;
        }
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
    if tabs.len() <= 1 {
        return vec![None; tabs.len()];
    }
    let mut counts: HashMap<&str, usize> = HashMap::with_capacity(tabs.len());
    for tab in tabs {
        *counts.entry(tab.title_str()).or_default() += 1;
    }
    tabs.iter()
        .map(|tab| {
            let duplicated = counts.get(tab.title_str()).copied().unwrap_or(0) > 1;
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
}
