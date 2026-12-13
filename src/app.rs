//! Main Blink application state, event handling, file I/O, autosave, crash
//! recovery, external disk conflict detection, exports, and multi-window model.

mod views;

use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use meridian_toolkit::{
    files::{self, Asked, Saving},
    prelude::*,
    style::{Choices, Scheme},
    subscription,
};

use crate::{
    backup::{self, BackupRecord, OrphanClass},
    config::{self, ColorScheme, Settings},
    conflict::{self, AutosaveOutcome, FileFingerprint},
    doc::{DiskConflict, DocumentTab, ViewMode},
    export, folder, markdown, pdf, syntax,
};

pub const MAIN_WINDOW: u64 = 0;

const AUTOSAVE_DELAY: Duration = Duration::from_millis(1500);
const BACKUP_DELAY: Duration = Duration::from_secs(2);
const FINGERPRINT_POLL: Duration = Duration::from_secs(3);
const PREVIEW_DEBOUNCE: Duration = Duration::from_millis(80);
const PREVIEW_DEBOUNCE_LINE_THRESHOLD: usize = 40;

/// Active folder sidebar state owned by a window.
#[derive(Debug, Clone)]
pub struct FolderState {
    pub root: PathBuf,
    pub listing: folder::Listing,
    pub search: String,
    pub collapsed: HashSet<PathBuf>,
}

impl FolderState {
    pub fn open(root: PathBuf) -> Self {
        let listing = folder::scan(&root, folder::MAX_FILES);
        Self {
            root,
            listing,
            search: String::new(),
            collapsed: HashSet::new(),
        }
    }

    pub fn name(&self) -> String {
        self.root.file_name().map_or_else(
            || self.root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
    }
}

/// One Blink document window (either the main window or a detached secondary window).
pub struct DocWindow {
    pub id: u64,
    pub tabs: Vec<DocumentTab>,
    pub active_tab: usize,
    pub view_mode: ViewMode,
    pub folder: Option<FolderState>,
    pub sidebar_open: bool,
    pub focus_mode: bool,
    pub content_width: i32,
    pub width: f32,
}

impl DocWindow {
    fn new(id: u64, initial_tab: DocumentTab, content_width: i32, width: f32) -> Self {
        Self {
            id,
            tabs: vec![initial_tab],
            active_tab: 0,
            view_mode: ViewMode::Split,
            folder: None,
            sidebar_open: false,
            focus_mode: false,
            content_width,
            width,
        }
    }

    pub fn active(&self) -> Option<&DocumentTab> {
        self.tabs.get(self.active_tab)
    }

    pub fn active_mut(&mut self) -> Option<&mut DocumentTab> {
        self.tabs.get_mut(self.active_tab)
    }

    pub fn window_title(&self) -> String {
        match self.active() {
            Some(tab) => {
                let prefix = if tab.is_modified() { "• " } else { "" };
                format!("{prefix}{} — Blink", tab.title())
            }
            None => match &self.folder {
                Some(folder) => format!("{} — Blink", folder.name()),
                None => String::from("Blink"),
            },
        }
    }
}

/// Pending unsaved-changes confirmation target.
#[derive(Debug, Clone)]
pub enum PendingClose {
    Tab { win: u64, tab_id: u64, name: String },
    Window { win: u64, name: String },
}

/// Messages processed by [`BlinkApp`].
#[derive(Clone, Debug)]
pub enum Msg {
    // CLI / second instance
    OpenTargets(Vec<OpenTarget>),

    // Window & mode controls
    SetViewMode(u64, ViewMode),
    ToggleFocusMode(u64),
    ExitFocusMode(u64),
    ToggleSidebar(u64),
    SetContentWidth(u64, i32),
    WindowChanged(u64, WindowGeometry),
    RequestCloseWindow(u64),
    ConfirmCloseDiscard,
    ConfirmCloseSave,
    CancelClose,

    // Tab management
    NewTab(u64),
    SelectTab(u64, usize),
    StepTab(u64, isize),
    CloseTab(u64, usize),
    CloseOtherTabs(u64, usize),
    MoveTabToNewWindow(u64, usize),

    // File & folder dialogs / operations
    PromptOpenFile(u64),
    PromptOpenFolder(u64),
    OpenFilePath(u64, PathBuf, bool),
    OpenFolderPath(u64, PathBuf),
    Save(u64),
    PromptSaveAs(u64),
    SaveAsChosen(u64, u64, PathBuf),
    ReloadFromDisk(u64),
    OverwriteDisk(u64),
    TriggerAutosave(u64),
    AutosaveFinished {
        tab_id: u64,
        path: PathBuf,
        outcome: AutosaveResult,
    },
    TriggerBackup(u64),
    PollFingerprints,

    // Exports
    PromptExportHtml(u64),
    PromptExportPdf(u64),
    ExportHtmlChosen(u64, PathBuf),
    ExportPdfChosen(u64, PathBuf),
    ExportFinished(Result<String, String>),

    // Editor & preview interactions
    BufferChanged(u64, u64),
    FlushPreview(u64),
    CursorMoved(u64),
    FormatBold(u64),
    FormatItalic(u64),
    FormatLink(u64),
    ToggleTask(u64, u64, usize),
    ToggleDetails(u64, u64, usize, bool),
    PreviewLink(u64, String),
    CopyCode(String),
    CopyPath(PathBuf),
    ShowInFiles(PathBuf),

    // Folder sidebar
    FolderSearchChanged(u64, String),
    ToggleFolderNode(u64, PathBuf),

    // Find & Replace
    OpenFind(u64),
    OpenReplace(u64),
    ToggleReplace(u64),
    CloseSearch(u64),
    SearchQueryChanged(u64, String),
    ReplaceTextChanged(u64, String),
    ToggleCaseSensitive(u64),
    FindNext(u64),
    FindPrev(u64),
    ReplaceOne(u64),
    ReplaceAll(u64),

    // Zoom
    ZoomIn,
    ZoomOut,
    ZoomReset,

    // Preferences
    OpenPreferences,
    ClosePreferences,
    SetColorScheme(usize),
    SetPrefContentWidth(usize),
    TextFontSearch(String),
    TextFontSelect(Option<String>),
    MonoFontSearch(String),
    MonoFontSelect(Option<String>),
    ToggleOpenInTabs,
    ToggleWrapText,
    ToggleLineNumbers,
    ToggleHighlightCurrentLine,
    ToggleShadeAlternateLines,
    SetTabWidth(f64),

