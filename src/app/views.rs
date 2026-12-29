//! Declarative UI view builders for Blink windows, tabs, folder sidebar,
//! source editor, live preview, search bar, status bar, preferences, and dialogs.

mod chrome;
mod menu_bar;
#[cfg(test)]
pub(crate) mod panes;
#[cfg(not(test))]
mod panes;

use std::{collections::HashMap, path::PathBuf, rc::Rc};

use meridian_toolkit::{
    paint,
    prelude::*,
    style::{self, Scheme},
};

use crate::{
    backup::BackupRecord,
    config::Settings,
    doc::{DiskConflict, SearchState, ViewMode},
    preview::PreviewDoc,
};

use self::chrome::{
    build_folder_search, build_folder_sidebar, build_preferences_dialog, build_recovery_alert,
    build_unsaved_alert, build_window_menu,
};
use self::panes::{build_conflict_banner, build_main_content, build_search_bar};
use super::{
    message::{Msg, PendingClose},
    window::{DocWindow, FolderState},
};

const SEARCH_FIELD_HEIGHT: f32 = 34.0;
const SEARCH_FIELD_RADIUS: f32 = 10.0;
const NARROW_SEARCH_WIDTH: f32 = 600.0;
pub(super) const NARROW_SPLIT_WIDTH: f32 = 640.0;
const TOGGLE_PILL_MIN_WIDTH: f32 = 38.0;
const DROP_HALO_INSET: f32 = 8.0;
const DROP_HALO_SQUARE_RADIUS: f32 = 10.0;

pub(super) enum WindowOverlay {
    Preferences {
        text_font_search: String,
        mono_font_search: String,
    },
    Unsaved(PendingClose),
    Recovery(BackupRecord),
}

pub(super) struct TabMeta {
    pub id: u64,
    pub title: Rc<str>,
    pub modified: bool,
}

/// Snapshot of the single active tab's interactive state.
pub(super) struct ActiveTabSnapshot {
    pub id: u64,
    pub title: Rc<str>,
    pub path: Option<PathBuf>,
    pub modified: bool,
    pub handle: CodeEditorHandle,
    pub highlighter: Rc<dyn SyntaxHighlighter>,
    pub disk_conflict: Option<DiskConflict>,
    pub details_open: Rc<HashMap<usize, bool>>,
    pub details_rev: u64,
    pub search: SearchState,
    pub cursor_line: usize,
    pub cursor_col: usize,
    pub can_undo: bool,
    pub can_redo: bool,
    pub has_selection: bool,
    pub is_empty: bool,
    pub source_scrolled_past_top: bool,
    pub word_count: usize,
    pub char_count: usize,
    pub preview: Option<(Rc<PreviewDoc>, u64)>,
}

/// Lightweight snapshot used to render main and secondary document windows.
pub(super) struct WindowSnapshot {
    pub id: u64,
    pub tabs: Vec<TabMeta>,
    pub subtitles: Rc<[Option<String>]>,
    pub active_tab: usize,
    pub active: Option<ActiveTabSnapshot>,
    pub view_mode: ViewMode,
    pub folder: Option<Rc<FolderState>>,
    pub sidebar_open: bool,
    pub focus_mode: bool,
    pub drop_hover: bool,
    pub taking_tab: bool,
    pub dragged_tab: Option<usize>,
    pub content_width: i32,
    pub page_width: f32,
    pub settings: Rc<Settings>,
    pub window_title: String,
    pub overlays: Vec<WindowOverlay>,
}

impl ActiveTabSnapshot {
    fn from_tab(
        tab: &crate::doc::DocumentTab,
        settings: &Settings,
        dark_mode: bool,
        shows_preview: bool,
    ) -> Self {
        let preview = shows_preview.then(|| {
            tab.ensure_preview(
                dark_mode,
                settings.preview_font_size(),
                settings.optional_text_font(),
                settings.optional_monospace_font(),
            )
        });
        let (word_count, char_count) = tab.word_and_char_counts();
        Self {
            id: tab.id,
            title: tab.title_rc(),
            path: tab.path.clone(),
            modified: tab.is_modified(),
            handle: tab.handle.clone(),
            highlighter: Rc::clone(&tab.highlighter),
            disk_conflict: tab.disk_conflict,
            details_open: Rc::clone(&tab.details_open),
            details_rev: tab.details_rev,
            search: tab.search.clone(),
            cursor_line: tab.cursor_line,
            cursor_col: tab.cursor_col,
            can_undo: tab.handle.can_undo(),
            can_redo: tab.handle.can_redo(),
            has_selection: tab.handle.selection().is_some(),
            is_empty: tab.handle.is_empty(),
            source_scrolled_past_top: tab.handle.scroll_offset().1 > 0.5,
            word_count,
            char_count,
            preview,
        }
    }
}

