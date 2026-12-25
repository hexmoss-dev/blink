use std::{collections::HashSet, path::PathBuf, rc::Rc};

use meridian_toolkit::prelude::*;

use super::{
    BlinkApp, MAIN_WINDOW,
    message::{Msg, PendingAfterSave, PendingClose},
};
use crate::{
    backup,
    doc::{DocumentTab, ViewMode},
    folder,
};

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
    pub fn from_listing(root: PathBuf, listing: folder::Listing) -> Self {
        Self {
            root,
            listing: Rc::new(listing),
            search: String::new(),
            filtered: None,
            collapsed: HashSet::new(),
        }
    }

    pub fn update_listing(&mut self, listing: folder::Listing) {
        self.listing = Rc::new(listing);
        let trimmed = self.search.trim();
        self.filtered =
            (!trimmed.is_empty()).then(|| Rc::new(folder::filter(&self.listing.entries, trimmed)));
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
    pub suspended: bool,
    pub drop_hover: bool,
    pub content_width: i32,
    pub width: f32,
    pub page_width: f32,
    tab_subtitles: Rc<[Option<String>]>,
    #[cfg(test)]
    subtitle_computes: usize,
}

impl DocWindow {
    pub(super) fn new(
        id: u64,
        initial_tab: DocumentTab,
        view_mode: ViewMode,
        content_width: i32,
        width: f32,
    ) -> Self {
        Self {
            id,
            tabs: vec![initial_tab],
            active_tab: 0,
            view_mode,
            folder: None,
            sidebar_open: false,
            focus_mode: false,
            was_fullscreen: false,
            suspended: false,
            drop_hover: false,
            content_width,
            width,
            page_width: width,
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
            Some(tab) if tab.is_modified() => {
                crate::tr!("window-title-modified", name = tab.title())
            }
            Some(tab) => crate::tr!("window-title", name = tab.title()),
            None => match &self.folder {
                Some(folder) => crate::tr!("window-title", name = folder.name()),
                None => crate::tr!("app-title"),
            },
        }
    }
}

