#[cfg(target_os = "linux")]
use std::os::unix::fs::OpenOptionsExt;
use std::{
    fs,
    io::Read as _,
    path::{Path, PathBuf},
    rc::Rc,
};

use meridian_toolkit::{
    files::{self, Asked, Saving},
    prelude::*,
};

use super::{
    BlinkApp, MAX_DOCUMENT_BYTES,
    message::{ClassifiedTarget, ExportError, FileOpenError, Msg, PendingAfterSave},
    window::{DocWindow, FolderState},
};
use crate::{
    backup,
    conflict::{self, FileFingerprint},
    doc::{DiskConflict, DocumentTab, ViewMode},
    export, folder, pdf, syntax,
};

impl BlinkApp {
    fn classify_paths_off_thread(&mut self, win_id: u64, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        self.pending_io += 1;
        self.sender
            .spawn_blocking(move || {
                let classified = paths
                    .into_iter()
                    .map(|path| {
                        if path.is_dir() {
                            ClassifiedTarget::Folder(path)
                        } else {
                            let canonical = fs::canonicalize(&path).ok();
                            let result = read_document_bounded(&path);
                            ClassifiedTarget::File {
                                path,
                                canonical,
                                result,
                            }
                        }
                    })
                    .collect();
                Msg::TargetsClassified(win_id, classified)
            })
            .detach();
    }

    pub(super) fn handle_open_targets(&mut self, targets: &[OpenTarget]) {
        let Some(target_win) = self.target_window() else {
            return;
        };
        let paths: Vec<PathBuf> = targets
            .iter()
            .filter_map(|target| match target {
                OpenTarget::Path(path) => Some(path.clone()),
                OpenTarget::Uri(uri) => meridian_desktop::exec::path_of_uri(uri),
            })
            .collect();
        self.classify_paths_off_thread(target_win, paths);
    }

    pub(super) fn handle_drop_files(&mut self, win_id: u64, uris: &[String]) {
        if let Some(win) = self.window_mut(win_id) {
            win.drop_hover = false;
        }
        let paths: Vec<PathBuf> = uris
            .iter()
            .filter_map(|uri| meridian_desktop::exec::path_of_uri(uri))
            .collect();
        self.classify_paths_off_thread(win_id, paths);
    }

    pub(super) fn apply_classified_targets(
        &mut self,
        win_id: u64,
        classified: Vec<ClassifiedTarget>,
    ) {
        self.pending_io = self.pending_io.saturating_sub(1);
        for target in classified {
            match target {
                ClassifiedTarget::Folder(path) => self.open_folder(win_id, path, false),
                ClassifiedTarget::File {
                    path,
                    canonical,
                    result,
                } => self.apply_loaded_file(win_id, path, canonical, false, result),
            }
        }
    }

    pub(super) fn open_folder(&mut self, win_id: u64, root: PathBuf, refresh_only: bool) {
        self.pending_io += 1;
        self.sender
            .spawn_blocking(move || {
                let result = if root.is_dir() {
                    folder::scan_checked(&root, folder::MAX_FILES).map_err(|error| {
                        super::message::FolderOpenError::Unreadable(error.to_string())
                    })
                } else {
                    Err(super::message::FolderOpenError::Missing)
                };
                Msg::FolderScanned {
                    win_id,
                    root,
                    result,
                    refresh_only,
                }
            })
            .detach();
    }

    pub(super) fn finish_folder_scanned(
        &mut self,
        win_id: u64,
        root: PathBuf,
        result: Result<folder::Listing, super::message::FolderOpenError>,
        refresh_only: bool,
    ) {
        self.pending_io = self.pending_io.saturating_sub(1);
        let listing = match result {
            Ok(listing) => listing,
            Err(super::message::FolderOpenError::Missing) => {
                if !refresh_only {
                    let name = root.display().to_string();
                    self.toast_win(win_id, crate::tr!("folder-missing", name = name));
                }
                return;
            }
            Err(super::message::FolderOpenError::Unreadable(reason)) => {
                if !refresh_only {
                    let name = root.display().to_string();
                    self.toast_win(
                        win_id,
                        crate::tr!("error-open-file", name = name, reason = reason),
                    );
                }
                return;
            }
        };
        if refresh_only {
            if let Some(win) = self.window_mut(win_id)
                && let Some(folder) = win.folder.as_mut()
                && folder.root == root
            {
                Rc::make_mut(folder).update_listing(listing);
            }
            return;
        }
        self.settings_mut().record_recent_folder(&root);
        self.save_settings();
        let state = Rc::new(FolderState::from_listing(root, listing));
        if let Some(win) = self.window_mut(win_id) {
            win.folder = Some(state);
            win.sidebar_open = true;
        }
    }