    // Crash recovery
    RestoreRecovery,
    DiscardRecovery,
}

#[derive(Clone, Copy, Debug)]
pub enum AutosaveResult {
    Saved(Option<FileFingerprint>),
    Conflict,
    Deleted,
    Failed,
}

/// Top-level Blink application state.
pub struct BlinkApp {
    sender: Sender<Msg>,
    pub settings: Settings,
    pub main_window: DocWindow,
    pub extra_windows: Vec<DocWindow>,
    next_window_id: u64,
    next_tab_id: u64,
    pub prefs_open: bool,
    prefs_text_font_search: String,
    prefs_mono_font_search: String,
    pub pending_close: Option<PendingClose>,
    pub recovery_queue: Vec<BackupRecord>,
    autosave_timers: HashMap<u64, Timer>,
    backup_timers: HashMap<u64, Timer>,
    preview_timers: HashMap<u64, Timer>,
    last_dark_mode: Cell<bool>,
    persist_settings: bool,
    backups_dir: PathBuf,
}

impl BlinkApp {
    pub fn new(sender: Sender<Msg>) -> Self {
        let settings = Settings::load();
        let backups_dir = backup::backups_dir();
        let recovery_queue = discover_orphan_backups(&backups_dir, &backup::locks_dir());
        Self::build(sender, settings, recovery_queue, true, backups_dir)
    }

    #[cfg(test)]
    pub fn new_for_test(sender: Sender<Msg>, backups_dir: PathBuf) -> Self {
        Self::build(sender, Settings::default(), Vec::new(), false, backups_dir)
    }

    fn build(
        sender: Sender<Msg>,
        settings: Settings,
        recovery_queue: Vec<BackupRecord>,
        persist_settings: bool,
        backups_dir: PathBuf,
    ) -> Self {
        let first_tab = DocumentTab::new_untitled(1);
        let initial_width = settings.window_width as f32;
        let main_window = DocWindow::new(
            MAIN_WINDOW,
            first_tab,
            settings.content_width,
            initial_width,
        );
        Self {
            sender,
            settings,
            main_window,
            extra_windows: Vec::new(),
            next_window_id: 1,
            next_tab_id: 2,
            prefs_open: false,
            prefs_text_font_search: String::new(),
            prefs_mono_font_search: String::new(),
            pending_close: None,
            recovery_queue,
            autosave_timers: HashMap::new(),
            backup_timers: HashMap::new(),
            preview_timers: HashMap::new(),
            last_dark_mode: Cell::new(false),
            persist_settings,
            backups_dir,
        }
    }

    fn alloc_tab_id(&mut self) -> u64 {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        id
    }

    fn alloc_window_id(&mut self) -> u64 {
        let id = self.next_window_id;
        self.next_window_id += 1;
        id
    }

    fn window(&self, id: u64) -> Option<&DocWindow> {
        if id == MAIN_WINDOW {
            Some(&self.main_window)
        } else {
            self.extra_windows.iter().find(|w| w.id == id)
        }
    }

    fn window_mut(&mut self, id: u64) -> Option<&mut DocWindow> {
        if id == MAIN_WINDOW {
            Some(&mut self.main_window)
        } else {
            self.extra_windows.iter_mut().find(|w| w.id == id)
        }
    }

    fn find_tab_mut(&mut self, tab_id: u64) -> Option<(u64, &mut DocumentTab)> {
        if let Some(tab) = self.main_window.tabs.iter_mut().find(|t| t.id == tab_id) {
            return Some((MAIN_WINDOW, tab));
        }
        for win in &mut self.extra_windows {
            if let Some(tab) = win.tabs.iter_mut().find(|t| t.id == tab_id) {
                return Some((win.id, tab));
            }
        }
        None
    }

    fn find_open_path(&self, path: &Path) -> Option<(u64, usize)> {
        let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let matches = |tab: &DocumentTab| {
            tab.path
                .as_deref()
                .is_some_and(|p| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()) == target)
        };
        if let Some(idx) = self.main_window.tabs.iter().position(matches) {
            return Some((MAIN_WINDOW, idx));
        }
        for win in &self.extra_windows {
            if let Some(idx) = win.tabs.iter().position(matches) {
                return Some((win.id, idx));
            }
        }
        None
    }

    fn save_settings(&self) {
        if self.persist_settings
            && let Err(err) = self.settings.save()
        {
            tracing::warn!("failed to save blink settings: {err}");
        }
    }

    fn toast_win(&self, win_id: u64, text: String) {
        if win_id == MAIN_WINDOW {
            self.sender.toast(text);
        } else {
            self.sender.toast_on(("doc-win", win_id), text);
        }
    }

    fn handle_open_targets(&mut self, targets: &[OpenTarget]) {
        for target in targets {
            let path = match target {
                OpenTarget::Path(path) => Some(path.clone()),
                OpenTarget::Uri(uri) => meridian_desktop::exec::path_of_uri(uri),
            };
            let Some(path) = path else { continue };
            if path.is_dir() {
                self.open_folder(MAIN_WINDOW, path);
            } else {
                self.open_file(MAIN_WINDOW, path, false);
            }
        }
    }

    fn open_folder(&mut self, win_id: u64, root: PathBuf) {
        if !root.is_dir() {
            let name = root.display().to_string();
            self.toast_win(win_id, crate::tr!("folder-missing", name = name));
            return;
        }
        self.settings.record_recent_folder(&root);
        self.save_settings();
        let state = FolderState::open(root);
        if let Some(win) = self.window_mut(win_id) {
            win.folder = Some(state);
            win.sidebar_open = true;
        }
    }