impl BlinkApp {
    pub(super) fn new_tab(&mut self, win_id: u64) {
        let tab_id = self.alloc_tab_id();
        let tab = DocumentTab::new_untitled(tab_id);
        if !self.settings.open_in_tabs {
            let new_win_id = self.alloc_window_id();
            self.extra_windows.push(DocWindow::new(
                new_win_id,
                tab,
                ViewMode::Split,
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

    pub(super) fn close_active_tab(&mut self, win_id: u64) {
        let active = self
            .window(win_id)
            .filter(|w| w.tabs.len() > 1)
            .map(|w| w.active_tab);
        match active {
            Some(idx) => self.close_tab_or_confirm(win_id, idx),
            None => self.request_close_window(win_id),
        }
    }

    pub(super) fn close_tab_or_confirm(&mut self, win_id: u64, idx: usize) {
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

    pub(super) fn remove_tab_force(&mut self, win_id: u64, tab_id: u64) {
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
            let dir = self.backups_dir.clone();
            self.sender
                .spawn_blocking(move || {
                    backup::delete_backup(&dir, &bid);
                    Msg::SettingsSaved(Ok(()))
                })
                .detach();
        }

        if emptied {
            if self.open_window_count() > 1 {
                self.close_window_force(win_id);
            } else {
                let fresh_id = self.alloc_tab_id();
                if let Some(win) = self.window_mut(win_id) {
                    win.tabs.push(DocumentTab::new_untitled(fresh_id));
                    win.active_tab = 0;
                    win.view_mode = ViewMode::Split;
                    win.refresh_subtitles();
                }
            }
        }
    }

    pub(super) fn close_other_tabs(&mut self, win_id: u64, keep_idx: usize) {
        let (to_close, kept_modified): (Vec<u64>, usize) = self
            .window(win_id)
            .map(|win| {
                let mut close = Vec::new();
                let mut skipped = 0usize;
                for (i, tab) in win.tabs.iter().enumerate() {
                    if i == keep_idx {
                        continue;
                    }
                    if tab.is_modified() {
                        skipped += 1;
                    } else {
                        close.push(tab.id);
                    }
                }
                (close, skipped)
            })
            .unwrap_or_default();
        for tab_id in to_close {
            self.remove_tab_force(win_id, tab_id);
        }
        if kept_modified > 0 {
            self.toast_win(
                win_id,
                crate::tr!("unsaved-tabs-kept", count = kept_modified),
            );
        }
    }

    pub(super) fn move_tab_to_new_window(&mut self, win_id: u64, idx: usize) {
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
            let new_win = DocWindow::new(
                new_id,
                tab,
                view_mode,
                content_width,
                self.settings.window_width as f32,
            );
            self.extra_windows.push(new_win);
            self.active_window = new_id;
        }
    }

    pub(super) fn on_drag_tab(&mut self, win_id: u64, index: usize, phase: DragPhase) -> bool {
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
                view_mode,
                content_width,
                self.settings.window_width as f32,
            );
            restored.tabs.clear();
            self.extra_windows.push(restored);
        }
    }

    pub(super) fn on_tab_over(&mut self, win_id: u64, before: usize) -> bool {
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

    pub(super) fn on_detach_tab(&mut self) -> bool {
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
        let new_win = DocWindow::new(
            new_id,
            tab,
            view_mode,
            content_width,
            self.settings.window_width as f32,
        );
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

    pub(super) fn request_close_window(&mut self, win_id: u64) {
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

    pub(super) fn close_window_force(&mut self, win_id: u64) {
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

    pub(super) fn set_focus_mode(&mut self, win_id: u64, force: Option<bool>) {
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

    pub(super) fn record_window_geometry(&mut self, win_id: u64, geom: &WindowGeometry) -> bool {
        if geom.state.active && self.window(win_id).is_some() {
            self.active_window = win_id;
        }
        let mut needs_redraw = false;
        let mut resumed = false;
        if let Some(win) = self.window_mut(win_id) {
            let was_suspended = win.suspended;
            win.suspended = geom.state.suspended;
            resumed = was_suspended && !geom.state.suspended;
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
        if resumed {
            self.poll_window_fingerprints(win_id);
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
            self.schedule_settings_save();
        }
        needs_redraw
    }

    pub(super) fn confirm_close_discard(&mut self) {
        if let Some(pending) = self.pending_close.take() {
            match pending {
                PendingClose::Tab { win, tab_id, .. } => self.remove_tab_force(win, tab_id),
                PendingClose::Window { win, .. } => self.close_window_force(win),
            }
        }
    }

    pub(super) fn start_save_tab_by_id(&mut self, win_id: u64, tab_id: u64) -> bool {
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
        true
    }

    pub(super) fn activate_tab_by_id(&mut self, win_id: u64, tab_id: u64) {
        if let Some(win) = self.window_mut(win_id)
            && let Some(idx) = win.tabs.iter().position(|t| t.id == tab_id)
        {
            win.active_tab = idx;
        }
    }

    pub(super) fn resume_close_window_save(&mut self, win: u64) {
        let next_dirty = self.window(win).and_then(|w| {
            w.tabs
                .iter()
                .find(|t| t.is_modified())
                .map(|t| (t.id, t.path.is_some()))
        });
        let Some((tab_id, has_path)) = next_dirty else {
            self.close_window_force(win);
            return;
        };
        if has_path {
            self.pending_after_save = Some((tab_id, false, PendingAfterSave::CloseWindow { win }));
            if !self.start_save_tab_by_id(win, tab_id) {
                self.pending_after_save = None;
            }
        } else {
            self.pending_after_save = Some((tab_id, true, PendingAfterSave::CloseWindow { win }));
            self.activate_tab_by_id(win, tab_id);
            self.prompt_save_as(win);
        }
    }

    pub(super) fn confirm_close_save(&mut self) {
        if let Some(pending) = self.pending_close.take() {
            match pending {
                PendingClose::Tab { win, tab_id, .. } => {
                    let has_path = self
                        .find_tab_mut(tab_id)
                        .is_some_and(|(_, t)| t.path.is_some());
                    if has_path {
                        self.pending_after_save =
                            Some((tab_id, false, PendingAfterSave::CloseTab { win, tab_id }));
                        if !self.start_save_tab_by_id(win, tab_id) {
                            self.pending_after_save = None;
                        }
                    } else {
                        self.pending_after_save =
                            Some((tab_id, true, PendingAfterSave::CloseTab { win, tab_id }));
                        self.activate_tab_by_id(win, tab_id);
                        self.prompt_save_as(win);
                    }
                }
                PendingClose::Window { win, .. } => self.resume_close_window_save(win),
            }
        }
    }
}
