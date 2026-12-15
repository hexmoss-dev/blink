//! Main Blink application state, event handling, file I/O, autosave, crash
//! recovery, external disk conflict detection, exports, and multi-window model.

mod views;

#[cfg(test)]
pub(crate) use views::preview_render_count;

use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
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
const PREVIEW_DEBOUNCE: Duration = Duration::from_millis(180);
const PREVIEW_DEBOUNCE_LARGE: Duration = Duration::from_millis(260);
const PREVIEW_DEBOUNCE_LINE_THRESHOLD: usize = 40;
const PREVIEW_DEBOUNCE_LARGE_LINE_THRESHOLD: usize = 300;
const PREVIEW_DEBOUNCE_CHAR_THRESHOLD: usize = 2000;

/// Active folder sidebar state owned by a window.
#[derive(Debug, Clone)]
pub struct FolderState {
    pub root: PathBuf,
    pub listing: Rc<folder::Listing>,
    pub search: String,
    filtered: Option<Rc<Vec<folder::Entry>>>,
    pub collapsed: HashSet<PathBuf>,
}

impl FolderState {
    pub fn open(root: PathBuf) -> Self {
        let listing = Rc::new(folder::scan(&root, folder::MAX_FILES));
        Self {
            root,
            listing,
            search: String::new(),
            filtered: None,
            collapsed: HashSet::new(),
        }
    }

    pub fn set_search(&mut self, query: String) {
        let trimmed = query.trim();
        self.filtered =
            (!trimmed.is_empty()).then(|| Rc::new(folder::filter(&self.listing.entries, trimmed)));
        self.search = query;
    }

    pub fn shown_entries(&self) -> &[folder::Entry] {
        self.filtered
            .as_deref()
            .map_or(&self.listing.entries, Vec::as_slice)
    }

    pub fn name(&self) -> String {
        self.root.file_name().map_or_else(
            || self.root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
    }
}

/// Active pointer drag of a document tab across bars or into a detached window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabDrag {
    pub from: (u64, usize),
    pub shown: usize,
    pub at: (u64, usize),
    pub detached: Option<u64>,
    /// Source window state saved if moving its sole tab temporarily closed it,
    /// so canceling the drag (`DragPhase::Refused`) can restore the window.
    closed_source: Option<(u64, ViewMode, i32)>,
}

/// One Blink document window (either the main window or a detached secondary window).
pub struct DocWindow {
    pub id: u64,
    pub tabs: Vec<DocumentTab>,
    pub active_tab: usize,
    pub view_mode: ViewMode,
    pub folder: Option<Rc<FolderState>>,
    pub sidebar_open: bool,
    pub focus_mode: bool,
    pub was_fullscreen: bool,
    pub drop_hover: bool,
    pub content_width: i32,
    pub width: f32,
    tab_subtitles: Rc<[Option<String>]>,
    #[cfg(test)]
    subtitle_computes: usize,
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
            was_fullscreen: false,
            drop_hover: false,
            content_width,
            width,
            tab_subtitles: Rc::from([None]),
            #[cfg(test)]
            subtitle_computes: 0,
        }
    }

    pub fn refresh_subtitles(&mut self) {
        self.tab_subtitles = Rc::from(crate::doc::disambiguated_subtitles(&self.tabs));
        #[cfg(test)]
        {
            self.subtitle_computes += 1;
        }
    }

    pub(super) fn subtitles_snapshot(&self) -> Rc<[Option<String>]> {
        if self.tab_subtitles.len() == self.tabs.len() {
            Rc::clone(&self.tab_subtitles)
        } else {
            Rc::from(crate::doc::disambiguated_subtitles(&self.tabs))
        }
    }

    #[cfg(test)]
    pub fn subtitle_compute_count(&self) -> usize {
        self.subtitle_computes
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
                format!("{prefix}{} — Blink", tab.title_str())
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
    Window { win: u64, names: Vec<String> },
}

/// Follow-up close action resumed once Save As completes for an untitled tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingAfterSave {
    CloseTab { win: u64, tab_id: u64 },
    CloseWindow { win: u64 },
}

impl PendingClose {
    pub const fn win_id(&self) -> u64 {
        match *self {
            Self::Tab { win, .. } | Self::Window { win, .. } => win,
        }
    }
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
    CloseActiveTab(u64),
    CloseOtherTabs(u64, usize),
    MoveTabToNewWindow(u64, usize),
    DragTab(u64, usize, DragPhase),
    TabOver(u64, usize),
    DetachTab,

    // Drag-and-drop file opening
    DropHover(u64, bool),
    DropFiles(u64, Vec<String>),

    // File & folder dialogs / operations
    PromptOpenFile(u64),
    PromptOpenFolder(u64),
    OpenFilePath(u64, PathBuf, bool),
    OpenFolderPath(u64, PathBuf),
    Save(u64),
    PromptSaveAs(u64),
    SaveAsChosen(u64, u64, PathBuf),
    SaveAsCanceled(u64),
    ReloadFromDisk(u64),
    OverwriteDisk(u64),
    TriggerAutosave(u64),
    AutosaveFinished {
        tab_id: u64,
        path: PathBuf,
        saved_version: u64,
        generation: u64,
        outcome: AutosaveResult,
    },
    TriggerBackup(u64),
    PollFingerprints,

    // Exports
    PromptExportHtml(u64),
    PromptExportPdf(u64),
    ExportHtmlChosen(u64, u64, PathBuf),
    ExportPdfChosen(u64, u64, PathBuf),
    ExportFinished(u64, Result<String, String>),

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
    CopyCode(u64, u64, usize),
    CopyPath(u64, PathBuf),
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
    DeferRecovery,
}

#[derive(Clone, Copy, Debug)]
pub enum AutosaveResult {
    Saved(Option<FileFingerprint>),
    Conflict,
    Deleted,
    Failed,
}

enum Dispatch {
    Handled(bool),
    Unhandled(Msg),
}