    fn open_file(&mut self, win_id: u64, path: PathBuf, force_new_window: bool) {
        if let Some((found_win, idx)) = self.find_open_path(&path) {
            if let Some(win) = self.window_mut(found_win) {
                win.active_tab = idx;
            }
            return;
        }
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) => {
                tracing::warn!("failed to read {}: {err}", path.display());
                let name = path.file_name().map_or_else(
                    || path.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                );
                self.toast_win(win_id, crate::tr!("error-open-file", name = name));
                return;
            }
        };
        let fp = FileFingerprint::read_from_path(&path).ok();
        self.settings.record_recent_file(&path);
        self.save_settings();
        let tab_id = self.alloc_tab_id();
        let tab = DocumentTab::from_file(tab_id, path, &text, fp);
        let open_separately = force_new_window || !self.settings.open_in_tabs;

        if open_separately {
            let replace_main = win_id == MAIN_WINDOW
                && self.main_window.tabs.len() == 1
                && self.main_window.tabs[0].is_empty_untitled();
            if replace_main {
                self.main_window.tabs[0] = tab;
                self.main_window.active_tab = 0;
            } else {
                let new_win_id = self.alloc_window_id();
                let new_win = DocWindow::new(
                    new_win_id,
                    tab,
                    self.settings.content_width,
                    self.settings.window_width as f32,
                );
                self.extra_windows.push(new_win);
            }
            return;
        }

        if let Some(win) = self.window_mut(win_id) {
            if win.tabs.len() == 1 && win.tabs[0].is_empty_untitled() {
                win.tabs[0] = tab;
                win.active_tab = 0;
            } else {
                win.tabs.push(tab);
                win.active_tab = win.tabs.len() - 1;
            }
        }
    }

    fn new_tab(&mut self, win_id: u64) {
        let tab_id = self.alloc_tab_id();
        let tab = DocumentTab::new_untitled(tab_id);
        if !self.settings.open_in_tabs {
            let new_win_id = self.alloc_window_id();
            self.extra_windows.push(DocWindow::new(
                new_win_id,
                tab,
                self.settings.content_width,
                self.settings.window_width as f32,
            ));
            return;
        }
        if let Some(win) = self.window_mut(win_id) {
            win.tabs.push(tab);
            win.active_tab = win.tabs.len() - 1;
        }
    }

    fn close_tab_or_confirm(&mut self, win_id: u64, idx: usize) {
        let Some(win) = self.window(win_id) else {
            return;
        };
        let Some(tab) = win.tabs.get(idx) else {
            return;
        };
        if tab.is_modified() {
            self.pending_close = Some(PendingClose::Tab {
                win: win_id,
                tab_id: tab.id,
                name: tab.title(),
            });
            return;
        }
        self.remove_tab_force(win_id, tab.id);
    }

    fn remove_tab_force(&mut self, win_id: u64, tab_id: u64) {
        self.autosave_timers.remove(&tab_id);
        self.backup_timers.remove(&tab_id);
        self.preview_timers.remove(&tab_id);
        let mut removed_backup_id = None;
        let mut close_window = false;

        if let Some(win) = self.window_mut(win_id)
            && let Some(pos) = win.tabs.iter().position(|t| t.id == tab_id)
        {
            let removed = win.tabs.remove(pos);
            removed_backup_id = Some(removed.backup_id);
            if win.tabs.is_empty() {
                if win.folder.is_none() {
                    close_window = true;
                } else {
                    win.active_tab = 0;
                }
            } else if win.active_tab >= win.tabs.len() {
                win.active_tab = win.tabs.len() - 1;
            }
        }

        if let Some(bid) = removed_backup_id {
            backup::delete_backup(&self.backups_dir, &bid);
        }

        if close_window {
            if win_id == MAIN_WINDOW {
                if let Some(next) = self.extra_windows.pop() {
                    self.main_window = next;
                    self.main_window.id = MAIN_WINDOW;
                } else {
                    let fresh_id = self.alloc_tab_id();
                    self.main_window
                        .tabs
                        .push(DocumentTab::new_untitled(fresh_id));
                    self.main_window.active_tab = 0;
                }
            } else {
                self.extra_windows.retain(|w| w.id != win_id);
            }
        }
    }

    fn close_other_tabs(&mut self, win_id: u64, keep_idx: usize) {
        let to_close: Vec<u64> = self
            .window(win_id)
            .map(|win| {
                win.tabs
                    .iter()
                    .enumerate()
                    .filter(|(i, tab)| *i != keep_idx && !tab.is_modified())
                    .map(|(_, tab)| tab.id)
                    .collect()
            })
            .unwrap_or_default();
        for tab_id in to_close {
            self.remove_tab_force(win_id, tab_id);
        }
    }

    fn move_tab_to_new_window(&mut self, win_id: u64, idx: usize) {
        let Some(win) = self.window_mut(win_id) else {
            return;
        };
        if win.tabs.len() <= 1 || idx >= win.tabs.len() {
            return;
        }
        let tab = win.tabs.remove(idx);
        if win.active_tab >= win.tabs.len() {
            win.active_tab = win.tabs.len() - 1;
        }
        let new_id = self.alloc_window_id();
        self.extra_windows.push(DocWindow::new(
            new_id,
            tab,
            self.settings.content_width,
            self.settings.window_width as f32,
        ));
    }

    fn request_close_window(&mut self, win_id: u64) {
        let dirty_name = self.window(win_id).and_then(|win| {
            win.tabs
                .iter()
                .find(|t| t.is_modified())
                .map(DocumentTab::title)
        });
        if let Some(name) = dirty_name {
            self.pending_close = Some(PendingClose::Window { win: win_id, name });
            return;
        }
        self.close_window_force(win_id);
    }

    fn close_window_force(&mut self, win_id: u64) {
        let backup_ids: Vec<(u64, String)> = self
            .window(win_id)
            .map(|w| w.tabs.iter().map(|t| (t.id, t.backup_id.clone())).collect())
            .unwrap_or_default();
        for (tab_id, bid) in backup_ids {
            self.autosave_timers.remove(&tab_id);
            self.backup_timers.remove(&tab_id);
            self.preview_timers.remove(&tab_id);
            backup::delete_backup(&self.backups_dir, &bid);
        }
        if win_id == MAIN_WINDOW {
            self.sender.close();
        } else {
            self.extra_windows.retain(|w| w.id != win_id);
            self.sender.close_window(("doc-win", win_id));
        }
    }

    fn save_active(&mut self, win_id: u64) {
        let info = self.window(win_id).and_then(|w| {
            let tab = w.active()?;
            Some((tab.id, tab.path.clone(), tab.text(), tab.title()))
        });
        let Some((tab_id, path, text, title)) = info else {
            return;
        };
        let Some(path) = path else {
            self.prompt_save_as(win_id);
            return;
        };
        self.write_tab_to_path(win_id, tab_id, &path, &text, &title);
    }

    fn write_tab_to_path(
        &mut self,
        win_id: u64,
        tab_id: u64,
        path: &Path,
        text: &str,
        fallback_name: &str,
    ) {
        match conflict::write_text_atomically(path, text) {
            Ok(()) => {
                let fp = FileFingerprint::read_from_path(path).ok();
                let new_backup_id = backup::backup_id_for_path(path);
                let name = path.file_name().map_or_else(
                    || fallback_name.to_owned(),
                    |n| n.to_string_lossy().into_owned(),
                );
                let backups_dir = self.backups_dir.clone();
                if let Some((_, tab)) = self.find_tab_mut(tab_id) {
                    backup::delete_backup(&backups_dir, &tab.backup_id);
                    backup::delete_backup(&backups_dir, &new_backup_id);
                    tab.backup_id = new_backup_id;
                    tab.last_backup_hash = None;
                    tab.path = Some(path.to_path_buf());
                    tab.fingerprint = fp;
                    tab.disk_conflict = None;
                    tab.handle.mark_saved();
                }
                self.autosave_timers.remove(&tab_id);
                self.backup_timers.remove(&tab_id);
                self.settings.record_recent_file(path);
                self.save_settings();
                self.toast_win(win_id, crate::tr!("saved-file", name = name));
            }
            Err(err) => {
                tracing::warn!("failed to save {}: {err}", path.display());
                self.toast_win(
                    win_id,
                    crate::tr!("error-save-file", name = fallback_name.to_owned()),
                );
            }
        }
    }

    fn prompt_open_file(&self, win_id: u64) {
        let sender = self.sender.clone();
        let current_folder = self
            .window(win_id)
            .and_then(|w| w.active().and_then(|t| t.base_dir().map(Path::to_path_buf)));
        let mut asked = Asked::new(crate::tr!("open-document"))
            .multiple(true)
            .filter(crate::tr!("markdown-files"), ["*.md", "*.markdown"])
            .filter(crate::tr!("all-files"), ["*"]);
        if let Some(folder) = current_folder {
            asked = asked.current_folder(folder);
        }
        meridian_loop::Task::start(async move {
            if let Ok(paths) = files::open(asked).await {
                for path in paths {
                    sender.send(Msg::OpenFilePath(win_id, path, false));
                }
            }
        })
        .detach();
    }

    fn prompt_open_folder(&self, win_id: u64) {
        let sender = self.sender.clone();
        let asked = Asked::new(crate::tr!("open-folder")).folder(true);
        meridian_loop::Task::start(async move {
            if let Ok(paths) = files::open(asked).await
                && let Some(folder) = paths.into_iter().next()
            {
                sender.send(Msg::OpenFolderPath(win_id, folder));
            }
        })
        .detach();
    }

    fn prompt_save_as(&self, win_id: u64) {
        let Some(win) = self.window(win_id) else {
            return;
        };
        let Some(tab) = win.active() else { return };
        let tab_id = tab.id;
        let suggested = tab.path.as_deref().and_then(Path::file_name).map_or_else(
            || crate::tr!("untitled-filename"),
            |n| n.to_string_lossy().into_owned(),
        );
        let mut saving = Saving::new(crate::tr!("save-as"), suggested)
            .filter(crate::tr!("markdown-files"), ["*.md", "*.markdown"])
            .filter(crate::tr!("all-files"), ["*"]);
        if let Some(dir) = tab.base_dir() {
            saving = saving.folder(dir);
        }
        let sender = self.sender.clone();
        meridian_loop::Task::start(async move {
            if let Ok(Some(path)) = files::save(saving).await {
                sender.send(Msg::SaveAsChosen(win_id, tab_id, path));
            }
        })
        .detach();
    }

    fn prompt_export(&self, win_id: u64, is_pdf: bool) {
        let Some(win) = self.window(win_id) else {
            return;
        };
        let Some(tab) = win.active() else { return };
        let tab_id = tab.id;
        let ext = if is_pdf { "pdf" } else { "html" };
        let title = if is_pdf {
            crate::tr!("export-pdf")
        } else {
            crate::tr!("export-html")
        };
        let filter_name = if is_pdf {
            crate::tr!("pdf-files")
        } else {
            crate::tr!("html-files")
        };
        let mut saving = Saving::new(title, format!("{}.{ext}", tab.export_stem()))
            .filter(filter_name, [format!("*.{ext}")]);
        if let Some(dir) = tab.base_dir() {
            saving = saving.folder(dir);
        }
        let sender = self.sender.clone();
        meridian_loop::Task::start(async move {
            if let Ok(Some(path)) = files::save(saving).await {
                let msg = if is_pdf {
                    Msg::ExportPdfChosen(tab_id, path)
                } else {
                    Msg::ExportHtmlChosen(tab_id, path)
                };
                sender.send(msg);
            }
        })
        .detach();
    }

    fn run_export(&self, tab_id: u64, dest: PathBuf, is_pdf: bool) {
        let found = self
            .main_window
            .tabs
            .iter()
            .chain(self.extra_windows.iter().flat_map(|w| w.tabs.iter()))
            .find(|t| t.id == tab_id);
        let Some(tab) = found else { return };
        let text = tab.text();
        let title = tab.title();
        let base_dir = tab.base_dir().map(Path::to_path_buf);
        let text_font = self.settings.export_text_font();
        let monospace_font = self.settings.export_monospace_font();
        let width = self.settings.content_width;
        let out_name = dest.file_name().map_or_else(
            || dest.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );

        self.sender
            .spawn_blocking(move || {
                let light = syntax::code_highlights_for_document(&text, false);
                let dark = if is_pdf {
                    Vec::new()
                } else {
                    syntax::code_highlights_for_document(&text, true)
                };
                let options = export::Options {
                    title,
                    base_dir,
                    text_font,
                    monospace_font,
                    width,
                    light,
                    dark,
                };
                let write_res = if is_pdf {
                    pdf::render_pdf(&text, &options)
                        .map_err(|err| err.to_string())
                        .and_then(|bytes| {
                            conflict::write_text_atomically(&dest, bytes)
                                .map_err(|err| err.to_string())
                        })
                } else {
                    let html = export::render_html(&text, &options);
                    conflict::write_text_atomically(&dest, html).map_err(|err| err.to_string())
                };
                Msg::ExportFinished(write_res.map(|()| out_name))
            })
            .detach();
    }

    fn schedule_background_persistence(&mut self, tab_id: u64) {
        let timer_backup = self.sender.after(BACKUP_DELAY, Msg::TriggerBackup(tab_id));
        self.backup_timers.insert(tab_id, timer_backup);

        let can_autosave = self
            .find_tab_mut(tab_id)
            .is_some_and(|(_, tab)| tab.path.is_some() && tab.disk_conflict.is_none());
        if can_autosave {
            let timer_save = self
                .sender
                .after(AUTOSAVE_DELAY, Msg::TriggerAutosave(tab_id));
            self.autosave_timers.insert(tab_id, timer_save);
        }
    }

    fn trigger_autosave(&mut self, tab_id: u64) {
        self.autosave_timers.remove(&tab_id);
        let payload = self.find_tab_mut(tab_id).and_then(|(_, tab)| {
            if !tab.is_modified() || tab.disk_conflict.is_some() {
                return None;
            }
            let path = tab.path.clone()?;
            let fp = tab.fingerprint?;
            Some((path, tab.text(), fp))
        });
        let Some((path, text, fp)) = payload else {
            return;
        };
        let path_for_msg = path.clone();
        self.sender
            .spawn_blocking(move || {
                let outcome = match conflict::autosave_with_conflict_check(&path, &text, &fp) {
                    AutosaveOutcome::Saved => {
                        AutosaveResult::Saved(FileFingerprint::read_from_path(&path).ok())
                    }
                    AutosaveOutcome::ConflictDetected => AutosaveResult::Conflict,
                    AutosaveOutcome::FileDeleted => AutosaveResult::Deleted,
                    AutosaveOutcome::Failed(err) => {
                        tracing::warn!("autosave failed for {}: {err}", path.display());
                        AutosaveResult::Failed
                    }
                };
                Msg::AutosaveFinished {
                    tab_id,
                    path: path_for_msg,
                    outcome,
                }
            })
            .detach();
    }

    fn handle_autosave_finished(&mut self, tab_id: u64, path: &Path, outcome: AutosaveResult) {
        let Some((win_id, tab)) = self.find_tab_mut(tab_id) else {
            return;
        };
        if tab.path.as_deref() != Some(path) {
            return;
        }
        let title = tab.title();
        match outcome {
            AutosaveResult::Saved(fp) => {
                tab.fingerprint = fp;
                tab.disk_conflict = None;
                tab.handle.mark_saved();
                let bid = tab.backup_id.clone();
                tab.last_backup_hash = None;
                backup::delete_backup(&self.backups_dir, &bid);
            }
            AutosaveResult::Conflict => {
                tab.disk_conflict = Some(DiskConflict::ModifiedExternally);
            }
            AutosaveResult::Deleted => {
                tab.disk_conflict = Some(DiskConflict::DeletedOnDisk);
            }
            AutosaveResult::Failed => {
                self.toast_win(win_id, crate::tr!("autosave-failed", name = title));
            }
        }
    }

    fn trigger_backup(&mut self, tab_id: u64) {
        self.backup_timers.remove(&tab_id);
        let dir = self.backups_dir.clone();
        let Some((_, tab)) = self.find_tab_mut(tab_id) else {
            return;
        };
        if !tab.is_modified() {
            return;
        }
        let text = tab.text();
        let hash = backup::content_hash(&text);
        if tab.last_backup_hash == Some(hash) {
            return;
        }
        let record = tab.build_backup_record();
        if let Err(err) = backup::write_backup(&dir, &record, &text) {
            tracing::warn!("backup write failed for {}: {err}", record.backup_id);
        } else {
            tab.last_backup_hash = Some(hash);
        }
    }

    fn poll_fingerprints(&mut self) {
        for win in std::iter::once(&mut self.main_window).chain(self.extra_windows.iter_mut()) {
            let Some(tab) = win.active_mut() else {
                continue;
            };
            let (Some(path), Some(expected)) = (tab.path.as_deref(), tab.fingerprint) else {
                continue;
            };
            if tab.disk_conflict.is_some() {
                continue;
            }
            match FileFingerprint::read_from_path(path) {
                Ok(current) if current.conflicts_with(&expected) => {
                    tab.disk_conflict = Some(DiskConflict::ModifiedExternally);
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    tab.disk_conflict = Some(DiskConflict::DeletedOnDisk);
                }
                _ => {}
            }
        }
    }

    fn reload_active_from_disk(&mut self, win_id: u64) {
        let backups_dir = self.backups_dir.clone();
        let Some(win) = self.window_mut(win_id) else {
            return;
        };
        let Some(tab) = win.active_mut() else { return };
        let Some(path) = tab.path.clone() else { return };
        let title = tab.title();
        match fs::read_to_string(&path) {
            Ok(text) => {
                tab.handle.load_text(&text);
                tab.fingerprint = FileFingerprint::read_from_path(&path).ok();
                tab.disk_conflict = None;
                tab.sync_stats();
                tab.refresh_search();
                backup::delete_backup(&backups_dir, &tab.backup_id);
                tab.last_backup_hash = None;
            }
            Err(err) => {
                tracing::warn!("failed to reload {}: {err}", path.display());
                self.toast_win(win_id, crate::tr!("error-open-file", name = title));
            }
        }
    }

    fn refresh_active_search(&mut self, win_id: u64) {
        let dark = self.last_dark_mode.get();
        let preview_size = self.settings.preview_font_size();
        let text_font = self.settings.optional_text_font().map(str::to_owned);
        let mono_font = self.settings.optional_monospace_font().map(str::to_owned);
        if let Some(win) = self.window_mut(win_id) {
            let shows_preview = win.view_mode.shows_preview();
            if let Some(tab) = win.active_mut() {
                if !tab.search.open || tab.search.query.is_empty() {
                    tab.refresh_search();
                    return;
                }
                if shows_preview {
                    tab.preview_deferred = false;
                    let _ = tab.ensure_preview(
                        dark,
                        preview_size,
                        text_font.as_deref(),
                        mono_font.as_deref(),
                    );
                }
                tab.refresh_search();
            }
        }
    }

    fn handle_preview_link(&mut self, win_id: u64, href: &str) {
        let base_dir = self
            .window(win_id)
            .and_then(|w| w.active().and_then(|t| t.base_dir().map(Path::to_path_buf)));
        match markdown::link_target(href, base_dir.as_deref()) {
            Some(markdown::LinkTarget::Web(url)) => self.sender.open(url),
            Some(markdown::LinkTarget::Heading(id)) => {
                self.sender.reveal(("anchor", id));
            }
            Some(markdown::LinkTarget::Document(path)) => {
                if path.is_file() {
                    self.open_file(win_id, path, false);
                } else {
                    self.toast_win(win_id, crate::tr!("linked-file-missing"));
                }
            }
            None => {}
        }
    }

    fn restore_next_recovery(&mut self) {
        if self.recovery_queue.is_empty() {
            return;
        }
        let record = self.recovery_queue.remove(0);
        if let Ok(content) = backup::read_content(&self.backups_dir, &record.backup_id) {
            let tab_id = self.alloc_tab_id();
            let tab = DocumentTab::from_recovery(tab_id, &record, &content);
            if self.main_window.tabs.len() == 1 && self.main_window.tabs[0].is_empty_untitled() {
                self.main_window.tabs[0] = tab;
                self.main_window.active_tab = 0;
            } else {
                self.main_window.tabs.push(tab);
                self.main_window.active_tab = self.main_window.tabs.len() - 1;
            }
            self.schedule_background_persistence(tab_id);
        }
        backup::delete_backup(&self.backups_dir, &record.backup_id);
    }

    fn discard_next_recovery(&mut self) {
        if self.recovery_queue.is_empty() {
            return;
        }
        let record = self.recovery_queue.remove(0);
        backup::delete_backup(&self.backups_dir, &record.backup_id);
    }

    fn handle_editor_msg(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::BufferChanged(win_id, tab_id) => {
                let debounce_enabled = self.persist_settings;
                let mut should_debounce = false;
                if let Some((_, tab)) = self.find_tab_mut(tab_id) {
                    tab.sync_stats();
                    if debounce_enabled
                        && tab.handle.line_count() >= PREVIEW_DEBOUNCE_LINE_THRESHOLD
                        && tab.cached_preview().is_some()
                    {
                        tab.preview_deferred = true;
                        should_debounce = true;
                    } else {
                        tab.preview_deferred = false;
                    }
                }
                if should_debounce {
                    let timer = self
                        .sender
                        .after(PREVIEW_DEBOUNCE, Msg::FlushPreview(tab_id));
                    self.preview_timers.insert(tab_id, timer);
                } else {
                    self.preview_timers.remove(&tab_id);
                }
                self.refresh_active_search(win_id);
                self.schedule_background_persistence(tab_id);
            }
            Msg::FlushPreview(tab_id) => {
                self.preview_timers.remove(&tab_id);
                if let Some((win_id, tab)) = self.find_tab_mut(tab_id) {
                    tab.preview_deferred = false;
                    if tab.search.open && !tab.search.query.is_empty() {
                        self.refresh_active_search(win_id);
                    }
                }
            }
            Msg::CursorMoved(tab_id) => {
                if let Some((_, tab)) = self.find_tab_mut(tab_id) {
                    tab.sync_stats();
                }
            }
            Msg::FormatBold(win_id) => self.apply_format(win_id, "**", "**"),
            Msg::FormatItalic(win_id) => self.apply_format(win_id, "*", "*"),
            Msg::FormatLink(win_id) => self.apply_format(win_id, "[", "](https://)"),
            Msg::ToggleTask(win_id, tab_id, offset) => {
                if let Some((_, tab)) = self.find_tab_mut(tab_id)
                    && tab.toggle_task(offset)
                {
                    self.refresh_active_search(win_id);
                    self.schedule_background_persistence(tab_id);
                }
            }
            Msg::ToggleDetails(win_id, tab_id, details_id, next_open) => {
                if let Some((_, tab)) = self.find_tab_mut(tab_id) {
                    tab.details_open.insert(details_id, next_open);
                }
                self.refresh_active_search(win_id);
            }
            Msg::PreviewLink(win_id, href) => self.handle_preview_link(win_id, &href),
            Msg::CopyCode(code) => {
                self.sender.copy_text(code);
                self.sender.toast(crate::tr!("code-copied"));
            }
            Msg::CopyPath(path) => {
                self.sender.copy_text(path.display().to_string());
                self.sender.toast(crate::tr!("path-copied"));
            }
            Msg::ShowInFiles(path) => {
                if let Some(parent) = path.parent() {
                    self.sender.open_file(parent);
                }
            }
            _ => return false,
        }
        true
    }

    fn handle_search_msg(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::OpenFind(win_id) => self.open_search_bar(win_id, false),
            Msg::OpenReplace(win_id) => self.open_search_bar(win_id, true),
            Msg::ToggleReplace(win_id) => {
                let mut focus_replace = false;
                if let Some(win) = self.window_mut(win_id)
                    && let Some(tab) = win.active_mut()
                {
                    tab.search.replace_open = !tab.search.replace_open;
                    focus_replace = tab.search.replace_open && !tab.search.query.is_empty();
                }
                if focus_replace {
                    self.sender.focus(("replace-entry", win_id));
                }
            }
            Msg::CloseSearch(win_id) => {
                let mut editor_tab = None;
                if let Some(win) = self.window_mut(win_id) {
                    let shows_source = win.view_mode.shows_source();
                    if let Some(tab) = win.active_mut() {
                        tab.search.open = false;
                        tab.search.replace_open = false;
                        tab.refresh_search();
                        if shows_source {
                            editor_tab = Some(tab.id);
                        }
                    }
                }
                if let Some(tab_id) = editor_tab {
                    self.sender.focus(("editor", tab_id));
                }
            }
            Msg::SearchQueryChanged(win_id, query) => {
                if let Some(win) = self.window_mut(win_id)
                    && let Some(tab) = win.active_mut()
                {
                    tab.search.query = query;
                    tab.search.source_active = None;
                    tab.search.preview_active = None;
                }
                self.refresh_active_search(win_id);
            }
            Msg::ReplaceTextChanged(win_id, text) => {
                if let Some(win) = self.window_mut(win_id)
                    && let Some(tab) = win.active_mut()
                {
                    tab.search.replacement = text;
                }
            }
            Msg::ToggleCaseSensitive(win_id) => {
                if let Some(win) = self.window_mut(win_id)
                    && let Some(tab) = win.active_mut()
                {
                    tab.search.case_sensitive = !tab.search.case_sensitive;
                }
                self.refresh_active_search(win_id);
            }
            Msg::FindNext(win_id) => self.step_search(win_id, true),
            Msg::FindPrev(win_id) => self.step_search(win_id, false),
            Msg::ReplaceOne(win_id) => self.replace_one_in_active(win_id),
            Msg::ReplaceAll(win_id) => self.replace_all_in_active(win_id),
            _ => return false,
        }
        true
    }

    fn open_search_bar(&mut self, win_id: u64, replace_open: bool) {
        let mut focus_replace = false;
        if let Some(win) = self.window_mut(win_id) {
            let shows_source = win.view_mode.shows_source();
            if let Some(tab) = win.active_mut() {
                tab.search.open = true;
                tab.search.replace_open = replace_open && shows_source;
                focus_replace = tab.search.replace_open && !tab.search.query.is_empty();
            }
        }
        self.refresh_active_search(win_id);
        if focus_replace {
            self.sender.focus(("replace-entry", win_id));
        } else {
            self.sender.focus(("find-entry", win_id));
        }
    }

    fn replace_one_in_active(&mut self, win_id: u64) {
        let changed_tab = self.window_mut(win_id).and_then(|win| {
            let tab = win.active_mut()?;
            tab.replace_current().then_some(tab.id)
        });
        if let Some(tab_id) = changed_tab {
            self.refresh_active_search(win_id);
            self.schedule_background_persistence(tab_id);
        }
    }

    fn replace_all_in_active(&mut self, win_id: u64) {
        let replaced = self.window_mut(win_id).and_then(|win| {
            let tab = win.active_mut()?;
            let count = tab.replace_all();
            (count > 0).then_some((tab.id, count))
        });
        if let Some((tab_id, count)) = replaced {
            self.refresh_active_search(win_id);
            self.schedule_background_persistence(tab_id);
            self.toast_win(win_id, crate::tr!("matches-replaced", count = count));
        }
    }

    fn apply_format(&mut self, win_id: u64, prefix: &str, suffix: &str) {
        let changed = self.window_mut(win_id).and_then(|win| {
            if !win.view_mode.shows_source() {
                return None;
            }
            let tab = win.active_mut()?;
            tab.wrap_selection(prefix, suffix);
            Some(tab.id)
        });
        if let Some(tab_id) = changed {
            self.refresh_active_search(win_id);
            self.schedule_background_persistence(tab_id);
        }
    }

    fn step_search(&mut self, win_id: u64, forward: bool) {
        let reveal_id = self.window_mut(win_id).and_then(|win| {
            let mode = win.view_mode;
            win.active_mut()?.step_match(forward, mode)
        });
        if let Some(rich_id) = reveal_id {
            self.sender.reveal(("preview-rich", rich_id));
        }
    }

    fn handle_prefs_msg(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::OpenPreferences => self.prefs_open = true,
            Msg::ClosePreferences => {
                self.prefs_open = false;
                self.prefs_text_font_search.clear();
                self.prefs_mono_font_search.clear();
            }
            Msg::SetColorScheme(idx) => {
                self.settings.color_scheme = ColorScheme::from_index(idx);
                self.save_settings();
            }
            Msg::SetPrefContentWidth(idx) => {
                if let Some(&width) = config::CONTENT_WIDTHS.get(idx) {
                    self.settings.content_width = width;
                    self.main_window.content_width = width;
                    for win in &mut self.extra_windows {
                        win.content_width = width;
                    }
                    self.save_settings();
                }
            }
            Msg::TextFontSearch(q) => self.prefs_text_font_search = q,
            Msg::TextFontSelect(family) => {
                self.settings.text_font = family.unwrap_or_default();
                self.prefs_text_font_search.clear();
                self.save_settings();
            }
            Msg::MonoFontSearch(q) => self.prefs_mono_font_search = q,
            Msg::MonoFontSelect(family) => {
                self.settings.monospace_font = family.unwrap_or_default();
                self.prefs_mono_font_search.clear();
                self.save_settings();
            }
            Msg::ToggleOpenInTabs => {
                self.settings.open_in_tabs = !self.settings.open_in_tabs;
                self.save_settings();
            }
            Msg::ToggleWrapText => {
                self.settings.wrap_text = !self.settings.wrap_text;
                self.save_settings();
            }
            Msg::ToggleLineNumbers => {
                self.settings.show_line_numbers = !self.settings.show_line_numbers;
                self.save_settings();
            }
            Msg::ToggleHighlightCurrentLine => {
                self.settings.highlight_current_line = !self.settings.highlight_current_line;
                self.save_settings();
            }
            Msg::ToggleShadeAlternateLines => {
                self.settings.shade_alternate_lines = !self.settings.shade_alternate_lines;
                self.save_settings();
            }
            Msg::SetTabWidth(val) => {
                self.settings.tab_width = (val.round() as usize).clamp(1, 16);
                self.save_settings();
            }
            Msg::ZoomIn => {
                self.settings.zoom =
                    (self.settings.zoom + 1).clamp(config::MIN_ZOOM, config::MAX_ZOOM);
                self.save_settings();
            }
            Msg::ZoomOut => {
                self.settings.zoom =
                    (self.settings.zoom - 1).clamp(config::MIN_ZOOM, config::MAX_ZOOM);
                self.save_settings();
            }
            Msg::ZoomReset => {
                self.settings.zoom = 0;
                self.save_settings();
            }
            _ => return false,
        }
        true
    }

    fn handle_window_and_tab_msg(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::SetViewMode(win_id, mode) => {
                if let Some(win) = self.window_mut(win_id) {
                    win.view_mode = mode;
                }
            }
            Msg::ToggleFocusMode(win_id) => self.set_focus_mode(win_id, None),
            Msg::ExitFocusMode(win_id) => self.set_focus_mode(win_id, Some(false)),
            Msg::ToggleSidebar(win_id) => {
                if let Some(win) = self.window_mut(win_id)
                    && win.folder.is_some()
                {
                    win.sidebar_open = !win.sidebar_open;
                }
            }
            Msg::SetContentWidth(win_id, width) => {
                if let Some(win) = self.window_mut(win_id) {
                    win.content_width = width;
                }
            }
            Msg::WindowChanged(win_id, geom) => self.record_window_geometry(win_id, &geom),
            Msg::RequestCloseWindow(win_id) => self.request_close_window(win_id),
            Msg::ConfirmCloseDiscard => self.confirm_close_discard(),
            Msg::ConfirmCloseSave => self.confirm_close_save(),
            Msg::CancelClose => self.pending_close = None,
            Msg::NewTab(win_id) => self.new_tab(win_id),
            Msg::SelectTab(win_id, idx) => {
                if let Some(win) = self.window_mut(win_id)
                    && idx < win.tabs.len()
                {
                    win.active_tab = idx;
                }
            }
            Msg::StepTab(win_id, delta) => {
                if let Some(win) = self.window_mut(win_id)
                    && win.tabs.len() > 1
                {
                    let len = win.tabs.len().cast_signed();
                    let next = (win.active_tab.cast_signed() + delta).rem_euclid(len) as usize;
                    win.active_tab = next;
                }
            }
            Msg::CloseTab(win_id, idx) => self.close_tab_or_confirm(win_id, idx),
            Msg::CloseOtherTabs(win_id, idx) => self.close_other_tabs(win_id, idx),
            Msg::MoveTabToNewWindow(win_id, idx) => self.move_tab_to_new_window(win_id, idx),
            _ => return false,
        }
        true
    }

    fn set_focus_mode(&mut self, win_id: u64, force: Option<bool>) {
        let Some(win) = self.window_mut(win_id) else {
            return;
        };
        let target = force.unwrap_or(!win.focus_mode);
        if win.focus_mode == target {
            return;
        }
        win.focus_mode = target;
        if win_id == MAIN_WINDOW {
            self.sender.fullscreen(target);
        } else {
            self.sender.fullscreen_window(("doc-win", win_id), target);
        }
    }

    fn record_window_geometry(&mut self, win_id: u64, geom: &WindowGeometry) {
        if geom.width > 0.0
            && let Some(win) = self.window_mut(win_id)
        {
            win.width = geom.width;
        }
        if win_id != MAIN_WINDOW {
            return;
        }
        let maximized = geom.state.maximized;
        let next_w = if !maximized && geom.width >= 360.0 {
            geom.width.round() as u32
        } else {
            self.settings.window_width
        };
        let next_h = if !maximized && geom.height >= 294.0 {
            geom.height.round() as u32
        } else {
            self.settings.window_height
        };
        let changed = self.settings.window_maximized != maximized
            || self.settings.window_width != next_w
            || self.settings.window_height != next_h;
        if changed {
            self.settings.window_maximized = maximized;
            self.settings.window_width = next_w;
            self.settings.window_height = next_h;
            self.save_settings();
        }
    }

    fn confirm_close_discard(&mut self) {
        if let Some(pending) = self.pending_close.take() {
            match pending {
                PendingClose::Tab { win, tab_id, .. } => self.remove_tab_force(win, tab_id),
                PendingClose::Window { win, .. } => self.close_window_force(win),
            }
        }
    }

    fn save_tab_by_id(&mut self, win_id: u64, tab_id: u64) -> bool {
        let info = self.find_tab_mut(tab_id).and_then(|(_, tab)| {
            let path = tab.path.clone()?;
            Some((path, tab.text(), tab.title()))
        });
        let Some((path, text, title)) = info else {
            return false;
        };
        self.write_tab_to_path(win_id, tab_id, &path, &text, &title);
        self.find_tab_mut(tab_id)
            .is_some_and(|(_, tab)| !tab.is_modified())
    }

    fn activate_tab_by_id(&mut self, win_id: u64, tab_id: u64) {
        if let Some(win) = self.window_mut(win_id)
            && let Some(idx) = win.tabs.iter().position(|t| t.id == tab_id)
        {
            win.active_tab = idx;
        }
    }

    fn confirm_close_save(&mut self) {
        if let Some(pending) = self.pending_close.take() {
            match pending {
                PendingClose::Tab { win, tab_id, .. } => {
                    let has_path = self
                        .find_tab_mut(tab_id)
                        .is_some_and(|(_, t)| t.path.is_some());
                    if has_path {
                        if self.save_tab_by_id(win, tab_id) {
                            self.remove_tab_force(win, tab_id);
                        }
                    } else {
                        self.activate_tab_by_id(win, tab_id);
                        self.prompt_save_as(win);
                    }
                }
                PendingClose::Window { win, .. } => {
                    let dirty_tabs: Vec<(u64, bool)> = self
                        .window(win)
                        .map(|w| {
                            w.tabs
                                .iter()
                                .filter(|t| t.is_modified())
                                .map(|t| (t.id, t.path.is_some()))
                                .collect()
                        })
                        .unwrap_or_default();
                    for (tab_id, has_path) in dirty_tabs {
                        if has_path {
                            if !self.save_tab_by_id(win, tab_id) {
                                return;
                            }
                        } else {
                            self.activate_tab_by_id(win, tab_id);
                            self.prompt_save_as(win);
                            return;
                        }
                    }
                    let still_dirty = self
                        .window(win)
                        .is_some_and(|w| w.tabs.iter().any(DocumentTab::is_modified));
                    if !still_dirty {
                        self.close_window_force(win);
                    }
                }
            }
        }
    }

    fn handle_file_and_export_msg(&mut self, msg: Msg) {
        match msg {
            Msg::OpenTargets(targets) => self.handle_open_targets(&targets),
            Msg::PromptOpenFile(win_id) => self.prompt_open_file(win_id),
            Msg::PromptOpenFolder(win_id) => self.prompt_open_folder(win_id),
            Msg::OpenFilePath(win_id, path, new_win) => self.open_file(win_id, path, new_win),
            Msg::OpenFolderPath(win_id, path) => self.open_folder(win_id, path),
            Msg::Save(win_id) | Msg::OverwriteDisk(win_id) => self.save_active(win_id),
            Msg::PromptSaveAs(win_id) => self.prompt_save_as(win_id),
            Msg::SaveAsChosen(win_id, tab_id, path) => {
                if let Some((_, tab)) = self.find_tab_mut(tab_id) {
                    let text = tab.text();
                    let title = tab.title();
                    self.write_tab_to_path(win_id, tab_id, &path, &text, &title);
                }
            }
            Msg::ReloadFromDisk(win_id) => self.reload_active_from_disk(win_id),
            Msg::TriggerAutosave(tab_id) => self.trigger_autosave(tab_id),
            Msg::AutosaveFinished {
                tab_id,
                path,
                outcome,
            } => self.handle_autosave_finished(tab_id, &path, outcome),
            Msg::TriggerBackup(tab_id) => self.trigger_backup(tab_id),
            Msg::PollFingerprints => self.poll_fingerprints(),
            Msg::PromptExportHtml(win_id) => self.prompt_export(win_id, false),
            Msg::PromptExportPdf(win_id) => self.prompt_export(win_id, true),
            Msg::ExportHtmlChosen(tab_id, path) => self.run_export(tab_id, path, false),
            Msg::ExportPdfChosen(tab_id, path) => self.run_export(tab_id, path, true),
            Msg::ExportFinished(res) => match res {
                Ok(name) => self.sender.toast(crate::tr!("exported-file", name = name)),
                Err(err) => {
                    tracing::warn!("export failed: {err}");
                    self.sender.toast(crate::tr!("error-export"));
                }
            },
            Msg::FolderSearchChanged(win_id, query) => {
                if let Some(win) = self.window_mut(win_id)
                    && let Some(folder) = win.folder.as_mut()
                {
                    folder.search = query;
                }
            }
            Msg::ToggleFolderNode(win_id, path) => {
                if let Some(win) = self.window_mut(win_id)
                    && let Some(folder) = win.folder.as_mut()
                    && !folder.collapsed.remove(&path)
                {
                    folder.collapsed.insert(path);
                }
            }
            Msg::RestoreRecovery => self.restore_next_recovery(),
            Msg::DiscardRecovery => self.discard_next_recovery(),
            _ => {}
        }
    }
}