impl WindowSnapshot {
    pub fn from_window(
        win: &DocWindow,
        settings: &Rc<Settings>,
        dark_mode: bool,
        taking_tab: bool,
        dragged_tab: Option<usize>,
        overlays: Vec<WindowOverlay>,
    ) -> Self {
        let tabs = win
            .tabs
            .iter()
            .map(|tab| TabMeta {
                id: tab.id,
                title: tab.title_rc(),
                modified: tab.is_modified(),
            })
            .collect();
        let active = win.active().map(|tab| {
            ActiveTabSnapshot::from_tab(tab, settings, dark_mode, win.view_mode.shows_preview())
        });
        Self {
            id: win.id,
            tabs,
            subtitles: win.subtitles_snapshot(),
            active_tab: win.active_tab,
            active,
            view_mode: win.view_mode,
            folder: win.folder.as_ref().map(Rc::clone),
            sidebar_open: win.sidebar_open,
            focus_mode: win.focus_mode,
            drop_hover: win.drop_hover,
            taking_tab,
            dragged_tab,
            content_width: win.content_width,
            page_width: if win.page_width > 0.0 {
                win.page_width
            } else {
                win.width
            },
            settings: Rc::clone(settings),
            window_title: win.window_title(),
            overlays,
        }
    }
}

pub(super) fn build_snapshot_body(snapshot: &WindowSnapshot, cx: &Context) -> Body<Msg> {
    build_body_inner(snapshot, cx)
}

fn build_page_chrome(
    win: &WindowSnapshot,
    active_tab: Option<&ActiveTabSnapshot>,
    content: View<Msg>,
    top_clearance: f32,
    pinned: Option<View<Msg>>,
) -> Page<Msg> {
    let has_pinned = pinned.is_some();
    let pinned_block = pinned.map(|view| {
        view.margin(Insets {
            top: top_clearance,
            ..Insets::default()
        })
    });
    let body: View<Msg> = col![..pinned_block, content.expand()].expand().into();
    let mut page = attach_page_toolbar(
        Page::new(body).under_toolbar().key("editor"),
        win,
        active_tab,
    );
    if has_pinned {
        page = page.scrolled_past_top(false);
    } else if win.view_mode == ViewMode::Split && win.page_width < NARROW_SPLIT_WIDTH {
        page = page.scrolled_past_top(active_tab.is_some_and(|t| t.source_scrolled_past_top));
    }
    if let Some(tab) = active_tab {
        page = page.title(tab.title.to_string());
    }
    page
}

fn attach_page_toolbar(
    page: Page<Msg>,
    win: &WindowSnapshot,
    active_tab: Option<&ActiveTabSnapshot>,
) -> Page<Msg> {
    let win_id = win.id;
    let mode_switcher = view_switcher(
        [
            crate::tr!("mode-edit"),
            crate::tr!("mode-preview"),
            crate::tr!("mode-split"),
        ],
        win.view_mode.index(),
        move |idx| Msg::SetViewMode(win_id, ViewMode::from_index(idx)),
    );
    let has_tab = active_tab.is_some();
    let search_open = active_tab.is_some_and(|t| t.search.open);
    let (focus_icon, focus_tip) = if win.focus_mode {
        ("view-restore-symbolic", crate::tr!("exit-focus-mode"))
    } else {
        ("view-fullscreen-symbolic", crate::tr!("focus-mode"))
    };
    page.middle(mode_switcher)
        .leading(
            icon_button("document-open-symbolic", crate::tr!("open-document"))
                .on_press(Msg::PromptOpenFile(win_id)),
        )
        .leading(
            icon_button("document-save-symbolic", crate::tr!("save-document"))
                .enabled(has_tab)
                .on_press(Msg::Save(win_id)),
        )
        .action(
            icon_button("edit-find-symbolic", crate::tr!("find"))
                .enabled(has_tab)
                .active(search_open)
                .on_press(if search_open {
                    Msg::CloseSearch(win_id)
                } else {
                    Msg::OpenFind(win_id)
                })
                .key(("find-toggle", win_id)),
        )
        .action(icon_button(focus_icon, focus_tip).on_press(Msg::ToggleFocusMode(win_id)))
        .toolbar_hidden(win.focus_mode)
}

