//! Declarative UI view builders for Blink windows, tabs, folder sidebar,
//! source editor, live preview, search bar, status bar, preferences, and dialogs.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
};

use meridian_toolkit::{
    paint,
    prelude::*,
    style::{self, DIM, Scheme},
};

use crate::{
    backup::BackupRecord,
    config::{self, Settings},
    doc::{DiskConflict, SearchState, ViewMode},
    folder,
    preview::{PreviewDoc, PreviewSearch, PreviewViewOpts, render_preview},
};

use super::{DocWindow, FolderState, Msg, PendingClose};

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

fn build_conflict_banner(
    win_id: u64,
    tab_id: u64,
    title: &str,
    conflict: DiskConflict,
    window_width: f32,
) -> View<Msg> {
    match conflict {
        DiskConflict::ModifiedExternally => {
            let msg = crate::tr!("conflict-banner-modified", name = title.to_owned());
            let text = label(msg)
                .wrap()
                .align(Align::Start, Align::Center)
                .expand_width();
            let reload = button(crate::tr!("reload")).on_press(Msg::ReloadFromDisk(win_id));
            let overwrite = button(crate::tr!("overwrite"))
                .destructive()
                .on_press(Msg::OverwriteDisk(win_id));
            let save_as = button(crate::tr!("save-as")).on_press(Msg::PromptSaveAs(win_id));
            let body: View<Msg> = if window_width < NARROW_SEARCH_WIDTH {
                col![
                    text,
                    row![empty().expand_width(), reload, overwrite, save_as].spacing(8.0)
                ]
                .spacing(8.0)
                .expand_width()
                .into()
            } else {
                row![text, reload, overwrite, save_as]
                    .spacing(8.0)
                    .align(Align::Fill, Align::Center)
                    .expand_width()
                    .into()
            };
            col![body]
                .padding(Insets::xy(14.0, 8.0))
                .background(paint::WARNING.opacity(0.22))
                .radius(10.0)
                .margin(Insets::x(10.0))
                .expand_width()
                .role(Role::Group)
                .key(("conflict-banner", win_id, tab_id))
                .into()
        }
        DiskConflict::DeletedOnDisk => banner(crate::tr!(
            "conflict-banner-deleted",
            name = title.to_owned()
        ))
        .warning()
        .action(crate::tr!("save"), Msg::OverwriteDisk(win_id))
        .margin(Insets::x(10.0))
        .key(("conflict-banner", win_id, tab_id))
        .into(),
    }
}

fn build_search_bar(
    win_id: u64,
    tab: &ActiveTabSnapshot,
    view_mode: ViewMode,
    window_width: f32,
) -> View<Msg> {
    let narrow = window_width < NARROW_SEARCH_WIDTH;
    let has_matches = tab.search.total_for(view_mode) > 0;
    let mut rows = build_find_rows(win_id, tab, view_mode, has_matches, narrow);
    if tab.search.replace_open && view_mode.shows_source() {
        rows.extend(build_replace_rows(win_id, tab, has_matches, narrow));
    }

    column(rows)
        .spacing(6.0)
        .padding(Insets::xy(12.0, 8.0))
        .background(paint::CARD)
        .border(1.0, paint::CARD_RIM)
        .radius(10.0)
        .margin(Insets::x(10.0))
        .expand_width()
        .key(("search-bar", win_id))
        .into()
}

fn build_find_entry_pill(win_id: u64, query: &str, narrow: bool) -> View<Msg> {
    let min_entry_w = if narrow { 100.0 } else { 180.0 };
    search_entry(query, crate::tr!("search-placeholder"), move |q| {
        Msg::SearchQueryChanged(win_id, q)
    })
    .on_submit(Msg::FindNext(win_id))
    .min_size(min_entry_w, SEARCH_FIELD_HEIGHT)
    .expand_width()
    .key(("find-entry", win_id))
    .into()
}

