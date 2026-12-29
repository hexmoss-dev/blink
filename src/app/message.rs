use std::{fmt, path::PathBuf};

use meridian_toolkit::prelude::*;

use crate::{
    conflict::FileFingerprint,
    doc::{DiskConflict, ViewMode},
    folder,
};

/// Pending unsaved-changes confirmation target.
#[derive(Debug, Clone)]
pub enum PendingClose {
    Tab { win: u64, tab_id: u64, name: String },
    Window { win: u64, names: Vec<String> },
}

/// Follow-up close action resumed once Save As completes for an untitled tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PendingAfterSave {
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

/// Target resolved off the UI thread while preserving the caller's open order.
#[derive(Debug, Clone)]
pub enum ClassifiedTarget {
    Folder(PathBuf),
    File {
        path: PathBuf,
        canonical: Option<PathBuf>,
        result: Result<(String, Option<FileFingerprint>), FileOpenError>,
    },
}

/// External disk conflict paired with the tab snapshot captured when polling started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolledConflict {
    pub tab_id: u64,
    pub path: PathBuf,
    pub expected: FileFingerprint,
    pub save_generation: u64,
    pub conflict: DiskConflict,
}

/// Failure reported when scanning a folder for the sidebar.
#[derive(Clone, Debug)]
pub enum FolderOpenError {
    Missing,
    Unreadable(String),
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
    PagePlaced(u64, f32),
    #[cfg(test)]
    Noop,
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
    PortalError(u64, String),
    TargetsClassified(u64, Vec<ClassifiedTarget>),
    OpenFilePath(u64, PathBuf, bool),
    FileOpened {
        win_id: u64,
        path: PathBuf,
        canonical: Option<PathBuf>,
        force_new_window: bool,
        result: Result<(String, Option<FileFingerprint>), FileOpenError>,
    },
    OpenFolderPath(u64, PathBuf),
    FolderScanned {
        win_id: u64,
        root: PathBuf,
        result: Result<folder::Listing, FolderOpenError>,
        refresh_only: bool,
    },
    Save(u64),
    PromptSaveAs(u64),
    SaveAsChosen(u64, u64, PathBuf),
    SaveAsCanceled(u64),
    SaveFinished {
        win_id: u64,
        tab_id: u64,
        path: PathBuf,
        canonical: Option<PathBuf>,
        fallback_name: String,
        saved_version: u64,
        generation: u64,
        result: Result<(Option<FileFingerprint>, String), String>,
    },
    ReloadFromDisk(u64),
    FileReloaded {
        win_id: u64,
        tab_id: u64,
        path: PathBuf,
        result: Result<(String, Option<FileFingerprint>), FileOpenError>,
    },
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
    BackupFinished {
        tab_id: u64,
        hash: u64,
        ok: bool,
    },
    PollFingerprints,
    FingerprintsPolled(Vec<PolledConflict>),
    FlushSettingsSave,
    SettingsSaved(Result<(), SettingsSaveError>),

    // Exports
    PromptExportHtml(u64),
    PromptExportPdf(u64),
    ExportHtmlChosen(u64, u64, PathBuf),
    ExportPdfChosen(u64, u64, PathBuf),
    ExportFinished(u64, Result<String, ExportError>),

    // Editor & preview interactions
    BufferChanged(u64, u64),
    FlushPreview(u64),
    CursorMoved(u64),
    SourceScrolled(u64, u64, bool),
    FormatBold(u64),
    FormatItalic(u64),
    FormatLink(u64),
    Undo(u64),
    Redo(u64),
    Cut(u64),
    Copy(u64),
    RequestPaste(u64),
    Pasted(u64, u64, Option<String>),
    SelectAll(u64),
    ToggleTask(u64, u64, usize, u64),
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

#[derive(Clone, Debug)]
pub enum FileOpenError {
    TooLarge,
    Io(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsSaveError {
    Io(String),
}

impl fmt::Display for SettingsSaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for SettingsSaveError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExportError {
    PdfRender(String),
    Write(String),
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PdfRender(reason) | Self::Write(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for ExportError {}

#[derive(Clone, Debug)]
pub enum AutosaveResult {
    Saved(Option<FileFingerprint>),
    Conflict,
    Deleted,
    Failed(String),
}

pub(super) enum Dispatch {
    Handled(bool),
    Unhandled(Msg),
}
