use std::path::{Path, PathBuf};

use super::{
    AUTOSAVE_DELAY, BACKUP_DELAY, BlinkApp,
    message::{AutosaveResult, Msg, PolledConflict},
    window::DocWindow,
};
use crate::{
    backup::{self, BackupRecord, OrphanClass},
    conflict::{self, AutosaveOutcome, FileFingerprint},
    doc::{DiskConflict, DocumentTab},
};

impl BlinkApp {
    pub(super) fn schedule_background_persistence(&mut self, tab_id: u64) {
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

    pub(super) fn trigger_autosave(&mut self, tab_id: u64) {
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
                        AutosaveResult::Failed(err.to_string())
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

    pub(super) fn handle_autosave_finished(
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
            AutosaveResult::Failed(reason) => {
                self.toast_win(
                    win_id,
                    crate::tr!("autosave-failed", name = title, reason = reason),
                );
            }
        }
        if reschedule {
            self.schedule_background_persistence(tab_id);
        }
    }

    pub(super) fn trigger_backup(&mut self, tab_id: u64) {
        self.backup_timers.remove(&tab_id);
        let dir = self.backups_dir.clone();
        let payload = self.find_tab_mut(tab_id).and_then(|(_, tab)| {
            if !tab.is_modified() {
                return None;
            }
            let text = tab.text();
            let hash = backup::content_hash(&text);
            if tab.last_backup_hash == Some(hash) {
                return None;
            }
            Some((tab.build_backup_record(), text, hash))
        });
        let Some((record, text, hash)) = payload else {
            return;
        };
        self.pending_io += 1;
        self.sender
            .spawn_blocking(move || {
                let ok = match backup::write_backup(&dir, &record, &text) {
                    Ok(()) => true,
                    Err(err) => {
                        tracing::warn!("backup write failed for {}: {err}", record.backup_id);
                        false
                    }
                };
                Msg::BackupFinished { tab_id, hash, ok }
            })
            .detach();
    }

    pub(super) fn finish_backup(&mut self, tab_id: u64, hash: u64, ok: bool) {
        self.pending_io = self.pending_io.saturating_sub(1);
        if ok && let Some((_, tab)) = self.find_tab_mut(tab_id) {
            tab.last_backup_hash = Some(hash);
        }
    }

    fn collect_fingerprint_targets<'a>(
        windows: impl IntoIterator<Item = &'a DocWindow>,
    ) -> Vec<(u64, PathBuf, FileFingerprint, u64)> {
        windows
            .into_iter()
            .filter(|win| !win.suspended)
            .flat_map(|win| win.tabs.iter())
            .filter_map(|tab| {
                if tab.disk_conflict.is_some() {
                    return None;
                }
                Some((
                    tab.id,
                    tab.path.clone()?,
                    tab.fingerprint?,
                    tab.save_generation,
                ))
            })
            .collect()
    }

    pub(super) fn poll_fingerprints(&mut self) {
        let targets = Self::collect_fingerprint_targets(
            self.main_window_open
                .then_some(&self.main_window)
                .into_iter()
                .chain(self.extra_windows.iter()),
        );
        self.spawn_fingerprint_poll(targets);
    }

    pub(super) fn poll_window_fingerprints(&mut self, win_id: u64) {
        let targets = Self::collect_fingerprint_targets(self.window(win_id));
        self.spawn_fingerprint_poll(targets);
    }

    pub(super) fn poll_single_tab_fingerprint(&mut self, win_id: u64) {
        let target = self.window(win_id).and_then(|win| {
            let tab = win.active()?;
            if tab.disk_conflict.is_some() {
                return None;
            }
            Some((
                tab.id,
                tab.path.clone()?,
                tab.fingerprint?,
                tab.save_generation,
            ))
        });
        if let Some(target) = target {
            self.spawn_fingerprint_poll(vec![target]);
        }
    }

    fn spawn_fingerprint_poll(&mut self, targets: Vec<(u64, PathBuf, FileFingerprint, u64)>) {
        if self.fingerprint_poll_in_flight || targets.is_empty() {
            return;
        }
        self.fingerprint_poll_in_flight = true;
        self.pending_io += 1;
        self.sender
            .spawn_blocking(move || {
                let mut conflicts = Vec::new();
                for (tab_id, path, expected, save_generation) in targets {
                    match FileFingerprint::read_from_path(&path) {
                        Ok(current) if current.conflicts_with(&expected) => {
                            conflicts.push(PolledConflict {
                                tab_id,
                                path,
                                expected,
                                save_generation,
                                conflict: DiskConflict::ModifiedExternally,
                            });
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                            conflicts.push(PolledConflict {
                                tab_id,
                                path,
                                expected,
                                save_generation,
                                conflict: DiskConflict::DeletedOnDisk,
                            });
                        }
                        _ => {}
                    }
                }
                Msg::FingerprintsPolled(conflicts)
            })
            .detach();
    }

    pub(super) fn apply_polled_fingerprints(&mut self, conflicts: Vec<PolledConflict>) -> bool {
        self.fingerprint_poll_in_flight = false;
        self.pending_io = self.pending_io.saturating_sub(1);
        let mut changed = false;
        for entry in conflicts {
            if let Some((_, tab)) = self.find_tab_mut(entry.tab_id)
                && tab.path.as_deref() == Some(entry.path.as_path())
                && tab.fingerprint == Some(entry.expected)
                && tab.save_generation == entry.save_generation
                && tab.disk_conflict != Some(entry.conflict)
            {
                tab.disk_conflict = Some(entry.conflict);
                changed = true;
            }
        }
        changed
    }

    pub(super) fn restore_next_recovery(&mut self) {
        let Some(record) = self.recovery_queue.pop_front() else {
            return;
        };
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
                        crate::tr!(
                            "error-open-file",
                            name = record.display_name,
                            reason = err.to_string()
                        ),
                    );
                }
            }
        }
    }

    pub(super) fn discard_next_recovery(&mut self) {
        let Some(record) = self.recovery_queue.pop_front() else {
            return;
        };
        backup::delete_backup(&self.backups_dir, &record.backup_id);
    }

    pub(super) fn defer_next_recovery(&mut self) {
        let _ = self.recovery_queue.pop_front();
    }
}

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