/// Top-level Blink application state.
pub struct BlinkApp {
    sender: Sender<Msg>,
    pub settings: Rc<Settings>,
    pub main_window: DocWindow,
    pub main_window_open: bool,
    pub extra_windows: Vec<DocWindow>,
    active_window: u64,
    next_window_id: u64,
    next_tab_id: u64,
    pub prefs_open: bool,
    prefs_window: Option<u64>,
    prefs_text_font_search: String,
    prefs_mono_font_search: String,
    pub pending_close: Option<PendingClose>,
    pending_after_save: Option<(u64, PendingAfterSave)>,
    pub tab_drag: Option<TabDrag>,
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
            settings: Rc::new(settings),
            main_window,
            main_window_open: true,
            extra_windows: Vec::new(),
            active_window: MAIN_WINDOW,
            next_window_id: 1,
            next_tab_id: 2,
            prefs_open: false,
            prefs_window: None,
            prefs_text_font_search: String::new(),
            prefs_mono_font_search: String::new(),
            pending_close: None,
            pending_after_save: None,
            tab_drag: None,
            recovery_queue,
            autosave_timers: HashMap::new(),
            backup_timers: HashMap::new(),
            preview_timers: HashMap::new(),
            last_dark_mode: Cell::new(false),
            persist_settings,
            backups_dir,
        }
    }

    fn settings_mut(&mut self) -> &mut Settings {
        Rc::make_mut(&mut self.settings)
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

    fn open_window_count(&self) -> usize {
        usize::from(self.main_window_open) + self.extra_windows.len()
    }

    fn target_window(&self) -> Option<u64> {
        if self.window(self.active_window).is_some() {
            return Some(self.active_window);
        }
        if self.main_window_open {
            return Some(MAIN_WINDOW);
        }
        self.extra_windows.first().map(|w| w.id)
    }

    fn window(&self, id: u64) -> Option<&DocWindow> {
        if id == MAIN_WINDOW {
            self.main_window_open.then_some(&self.main_window)
        } else {
            self.extra_windows.iter().find(|w| w.id == id)
        }
    }

    fn window_mut(&mut self, id: u64) -> Option<&mut DocWindow> {
        if id == MAIN_WINDOW {
            self.main_window_open.then_some(&mut self.main_window)
        } else {
            self.extra_windows.iter_mut().find(|w| w.id == id)
        }
    }

    fn find_tab_mut(&mut self, tab_id: u64) -> Option<(u64, &mut DocumentTab)> {
        if self.main_window_open
            && let Some(tab) = self.main_window.tabs.iter_mut().find(|t| t.id == tab_id)
        {
            return Some((MAIN_WINDOW, tab));
        }
        for win in &mut self.extra_windows {
            if let Some(tab) = win.tabs.iter_mut().find(|t| t.id == tab_id) {
                return Some((win.id, tab));
            }
        }
        None
    }

    fn find_open_path_excluding(
        &self,
        path: &Path,
        exclude_tab_id: Option<u64>,
    ) -> Option<(u64, usize)> {
        let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let matches = |tab: &DocumentTab| {
            exclude_tab_id != Some(tab.id)
                && tab.path.as_deref().is_some_and(|p| {
                    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()) == target
                })
        };
        if self.main_window_open
            && let Some(idx) = self.main_window.tabs.iter().position(matches)
        {
            return Some((MAIN_WINDOW, idx));
        }
        for win in &self.extra_windows {
            if let Some(idx) = win.tabs.iter().position(matches) {
                return Some((win.id, idx));
            }
        }
        None
    }

    fn find_open_path(&self, path: &Path) -> Option<(u64, usize)> {
        self.find_open_path_excluding(path, None)
    }

    fn save_settings(&self) {
        if self.persist_settings
            && let Err(err) = self.settings.save()
        {
            tracing::warn!("failed to save blink settings: {err}");
        }
    }

    fn toast_win(&self, win_id: u64, text: String) {
        let target = if self.window(win_id).is_some() {
            win_id
        } else {
            self.target_window().unwrap_or(MAIN_WINDOW)
        };
        if target == MAIN_WINDOW {
            self.sender.toast(text);
        } else {
            self.sender.toast_on(("doc-win", target), text);
        }
    }

    fn activate_win(&self, win_id: u64) {
        if win_id == MAIN_WINDOW {
            self.sender.activate("");
        } else {
            self.sender.activate_window(("doc-win", win_id), "");
        }
    }

    fn handle_open_targets(&mut self, targets: &[OpenTarget]) {
        let Some(target_win) = self.target_window() else {
            return;
        };
        for target in targets {
            let path = match target {
                OpenTarget::Path(path) => Some(path.clone()),
                OpenTarget::Uri(uri) => meridian_desktop::exec::path_of_uri(uri),
            };
            let Some(path) = path else { continue };
            if path.is_dir() {
                self.open_folder(target_win, path);
            } else {
                self.open_file(target_win, path, false);
            }
        }
    }

    fn handle_drop_files(&mut self, win_id: u64, uris: &[String]) {
        if let Some(win) = self.window_mut(win_id) {
            win.drop_hover = false;
        }
        for uri in uris {
            let Some(path) = meridian_desktop::exec::path_of_uri(uri) else {
                continue;
            };
            if path.is_dir() {
                self.open_folder(win_id, path);
            } else {
                self.open_file(win_id, path, false);
            }
        }
    }

    fn open_folder(&mut self, win_id: u64, root: PathBuf) {
        if !root.is_dir() {
            let name = root.display().to_string();
            self.toast_win(win_id, crate::tr!("folder-missing", name = name));
            return;
        }
        self.settings_mut().record_recent_folder(&root);
        self.save_settings();
        let state = Rc::new(FolderState::open(root));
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
            self.active_window = found_win;
            if found_win != win_id {
                self.activate_win(found_win);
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
        self.settings_mut().record_recent_file(&path);
        self.save_settings();
        let tab_id = self.alloc_tab_id();
        let tab = DocumentTab::from_file(tab_id, path, &text, fp);
        let open_separately = force_new_window || !self.settings.open_in_tabs;

        if open_separately {
            self.place_tab_separately(win_id, tab);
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
            win.refresh_subtitles();
        }
    }

    fn place_tab_separately(&mut self, win_id: u64, tab: DocumentTab) {
        let replace_existing = self
            .window(win_id)
            .is_some_and(|w| w.tabs.len() == 1 && w.tabs[0].is_empty_untitled());
        if replace_existing && let Some(win) = self.window_mut(win_id) {
            win.tabs[0] = tab;
            win.active_tab = 0;
            win.refresh_subtitles();
            return;
        }
        let new_win_id = self.alloc_window_id();
        let new_win = DocWindow::new(
            new_win_id,
            tab,
            self.settings.content_width,
            self.settings.window_width as f32,
        );
        self.extra_windows.push(new_win);
        self.active_window = new_win_id;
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
            self.active_window = new_win_id;
            return;
        }
        if let Some(win) = self.window_mut(win_id) {
            win.tabs.push(tab);
            win.active_tab = win.tabs.len() - 1;
            win.refresh_subtitles();
        }
    }

    fn close_active_tab(&mut self, win_id: u64) {
        let active = self
            .window(win_id)
            .filter(|w| w.tabs.len() > 1)
            .map(|w| w.active_tab);
        match active {
            Some(idx) => self.close_tab_or_confirm(win_id, idx),
            None => self.request_close_window(win_id),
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
        let mut emptied = false;

        if let Some(win) = self.window_mut(win_id)
            && let Some(pos) = win.tabs.iter().position(|t| t.id == tab_id)
        {
            let removed = win.tabs.remove(pos);
            removed_backup_id = Some(removed.backup_id);
            if win.tabs.is_empty() {
                win.active_tab = 0;
                emptied = win.folder.is_none();
            } else if win.active_tab > pos || win.active_tab >= win.tabs.len() {
                win.active_tab = win.active_tab.saturating_sub(1);
            }
            win.refresh_subtitles();
        }

        if let Some(bid) = removed_backup_id {
            backup::delete_backup(&self.backups_dir, &bid);
        }

        if emptied {
            if self.open_window_count() > 1 {
                self.close_window_force(win_id);
            } else {
                let fresh_id = self.alloc_tab_id();
                if let Some(win) = self.window_mut(win_id) {
                    win.tabs.push(DocumentTab::new_untitled(fresh_id));
                    win.active_tab = 0;
                    win.refresh_subtitles();
                }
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
        let moved = self.window_mut(win_id).and_then(|win| {
            if win.tabs.len() <= 1 || idx >= win.tabs.len() {
                return None;
            }
            let tab = win.tabs.remove(idx);
            if win.active_tab > idx || win.active_tab >= win.tabs.len() {
                win.active_tab = win.active_tab.saturating_sub(1);
            }
            win.refresh_subtitles();
            Some((tab, win.view_mode, win.content_width))
        });
        if let Some((tab, view_mode, content_width)) = moved {
            let new_id = self.alloc_window_id();
            let mut new_win = DocWindow::new(
                new_id,
                tab,
                content_width,
                self.settings.window_width as f32,
            );
            new_win.view_mode = view_mode;
            self.extra_windows.push(new_win);
            self.active_window = new_id;
        }
    }

    fn on_drag_tab(&mut self, win_id: u64, index: usize, phase: DragPhase) -> bool {
        match phase {
            DragPhase::Began => {
                let Some(win) = self.window(win_id).filter(|w| index < w.tabs.len()) else {
                    return false;
                };
                self.tab_drag = Some(TabDrag {
                    from: (win_id, index),
                    shown: win.active_tab,
                    at: (win_id, index),
                    detached: None,
                    closed_source: None,
                });
                true
            }
            DragPhase::Moved => false,
            DragPhase::Ended => self.tab_drag.take().is_some(),
            DragPhase::Refused => {
                let Some(drag) = self.tab_drag.take() else {
                    return false;
                };
                if let Some((src_id, view_mode, content_width)) = drag.closed_source
                    && self.window(src_id).is_none()
                {
                    self.restore_closed_drag_window(src_id, view_mode, content_width);
                }
                if drag.at != drag.from {
                    self.move_tab_to(drag.at, drag.from);
                }
                if let Some(win) = self.window_mut(drag.from.0)
                    && !win.tabs.is_empty()
                {
                    win.active_tab = drag.shown.min(win.tabs.len() - 1);
                }
                true
            }
        }
    }

    fn restore_closed_drag_window(&mut self, win_id: u64, view_mode: ViewMode, content_width: i32) {
        if win_id == MAIN_WINDOW {
            self.main_window.tabs.clear();
            self.main_window.view_mode = view_mode;
            self.main_window.content_width = content_width;
            self.main_window_open = true;
        } else {
            let mut restored = DocWindow::new(
                win_id,
                DocumentTab::new_untitled(0),
                content_width,
                self.settings.window_width as f32,
            );
            restored.tabs.clear();
            restored.view_mode = view_mode;
            self.extra_windows.push(restored);
        }
    }

    fn on_tab_over(&mut self, win_id: u64, before: usize) -> bool {
        let Some(mut drag) = self.tab_drag else {
            return false;
        };
        let to = if win_id == drag.at.0 && before > drag.at.1 {
            before - 1
        } else {
            before
        };
        if (win_id, to) != drag.at && self.move_tab_to(drag.at, (win_id, to)) {
            let closed_source = self.tab_drag.and_then(|current| current.closed_source);
            drag.at = (win_id, to);
            drag.detached = drag.detached.filter(|&id| self.window(id).is_some());
            drag.closed_source = closed_source;
            self.tab_drag = Some(drag);
            true
        } else {
            false
        }
    }

    fn on_detach_tab(&mut self) -> bool {
        let Some(drag) = self.tab_drag.filter(|d| d.detached.is_none()) else {
            return false;
        };
        let (win_id, index) = drag.at;
        let moved = self.window_mut(win_id).and_then(|win| {
            if win.tabs.len() < 2 || index >= win.tabs.len() {
                return None;
            }
            let tab = win.tabs.remove(index);
            if win.active_tab > index || win.active_tab >= win.tabs.len() {
                win.active_tab = win.active_tab.saturating_sub(1);
            }
            win.refresh_subtitles();
            Some((tab, win.view_mode, win.content_width))
        });
        let Some((tab, view_mode, content_width)) = moved else {
            return false;
        };
        let new_id = self.alloc_window_id();
        let mut new_win = DocWindow::new(
            new_id,
            tab,
            content_width,
            self.settings.window_width as f32,
        );
        new_win.view_mode = view_mode;
        self.extra_windows.push(new_win);
        self.active_window = new_id;
        self.tab_drag = Some(TabDrag {
            at: (new_id, 0),
            detached: Some(new_id),
            ..drag
        });
        self.sender.carry_window(("doc-win", new_id));
        true
    }

    fn move_tab_to(&mut self, from: (u64, usize), to: (u64, usize)) -> bool {
        let (from_win, from_at) = from;
        let (to_win, to_at) = to;
        if self.window(to_win).is_none() {
            return false;
        }
        if from_win == to_win {
            return self.reorder_tab_within(from_win, from_at, to_at);
        }
        let Some(src) = self.window_mut(from_win).filter(|w| from_at < w.tabs.len()) else {
            return false;
        };
        let tab = src.tabs.remove(from_at);
        let tab_id = tab.id;
        let emptied = src.tabs.is_empty() && src.folder.is_none();
        let src_snapshot = emptied.then_some((from_win, src.view_mode, src.content_width));
        if src.active_tab > from_at || src.active_tab >= src.tabs.len() {
            src.active_tab = src.active_tab.saturating_sub(1);
        }
        src.refresh_subtitles();
        if emptied {
            if let Some(drag) = self.tab_drag.as_mut()
                && drag.from.0 == from_win
                && drag.detached != Some(from_win)
            {
                drag.closed_source = src_snapshot;
            }
            self.remove_empty_window(from_win, to_win);
        }
        let Some(dst) = self.window_mut(to_win) else {
            return false;
        };
        let idx = to_at.min(dst.tabs.len());
        dst.tabs.insert(idx, tab);
        dst.active_tab = idx;
        dst.refresh_subtitles();
        if let Some(PendingClose::Tab {
            win,
            tab_id: pending_id,
            ..
        }) = self.pending_close.as_mut()
            && *pending_id == tab_id
        {
            *win = to_win;
        }
        true
    }

    fn reorder_tab_within(&mut self, win_id: u64, from_at: usize, to_at: usize) -> bool {
        let Some(win) = self.window_mut(win_id).filter(|w| from_at < w.tabs.len()) else {
            return false;
        };
        let to_at = to_at.min(win.tabs.len() - 1);
        if from_at == to_at {
            return false;
        }
        let tab = win.tabs.remove(from_at);
        win.tabs.insert(to_at, tab);
        if win.active_tab == from_at {
            win.active_tab = to_at;
        } else if from_at < win.active_tab && win.active_tab <= to_at {
            win.active_tab -= 1;
        } else if to_at <= win.active_tab && win.active_tab < from_at {
            win.active_tab += 1;
        }
        win.refresh_subtitles();
        true
    }

    fn remove_empty_window(&mut self, win_id: u64, fallback_active: u64) {
        if win_id == MAIN_WINDOW {
            self.main_window.tabs.clear();
            self.main_window.folder = None;
            self.main_window.sidebar_open = false;
            self.main_window.drop_hover = false;
            self.main_window_open = false;
        } else {
            self.extra_windows.retain(|w| w.id != win_id);
        }
        if self.active_window == win_id {
            self.active_window = fallback_active;
        }
        if self.prefs_window == Some(win_id) {
            self.prefs_window = Some(fallback_active);
        }
    }

    fn request_close_window(&mut self, win_id: u64) {
        let dirty_names: Vec<String> = self
            .window(win_id)
            .map(|win| {
                win.tabs
                    .iter()
                    .filter(|t| t.is_modified())
                    .map(DocumentTab::title)
                    .collect()
            })
            .unwrap_or_default();
        if !dirty_names.is_empty() {
            self.pending_close = Some(PendingClose::Window {
                win: win_id,
                names: dirty_names,
            });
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
        if self
            .tab_drag
            .is_some_and(|d| d.from.0 == win_id || d.at.0 == win_id || d.detached == Some(win_id))
        {
            self.tab_drag = None;
        }
        if self
            .pending_close
            .as_ref()
            .is_some_and(|p| p.win_id() == win_id)
        {
            self.pending_close = None;
        }
        if win_id == MAIN_WINDOW {
            self.main_window.tabs.clear();
            self.main_window.folder = None;
            self.main_window.sidebar_open = false;
            self.main_window.drop_hover = false;
            self.main_window_open = false;
            self.main_window.refresh_subtitles();
            if self.extra_windows.is_empty() {
                self.sender.close();
            }
        } else {
            self.extra_windows.retain(|w| w.id != win_id);
        }
        if self.active_window == win_id
            && let Some(next) = self.target_window()
        {
            self.active_window = next;
        }
        if self.prefs_window == Some(win_id) {
            self.prefs_window = self.target_window();
        }
    }

    fn check_disk_conflict(&mut self, tab_id: u64, path: &Path) -> Option<DiskConflict> {
        let (_, tab) = self.find_tab_mut(tab_id)?;
        if let Some(conflict) = tab.disk_conflict {
            return Some(conflict);
        }
        let expected = tab.fingerprint?;
        match FileFingerprint::read_from_path(path) {
            Ok(current) if current.conflicts_with(&expected) => {
                tab.disk_conflict = Some(DiskConflict::ModifiedExternally);
                Some(DiskConflict::ModifiedExternally)
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                tab.disk_conflict = Some(DiskConflict::DeletedOnDisk);
                Some(DiskConflict::DeletedOnDisk)
            }
            _ => None,
        }
    }

    fn save_active(&mut self, win_id: u64, force_overwrite: bool) {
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
        if !force_overwrite && self.check_disk_conflict(tab_id, &path).is_some() {
            return;
        }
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
                let mut tab_win = None;
                if let Some((owner_win, tab)) = self.find_tab_mut(tab_id) {
                    backup::delete_backup(&backups_dir, &tab.backup_id);
                    backup::delete_backup(&backups_dir, &new_backup_id);
                    tab.backup_id = new_backup_id;
                    tab.last_backup_hash = None;
                    tab.save_generation = tab.save_generation.wrapping_add(1);
                    tab.autosave_in_flight = None;
                    tab.set_path(Some(path.to_path_buf()));
                    tab.fingerprint = fp;
                    tab.disk_conflict = None;
                    tab.mark_saved();
                    tab_win = Some(owner_win);
                }
                if let Some(owner_win) = tab_win
                    && let Some(win) = self.window_mut(owner_win)
                {
                    win.refresh_subtitles();
                }
                self.autosave_timers.remove(&tab_id);
                self.backup_timers.remove(&tab_id);
                self.settings_mut().record_recent_file(path);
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
            match files::save(saving).await {
                Ok(Some(path)) => sender.send(Msg::SaveAsChosen(win_id, tab_id, path)),
                Ok(None) | Err(_) => sender.send(Msg::SaveAsCanceled(tab_id)),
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
                    Msg::ExportPdfChosen(win_id, tab_id, path)
                } else {
                    Msg::ExportHtmlChosen(win_id, tab_id, path)
                };
                sender.send(msg);
            }
        })
        .detach();
    }

    fn run_export(&self, win_id: u64, tab_id: u64, dest: PathBuf, is_pdf: bool) {
        let main_tabs = self
            .main_window_open
            .then_some(self.main_window.tabs.as_slice())
            .into_iter()
            .flatten();
        let found = main_tabs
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
                Msg::ExportFinished(win_id, write_res.map(|()| out_name))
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
            if !tab.is_modified() || tab.disk_conflict.is_some() || tab.autosave_in_flight.is_some()
            {
                return None;
            }
            let path = tab.path.clone()?;
            let fp = tab.fingerprint?;
            let saved_version = tab.handle.version();
            tab.save_generation = tab.save_generation.wrapping_add(1);
            let generation = tab.save_generation;
            tab.autosave_in_flight = Some(generation);
            Some((path, tab.text(), fp, saved_version, generation))
        });
        let Some((path, text, fp, saved_version, generation)) = payload else {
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
                    saved_version,
                    generation,
                    outcome,
                }
            })
            .detach();
    }

    fn handle_autosave_finished(
        &mut self,
        tab_id: u64,
        path: &Path,
        saved_version: u64,
        generation: u64,
        outcome: AutosaveResult,
    ) {
        let Some((win_id, tab)) = self.find_tab_mut(tab_id) else {
            return;
        };
        if tab.path.as_deref() != Some(path) || generation < tab.save_generation {
            return;
        }
        if tab
            .autosave_in_flight
            .is_some_and(|expected| expected != generation)
        {
            return;
        }
        tab.autosave_in_flight = None;
        let title = tab.title();
        let mut reschedule = false;
        match outcome {
            AutosaveResult::Saved(fp) => {
                tab.fingerprint = fp;
                tab.disk_conflict = None;
                // Only clear modified state and backup if no edits landed while writing.
                if tab.handle.version() == saved_version {
                    tab.mark_saved();
                    let bid = tab.backup_id.clone();
                    tab.last_backup_hash = None;
                    backup::delete_backup(&self.backups_dir, &bid);
                } else {
                    reschedule = true;
                }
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
        if reschedule {
            self.schedule_background_persistence(tab_id);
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

    fn poll_tab_fingerprint(tab: &mut DocumentTab) -> bool {
        let (Some(path), Some(expected)) = (tab.path.as_deref(), tab.fingerprint) else {
            return false;
        };
        if tab.disk_conflict.is_some() {
            return false;
        }
        match FileFingerprint::read_from_path(path) {
            Ok(current) if current.conflicts_with(&expected) => {
                tab.disk_conflict = Some(DiskConflict::ModifiedExternally);
                true
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                tab.disk_conflict = Some(DiskConflict::DeletedOnDisk);
                true
            }
            _ => false,
        }
    }

    fn poll_fingerprints(&mut self) -> bool {
        let mut changed = false;
        let main = self.main_window_open.then_some(&mut self.main_window);
        for win in main.into_iter().chain(self.extra_windows.iter_mut()) {
            for tab in &mut win.tabs {
                changed |= Self::poll_tab_fingerprint(tab);
            }
        }
        changed
    }

    fn reload_active_from_disk(&mut self, win_id: u64) {
        let backups_dir = self.backups_dir.clone();
        let Some(win) = self.window_mut(win_id) else {
            return;
        };
        let Some(tab) = win.active_mut() else { return };
        let Some(path) = tab.path.clone() else { return };
        let tab_id = tab.id;
        let title = tab.title();
        match fs::read_to_string(&path) {
            Ok(text) => {
                tab.load_text(&text);
                tab.save_generation = tab.save_generation.wrapping_add(1);
                tab.autosave_in_flight = None;
                tab.fingerprint = FileFingerprint::read_from_path(&path).ok();
                tab.disk_conflict = None;
                tab.preview_deferred = false;
                let _ = tab.sync_stats();
                tab.refresh_search();
                backup::delete_backup(&backups_dir, &tab.backup_id);
                tab.last_backup_hash = None;
                self.autosave_timers.remove(&tab_id);
                self.backup_timers.remove(&tab_id);
                self.preview_timers.remove(&tab_id);
            }
            Err(err) => {
                tracing::warn!("failed to reload {}: {err}", path.display());
                self.toast_win(win_id, crate::tr!("error-open-file", name = title));
            }
        }
    }

    fn refresh_active_search(&mut self, win_id: u64, force_preview: bool) {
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
                if shows_preview && (force_preview || !tab.preview_deferred) {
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
        let info = self.window(win_id).and_then(|w| {
            let tab = w.active()?;
            Some((tab.id, tab.base_dir().map(Path::to_path_buf)))
        });
        let Some((tab_id, base_dir)) = info else {
            return;
        };
        match markdown::link_target(href, base_dir.as_deref()) {
            Some(markdown::LinkTarget::Web(url)) => self.sender.open(url),
            Some(markdown::LinkTarget::Heading(id)) => {
                self.sender.reveal(("anchor", tab_id, id));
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
        match backup::read_content(&self.backups_dir, &record.backup_id) {
            Ok(content) => {
                let tab_id = self.alloc_tab_id();
                let tab = DocumentTab::from_recovery(tab_id, &record, &content);
                if let Some(win_id) = self.target_window()
                    && let Some(win) = self.window_mut(win_id)
                {
                    if win.tabs.len() == 1 && win.tabs[0].is_empty_untitled() {
                        win.tabs[0] = tab;
                        win.active_tab = 0;
                    } else {
                        win.tabs.push(tab);
                        win.active_tab = win.tabs.len() - 1;
                    }
                    win.refresh_subtitles();
                }
                self.schedule_background_persistence(tab_id);
            }
            Err(err) => {
                tracing::warn!("failed to read backup {}: {err}", record.backup_id);
                if let Some(win_id) = self.target_window() {
                    self.toast_win(
                        win_id,
                        crate::tr!("error-open-file", name = record.display_name),
                    );
                }
            }
        }
    }

    fn discard_next_recovery(&mut self) {
        if self.recovery_queue.is_empty() {
            return;
        }
        let record = self.recovery_queue.remove(0);
        backup::delete_backup(&self.backups_dir, &record.backup_id);
    }

    fn defer_next_recovery(&mut self) {
        if !self.recovery_queue.is_empty() {
            self.recovery_queue.remove(0);
        }
    }

    fn handle_buffer_changed(&mut self, win_id: u64, tab_id: u64) {
        let debounce_enabled = self.persist_settings;
        let shows_preview = self
            .window(win_id)
            .is_some_and(|w| w.view_mode.shows_preview());
        let mut debounce_delay: Option<Duration> = None;
        if let Some((_, tab)) = self.find_tab_mut(tab_id) {
            let _ = tab.sync_stats();
            let lines = tab.handle.line_count();
            let large_doc = lines >= PREVIEW_DEBOUNCE_LINE_THRESHOLD
                || tab.word_and_char_counts().1 >= PREVIEW_DEBOUNCE_CHAR_THRESHOLD;
            if debounce_enabled && shows_preview && large_doc && tab.cached_preview().is_some() {
                tab.preview_deferred = true;
                debounce_delay = Some(if lines >= PREVIEW_DEBOUNCE_LARGE_LINE_THRESHOLD {
                    PREVIEW_DEBOUNCE_LARGE
                } else {
                    PREVIEW_DEBOUNCE
                });
            } else {
                tab.preview_deferred = false;
            }
        }
        if let Some(delay) = debounce_delay {
            let timer = self.sender.after(delay, Msg::FlushPreview(tab_id));
            self.preview_timers.insert(tab_id, timer);
        } else {
            self.preview_timers.remove(&tab_id);
        }
        self.refresh_active_search(win_id, debounce_delay.is_none());
        self.schedule_background_persistence(tab_id);
    }

    fn handle_flush_preview(&mut self, tab_id: u64) -> bool {
        self.preview_timers.remove(&tab_id);
        let mut refreshed = None;
        if let Some((win_id, tab)) = self.find_tab_mut(tab_id) {
            if !tab.preview_deferred {
                return false;
            }
            tab.preview_deferred = false;
            if tab.search.open && !tab.search.query.is_empty() {
                refreshed = Some(win_id);
            }
        }
        if let Some(win_id) = refreshed {
            self.refresh_active_search(win_id, true);
        }
        true
    }

    fn copy_code_block(&mut self, win_id: u64, tab_id: u64, rich_id: usize) {
        let code = self.find_tab_mut(tab_id).and_then(|(_, tab)| {
            let doc = tab.cached_preview()?;
            doc.code_block_text(rich_id).map(str::to_owned)
        });
        if let Some(code) = code {
            self.sender.copy_text(code);
            self.toast_win(win_id, crate::tr!("code-copied"));
        }
    }

    fn handle_editor_msg(&mut self, msg: Msg) -> Dispatch {
        match msg {
            Msg::BufferChanged(win_id, tab_id) => self.handle_buffer_changed(win_id, tab_id),
            Msg::FlushPreview(tab_id) => {
                return Dispatch::Handled(self.handle_flush_preview(tab_id));
            }
            Msg::CursorMoved(tab_id) => {
                let changed = self
                    .find_tab_mut(tab_id)
                    .is_some_and(|(_, tab)| tab.sync_stats());
                return Dispatch::Handled(changed);
            }
            Msg::FormatBold(win_id) => self.apply_format(win_id, "**", "**"),
            Msg::FormatItalic(win_id) => self.apply_format(win_id, "*", "*"),
            Msg::FormatLink(win_id) => self.apply_format(win_id, "[", "](https://)"),
            Msg::ToggleTask(win_id, tab_id, offset) => {
                if let Some((_, tab)) = self.find_tab_mut(tab_id)
                    && tab.toggle_task(offset)
                {
                    self.refresh_active_search(win_id, true);
                    self.schedule_background_persistence(tab_id);
                }
            }
            Msg::ToggleDetails(win_id, tab_id, details_id, next_open) => {
                if let Some((_, tab)) = self.find_tab_mut(tab_id) {
                    tab.set_details_open(details_id, next_open);
                }
                self.refresh_active_search(win_id, true);
            }
            Msg::PreviewLink(win_id, href) => self.handle_preview_link(win_id, &href),
            Msg::CopyCode(win_id, tab_id, rich_id) => {
                self.copy_code_block(win_id, tab_id, rich_id);
                return Dispatch::Handled(false);
            }
            Msg::CopyPath(win_id, path) => {
                self.sender.copy_text(path.display().to_string());
                self.toast_win(win_id, crate::tr!("path-copied"));
                return Dispatch::Handled(false);
            }
            Msg::ShowInFiles(path) => {
                if let Some(parent) = path.parent() {
                    self.sender.open_file(parent);
                }
                return Dispatch::Handled(false);
            }
            other => return Dispatch::Unhandled(other),
        }
        Dispatch::Handled(true)
    }

    fn handle_search_msg(&mut self, msg: Msg) -> Dispatch {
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
                self.refresh_active_search(win_id, true);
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
                self.refresh_active_search(win_id, true);
            }
            Msg::FindNext(win_id) => self.step_search(win_id, true),
            Msg::FindPrev(win_id) => self.step_search(win_id, false),
            Msg::ReplaceOne(win_id) => self.replace_one_in_active(win_id),
            Msg::ReplaceAll(win_id) => self.replace_all_in_active(win_id),
            other => return Dispatch::Unhandled(other),
        }
        Dispatch::Handled(true)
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
        self.refresh_active_search(win_id, true);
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
            self.refresh_active_search(win_id, true);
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
            self.refresh_active_search(win_id, true);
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
            self.refresh_active_search(win_id, true);
            self.schedule_background_persistence(tab_id);
        }
    }

    fn step_search(&mut self, win_id: u64, forward: bool) {
        let reveal_target = self.window_mut(win_id).and_then(|win| {
            let mode = win.view_mode;
            let tab = win.active_mut()?;
            let rich_id = tab.step_match(forward, mode)?;
            Some((tab.id, rich_id))
        });
        if let Some((tab_id, rich_id)) = reveal_target {
            self.sender.reveal(("preview-rich", tab_id, rich_id));
        }
    }

    fn handle_prefs_msg(&mut self, msg: Msg) -> Dispatch {
        match msg {
            Msg::OpenPreferences => {
                self.prefs_open = true;
                self.prefs_window = self.target_window();
            }
            Msg::ClosePreferences => {
                self.prefs_open = false;
                self.prefs_window = None;
                self.prefs_text_font_search.clear();
                self.prefs_mono_font_search.clear();
            }
            Msg::SetColorScheme(idx) => {
                self.settings_mut().color_scheme = ColorScheme::from_index(idx);
                self.save_settings();
            }
            Msg::SetPrefContentWidth(idx) => {
                if let Some(&width) = config::CONTENT_WIDTHS.get(idx) {
                    self.settings_mut().content_width = width;
                    if self.main_window_open {
                        self.main_window.content_width = width;
                    }
                    for win in &mut self.extra_windows {
                        win.content_width = width;
                    }
                    self.save_settings();
                }
            }
            Msg::TextFontSearch(q) => self.prefs_text_font_search = q,
            Msg::TextFontSelect(family) => {
                self.settings_mut().text_font = family.unwrap_or_default();
                self.prefs_text_font_search.clear();
                self.save_settings();
            }
            Msg::MonoFontSearch(q) => self.prefs_mono_font_search = q,
            Msg::MonoFontSelect(family) => {
                self.settings_mut().monospace_font = family.unwrap_or_default();
                self.prefs_mono_font_search.clear();
                self.save_settings();
            }
            Msg::ToggleOpenInTabs => {
                let s = self.settings_mut();
                s.open_in_tabs = !s.open_in_tabs;
                self.save_settings();
            }
            Msg::ToggleWrapText => {
                let s = self.settings_mut();
                s.wrap_text = !s.wrap_text;
                self.save_settings();
            }
            Msg::ToggleLineNumbers => {
                let s = self.settings_mut();
                s.show_line_numbers = !s.show_line_numbers;
                self.save_settings();
            }
            Msg::ToggleHighlightCurrentLine => {
                let s = self.settings_mut();
                s.highlight_current_line = !s.highlight_current_line;
                self.save_settings();
            }
            Msg::ToggleShadeAlternateLines => {
                let s = self.settings_mut();
                s.shade_alternate_lines = !s.shade_alternate_lines;
                self.save_settings();
            }
            Msg::SetTabWidth(val) => {
                self.settings_mut().tab_width = (val.round() as usize).clamp(1, 16);
                self.save_settings();
            }
            Msg::ZoomIn => {
                let s = self.settings_mut();
                s.zoom = (s.zoom + 1).clamp(config::MIN_ZOOM, config::MAX_ZOOM);
                self.save_settings();
            }
            Msg::ZoomOut => {
                let s = self.settings_mut();
                s.zoom = (s.zoom - 1).clamp(config::MIN_ZOOM, config::MAX_ZOOM);
                self.save_settings();
            }
            Msg::ZoomReset => {
                self.settings_mut().zoom = 0;
                self.save_settings();
            }
            other => return Dispatch::Unhandled(other),
        }
        Dispatch::Handled(true)
    }

    fn handle_drag_and_drop_msg(&mut self, msg: Msg) -> Dispatch {
        match msg {
            Msg::DragTab(win_id, idx, phase) => {
                Dispatch::Handled(self.on_drag_tab(win_id, idx, phase))
            }
            Msg::TabOver(win_id, before) => Dispatch::Handled(self.on_tab_over(win_id, before)),
            Msg::DetachTab => Dispatch::Handled(self.on_detach_tab()),
            Msg::DropHover(win_id, hovering) => {
                let changed = self.window_mut(win_id).is_some_and(|win| {
                    let diff = win.drop_hover != hovering;
                    win.drop_hover = hovering;
                    diff
                });
                Dispatch::Handled(changed)
            }
            Msg::DropFiles(win_id, uris) => {
                self.handle_drop_files(win_id, &uris);
                Dispatch::Handled(true)
            }
            other => Dispatch::Unhandled(other),
        }
    }

    fn handle_window_and_tab_msg(&mut self, msg: Msg) -> Dispatch {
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
            Msg::WindowChanged(win_id, geom) => {
                return Dispatch::Handled(self.record_window_geometry(win_id, &geom));
            }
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
                    if let Some(tab) = win.active_mut() {
                        Self::poll_tab_fingerprint(tab);
                    }
                }
            }
            Msg::StepTab(win_id, delta) => {
                if let Some(win) = self.window_mut(win_id)
                    && win.tabs.len() > 1
                {
                    let len = win.tabs.len().cast_signed();
                    let next = (win.active_tab.cast_signed() + delta).rem_euclid(len) as usize;
                    win.active_tab = next;
                    if let Some(tab) = win.active_mut() {
                        Self::poll_tab_fingerprint(tab);
                    }
                }
            }
            Msg::CloseTab(win_id, idx) => self.close_tab_or_confirm(win_id, idx),
            Msg::CloseActiveTab(win_id) => self.close_active_tab(win_id),
            Msg::CloseOtherTabs(win_id, idx) => self.close_other_tabs(win_id, idx),
            Msg::MoveTabToNewWindow(win_id, idx) => self.move_tab_to_new_window(win_id, idx),
            other => return Dispatch::Unhandled(other),
        }
        Dispatch::Handled(true)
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
        if !target {
            win.was_fullscreen = false;
        }
        if win_id == MAIN_WINDOW {
            self.sender.fullscreen(target);
        } else {
            self.sender.fullscreen_window(("doc-win", win_id), target);
        }
    }

    fn record_window_geometry(&mut self, win_id: u64, geom: &WindowGeometry) -> bool {
        if geom.state.active && self.window(win_id).is_some() {
            self.active_window = win_id;
        }
        let mut needs_redraw = false;
        if let Some(win) = self.window_mut(win_id) {
            if geom.width > 0.0 && (win.width - geom.width).abs() > 0.5 {
                win.width = geom.width;
                needs_redraw = true;
            }
            if geom.state.fullscreen {
                win.was_fullscreen = true;
            } else if win.was_fullscreen {
                win.was_fullscreen = false;
                if win.focus_mode {
                    win.focus_mode = false;
                    needs_redraw = true;
                }
            }
        }
        if win_id != MAIN_WINDOW && self.main_window_open {
            return needs_redraw;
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
            let s = self.settings_mut();
            s.window_maximized = maximized;
            s.window_width = next_w;
            s.window_height = next_h;
            self.save_settings();
        }
        needs_redraw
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
        if self.check_disk_conflict(tab_id, &path).is_some() {
            self.activate_tab_by_id(win_id, tab_id);
            return false;
        }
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

    fn resume_close_window_save(&mut self, win: u64) {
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
                self.pending_after_save = Some((tab_id, PendingAfterSave::CloseWindow { win }));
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
                        self.pending_after_save =
                            Some((tab_id, PendingAfterSave::CloseTab { win, tab_id }));
                        self.activate_tab_by_id(win, tab_id);
                        self.prompt_save_as(win);
                    }
                }
                PendingClose::Window { win, .. } => self.resume_close_window_save(win),
            }
        }
    }

    fn finish_save_as_chosen(&mut self, win_id: u64, tab_id: u64, path: &Path) {
        if self.find_open_path_excluding(path, Some(tab_id)).is_some() {
            if self
                .pending_after_save
                .is_some_and(|(pending_id, _)| pending_id == tab_id)
            {
                self.pending_after_save = None;
            }
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            self.toast_win(win_id, crate::tr!("error-save-already-open", name = name));
            return;
        }
        let info = self
            .find_tab_mut(tab_id)
            .map(|(_, tab)| (tab.text(), tab.title()));
        let Some((text, title)) = info else {
            return;
        };
        self.write_tab_to_path(win_id, tab_id, path, &text, &title);
        let saved = self
            .find_tab_mut(tab_id)
            .is_some_and(|(_, tab)| !tab.is_modified());
        if saved
            && let Some((pending_id, follow_up)) = self.pending_after_save
            && pending_id == tab_id
        {
            self.pending_after_save = None;
            match follow_up {
                PendingAfterSave::CloseTab { win, tab_id } => self.remove_tab_force(win, tab_id),
                PendingAfterSave::CloseWindow { win } => self.resume_close_window_save(win),
            }
        }
    }

    fn handle_file_and_export_msg(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::OpenTargets(targets) => self.handle_open_targets(&targets),
            Msg::PromptOpenFile(win_id) => {
                self.prompt_open_file(win_id);
                return false;
            }
            Msg::PromptOpenFolder(win_id) => {
                self.prompt_open_folder(win_id);
                return false;
            }
            Msg::OpenFilePath(win_id, path, new_win) => self.open_file(win_id, path, new_win),
            Msg::OpenFolderPath(win_id, path) => self.open_folder(win_id, path),
            Msg::Save(win_id) => self.save_active(win_id, false),
            Msg::OverwriteDisk(win_id) => self.save_active(win_id, true),
            Msg::PromptSaveAs(win_id) => {
                self.prompt_save_as(win_id);
                return false;
            }
            Msg::SaveAsChosen(win_id, tab_id, path) => {
                self.finish_save_as_chosen(win_id, tab_id, &path);
            }
            Msg::SaveAsCanceled(tab_id) => {
                if self
                    .pending_after_save
                    .is_some_and(|(pending_id, _)| pending_id == tab_id)
                {
                    self.pending_after_save = None;
                }
                return false;
            }
            Msg::ReloadFromDisk(win_id) => self.reload_active_from_disk(win_id),
            Msg::TriggerAutosave(tab_id) => {
                self.trigger_autosave(tab_id);
                return false;
            }
            Msg::AutosaveFinished {
                tab_id,
                path,
                saved_version,
                generation,
                outcome,
            } => self.handle_autosave_finished(tab_id, &path, saved_version, generation, outcome),
            Msg::TriggerBackup(tab_id) => {
                self.trigger_backup(tab_id);
                return false;
            }
            Msg::PollFingerprints => return self.poll_fingerprints(),
            Msg::PromptExportHtml(win_id) => {
                self.prompt_export(win_id, false);
                return false;
            }
            Msg::PromptExportPdf(win_id) => {
                self.prompt_export(win_id, true);
                return false;
            }
            Msg::ExportHtmlChosen(win_id, tab_id, path) => {
                self.run_export(win_id, tab_id, path, false);
                return false;
            }
            Msg::ExportPdfChosen(win_id, tab_id, path) => {
                self.run_export(win_id, tab_id, path, true);
                return false;
            }
            Msg::ExportFinished(win_id, res) => {
                match res {
                    Ok(name) => self.toast_win(win_id, crate::tr!("exported-file", name = name)),
                    Err(err) => {
                        tracing::warn!("export failed: {err}");
                        self.toast_win(win_id, crate::tr!("error-export"));
                    }
                }
                return false;
            }
            Msg::FolderSearchChanged(win_id, query) => {
                if let Some(win) = self.window_mut(win_id)
                    && let Some(folder) = win.folder.as_mut()
                {
                    Rc::make_mut(folder).set_search(query);
                }
            }
            Msg::ToggleFolderNode(win_id, path) => {
                if let Some(win) = self.window_mut(win_id)
                    && let Some(folder) = win.folder.as_mut()
                {
                    let state = Rc::make_mut(folder);
                    if !state.collapsed.remove(&path) {
                        state.collapsed.insert(path);
                    }
                }
            }
            Msg::RestoreRecovery => self.restore_next_recovery(),
            Msg::DiscardRecovery => self.discard_next_recovery(),
            Msg::DeferRecovery => self.defer_next_recovery(),
            _ => return false,
        }
        true
    }

    fn dispatch_msg(&mut self, msg: Msg) -> bool {
        let msg = match self.handle_editor_msg(msg) {
            Dispatch::Handled(changed) => return changed,
            Dispatch::Unhandled(msg) => msg,
        };
        let msg = match self.handle_search_msg(msg) {
            Dispatch::Handled(changed) => return changed,
            Dispatch::Unhandled(msg) => msg,
        };
        let msg = match self.handle_prefs_msg(msg) {
            Dispatch::Handled(changed) => return changed,
            Dispatch::Unhandled(msg) => msg,
        };
        let msg = match self.handle_drag_and_drop_msg(msg) {
            Dispatch::Handled(changed) => return changed,
            Dispatch::Unhandled(msg) => msg,
        };
        let msg = match self.handle_window_and_tab_msg(msg) {
            Dispatch::Handled(changed) => return changed,
            Dispatch::Unhandled(msg) => msg,
        };
        self.handle_file_and_export_msg(msg)
    }

    fn overlays_for(&self, win_id: u64) -> Vec<views::WindowOverlay> {
        let mut overlays = Vec::new();
        let prefs_target = self.prefs_window.or_else(|| self.target_window());
        if self.prefs_open && prefs_target == Some(win_id) {
            overlays.push(views::WindowOverlay::Preferences {
                text_font_search: self.prefs_text_font_search.clone(),
                mono_font_search: self.prefs_mono_font_search.clone(),
            });
        }
        if let Some(pending) = &self.pending_close {
            if pending.win_id() == win_id {
                overlays.push(views::WindowOverlay::Unsaved(pending.clone()));
            }
        } else if let Some(record) = self.recovery_queue.first()
            && self.target_window() == Some(win_id)
        {
            overlays.push(views::WindowOverlay::Recovery(record.clone()));
        }
        overlays
    }

    fn snapshot_for(&self, win: &DocWindow, dark: bool) -> views::WindowSnapshot {
        let taking_tab = self.tab_drag.is_some_and(|d| d.detached != Some(win.id));
        let dragged_tab = self
            .tab_drag
            .filter(|d| d.at.0 == win.id && d.detached != Some(win.id))
            .map(|d| d.at.1);
        views::WindowSnapshot::from_window(
            win,
            &self.settings,
            dark,
            taking_tab,
            dragged_tab,
            self.overlays_for(win.id),
        )
    }
}