fn build_body_inner(win: &WindowSnapshot, cx: &Context) -> Body<Msg> {
    let dark = cx.style().scheme == Scheme::Dark;
    let win_id = win.id;
    let active_tab = win.active.as_ref();
    let top_clearance = if win.focus_mode {
        0.0
    } else {
        meridian_toolkit::toolbar_height(cx.style().corner_scale)
    };
    let bottom_clearance = cx.bottom_clearance();
    let pinned = build_pinned_chrome(win, active_tab);
    let pane_top = if pinned.is_some() { 0.0 } else { top_clearance };
    let content = wrap_drop_target(
        build_main_content(win, active_tab, dark, pane_top, bottom_clearance),
        win_id,
        win.drop_hover,
        cx,
    );
    let page = build_page_chrome(win, active_tab, content, top_clearance, pinned);
    let active_path = active_tab.and_then(|t| t.path.as_deref());
    let mut body = match &win.folder {
        Some(folder_state) if !win.focus_mode => Body::sidebar(
            build_folder_sidebar(win_id, folder_state, active_path),
            page,
        )
        .sidebar_search(build_folder_search(win_id, &folder_state.search))
        .sidebar_open(win.sidebar_open, Msg::ToggleSidebar(win_id))
        .sidebar_width(210.0, 300.0),
        _ => Body::page(page),
    };

    body = body
        .window_title(win.window_title.clone())
        .menu(build_window_menu(win))
        .menu_bar(menu_bar::build(win))
        .app_menu_preferences(menu_bar::app_menu_preferences())
        .on_close(Msg::RequestCloseWindow(win_id))
        .on_window_change(move |geom| Msg::WindowChanged(win_id, geom));

    if !win.overlays.is_empty() {
        let overlay_views: Vec<View<Msg>> = win
            .overlays
            .iter()
            .map(|overlay| build_overlay_view(overlay, &win.settings))
            .collect();
        body = body.over(overlay_views);
    }

    attach_shortcuts(
        body,
        win_id,
        win.focus_mode,
        active_tab,
        !win.overlays.is_empty(),
        win.sidebar_open && win.folder.as_ref().is_some_and(|f| !f.search.is_empty()),
    )
}

fn build_overlay_view(overlay: &WindowOverlay, settings: &Settings) -> View<Msg> {
    match overlay {
        WindowOverlay::Preferences {
            text_font_search,
            mono_font_search,
        } => build_preferences_dialog(settings, text_font_search, mono_font_search),
        WindowOverlay::Unsaved(pending) => build_unsaved_alert(pending),
        WindowOverlay::Recovery(record) => build_recovery_alert(record),
    }
}

fn wrap_drop_target(
    content: impl IntoView<Msg>,
    win_id: u64,
    drop_hover: bool,
    cx: &Context,
) -> View<Msg> {
    let halo = drop_hover.then(|| drop_halo(cx));
    overlay![content.into(), ..halo]
        .expand()
        .on_placed(move |placed| Msg::PagePlaced(win_id, placed.width))
        .on_drop(move |event| handle_file_drop(win_id, event))
        .into()
}

fn drop_halo(cx: &Context) -> View<Msg> {
    let ws = cx.window_state();
    let halo = empty()
        .expand()
        .background(paint::ACCENT_SOFT)
        .border(2.0, paint::ACCENT)
        .margin(Insets::all(DROP_HALO_INSET))
        .fade_transition(Spring::QUICK)
        .hidden_from_access()
        .key("drop-halo");
    if ws.fullscreen || ws.maximized {
        halo.radius(DROP_HALO_SQUARE_RADIUS)
    } else {
        halo.radius_within(style::WINDOW_RADIUS, DROP_HALO_INSET)
    }
}

fn handle_file_drop(win_id: u64, event: DropEvent) -> Option<Msg> {
    match event.phase {
        DropPhase::Over if event.carried == DragData::Files => Some(Msg::DropHover(win_id, true)),
        DropPhase::Dropped(DropData::Files(uris)) => Some(Msg::DropFiles(win_id, uris)),
        DropPhase::Left | DropPhase::Dropped(_) => Some(Msg::DropHover(win_id, false)),
        DropPhase::Over => None,
    }
}