    pub(super) fn focus_existing_tab(&mut self, from_win: u64, found_win: u64, idx: usize) {
        if let Some(win) = self.window_mut(found_win) {
            win.active_tab = idx;
        }
        self.active_window = found_win;
        if found_win != from_win {
            self.activate_win(found_win);
        }
    }

    pub(super) fn open_file(&mut self, win_id: u64, path: PathBuf, force_new_window: bool) {
        if let Some((found_win, idx)) = self.find_open_path(&path, None) {
            self.focus_existing_tab(win_id, found_win, idx);
            return;
        }
        self.pending_io += 1;
        self.sender
            .spawn_blocking(move || {
                let canonical = fs::canonicalize(&path).ok();
                let result = read_document_bounded(&path);
                Msg::FileOpened {
                    win_id,
                    path,
                    canonical,
                    force_new_window,
                    result,
                }
            })
            .detach();
    }

    pub(super) fn finish_file_opened(
        &mut self,
        win_id: u64,
        path: PathBuf,
        canonical: Option<PathBuf>,
        force_new_window: bool,
        result: Result<(String, Option<FileFingerprint>), FileOpenError>,
    ) {
        self.pending_io = self.pending_io.saturating_sub(1);
        self.apply_loaded_file(win_id, path, canonical, force_new_window, result);
    }

    fn apply_loaded_file(
        &mut self,
        win_id: u64,
        path: PathBuf,
        canonical: Option<PathBuf>,
        force_new_window: bool,
        result: Result<(String, Option<FileFingerprint>), FileOpenError>,
    ) {
        if let Some((found_win, idx)) = self.find_open_path(&path, canonical.as_deref()) {
            self.focus_existing_tab(win_id, found_win, idx);
            return;
        }
        let (text, fp) = match result {
            Ok(loaded) => loaded,
            Err(err) => {
                self.toast_open_error(win_id, &path, &err);
                return;
            }
        };
        self.settings_mut().record_recent_file(&path);
        self.save_settings();
        let tab_id = self.alloc_tab_id();
        let tab = DocumentTab::from_file(tab_id, path, canonical, &text, fp);
        let open_separately = force_new_window || !self.settings.open_in_tabs;

        if open_separately {
            self.place_tab_separately(win_id, tab);
            return;
        }
        if let Some(win) = self.window_mut(win_id) {
            if Self::has_empty_tab_slot(win) {
                win.tabs.clear();
                win.tabs.push(tab);
                win.active_tab = 0;
                win.view_mode = ViewMode::Preview;
            } else {
                win.tabs.push(tab);
                win.active_tab = win.tabs.len() - 1;
            }
            win.refresh_subtitles();
        }
    }

    fn toast_open_error(&self, win_id: u64, path: &Path, err: &FileOpenError) {
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        match err {
            FileOpenError::TooLarge => {
                tracing::warn!("refused to open oversized file {}", path.display());
                self.toast_win(win_id, crate::tr!("error-file-too-large", name = name));
            }
            FileOpenError::Io(reason) => {
                tracing::warn!("failed to read {}: {reason}", path.display());
                self.toast_win(
                    win_id,
                    crate::tr!("error-open-file", name = name, reason = reason.clone()),
                );
            }
        }
    }

    fn has_empty_tab_slot(win: &DocWindow) -> bool {
        win.tabs.is_empty() || (win.tabs.len() == 1 && win.tabs[0].is_empty_untitled())
    }

    fn place_tab_separately(&mut self, win_id: u64, tab: DocumentTab) {
        if let Some(win) = self.window_mut(win_id)
            && Self::has_empty_tab_slot(win)
        {
            win.tabs.clear();
            win.tabs.push(tab);
            win.active_tab = 0;
            win.view_mode = ViewMode::Preview;
            win.refresh_subtitles();
            return;
        }
        let new_win_id = self.alloc_window_id();
        let new_win = DocWindow::new(
            new_win_id,
            tab,
            ViewMode::Preview,
            self.settings.content_width,
            self.settings.window_width as f32,
        );
        self.extra_windows.push(new_win);
        self.active_window = new_win_id;
    }