fn build_find_rows(
    win_id: u64,
    tab: &ActiveTabSnapshot,
    view_mode: ViewMode,
    has_matches: bool,
    narrow: bool,
) -> Vec<View<Msg>> {
    let find_pill = build_find_entry_pill(win_id, &tab.search.query, narrow);
    let status = tab.search.status_text(view_mode);
    let status_view: Option<View<Msg>> = (!status.is_empty()).then(|| {
        label(status)
            .font(Font::SMALL)
            .opacity(DIM)
            .align(Align::Center, Align::Center)
            .into()
    });
    let case_tip = crate::tr!("case-sensitive");
    let case_btn = button(crate::tr!("match-case-label"))
        .flat()
        .small()
        .min_size(TOGGLE_PILL_MIN_WIDTH, 28.0)
        .tooltip(case_tip.clone())
        .accessible_name(case_tip)
        .active(tab.search.case_sensitive)
        .on_press(Msg::ToggleCaseSensitive(win_id));
    let prev_btn = icon_button("go-up-symbolic", crate::tr!("previous-match"))
        .flat()
        .small()
        .enabled(has_matches)
        .on_press(Msg::FindPrev(win_id));
    let next_btn = icon_button("go-down-symbolic", crate::tr!("next-match"))
        .flat()
        .small()
        .enabled(has_matches)
        .on_press(Msg::FindNext(win_id));
    let replace_toggle = view_mode.shows_source().then(|| {
        icon_button("edit-find-replace-symbolic", crate::tr!("find-replace"))
            .flat()
            .small()
            .active(tab.search.replace_open)
            .on_press(Msg::ToggleReplace(win_id))
    });
    let close_btn = icon_button("window-close-symbolic", crate::tr!("close-search"))
        .flat()
        .small()
        .on_press(Msg::CloseSearch(win_id));

    if narrow {
        vec![
            row![find_pill, prev_btn, next_btn, close_btn]
                .spacing(6.0)
                .align(Align::Fill, Align::Center)
                .into(),
            row![
                ..status_view,
                empty().expand_width(),
                case_btn,
                ..replace_toggle
            ]
            .spacing(6.0)
            .align(Align::Fill, Align::Center)
            .into(),
        ]
    } else {
        vec![
            row![
                find_pill,
                ..status_view,
                prev_btn,
                next_btn,
                case_btn,
                ..replace_toggle,
                close_btn,
            ]
            .spacing(6.0)
            .align(Align::Fill, Align::Center)
            .into(),
        ]
    }
}

fn build_replace_rows(
    win_id: u64,
    tab: &ActiveTabSnapshot,
    has_matches: bool,
    narrow: bool,
) -> Vec<View<Msg>> {
    let min_entry_w = if narrow { 100.0 } else { 180.0 };
    let replace_entry = entry(&tab.search.replacement)
        .placeholder(crate::tr!("replace-placeholder"))
        .on_input(move |text| Msg::ReplaceTextChanged(win_id, text))
        .on_submit(Msg::ReplaceOne(win_id))
        .accessible_name(crate::tr!("replace-placeholder"))
        .align(Align::Fill, Align::Center)
        .margin(Insets::x(10.0))
        .key(("replace-entry", win_id));
    let replace_pill = overlay![replace_entry]
        .min_size(min_entry_w, SEARCH_FIELD_HEIGHT)
        .radius(SEARCH_FIELD_RADIUS)
        .clip()
        .background(paint::CONTROL)
        .focus_within()
        .expand_width();
    let replace_one = button(crate::tr!("replace"))
        .flat()
        .small()
        .enabled(has_matches)
        .on_press(Msg::ReplaceOne(win_id));
    let replace_all = button(crate::tr!("replace-all"))
        .flat()
        .small()
        .enabled(has_matches)
        .on_press(Msg::ReplaceAll(win_id));
    if narrow {
        vec![
            row![replace_pill].align(Align::Fill, Align::Center).into(),
            row![empty().expand_width(), replace_one, replace_all]
                .spacing(6.0)
                .align(Align::Fill, Align::Center)
                .into(),
        ]
    } else {
        vec![
            row![replace_pill, replace_one, replace_all]
                .spacing(6.0)
                .align(Align::Fill, Align::Center)
                .into(),
        ]
    }
}