fn attach_shortcuts(
    mut body: Body<Msg>,
    win_id: u64,
    focus_mode: bool,
    active_tab: Option<&ActiveTabSnapshot>,
    has_modal_overlay: bool,
    has_folder_search: bool,
) -> Body<Msg> {
    body = body
        .shortcut("<Control>n", Msg::NewTab(win_id))
        .shortcut("<Control>w", Msg::CloseActiveTab(win_id))
        .shortcut("<Control>o", Msg::PromptOpenFile(win_id))
        .shortcut("<Control><Shift>o", Msg::PromptOpenFolder(win_id))
        .shortcut("<Control>s", Msg::Save(win_id))
        .shortcut("<Control><Shift>s", Msg::PromptSaveAs(win_id))
        .shortcut("<Control>f", Msg::OpenFind(win_id))
        .shortcut("<Control>h", Msg::OpenReplace(win_id))
        .shortcut("<Control>g", Msg::FindNext(win_id))
        .shortcut("<Control><Shift>g", Msg::FindPrev(win_id))
        .shortcut("<Control>b", Msg::FormatBold(win_id))
        .shortcut("<Control>i", Msg::FormatItalic(win_id))
        .shortcut("<Control>k", Msg::FormatLink(win_id))
        .shortcut("<Control>1", Msg::SetViewMode(win_id, ViewMode::Source))
        .shortcut("<Control>2", Msg::SetViewMode(win_id, ViewMode::Preview))
        .shortcut("<Control>3", Msg::SetViewMode(win_id, ViewMode::Split))
        .shortcut("<Control>Tab", Msg::StepTab(win_id, 1))
        .shortcut("<Control><Shift>Tab", Msg::StepTab(win_id, -1))
        .shortcut("<Control>Page_Down", Msg::StepTab(win_id, 1))
        .shortcut("<Control>Page_Up", Msg::StepTab(win_id, -1))
        .shortcut("<Control>plus", Msg::ZoomIn)
        .shortcut("<Control>equal", Msg::ZoomIn)
        .shortcut("<Control>minus", Msg::ZoomOut)
        .shortcut("<Control>0", Msg::ZoomReset)
        .shortcut("<Control>comma", Msg::OpenPreferences)
        .shortcut("F11", Msg::ToggleFocusMode(win_id));

    if !has_modal_overlay {
        if active_tab.is_some_and(|t| t.search.open) {
            body = body.shortcut("Escape", Msg::CloseSearch(win_id));
        } else if focus_mode {
            body = body.shortcut("Escape", Msg::ExitFocusMode(win_id));
        } else if has_folder_search {
            body = body.shortcut("Escape", Msg::FolderSearchChanged(win_id, String::new()));
        }
    }
    body
}

fn build_tab_bar_row(win: &WindowSnapshot) -> View<Msg> {
    let win_id = win.id;
    let tab_count = win.tabs.len();
    let items: Vec<TabItem<Msg>> = win
        .tabs
        .iter()
        .enumerate()
        .map(|(idx, tab)| {
            let mut item = TabItem::new(tab.title.as_ref())
                .modified(tab.modified)
                .key(tab.id);
            if let Some(Some(sub)) = win.subtitles.get(idx) {
                item = item.subtitle(sub.clone());
            }
            item
        })
        .collect();
    let bar = tab_bar_items(
        items,
        win.active_tab,
        move |idx| Msg::SelectTab(win_id, idx),
        move |idx| Msg::CloseTab(win_id, idx),
    )
    .on_new_tab(Msg::NewTab(win_id))
    .on_move(
        move |idx, phase| Msg::DragTab(win_id, idx, phase),
        move |idx| Msg::TabOver(win_id, idx),
    )
    .dragged(win.dragged_tab)
    .on_detach(|_| Msg::DetachTab)
    .tab_menu(move |idx| {
        vec![
            vec![
                MenuItem::new(
                    crate::tr!("move-to-new-window"),
                    Msg::MoveTabToNewWindow(win_id, idx),
                )
                .enabled(tab_count > 1),
            ],
            vec![
                MenuItem::new(
                    crate::tr!("close-other-tabs"),
                    Msg::CloseOtherTabs(win_id, idx),
                )
                .enabled(tab_count > 1),
                MenuItem::new(crate::tr!("close-tab"), Msg::CloseTab(win_id, idx)),
            ],
        ]
    });
    col![bar]
        .margin(Insets {
            top: 2.0,
            right: 10.0,
            bottom: 2.0,
            left: 0.0,
        })
        .expand_width()
        .into()
}

fn build_pinned_chrome(
    win: &WindowSnapshot,
    active_tab: Option<&ActiveTabSnapshot>,
) -> Option<View<Msg>> {
    let mut rows: Vec<View<Msg>> = Vec::new();
    if !win.focus_mode && (win.tabs.len() > 1 || win.taking_tab) {
        rows.push(build_tab_bar_row(win));
    }
    if let Some(tab) = active_tab {
        if let Some(conflict) = tab.disk_conflict {
            rows.push(build_conflict_banner(
                win.id,
                tab.id,
                &tab.title,
                conflict,
                win.page_width,
            ));
        }
        if tab.search.open {
            rows.push(build_search_bar(win.id, tab, win.view_mode, win.page_width));
        }
    }
    (!rows.is_empty()).then(|| column(rows).spacing(4.0).expand_width().into())
}
