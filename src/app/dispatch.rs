use std::{path::Path, rc::Rc, time::Duration};

use super::{
    BlinkApp, PREVIEW_DEBOUNCE, PREVIEW_DEBOUNCE_CHAR_THRESHOLD, PREVIEW_DEBOUNCE_LARGE,
    PREVIEW_DEBOUNCE_LARGE_LINE_THRESHOLD, PREVIEW_DEBOUNCE_LINE_THRESHOLD,
    message::{Dispatch, Msg},
    views,
};
use crate::{
    config::{self, ColorScheme},
    doc::ViewMode,
    markdown,
};

impl BlinkApp {
    pub(super) fn refresh_active_search(&mut self, win_id: u64, force_preview: bool) {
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
            self.refresh_active_search(win_id, true);
        }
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

    fn handle_source_scrolled(
        &mut self,
        win_id: u64,
        tab_id: u64,
        scrolled_past_top: bool,
    ) -> bool {
        let Some(win) = self.window_mut(win_id) else {
            return false;
        };
        let stacked_split = win.view_mode == ViewMode::Split
            && (if win.page_width > 0.0 {
                win.page_width
            } else {
                win.width
            }) < views::NARROW_SPLIT_WIDTH;
        let is_active = win.active().is_some_and(|tab| tab.id == tab_id);
        let Some(tab) = win.tabs.iter_mut().find(|tab| tab.id == tab_id) else {
            return false;
        };
        let changed = tab.source_scrolled_past_top != scrolled_past_top;
        tab.source_scrolled_past_top = scrolled_past_top;
        changed && stacked_split && is_active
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
            Msg::SourceScrolled(win_id, tab_id, scrolled_past_top) => {
                return Dispatch::Handled(self.handle_source_scrolled(
                    win_id,
                    tab_id,
                    scrolled_past_top,
                ));
            }
            Msg::FormatBold(win_id) => self.apply_format(win_id, "**", "**"),
            Msg::FormatItalic(win_id) => self.apply_format(win_id, "*", "*"),
            Msg::FormatLink(win_id) => self.apply_format(win_id, "[", "](https://)"),
            Msg::ToggleTask(win_id, tab_id, offset, preview_version) => {
                if let Some((_, tab)) = self.find_tab_mut(tab_id)
                    && tab.handle.version() == preview_version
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
                let folder = path
                    .parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                    .unwrap_or_else(|| Path::new("."));
                self.sender.open_file(folder);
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
                self.settings_mut().content_width = width;
                if let Some(win) = self.window_mut(win_id) {
                    win.content_width = width;
                }
                self.save_settings();
            }
            Msg::WindowChanged(win_id, geom) => {
                return Dispatch::Handled(self.record_window_geometry(win_id, &geom));
            }
            Msg::PagePlaced(win_id, width) => {
                let changed = width > 0.0
                    && self.window_mut(win_id).is_some_and(|win| {
                        let diff = (win.page_width - width).abs() > 0.5;
                        if diff {
                            win.page_width = width;
                        }
                        diff
                    });
                return Dispatch::Handled(changed);
            }
            #[cfg(test)]
            Msg::Noop => return Dispatch::Handled(false),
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
                self.poll_single_tab_fingerprint(win_id);
            }
            Msg::StepTab(win_id, delta) => {
                if let Some(win) = self.window_mut(win_id)
                    && win.tabs.len() > 1
                {
                    let len = win.tabs.len().cast_signed();
                    let next = (win.active_tab.cast_signed() + delta).rem_euclid(len) as usize;
                    win.active_tab = next;
                }
                self.poll_single_tab_fingerprint(win_id);
            }
            Msg::CloseTab(win_id, idx) => self.close_tab_or_confirm(win_id, idx),
            Msg::CloseActiveTab(win_id) => self.close_active_tab(win_id),
            Msg::CloseOtherTabs(win_id, idx) => self.close_other_tabs(win_id, idx),
            Msg::MoveTabToNewWindow(win_id, idx) => self.move_tab_to_new_window(win_id, idx),
            other => return Dispatch::Unhandled(other),
        }
        Dispatch::Handled(true)
    }

    fn handle_file_io_msg(&mut self, msg: Msg) -> Dispatch {
        match msg {
            Msg::OpenTargets(targets) => self.handle_open_targets(&targets),
            Msg::PromptOpenFile(win_id) => {
                self.prompt_open_file(win_id);
                return Dispatch::Handled(false);
            }
            Msg::PromptOpenFolder(win_id) => {
                self.prompt_open_folder(win_id);
                return Dispatch::Handled(false);
            }
            Msg::PortalError(win_id, error) => {
                self.toast_win(win_id, crate::tr!("error-file-dialog", error = error));
                return Dispatch::Handled(false);
            }
            Msg::TargetsClassified(win_id, classified) => {
                self.apply_classified_targets(win_id, classified);
            }
            Msg::OpenFilePath(win_id, path, new_win) => self.open_file(win_id, path, new_win),
            Msg::FileOpened {
                win_id,
                path,
                canonical,
                force_new_window,
                result,
            } => self.finish_file_opened(win_id, path, canonical, force_new_window, result),
            Msg::OpenFolderPath(win_id, path) => self.open_folder(win_id, path, false),
            Msg::FolderScanned {
                win_id,
                root,
                result,
                refresh_only,
            } => self.finish_folder_scanned(win_id, root, result, refresh_only),
            Msg::Save(win_id) => self.save_active(win_id, false),
            Msg::OverwriteDisk(win_id) => self.save_active(win_id, true),
            Msg::PromptSaveAs(win_id) => {
                self.prompt_save_as(win_id);
                return Dispatch::Handled(false);
            }
            Msg::SaveAsChosen(win_id, tab_id, path) => {
                self.finish_save_as_chosen(win_id, tab_id, &path);
            }
            Msg::SaveAsCanceled(tab_id) => {
                if self
                    .pending_after_save
                    .is_some_and(|(pending_id, awaiting_dialog, _)| {
                        pending_id == tab_id && awaiting_dialog
                    })
                {
                    self.pending_after_save = None;
                }
                return Dispatch::Handled(false);
            }
            Msg::SaveFinished {
                win_id,
                tab_id,
                path,
                canonical,
                fallback_name,
                saved_version,
                generation,
                result,
            } => self.finish_save(
                win_id,
                tab_id,
                &path,
                canonical,
                fallback_name,
                saved_version,
                generation,
                result,
            ),
            Msg::ReloadFromDisk(win_id) => self.reload_active_from_disk(win_id),
            Msg::FileReloaded {
                win_id,
                tab_id,
                path,
                result,
            } => self.finish_file_reloaded(win_id, tab_id, &path, result),
            other => return Dispatch::Unhandled(other),
        }
        Dispatch::Handled(true)
    }

    fn handle_background_and_export_msg(&mut self, msg: Msg) -> bool {
        match msg {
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
            Msg::BackupFinished { tab_id, hash, ok } => {
                self.finish_backup(tab_id, hash, ok);
                return false;
            }
            Msg::PollFingerprints => {
                self.poll_fingerprints();
                return false;
            }
            Msg::FingerprintsPolled(conflicts) => return self.apply_polled_fingerprints(conflicts),
            Msg::FlushSettingsSave => {
                self.save_settings();
                return false;
            }
            Msg::SettingsSaved(res) => {
                if let Err(err) = res {
                    tracing::warn!("failed to save blink settings: {err}");
                }
                return false;
            }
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
                        self.toast_win(
                            win_id,
                            crate::tr!("error-export", reason = err.to_string()),
                        );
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

    fn handle_edit_action(&mut self, msg: Msg) -> Dispatch {
        match msg {
            Msg::Undo(win_id) => {
                self.apply_editor_edit(win_id, meridian_toolkit::CodeEditorHandle::undo);
            }
            Msg::Redo(win_id) => {
                self.apply_editor_edit(win_id, meridian_toolkit::CodeEditorHandle::redo);
            }
            Msg::Cut(win_id) => self.cut_active_selection(win_id),
            Msg::Copy(win_id) => {
                self.copy_active_selection(win_id);
                return Dispatch::Handled(false);
            }
            Msg::RequestPaste(win_id) => {
                self.request_editor_paste(win_id);
                return Dispatch::Handled(false);
            }
            Msg::Pasted(win_id, tab_id, text) => self.apply_editor_paste(win_id, tab_id, text),
            Msg::SelectAll(win_id) => self.select_all_in_active(win_id),
            other => return Dispatch::Unhandled(other),
        }
        Dispatch::Handled(true)
    }

    fn apply_editor_edit(
        &mut self,
        win_id: u64,
        edit: impl FnOnce(&meridian_toolkit::CodeEditorHandle) -> bool,
    ) {
        let changed = self.window_mut(win_id).and_then(|win| {
            if !win.view_mode.shows_source() {
                return None;
            }
            let tab = win.active_mut()?;
            if !edit(&tab.handle) {
                return None;
            }
            let _ = tab.sync_stats();
            Some(tab.id)
        });
        if let Some(tab_id) = changed {
            self.refresh_active_search(win_id, true);
            self.schedule_background_persistence(tab_id);
        }
    }

    fn cut_active_selection(&mut self, win_id: u64) {
        let cut = self.window_mut(win_id).and_then(|win| {
            if !win.view_mode.shows_source() {
                return None;
            }
            let tab = win.active_mut()?;
            let text = tab
                .handle
                .mutate_buffer(meridian_toolkit::CodeBuffer::cut_selection)?;
            let _ = tab.sync_stats();
            Some((tab.id, text))
        });
        if let Some((tab_id, text)) = cut {
            self.sender.copy_text(text);
            self.refresh_active_search(win_id, true);
            self.schedule_background_persistence(tab_id);
        }
    }

    fn copy_active_selection(&self, win_id: u64) {
        let selected = self.window(win_id).and_then(|win| {
            win.view_mode
                .shows_source()
                .then(|| win.active()?.handle.selected_text())
                .flatten()
        });
        if let Some(text) = selected {
            self.sender.copy_text(text);
        }
    }

    fn request_editor_paste(&self, win_id: u64) {
        let tab_id = self
            .window(win_id)
            .filter(|win| win.view_mode.shows_source())
            .and_then(|win| win.active().map(|tab| tab.id));
        if let Some(tab_id) = tab_id {
            self.sender
                .read_clipboard_text(move |text| Msg::Pasted(win_id, tab_id, text));
        }
    }

    fn apply_editor_paste(&mut self, win_id: u64, tab_id: u64, text: Option<String>) {
        let Some(text) = text else {
            return;
        };
        let clean: String = text
            .chars()
            .filter(|&ch| ch == '\n' || ch == '\r' || ch == '\t' || !ch.is_control())
            .collect();
        let pasted = self.window_mut(win_id).is_some_and(|win| {
            if !win.view_mode.shows_source() {
                return false;
            }
            let Some(tab) = win.active_mut().filter(|tab| tab.id == tab_id) else {
                return false;
            };
            if clean.is_empty() && tab.handle.selection().is_none() {
                return false;
            }
            tab.handle.insert(&clean);
            let _ = tab.sync_stats();
            true
        });
        if pasted {
            self.refresh_active_search(win_id, true);
            self.schedule_background_persistence(tab_id);
        }
    }

    fn select_all_in_active(&mut self, win_id: u64) {
        if let Some(win) = self.window_mut(win_id)
            && win.view_mode.shows_source()
            && let Some(tab) = win.active_mut()
        {
            tab.handle.select_all();
            let _ = tab.sync_stats();
        }
    }

    pub(super) fn dispatch_msg(&mut self, msg: Msg) -> bool {
        let msg = match self.handle_edit_action(msg) {
            Dispatch::Handled(changed) => return changed,
            Dispatch::Unhandled(msg) => msg,
        };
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
        let msg = match self.handle_file_io_msg(msg) {
            Dispatch::Handled(changed) => return changed,
            Dispatch::Unhandled(msg) => msg,
        };
        self.handle_background_and_export_msg(msg)
    }
}