    pub(super) fn check_disk_conflict(&mut self, tab_id: u64, path: &Path) -> Option<DiskConflict> {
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

    pub(super) fn save_active(&mut self, win_id: u64, force_overwrite: bool) {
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

    pub(super) fn write_tab_to_path(
        &mut self,
        win_id: u64,
        tab_id: u64,
        path: &Path,
        text: &str,
        fallback_name: &str,
    ) {
        let Some((_, tab)) = self.find_tab_mut(tab_id) else {
            return;
        };
        tab.save_generation = tab.save_generation.wrapping_add(1);
        tab.autosave_in_flight = None;
        let generation = tab.save_generation;
        let saved_version = tab.handle.version();
        let old_backup_id = tab.backup_id.clone();
        let backups_dir = self.backups_dir.clone();
        let path_owned = path.to_path_buf();
        let text_owned = text.to_owned();
        let fallback_owned = fallback_name.to_owned();

        self.pending_io += 1;
        self.sender
            .spawn_blocking(move || {
                let result = match conflict::write_text_atomically(&path_owned, &text_owned) {
                    Ok(()) => {
                        let fp = FileFingerprint::read_from_path(&path_owned).ok();
                        let canonical = fs::canonicalize(&path_owned).ok();
                        let new_backup_id =
                            backup::backup_id_for_path(canonical.as_deref().unwrap_or(&path_owned));
                        if old_backup_id != new_backup_id {
                            backup::delete_backup(&backups_dir, &old_backup_id);
                        }
                        Ok((fp, new_backup_id, canonical))
                    }
                    Err(err) => Err(err.to_string()),
                };
                match result {
                    Ok((fp, new_backup_id, canonical)) => Msg::SaveFinished {
                        win_id,
                        tab_id,
                        path: path_owned,
                        canonical,
                        fallback_name: fallback_owned,
                        saved_version,
                        generation,
                        result: Ok((fp, new_backup_id)),
                    },
                    Err(err) => Msg::SaveFinished {
                        win_id,
                        tab_id,
                        path: path_owned,
                        canonical: None,
                        fallback_name: fallback_owned,
                        saved_version,
                        generation,
                        result: Err(err),
                    },
                }
            })
            .detach();
    }

    #[expect(clippy::too_many_arguments, reason = "async save completion payload")]
    pub(super) fn finish_save(
        &mut self,
        win_id: u64,
        tab_id: u64,
        path: &Path,
        canonical: Option<PathBuf>,
        fallback_name: String,
        saved_version: u64,
        generation: u64,
        result: Result<(Option<FileFingerprint>, String), String>,
    ) {
        self.pending_io = self.pending_io.saturating_sub(1);
        match result {
            Ok((fp, new_backup_id)) => {
                let name = path.file_name().map_or_else(
                    || fallback_name.clone(),
                    |n| n.to_string_lossy().into_owned(),
                );
                let mut tab_win = None;
                let mut cleanly_saved = false;
                let mut old_backup_id = None;
                if let Some((owner_win, tab)) = self.find_tab_mut(tab_id) {
                    if generation < tab.save_generation {
                        return;
                    }
                    old_backup_id = Some(tab.backup_id.clone());
                    tab.backup_id.clone_from(&new_backup_id);
                    tab.last_backup_hash = None;
                    tab.set_path(Some(path.to_path_buf()), canonical);
                    tab.fingerprint = fp;
                    tab.disk_conflict = None;
                    if tab.handle.version() == saved_version {
                        tab.mark_saved();
                        cleanly_saved = true;
                    }
                    tab_win = Some(owner_win);
                }
                if let Some(owner_win) = tab_win
                    && let Some(win) = self.window_mut(owner_win)
                {
                    win.refresh_subtitles();
                }
                if cleanly_saved {
                    self.autosave_timers.remove(&tab_id);
                    self.backup_timers.remove(&tab_id);
                    let backups_dir = self.backups_dir.clone();
                    self.sender
                        .spawn_blocking(move || {
                            if let Some(previous) = old_backup_id
                                && previous != new_backup_id
                            {
                                backup::delete_backup(&backups_dir, &previous);
                            }
                            backup::delete_backup(&backups_dir, &new_backup_id);
                            Msg::SettingsSaved(Ok(()))
                        })
                        .detach();
                } else {
                    self.schedule_background_persistence(tab_id);
                }
                self.settings_mut().record_recent_file(path);
                self.save_settings();
                self.refresh_folder_if_contains(path);
                self.toast_win(win_id, crate::tr!("saved-file", name = name));

                if cleanly_saved
                    && let Some((pending_id, _, follow_up)) = self.pending_after_save
                    && pending_id == tab_id
                {
                    self.pending_after_save = None;
                    match follow_up {
                        PendingAfterSave::CloseTab { win, tab_id } => {
                            self.remove_tab_force(win, tab_id);
                        }
                        PendingAfterSave::CloseWindow { win } => self.resume_close_window_save(win),
                    }
                }
            }
            Err(reason) => {
                tracing::warn!("failed to save {}: {reason}", path.display());
                if self
                    .pending_after_save
                    .is_some_and(|(pending_id, _, _)| pending_id == tab_id)
                {
                    self.pending_after_save = None;
                }
                self.toast_win(
                    win_id,
                    crate::tr!("error-save-file", name = fallback_name, reason = reason),
                );
            }
        }
    }

    fn refresh_folder_if_contains(&mut self, saved_path: &Path) {
        let targets: Vec<(u64, PathBuf)> = self
            .main_window_open
            .then_some(&self.main_window)
            .into_iter()
            .chain(self.extra_windows.iter())
            .filter_map(|win| {
                let root = win.folder.as_ref()?.root.as_path();
                saved_path
                    .starts_with(root)
                    .then(|| (win.id, root.to_path_buf()))
            })
            .collect();
        for (win_id, root) in targets {
            self.open_folder(win_id, root, true);
        }
    }

    pub(super) fn prompt_open_file(&self, win_id: u64) {
        if !self.persist_settings {
            return;
        }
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
            match files::open(asked).await {
                Ok(paths) => {
                    for path in paths {
                        sender.send(Msg::OpenFilePath(win_id, path, false));
                    }
                }
                Err(err) => {
                    tracing::warn!("open file dialog failed: {err}");
                    sender.send(Msg::PortalError(win_id, err.to_string()));
                }
            }
        })
        .detach();
    }