impl App for BlinkApp {
    type Message = Msg;

    fn choices(&self, mut session: Choices) -> Choices {
        session.scheme = self.settings.color_scheme.resolve(session.scheme);
        session
    }

    fn update(&mut self, msg: Msg) {
        if self.handle_editor_msg(msg.clone())
            || self.handle_search_msg(msg.clone())
            || self.handle_prefs_msg(msg.clone())
            || self.handle_window_and_tab_msg(msg.clone())
        {
            return;
        }
        self.handle_file_and_export_msg(msg);
    }

    fn body(&self, cx: &Context) -> Body<Msg> {
        let dark = cx.style().scheme == Scheme::Dark;
        self.last_dark_mode.set(dark);
        let mut body = views::build_window_body(&self.main_window, &self.settings, cx, true);
        let mut overlays: Vec<View<Msg>> = Vec::new();
        if self.prefs_open {
            overlays.push(views::build_preferences_dialog(
                &self.settings,
                &self.prefs_text_font_search,
                &self.prefs_mono_font_search,
            ));
        }
        if let Some(pending) = &self.pending_close {
            overlays.push(views::build_unsaved_alert(pending));
        } else if let Some(record) = self.recovery_queue.first() {
            overlays.push(views::build_recovery_alert(record));
        }
        if !overlays.is_empty() {
            body = body.over(overlays);
        }
        body
    }

