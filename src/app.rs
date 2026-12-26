//! Main Blink application state, event handling, file I/O, autosave, crash
//! recovery, external disk conflict detection, exports, and multi-window model.

mod dispatch;
mod files;
pub mod message;
mod persistence;
#[cfg(test)]
pub(crate) mod views;
#[cfg(not(test))]
mod views;
mod window;

use std::{
    cell::Cell,
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use meridian_toolkit::{
    prelude::*,
    style::{Choices, Scheme},
    subscription,
};

use self::{
    message::{Msg, PendingAfterSave, PendingClose, SettingsSaveError},
    persistence::discover_orphan_backups,
    window::{DocWindow, TabDrag},
};
use crate::{
    backup::{self, BackupRecord},
    config::Settings,
    doc::{DocumentTab, ViewMode},
};

pub const MAIN_WINDOW: u64 = 0;

const AUTOSAVE_DELAY: Duration = Duration::from_millis(1500);
const BACKUP_DELAY: Duration = Duration::from_secs(2);
const FINGERPRINT_POLL: Duration = Duration::from_secs(3);
const SETTINGS_SAVE_DELAY: Duration = Duration::from_millis(500);
/// Upper bound on document files opened into the editor buffer to prevent
/// unbounded memory use or main-loop stalls on huge non-Markdown files.
pub(crate) const MAX_DOCUMENT_BYTES: u64 = 32 * 1024 * 1024;
const PREVIEW_DEBOUNCE: Duration = Duration::from_millis(180);
const PREVIEW_DEBOUNCE_LARGE: Duration = Duration::from_millis(260);
const PREVIEW_DEBOUNCE_LINE_THRESHOLD: usize = 40;
const PREVIEW_DEBOUNCE_LARGE_LINE_THRESHOLD: usize = 300;
const PREVIEW_DEBOUNCE_CHAR_THRESHOLD: usize = 2000;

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
    pending_after_save: Option<(u64, bool, PendingAfterSave)>,
    pub tab_drag: Option<TabDrag>,
    pub recovery_queue: VecDeque<BackupRecord>,
    autosave_timers: HashMap<u64, Timer>,
    backup_timers: HashMap<u64, Timer>,
    preview_timers: HashMap<u64, Timer>,
    settings_save_timer: Option<Timer>,
    pending_io: usize,
    fingerprint_poll_in_flight: bool,
    last_dark_mode: Cell<bool>,
    persist_settings: bool,
    fingerprint_poll_interval: Option<Duration>,
    backups_dir: PathBuf,
}

impl BlinkApp {
    pub fn new(sender: Sender<Msg>) -> Self {
        let settings = Settings::load();
        let backups_dir = backup::backups_dir();
        let recovery_queue =
            VecDeque::from(discover_orphan_backups(&backups_dir, &backup::locks_dir()));
        Self::build(sender, settings, recovery_queue, true, backups_dir)
    }

    #[cfg(test)]
    pub fn new_for_test(sender: Sender<Msg>, backups_dir: PathBuf) -> Self {
        Self::build(
            sender,
            Settings::default(),
            VecDeque::new(),
            false,
            backups_dir,
        )
    }

    fn build(
        sender: Sender<Msg>,
        settings: Settings,
        recovery_queue: VecDeque<BackupRecord>,
        persist_settings: bool,
        backups_dir: PathBuf,
    ) -> Self {
        let first_tab = DocumentTab::new_untitled(1);
        let initial_width = settings.window_width as f32;
        let main_window = DocWindow::new(
            MAIN_WINDOW,
            first_tab,
            ViewMode::Split,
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
            settings_save_timer: None,
            pending_io: 0,
            fingerprint_poll_in_flight: false,
            last_dark_mode: Cell::new(false),
            persist_settings,
            fingerprint_poll_interval: persist_settings.then_some(FINGERPRINT_POLL),
            backups_dir,
        }
    }

    #[cfg(test)]
    pub fn with_fingerprint_poll_interval(mut self, interval: Duration) -> Self {
        self.fingerprint_poll_interval = Some(interval);
        self
    }

    #[cfg(test)]
    pub fn has_pending_io(&self) -> bool {
        self.pending_io > 0
    }

    #[cfg(test)]
    pub fn has_backup_timer(&self, tab_id: u64) -> bool {
        self.backup_timers.contains_key(&tab_id)
    }

    #[cfg(test)]
    pub fn pending_io_count(&self) -> usize {
        self.pending_io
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
        canonical: Option<&Path>,
        exclude_tab_id: Option<u64>,
    ) -> Option<(u64, usize)> {
        let matches = |tab: &DocumentTab| {
            if exclude_tab_id == Some(tab.id) {
                return false;
            }
            if let (Some(target), Some(tab_canon)) = (canonical, tab.canonical_path.as_deref()) {
                return tab_canon == target;
            }
            tab.path.as_deref() == Some(path)
                || canonical.is_some_and(|target| tab.path.as_deref() == Some(target))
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

    fn find_open_path(&self, path: &Path, canonical: Option<&Path>) -> Option<(u64, usize)> {
        self.find_open_path_excluding(path, canonical, None)
    }

    fn schedule_settings_save(&mut self) {
        if !self.persist_settings {
            return;
        }
        let timer = self
            .sender
            .after(SETTINGS_SAVE_DELAY, Msg::FlushSettingsSave);
        self.settings_save_timer = Some(timer);
    }

    fn save_settings(&mut self) {
        self.settings_save_timer = None;
        if !self.persist_settings {
            return;
        }
        let snapshot = (*self.settings).clone();
        self.sender
            .spawn_blocking(move || {
                Msg::SettingsSaved(
                    snapshot
                        .save()
                        .map_err(|err| SettingsSaveError::Io(err.to_string())),
                )
            })
            .detach();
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
        } else if let Some(record) = self.recovery_queue.front()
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

    fn subscriptions(&self, cx: &Context) -> Vec<Subscription<Msg>> {
        let Some(interval) = self.fingerprint_poll_interval else {
            return Vec::new();
        };
        let main = self
            .main_window_open
            .then_some((&self.main_window, cx.suspended()));
        let has_backed_file = main
            .into_iter()
            .chain(self.extra_windows.iter().map(|win| (win, win.suspended)))
            .any(|(win, suspended)| !suspended && win.tabs.iter().any(|tab| tab.path.is_some()));
        if has_backed_file {
            vec![subscription::every(interval).map(|_| Msg::PollFingerprints)]
        } else {
            Vec::new()
        }
    }
}