fn build_main_content(
    win: &WindowSnapshot,
    active_tab: Option<&ActiveTabSnapshot>,
    dark_mode: bool,
    top_inset: f32,
    bottom_clearance: f32,
) -> View<Msg> {
    let Some(tab) = active_tab else {
        return empty_state("text-x-generic-symbolic", crate::tr!("no-document-open"))
            .description(crate::tr!("pick-file-sidebar"))
            .margin(Insets {
                top: top_inset,
                bottom: bottom_clearance,
                ..Insets::default()
            })
            .expand()
            .into();
    };

    let pane_bottom = if win.focus_mode {
        bottom_clearance
    } else {
        0.0
    };
    let pane: View<Msg> = match win.view_mode {
        ViewMode::Source => build_source_pane(win, tab, top_inset, pane_bottom),
        ViewMode::Preview => build_preview_pane(win, tab, dark_mode, top_inset, pane_bottom),
        ViewMode::Split => build_split_panes(win, tab, dark_mode, top_inset, pane_bottom),
    };

    if win.focus_mode {
        return pane;
    }

    let show_doc_title = win.tabs.len() == 1;
    let mut status_bar = build_status_bar(tab, win.view_mode, show_doc_title, win.page_width);
    if bottom_clearance > 0.0 {
        status_bar = status_bar.margin(Insets {
            bottom: bottom_clearance,
            ..Insets::default()
        });
    }
    col![pane.expand(), status_bar]
        .align(Align::Fill, Align::Fill)
        .expand()
        .into()
}

fn build_split_panes(
    win: &WindowSnapshot,
    tab: &ActiveTabSnapshot,
    dark_mode: bool,
    top_inset: f32,
    bottom_inset: f32,
) -> View<Msg> {
    let stacked = win.page_width < NARROW_SPLIT_WIDTH;
    let source_bottom = if stacked { 0.0 } else { bottom_inset };
    let preview_top = if stacked { 0.0 } else { top_inset };
    let active_bar = empty()
        .min_size(0.0, 2.0)
        .background(paint::ACCENT.opacity(0.65))
        .radius(1.0)
        .align(Align::Fill, Align::End)
        .margin(Insets {
            left: 16.0,
            right: 16.0,
            bottom: 2.0,
            ..Insets::default()
        })
        .hidden_from_access()
        .key("active-pane-indicator");
    let source = overlay![
        build_source_pane(win, tab, top_inset, source_bottom).expand(),
        active_bar
    ]
    .expand()
    .clip();
    #[cfg(test)]
    let source = source.on_placed(|placed| {
        LAST_SOURCE_PLACED.with(|c| c.set((placed.width, placed.height)));
        Msg::Noop
    });
    let preview = build_preview_pane(win, tab, dark_mode, preview_top, bottom_inset)
        .expand()
        .clip();
    let (panes, divider) = split_pane_layout(stacked, source.into(), preview, top_inset);
    overlay![panes, divider]
        .align(Align::Fill, Align::Fill)
        .expand()
        .into()
}

fn split_pane_layout(
    stacked: bool,
    source: View<Msg>,
    preview: View<Msg>,
    top_inset: f32,
) -> (View<Msg>, View<Msg>) {
    if stacked {
        let panes = col![source, preview]
            .spacing(1.0)
            .homogeneous()
            .align(Align::Fill, Align::Fill)
            .expand()
            .into();
        let divider = empty()
            .min_size(0.0, 1.0)
            .background(Paint::Foreground(style::LINE))
            .align(Align::Fill, Align::Center)
            .hidden_from_access()
            .key("split-divider");
        (panes, divider)
    } else {
        let panes = row![source, preview]
            .spacing(1.0)
            .homogeneous()
            .align(Align::Fill, Align::Fill)
            .expand()
            .into();
        let divider = empty()
            .min_size(1.0, 0.0)
            .background(Paint::Foreground(style::LINE))
            .margin(Insets {
                top: top_inset,
                ..Insets::default()
            })
            .align(Align::Center, Align::Fill)
            .hidden_from_access()
            .key("split-divider");
        (panes, divider)
    }
}