    fn windows(&self) -> Vec<ExtraWindow<Msg>> {
        let dark = self.last_dark_mode.get();
        let settings = self.settings.clone();
        self.extra_windows
            .iter()
            .map(|win| {
                let snapshot = views::WindowSnapshot::from_window(win, &settings, dark);
                let title = win.window_title();
                let win_id = win.id;
                ExtraWindow::new(("doc-win", win_id), title, move |cx| {
                    views::build_snapshot_body(&snapshot, cx)
                })
                .independent()
                .size(settings.window_width, settings.window_height)
                .min_size(360, 294)
            })
            .collect()
    }

    fn subscriptions(&self, _cx: &Context) -> Vec<Subscription<Msg>> {
        if !self.persist_settings {
            return Vec::new();
        }
        let has_backed_file = std::iter::once(&self.main_window)
            .chain(self.extra_windows.iter())
            .any(|win| win.active().is_some_and(|tab| tab.path.is_some()));
        if has_backed_file {
            vec![subscription::every(FINGERPRINT_POLL).map(|_| Msg::PollFingerprints)]
        } else {
            Vec::new()
        }
    }
}

/// Discovers orphaned crash backups left by dead or crashed Blink processes.
pub fn discover_orphan_backups(backups_dir: &Path, locks_dir: &Path) -> Vec<BackupRecord> {
    backup::remove_stale_locks(locks_dir);
    let current_pid = std::process::id();
    let Ok(records) = backup::list_records(backups_dir) else {
        return Vec::new();
    };
    records
        .into_iter()
        .filter(|record| {
            let has_lock = backup::lock_present(locks_dir, record.owner_pid);
            let alive = backup::is_pid_alive(record.owner_pid);
            backup::classify(record.owner_pid, current_pid, has_lock, alive) == OrphanClass::Orphan
        })
        .collect()
}