    pub(super) fn prompt_open_folder(&self, win_id: u64) {
        if !self.persist_settings {
            return;
        }
        let sender = self.sender.clone();
        let asked = Asked::new(crate::tr!("open-folder")).folder(true);
        meridian_loop::Task::start(async move {
            match files::open(asked).await {
                Ok(paths) => {
                    if let Some(folder) = paths.into_iter().next() {
                        sender.send(Msg::OpenFolderPath(win_id, folder));
                    }
                }
                Err(err) => {
                    tracing::warn!("open folder dialog failed: {err}");
                    sender.send(Msg::PortalError(win_id, err.to_string()));
                }
            }
        })
        .detach();
    }

    pub(super) fn prompt_save_as(&self, win_id: u64) {
        if !self.persist_settings {
            return;
        }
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
                Ok(None) => sender.send(Msg::SaveAsCanceled(tab_id)),
                Err(err) => {
                    tracing::warn!("save dialog failed: {err}");
                    sender.send(Msg::SaveAsCanceled(tab_id));
                    sender.send(Msg::PortalError(win_id, err.to_string()));
                }
            }
        })
        .detach();
    }

    pub(super) fn prompt_export(&self, win_id: u64, is_pdf: bool) {
        if !self.persist_settings {
            return;
        }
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
            match files::save(saving).await {
                Ok(Some(path)) => {
                    let msg = if is_pdf {
                        Msg::ExportPdfChosen(win_id, tab_id, path)
                    } else {
                        Msg::ExportHtmlChosen(win_id, tab_id, path)
                    };
                    sender.send(msg);
                }
                Ok(None) => {}
                Err(err) => {
                    tracing::warn!("export dialog failed: {err}");
                    sender.send(Msg::PortalError(win_id, err.to_string()));
                }
            }
        })
        .detach();
    }

    pub(super) fn run_export(&self, win_id: u64, tab_id: u64, dest: PathBuf, is_pdf: bool) {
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
                        .map_err(|err| ExportError::PdfRender(err.to_string()))
                        .and_then(|bytes| {
                            conflict::write_text_atomically(&dest, bytes)
                                .map_err(|err| ExportError::Write(err.to_string()))
                        })
                } else {
                    let html = export::render_html(&text, &options);
                    conflict::write_text_atomically(&dest, html)
                        .map_err(|err| ExportError::Write(err.to_string()))
                };
                Msg::ExportFinished(win_id, write_res.map(|()| out_name))
            })
            .detach();
    }

    pub(super) fn reload_active_from_disk(&mut self, win_id: u64) {
        let info = self.window(win_id).and_then(|win| {
            let tab = win.active()?;
            Some((tab.id, tab.path.clone()?, tab.backup_id.clone()))
        });
        let Some((tab_id, path, backup_id)) = info else {
            return;
        };
        let backups_dir = self.backups_dir.clone();
        self.pending_io += 1;
        self.sender
            .spawn_blocking(move || {
                let result = read_document_bounded(&path);
                if result.is_ok() {
                    backup::delete_backup(&backups_dir, &backup_id);
                }
                Msg::FileReloaded {
                    win_id,
                    tab_id,
                    path,
                    result,
                }
            })
            .detach();
    }

    pub(super) fn finish_file_reloaded(
        &mut self,
        win_id: u64,
        tab_id: u64,
        path: &Path,
        result: Result<(String, Option<FileFingerprint>), FileOpenError>,
    ) {
        self.pending_io = self.pending_io.saturating_sub(1);
        match result {
            Ok((text, fp)) => {
                if let Some((_, tab)) = self.find_tab_mut(tab_id) {
                    tab.load_text(&text);
                    tab.save_generation = tab.save_generation.wrapping_add(1);
                    tab.autosave_in_flight = None;
                    tab.fingerprint = fp;
                    tab.disk_conflict = None;
                    tab.preview_deferred = false;
                    let _ = tab.sync_stats();
                    tab.refresh_search();
                    tab.last_backup_hash = None;
                }
                self.autosave_timers.remove(&tab_id);
                self.backup_timers.remove(&tab_id);
                self.preview_timers.remove(&tab_id);
            }
            Err(err) => self.toast_open_error(win_id, path, &err),
        }
    }

    pub(super) fn finish_save_as_chosen(&mut self, win_id: u64, tab_id: u64, path: &Path) {
        let canonical = fs::canonicalize(path).ok();
        if self
            .find_open_path_excluding(path, canonical.as_deref(), Some(tab_id))
            .is_some()
        {
            if self
                .pending_after_save
                .is_some_and(|(pending_id, _, _)| pending_id == tab_id)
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
        if let Some((pending_id, awaiting_dialog, _)) = self.pending_after_save.as_mut()
            && *pending_id == tab_id
        {
            *awaiting_dialog = false;
        }
        let info = self
            .find_tab_mut(tab_id)
            .map(|(_, tab)| (tab.text(), tab.title()));
        let Some((text, title)) = info else {
            return;
        };
        self.write_tab_to_path(win_id, tab_id, path, &text, &title);
    }
}