fn build_source_pane(
    win: &WindowSnapshot,
    tab: &ActiveTabSnapshot,
    top_inset: f32,
    bottom_inset: f32,
) -> View<Msg> {
    let win_id = win.id;
    let tab_id = tab.id;
    let editor = code_editor(&tab.handle)
        .highlighter_rc(Rc::clone(&tab.highlighter))
        .show_line_numbers(win.settings.show_line_numbers)
        .shade_alternate_lines(win.settings.shade_alternate_lines)
        .highlight_current_line(win.settings.highlight_current_line)
        .word_wrap(win.settings.wrap_text)
        .tab_width(win.settings.tab_width)
        .font_family(win.settings.optional_monospace_font().map(str::to_owned))
        .font_size(win.settings.editor_font_size())
        .scroll_insets(top_inset, bottom_inset)
        .highlights(tab.search.source_matches.clone(), tab.search.source_active)
        .on_change(move |_| Msg::BufferChanged(win_id, tab_id))
        .on_cursor(move |_| Msg::CursorMoved(tab_id))
        .on_scroll(move |_, y| Msg::SourceScrolled(win_id, tab_id, y > 0.5))
        .key(("editor", tab_id));
    #[cfg(test)]
    let editor = editor.on_placed(|placed| {
        LAST_EDITOR_PLACED.with(|c| c.set(placed.width));
        Msg::Noop
    });

    if win.view_mode == ViewMode::Source {
        let width = win.content_width as f32;
        editor
            .clamp(width, width)
            .align(Align::Fill, Align::Fill)
            .expand()
            .into()
    } else {
        editor.expand().into()
    }
}

struct PreviewMemo {
    win_id: u64,
    tab_id: u64,
    doc: Rc<PreviewDoc>,
    buffer_version: u64,
    dark_mode: bool,
    font_size_bits: u32,
    content_width_bits: u32,
    text_font: Option<String>,
    monospace_font: Option<String>,
    details_rev: u64,
    details_open: Rc<HashMap<usize, bool>>,
    search: Rc<PreviewSearch>,
    active_match: Option<usize>,
}

impl PartialEq for PreviewMemo {
    fn eq(&self, other: &Self) -> bool {
        self.win_id == other.win_id
            && self.tab_id == other.tab_id
            && Rc::ptr_eq(&self.doc, &other.doc)
            && self.buffer_version == other.buffer_version
            && self.dark_mode == other.dark_mode
            && self.font_size_bits == other.font_size_bits
            && self.content_width_bits == other.content_width_bits
            && self.text_font == other.text_font
            && self.monospace_font == other.monospace_font
            && self.details_rev == other.details_rev
            && Rc::ptr_eq(&self.search, &other.search)
            && self.active_match == other.active_match
    }
}

#[cfg(test)]
thread_local! {
    static PREVIEW_RENDERS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static LAST_SOURCE_PLACED: std::cell::Cell<(f32, f32)> = const { std::cell::Cell::new((0.0, 0.0)) };
    static LAST_PREVIEW_PLACED: std::cell::Cell<(f32, f32)> = const { std::cell::Cell::new((0.0, 0.0)) };
    static LAST_EDITOR_PLACED: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
    static LAST_PREVIEW_COLUMN_PLACED: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
}