impl App for BlinkApp {
    type Message = Msg;

    fn shows(&self) -> bool {
        self.main_window_open
    }

    fn choices(&self, mut session: Choices) -> Choices {
        session.scheme = self.settings.color_scheme.resolve(session.scheme);
        self.last_dark_mode.set(session.scheme == Scheme::Dark);
        session
    }

    fn update(&mut self, msg: Msg) {
        let _ = self.dispatch_msg(msg);
    }

    fn update_changed(&mut self, msg: Msg) -> bool {
        self.dispatch_msg(msg)
    }

    fn body(&self, cx: &Context) -> Body<Msg> {
        let dark = cx.style().scheme == Scheme::Dark;
        self.last_dark_mode.set(dark);
        let snapshot = self.snapshot_for(&self.main_window, dark);
        views::build_snapshot_body(&snapshot, cx)
    }

    fn windows(&self) -> Vec<ExtraWindow<Msg>> {
        let dark = self.last_dark_mode.get();
        let (width, height) = (self.settings.window_width, self.settings.window_height);
        self.extra_windows
            .iter()
            .map(|win| {
                let snapshot = self.snapshot_for(win, dark);
                let title = snapshot.window_title.clone();
                let win_id = win.id;
                ExtraWindow::new(("doc-win", win_id), title, move |cx| {
                    views::build_snapshot_body(&snapshot, cx)
                })
                .independent()
                .size(width, height)
                .min_size(360, 294)
            })
            .collect()
    }

    fn subscriptions(&self, _cx: &Context) -> Vec<Subscription<Msg>> {
        if !self.persist_settings {
            return Vec::new();
        }
        let main = self.main_window_open.then_some(&self.main_window);
        let has_backed_file = main
            .into_iter()
            .chain(self.extra_windows.iter())
            .any(|win| win.tabs.iter().any(|tab| tab.path.is_some()));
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