#[cfg(target_os = "linux")]
const O_NONBLOCK: i32 = 0o4000;

fn read_document_bounded(path: &Path) -> Result<(String, Option<FileFingerprint>), FileOpenError> {
    read_document_with_limit(path, MAX_DOCUMENT_BYTES)
}

fn read_document_with_limit(
    path: &Path,
    max_bytes: u64,
) -> Result<(String, Option<FileFingerprint>), FileOpenError> {
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(target_os = "linux")]
    opts.custom_flags(O_NONBLOCK);
    let file = opts
        .open(path)
        .map_err(|err| FileOpenError::Io(err.to_string()))?;
    let meta = file
        .metadata()
        .map_err(|err| FileOpenError::Io(err.to_string()))?;
    if !meta.is_file() {
        return Err(FileOpenError::Io(format!(
            "{} is not a regular file",
            path.display()
        )));
    }
    if meta.len() > max_bytes {
        return Err(FileOpenError::TooLarge);
    }
    let fp = meta.modified().ok().map(|mtime| FileFingerprint {
        mtime,
        size: meta.len(),
    });
    let mut bytes = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|err| FileOpenError::Io(err.to_string()))?;
    if bytes.len() as u64 > max_bytes {
        return Err(FileOpenError::TooLarge);
    }
    let text = String::from_utf8(bytes).map_err(|err| FileOpenError::Io(err.to_string()))?;
    Ok((text, fp))
}

#[cfg(test)]
mod tests;