#[cfg(test)]
pub(crate) fn preview_render_count() -> usize {
    PREVIEW_RENDERS.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(crate) fn last_split_pane_sizes() -> ((f32, f32), (f32, f32)) {
    (
        LAST_SOURCE_PLACED.with(std::cell::Cell::get),
        LAST_PREVIEW_PLACED.with(std::cell::Cell::get),
    )
}

#[cfg(test)]
pub(crate) fn last_content_column_widths() -> (f32, f32) {
    (
        LAST_EDITOR_PLACED.with(std::cell::Cell::get),
        LAST_PREVIEW_COLUMN_PLACED.with(std::cell::Cell::get),
    )
}

fn render_memoized_preview(data: &PreviewMemo) -> View<Msg> {
    #[cfg(test)]
    PREVIEW_RENDERS.with(|c| c.set(c.get().saturating_add(1)));
    let win_id = data.win_id;
    let tab_id = data.tab_id;
    let buffer_version = data.buffer_version;
    let opts = PreviewViewOpts {
        tab_id,
        dark_mode: data.dark_mode,
        font_size: f32::from_bits(data.font_size_bits),
        content_width: f32::from_bits(data.content_width_bits),
        text_font: data.text_font.as_deref(),
        monospace_font: data.monospace_font.as_deref(),
        details_open: &data.details_open,
        search: &data.search,
        active_match: data.active_match,
        on_link: Rc::new(move |href| Msg::PreviewLink(win_id, href)),
        on_toggle_task: Rc::new(move |offset| {
            Msg::ToggleTask(win_id, tab_id, offset, buffer_version)
        }),
        on_toggle_details: Rc::new(move |id, next_open| {
            Msg::ToggleDetails(win_id, tab_id, id, next_open)
        }),
        on_copy_code: Rc::new(move |rich_id| Msg::CopyCode(win_id, tab_id, rich_id)),
    };
    let view = render_preview(&data.doc, &opts);
    #[cfg(test)]
    let view = view.on_placed(|placed| {
        LAST_PREVIEW_COLUMN_PLACED.with(|c| c.set(placed.width));
        Msg::Noop
    });
    view
}

fn build_preview_pane(
    win: &WindowSnapshot,
    tab: &ActiveTabSnapshot,
    dark_mode: bool,
    top_inset: f32,
    bottom_inset: f32,
) -> View<Msg> {
    let win_id = win.id;
    let tab_id = tab.id;
    let rendered = match &tab.preview {
        Some((doc, buffer_version)) => memo(
            PreviewMemo {
                win_id,
                tab_id,
                doc: Rc::clone(doc),
                buffer_version: *buffer_version,
                dark_mode,
                font_size_bits: win.settings.preview_font_size().to_bits(),
                content_width_bits: (win.content_width as f32).to_bits(),
                text_font: win.settings.optional_text_font().map(str::to_owned),
                monospace_font: win.settings.optional_monospace_font().map(str::to_owned),
                details_rev: tab.details_rev,
                details_open: Rc::clone(&tab.details_open),
                search: Rc::clone(&tab.search.preview_search),
                active_match: tab.search.preview_active,
            },
            render_memoized_preview,
        ),
        None => empty(),
    };
    let pane = scroll(Axis::Down, rendered)
        .scroll_insets(top_inset, bottom_inset)
        .expand();
    #[cfg(test)]
    let pane = pane.on_placed(|placed| {
        LAST_PREVIEW_PLACED.with(|c| c.set((placed.width, placed.height)));
        Msg::Noop
    });
    pane.key(("preview-scroll", tab_id)).into()
}

fn build_status_bar(
    tab: &ActiveTabSnapshot,
    view_mode: ViewMode,
    show_doc_title: bool,
    window_width: f32,
) -> View<Msg> {
    let narrow = window_width < 520.0;
    let words = crate::tr!("word-count", count = tab.word_count);
    let chars = crate::tr!("char-count", count = tab.char_count);
    let stats = if narrow {
        words
    } else {
        format!("{words} · {chars}")
    };
    let doc_label: Option<View<Msg>> = show_doc_title.then(|| {
        let caption = if tab.modified {
            format!("• {}", tab.title)
        } else {
            tab.title.to_string()
        };
        label(caption)
            .font(Font::SMALL.bold())
            .ellipsize()
            .opacity(if tab.modified { 0.92 } else { DIM })
            .align(Align::Start, Align::Center)
            .into()
    });
    let cursor_label: Option<View<Msg>> = view_mode.shows_source().then(|| {
        let pos = crate::tr!(
            "cursor-position",
            line = tab.cursor_line,
            col = tab.cursor_col
        );
        label(pos)
            .font(Font::SMALL.tabular())
            .opacity(DIM)
            .align(Align::End, Align::Center)
            .into()
    });
    let bar = row![
        ..doc_label,
        label(stats)
            .font(Font::SMALL.tabular())
            .opacity(DIM)
            .align(Align::Start, Align::Center),
        empty().expand_width(),
        ..cursor_label,
    ]
    .spacing(12.0)
    .padding(Insets::xy(16.0, 5.0))
    .background(Paint::Foreground(0.03));

    col![
        empty()
            .min_size(0.0, 1.0)
            .background(Paint::Foreground(style::LINE))
            .expand_width()
            .hidden_from_access(),
        bar,
    ]
    .expand_width()
    .into()
}

fn build_folder_search(win_id: u64, query: &str) -> View<Msg> {
    search_entry(query, crate::tr!("search-files"), move |query| {
        Msg::FolderSearchChanged(win_id, query)
    })
    .key(("folder-search", win_id))
    .into()
}

fn build_folder_sidebar(
    win_id: u64,
    folder_state: &FolderState,
    active_path: Option<&Path>,
) -> View<Msg> {
    let header = label(folder_state.name())
        .font(Font::HEADING)
        .ellipsize()
        .align(Align::Start, Align::Center)
        .margin(Insets::xy(12.0, 8.0));

    let shown = folder_state.shown_entries();
    let mut items: Vec<View<Msg>> = vec![header.into()];
    if folder_state.listing.entries.is_empty() {
        items.push(
            empty_state("folder-symbolic", crate::tr!("no-markdown-files"))
                .description(crate::tr!("no-markdown-files-desc"))
                .into(),
        );
    } else if shown.is_empty() {
        items.push(
            empty_state("edit-find-symbolic", crate::tr!("no-results-found"))
                .description(crate::tr!("try-different-search"))
                .into(),
        );
    } else {
        let mut rows = Vec::new();
        collect_folder_rows(win_id, shown, 0, folder_state, active_path, &mut rows);
        items.push(column(rows).spacing(2.0).margin(Insets::x(6.0)).into());
    }
    if folder_state.listing.truncated {
        items.push(
            label(crate::tr!("folder-truncated", count = folder::MAX_FILES))
                .font(Font::SMALL)
                .opacity(DIM)
                .wrap()
                .margin(Insets::xy(12.0, 6.0))
                .into(),
        );
    }

    scroll(
        Axis::Down,
        column(items).spacing(4.0).margin(Insets {
            bottom: 6.0,
            ..Insets::default()
        }),
    )
    .expand()
    .into()
}

fn collect_folder_rows(
    win_id: u64,
    entries: &[folder::Entry],
    depth: usize,
    state: &FolderState,
    active_path: Option<&Path>,
    out: &mut Vec<View<Msg>>,
) {
    let indent = (depth as f32) * 14.0;
    for entry in entries {
        if let Some(children) = &entry.children {
            let collapsed = state.collapsed.contains(&entry.path) && state.search.trim().is_empty();
            let chevron = if collapsed {
                "pan-end-symbolic"
            } else {
                "pan-down-symbolic"
            };
            let folder_row = row![
                icon(chevron, 12.0).align(Align::Center, Align::Center),
                icon("folder-symbolic", 14.0).align(Align::Center, Align::Center),
                label(entry.name.clone())
                    .font(Font::BODY.bold())
                    .ellipsize()
                    .align(Align::Start, Align::Center)
                    .expand_width(),
            ]
            .spacing(6.0)
            .min_size(0.0, 40.0)
            .padding(Insets::new(5.0, 10.0, 5.0, 8.0 + indent))
            .radius(8.0)
            .hover_background(paint::ROW_HOVER)
            .on_press(Msg::ToggleFolderNode(win_id, entry.path.clone()))
            .role(Role::Button)
            .accessible_name(entry.name.clone())
            .key(("folder-dir", entry.path.clone()));
            out.push(folder_row.into());
            if !collapsed {
                collect_folder_rows(win_id, children, depth + 1, state, active_path, out);
            }
        } else {
            let is_active = active_path == Some(entry.path.as_path());
            let path = entry.path.clone();
            let path_menu = entry.path.clone();
            let file_icon =
                icon("text-x-generic-symbolic", 14.0).align(Align::Center, Align::Center);
            let file_label = label(entry.name.clone())
                .ellipsize()
                .align(Align::Start, Align::Center)
                .expand_width();
            let (file_icon, file_label) = if is_active {
                (
                    file_icon.color(paint::ACCENT_TEXT),
                    file_label.color(paint::ACCENT_TEXT),
                )
            } else {
                (file_icon, file_label)
            };
            let file_row = row![file_icon, file_label]
                .spacing(6.0)
                .min_size(0.0, 40.0)
                .padding(Insets::new(6.0, 10.0, 6.0, 12.0 + indent))
                .radius(8.0)
                .hover_background(paint::ROW_HOVER)
                .on_press(Msg::OpenFilePath(win_id, path, false))
                .context_menu(move || {
                    let p = path_menu.clone();
                    menu(vec![vec![
                        MenuItem::new(
                            crate::tr!("open-in-new-window"),
                            Msg::OpenFilePath(win_id, p.clone(), true),
                        ),
                        MenuItem::new(crate::tr!("copy-path"), Msg::CopyPath(win_id, p.clone())),
                        MenuItem::new(crate::tr!("show-in-files"), Msg::ShowInFiles(p)),
                    ]])
                })
                .role(Role::Button)
                .accessible_name(entry.name.clone())
                .key(("folder-file", entry.path.clone()));
            let styled_row: View<Msg> = if is_active {
                file_row.background(paint::ACCENT_SOFT).into()
            } else {
                file_row.into()
            };
            out.push(styled_row);
        }
    }
}

fn build_window_menu(win: &WindowSnapshot) -> Vec<Vec<MenuItem<Msg>>> {
    let win_id = win.id;
    let width_items: Vec<MenuItem<Msg>> = config::CONTENT_WIDTHS
        .iter()
        .map(|&width| {
            MenuItem::new(
                config::content_width_label(width),
                Msg::SetContentWidth(win_id, width),
            )
            .checked(win.content_width == width)
        })
        .collect();

    let has_tab = win.active.is_some();
    let recent_menu = build_recent_submenu(win_id, &win.settings);
    vec![
        vec![
            MenuItem::new(crate::tr!("new-document"), Msg::NewTab(win_id)).shortcut("<Control>n"),
            MenuItem::new(crate::tr!("open-folder"), Msg::PromptOpenFolder(win_id))
                .shortcut("<Control><Shift>o"),
            recent_menu,
        ],
        vec![
            MenuItem::new(crate::tr!("save-as"), Msg::PromptSaveAs(win_id))
                .enabled(has_tab)
                .shortcut("<Control><Shift>s"),
            MenuItem::new(crate::tr!("export-html"), Msg::PromptExportHtml(win_id))
                .enabled(has_tab),
            MenuItem::new(crate::tr!("export-pdf"), Msg::PromptExportPdf(win_id)).enabled(has_tab),
        ],
        vec![
            MenuItem::submenu(crate::tr!("content-width"), vec![width_items]),
            MenuItem::new(crate::tr!("focus-mode"), Msg::ToggleFocusMode(win_id))
                .checked(win.focus_mode)
                .shortcut("F11"),
        ],
        vec![
            MenuItem::new(crate::tr!("preferences"), Msg::OpenPreferences)
                .shortcut("<Control>comma"),
        ],
    ]
}

fn build_recent_submenu(win_id: u64, settings: &Settings) -> MenuItem<Msg> {
    let mut groups: Vec<Vec<MenuItem<Msg>>> = Vec::new();
    if !settings.recent_folders.is_empty() {
        let mut group = vec![MenuItem::heading(crate::tr!("recent-folders"))];
        for path in &settings.recent_folders {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            group.push(MenuItem::new(
                name,
                Msg::OpenFolderPath(win_id, path.clone()),
            ));
        }
        groups.push(group);
    }
    if !settings.recent_files.is_empty() {
        let mut group = vec![MenuItem::heading(crate::tr!("recent-files"))];
        for path in &settings.recent_files {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            group.push(MenuItem::new(
                name,
                Msg::OpenFilePath(win_id, path.clone(), false),
            ));
        }
        groups.push(group);
    }
    if groups.is_empty() {
        groups.push(vec![MenuItem::heading(crate::tr!("no-recent-items"))]);
    }
    MenuItem::submenu(crate::tr!("open-recent"), groups)
}

fn build_preferences_dialog(
    settings: &Settings,
    text_font_search: &str,
    mono_font_search: &str,
) -> View<Msg> {
    let scheme_choices = [
        crate::tr!("style-system"),
        crate::tr!("style-light"),
        crate::tr!("style-dark"),
    ];
    let width_choices: Vec<String> = config::CONTENT_WIDTHS
        .iter()
        .map(|&w| config::content_width_label(w))
        .collect();

    let appearance_section = section(crate::tr!("prefs-appearance")).rows([
        View::from(combo_row(
            crate::tr!("prefs-style"),
            scheme_choices,
            settings.color_scheme.index(),
            Msg::SetColorScheme,
        )),
        View::from(
            combo_row(
                crate::tr!("content-width"),
                width_choices,
                settings.content_width_index(),
                Msg::SetPrefContentWidth,
            )
            .subtitle(crate::tr!("prefs-content-width-desc")),
        ),
        View::from(
            font_picker_row(
                crate::tr!("prefs-text-font"),
                settings.optional_text_font(),
                text_font_search,
                Msg::TextFontSearch,
                Msg::TextFontSelect,
            )
            .subtitle(crate::tr!("prefs-text-font-desc"))
            .system_default_label(crate::tr!("prefs-use-system-font"))
            .on_close(Msg::TextFontSearch(String::new())),
        ),
        View::from(
            font_picker_row(
                crate::tr!("prefs-monospace-font"),
                settings.optional_monospace_font(),
                mono_font_search,
                Msg::MonoFontSearch,
                Msg::MonoFontSelect,
            )
            .subtitle(crate::tr!("prefs-monospace-font-desc"))
            .monospace_only(true)
            .system_default_label(crate::tr!("prefs-use-system-font"))
            .on_close(Msg::MonoFontSearch(String::new())),
        ),
    ]);

    let windows_section = section(crate::tr!("prefs-windows")).rows([switch_row(
        crate::tr!("prefs-open-in-tabs"),
        settings.open_in_tabs,
        Msg::ToggleOpenInTabs,
    )
    .subtitle(crate::tr!("prefs-open-in-tabs-desc"))]);

    let editor_section = section(crate::tr!("prefs-editor")).rows([
        View::from(switch_row(
            crate::tr!("prefs-wrap-text"),
            settings.wrap_text,
            Msg::ToggleWrapText,
        )),
        View::from(switch_row(
            crate::tr!("prefs-line-numbers"),
            settings.show_line_numbers,
            Msg::ToggleLineNumbers,
        )),
        View::from(switch_row(
            crate::tr!("prefs-highlight-current-line"),
            settings.highlight_current_line,
            Msg::ToggleHighlightCurrentLine,
        )),
        View::from(switch_row(
            crate::tr!("prefs-shade-alternate-lines"),
            settings.shade_alternate_lines,
            Msg::ToggleShadeAlternateLines,
        )),
        View::from(spin_row(
            crate::tr!("prefs-tab-width"),
            settings.tab_width as f64,
            Steps::new(1.0, 16.0, 1.0),
            Msg::SetTabWidth,
        )),
    ]);

    settings_dialog(crate::tr!("preferences"), Msg::ClosePreferences)
        .page(
            crate::tr!("prefs-appearance"),
            [appearance_section, windows_section],
        )
        .page(crate::tr!("prefs-editor"), [editor_section])
        .into()
}

fn build_unsaved_alert(pending: &PendingClose) -> View<Msg> {
    let body = match pending {
        PendingClose::Tab { name, .. } => crate::tr!("unsaved-changes-body", name = name.clone()),
        PendingClose::Window { names, .. } if names.len() <= 1 => crate::tr!(
            "unsaved-changes-body",
            name = names.first().cloned().unwrap_or_default()
        ),
        PendingClose::Window { names, .. } => crate::tr!(
            "unsaved-changes-many-body",
            first = names[0].clone(),
            others = names.len() - 1
        ),
    };
    alert(crate::tr!("unsaved-changes-title"))
        .body(body)
        .answer(crate::tr!("cancel"), Answer::Plain, Msg::CancelClose)
        .answer(
            crate::tr!("discard"),
            Answer::Destructive,
            Msg::ConfirmCloseDiscard,
        )
        .answer(crate::tr!("save"), Answer::Suggested, Msg::ConfirmCloseSave)
        .escape(Msg::CancelClose)
        .into()
}

fn build_recovery_alert(record: &BackupRecord) -> View<Msg> {
    alert(crate::tr!("recover-title"))
        .body(crate::tr!(
            "recover-body",
            name = record.display_name.clone()
        ))
        .answer(
            crate::tr!("restore"),
            Answer::Suggested,
            Msg::RestoreRecovery,
        )
        .answer(
            crate::tr!("discard"),
            Answer::Destructive,
            Msg::DiscardRecovery,
        )
        .escape(Msg::DeferRecovery)
        .into()
}
