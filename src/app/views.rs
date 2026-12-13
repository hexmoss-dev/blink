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
    style::{DIM, Scheme},
};

use crate::{
    backup::BackupRecord,
    config::{self, Settings},
    doc::{self, DiskConflict, SearchState, ViewMode},
    folder,
    preview::{PreviewDoc, PreviewViewOpts, render_preview},
};

use super::{DocWindow, FolderState, MAIN_WINDOW, Msg, PendingClose};

const SEARCH_FIELD_HEIGHT: f32 = 34.0;
const SEARCH_FIELD_RADIUS: f32 = 10.0;
const NARROW_SEARCH_WIDTH: f32 = 600.0;
const NARROW_SPLIT_WIDTH: f32 = 640.0;
const TOGGLE_PILL_MIN_WIDTH: f32 = 38.0;

/// Lightweight snapshot used to render secondary [`ExtraWindow`] instances.
pub(super) struct WindowSnapshot {
    pub id: u64,
    pub tabs: Vec<TabSnapshot>,
    pub active_tab: usize,
    pub view_mode: ViewMode,
    pub folder: Option<FolderState>,
    pub sidebar_open: bool,
    pub focus_mode: bool,
    pub content_width: i32,
    pub width: f32,
    pub settings: Settings,
    pub window_title: String,
}

pub(super) struct TabSnapshot {
    pub id: u64,
    pub title: String,
    pub path: Option<PathBuf>,
    pub subtitle: Option<String>,
    pub modified: bool,
    pub handle: CodeEditorHandle,
    pub highlighter: Rc<dyn SyntaxHighlighter>,
    pub disk_conflict: Option<DiskConflict>,
    pub details_open: HashMap<usize, bool>,
    pub search: SearchState,
    pub cursor_line: usize,
    pub cursor_col: usize,
    pub word_count: usize,
    pub char_count: usize,
    pub preview: Option<Rc<PreviewDoc>>,
}

impl WindowSnapshot {
    pub fn from_window(win: &DocWindow, settings: &Settings, dark_mode: bool) -> Self {
        let subtitles = doc::disambiguated_subtitles(&win.tabs);
        let shows_preview = win.view_mode.shows_preview();
        let tabs = win
            .tabs
            .iter()
            .enumerate()
            .zip(subtitles)
            .map(|((idx, tab), subtitle)| {
                let preview = (shows_preview && idx == win.active_tab).then(|| {
                    tab.ensure_preview(
                        dark_mode,
                        settings.preview_font_size(),
                        settings.optional_text_font(),
                        settings.optional_monospace_font(),
                    )
                });
                let (word_count, char_count) = tab.word_and_char_counts();
                TabSnapshot {
                    id: tab.id,
                    title: tab.title(),
                    path: tab.path.clone(),
                    subtitle,
                    modified: tab.is_modified(),
                    handle: tab.handle.clone(),
                    highlighter: Rc::clone(&tab.highlighter),
                    disk_conflict: tab.disk_conflict,
                    details_open: tab.details_open.clone(),
                    search: tab.search.clone(),
                    cursor_line: tab.cursor_line,
                    cursor_col: tab.cursor_col,
                    word_count,
                    char_count,
                    preview,
                }
            })
            .collect();
        Self {
            id: win.id,
            tabs,
            active_tab: win.active_tab,
            view_mode: win.view_mode,
            folder: win.folder.clone(),
            sidebar_open: win.sidebar_open,
            focus_mode: win.focus_mode,
            content_width: win.content_width,
            width: win.width,
            settings: settings.clone(),
            window_title: win.window_title(),
        }
    }
}

pub(super) fn build_window_body(
    win: &DocWindow,
    settings: &Settings,
    cx: &Context,
    is_main: bool,
) -> Body<Msg> {
    let dark = cx.style().scheme == Scheme::Dark;
    let snapshot = WindowSnapshot::from_window(win, settings, dark);
    build_body_inner(&snapshot, cx, is_main)
}

pub(super) fn build_snapshot_body(snapshot: &WindowSnapshot, cx: &Context) -> Body<Msg> {
    build_body_inner(snapshot, cx, false)
}

fn build_body_inner(win: &WindowSnapshot, cx: &Context, is_main: bool) -> Body<Msg> {
    let dark = cx.style().scheme == Scheme::Dark;
    let win_id = win.id;
    let active_tab = win.tabs.get(win.active_tab);

    let mode_switcher = toggle_group(
        [
            Toggle::text(
                crate::tr!("mode-edit"),
                Msg::SetViewMode(win_id, ViewMode::Source),
            )
            .tooltip(crate::tr!("mode-edit-tooltip")),
            Toggle::text(
                crate::tr!("mode-preview"),
                Msg::SetViewMode(win_id, ViewMode::Preview),
            )
            .tooltip(crate::tr!("mode-preview-tooltip")),
            Toggle::text(
                crate::tr!("mode-split"),
                Msg::SetViewMode(win_id, ViewMode::Split),
            )
            .tooltip(crate::tr!("mode-split-tooltip")),
        ],
        Some(win.view_mode.index()),
    );

    let content = build_main_content(win, active_tab, dark);

    let has_tab = active_tab.is_some();
    let mut page = Page::new(content)
        .middle(mode_switcher)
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
                .on_press(Msg::OpenFind(win_id)),
        )
        .action(
            icon_button(
                if win.focus_mode {
                    "view-restore-symbolic"
                } else {
                    "view-fullscreen-symbolic"
                },
                if win.focus_mode {
                    crate::tr!("exit-focus-mode")
                } else {
                    crate::tr!("focus-mode")
                },
            )
            .on_press(Msg::ToggleFocusMode(win_id)),
        )
        .toolbar_hidden(win.focus_mode);

    if let Some(pinned) = build_pinned_chrome(win, active_tab) {
        page = page.pinned(pinned);
    }

    let menu_sections = build_window_menu(win, is_main);
    let active_path = active_tab.and_then(|t| t.path.as_deref());
    let mut body = match &win.folder {
        Some(folder_state) if !win.focus_mode => Body::sidebar(
            build_folder_sidebar(win_id, folder_state, active_path),
            page,
        )
        .sidebar_open(win.sidebar_open, Msg::ToggleSidebar(win_id))
        .sidebar_width(210.0, 300.0),
        _ => Body::page(page),
    };

    body = body
        .window_title(win.window_title.clone())
        .menu(menu_sections)
        .on_close(Msg::RequestCloseWindow(win_id))
        .on_window_change(move |geom| Msg::WindowChanged(win_id, geom));

    attach_shortcuts(body, win_id, win.focus_mode, active_tab)
}

fn attach_shortcuts(
    mut body: Body<Msg>,
    win_id: u64,
    focus_mode: bool,
    active_tab: Option<&TabSnapshot>,
) -> Body<Msg> {
    body = body
        .shortcut("<Control>n", Msg::NewTab(win_id))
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
        .shortcut("F11", Msg::ToggleFocusMode(win_id))
        .shortcut("F9", Msg::ToggleSidebar(win_id));

    if focus_mode {
        body = body.shortcut("Escape", Msg::ExitFocusMode(win_id));
    } else if active_tab.is_some_and(|t| t.search.open) {
        body = body.shortcut("Escape", Msg::CloseSearch(win_id));
    }
    body
}

fn build_pinned_chrome(
    win: &WindowSnapshot,
    active_tab: Option<&TabSnapshot>,
) -> Option<View<Msg>> {
    if win.focus_mode {
        return None;
    }
    let mut rows: Vec<View<Msg>> = Vec::new();
    let win_id = win.id;
    let tab_count = win.tabs.len();

    if tab_count > 1 {
        let items: Vec<TabItem<Msg>> = win
            .tabs
            .iter()
            .map(|tab| {
                let mut item = TabItem::new(tab.title.clone())
                    .modified(tab.modified)
                    .key(tab.id);
                if let Some(sub) = &tab.subtitle {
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
        .auto_hide(true)
        .on_new_tab(Msg::NewTab(win_id))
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
        rows.push(
            col![bar]
                .margin(Insets::xy(10.0, 2.0))
                .expand_width()
                .into(),
        );
    }

    if let Some(tab) = active_tab {
        if let Some(conflict) = tab.disk_conflict {
            rows.push(build_conflict_banner(win_id, &tab.title, conflict));
        }
        if tab.search.open {
            rows.push(build_search_bar(win_id, tab, win.view_mode, win.width));
        }
    }

    if rows.is_empty() {
        None
    } else {
        Some(column(rows).spacing(4.0).expand_width().into())
    }
}

fn build_conflict_banner(win_id: u64, title: &str, conflict: DiskConflict) -> View<Msg> {
    match conflict {
        DiskConflict::ModifiedExternally => {
            let msg = crate::tr!("conflict-banner-modified", name = title.to_owned());
            let reload = button(crate::tr!("reload")).on_press(Msg::ReloadFromDisk(win_id));
            let overwrite = button(crate::tr!("overwrite"))
                .destructive()
                .on_press(Msg::OverwriteDisk(win_id));
            let save_as = button(crate::tr!("save-as")).on_press(Msg::PromptSaveAs(win_id));
            row![
                label(msg)
                    .wrap()
                    .align(Align::Start, Align::Center)
                    .expand_width(),
                reload,
                overwrite,
                save_as,
            ]
            .spacing(8.0)
            .padding(Insets::xy(14.0, 8.0))
            .background(meridian_toolkit::style::alpha([0.9, 0.65, 0.04, 1.0], 0.18))
            .radius(10.0)
            .margin(Insets::x(10.0))
            .expand_width()
            .key("conflict-banner")
            .into()
        }
        DiskConflict::DeletedOnDisk => banner(crate::tr!(
            "conflict-banner-deleted",
            name = title.to_owned()
        ))
        .warning()
        .action(crate::tr!("save"), Msg::OverwriteDisk(win_id))
        .margin(Insets::x(10.0))
        .key("conflict-banner")
        .into(),
    }
}

fn build_search_bar(
    win_id: u64,
    tab: &TabSnapshot,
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
        .background(Paint::Foreground(0.05))
        .border(1.0, Paint::Foreground(0.12))
        .radius(10.0)
        .margin(Insets::x(10.0))
        .expand_width()
        .key(("search-bar", win_id))
        .into()
}

fn build_find_entry_pill(win_id: u64, query: &str, narrow: bool) -> View<Msg> {
    let min_entry_w = if narrow { 100.0 } else { 180.0 };
    let find_entry = entry(query)
        .placeholder(crate::tr!("search-placeholder"))
        .on_input(move |q| Msg::SearchQueryChanged(win_id, q))
        .on_submit(Msg::FindNext(win_id))
        .accessible_name(crate::tr!("search-placeholder"))
        .align(Align::Fill, Align::Center)
        .margin(Insets::x(10.0))
        .key(("find-entry", win_id));
    overlay![find_entry]
        .min_size(min_entry_w, SEARCH_FIELD_HEIGHT)
        .radius(SEARCH_FIELD_RADIUS)
        .clip()
        .background(Paint::Foreground(0.1))
        .focus_within()
        .expand_width()
        .into()
}

fn build_find_rows(
    win_id: u64,
    tab: &TabSnapshot,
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
    let case_btn = button("Aa")
        .small()
        .min_size(TOGGLE_PILL_MIN_WIDTH, 28.0)
        .tooltip(case_tip.clone())
        .accessible_name(case_tip)
        .toggled(tab.search.case_sensitive)
        .on_press(Msg::ToggleCaseSensitive(win_id));
    let case_btn = if tab.search.case_sensitive {
        case_btn.suggested()
    } else {
        case_btn
    };
    let prev_btn = icon_button("go-up-symbolic", crate::tr!("previous-match"))
        .small()
        .enabled(has_matches)
        .on_press(Msg::FindPrev(win_id));
    let next_btn = icon_button("go-down-symbolic", crate::tr!("next-match"))
        .small()
        .enabled(has_matches)
        .on_press(Msg::FindNext(win_id));
    let replace_toggle = view_mode.shows_source().then(|| {
        icon_button("edit-find-replace-symbolic", crate::tr!("find-replace"))
            .small()
            .toggled(tab.search.replace_open)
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
    tab: &TabSnapshot,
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
        .background(Paint::Foreground(0.1))
        .focus_within()
        .expand_width();
    let replace_one = button(crate::tr!("replace"))
        .small()
        .enabled(has_matches)
        .on_press(Msg::ReplaceOne(win_id));
    let replace_all = button(crate::tr!("replace-all"))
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
    active_tab: Option<&TabSnapshot>,
    dark_mode: bool,
) -> View<Msg> {
    let Some(tab) = active_tab else {
        return empty_state("text-x-generic-symbolic", crate::tr!("no-document-open"))
            .description(crate::tr!("pick-file-sidebar"))
            .expand()
            .into();
    };

    let pane: View<Msg> = match win.view_mode {
        ViewMode::Source => build_source_pane(win, tab),
        ViewMode::Preview => build_preview_pane(win, tab, dark_mode),
        ViewMode::Split => build_split_panes(win, tab, dark_mode),
    };

    if win.focus_mode {
        return pane;
    }

    let show_doc_title = win.tabs.len() == 1;
    let status_bar = build_status_bar(tab, show_doc_title, win.width);
    col![pane.expand(), status_bar]
        .align(Align::Fill, Align::Fill)
        .expand()
        .into()
}

fn build_split_panes(win: &WindowSnapshot, tab: &TabSnapshot, dark_mode: bool) -> View<Msg> {
    let source = build_source_pane(win, tab)
        .radius(12.0)
        .border(1.0, paint::ACCENT.opacity(0.35))
        .clip();
    let preview = build_preview_pane(win, tab, dark_mode).radius(12.0).clip();
    let split_margin = Insets {
        top: 4.0,
        right: 8.0,
        bottom: 8.0,
        left: 8.0,
    };
    if win.width < NARROW_SPLIT_WIDTH {
        let divider = empty()
            .min_size(0.0, 1.0)
            .background(Paint::Foreground(0.12))
            .expand_width()
            .hidden_from_access();
        col![source, divider, preview]
            .spacing(4.0)
            .align(Align::Fill, Align::Fill)
            .margin(split_margin)
            .expand()
            .into()
    } else {
        let divider = empty()
            .min_size(1.0, 0.0)
            .background(Paint::Foreground(0.12))
            .align(Align::Start, Align::Fill)
            .hidden_from_access();
        row![source, divider, preview]
            .spacing(4.0)
            .align(Align::Fill, Align::Fill)
            .margin(split_margin)
            .expand()
            .into()
    }
}

fn build_source_pane(win: &WindowSnapshot, tab: &TabSnapshot) -> View<Msg> {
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
        .highlights(tab.search.source_matches.clone(), tab.search.source_active)
        .on_change(move |_| Msg::BufferChanged(win_id, tab_id))
        .on_cursor(move |_| Msg::CursorMoved(tab_id))
        .key(("editor", tab_id));

    if win.view_mode == ViewMode::Source {
        let side_pad = ((win.width - win.content_width as f32) / 2.0).max(0.0);
        col![editor.expand()]
            .padding(Insets::x(side_pad))
            .align(Align::Fill, Align::Fill)
            .expand()
            .into()
    } else {
        editor.expand().into()
    }
}

fn build_preview_pane(win: &WindowSnapshot, tab: &TabSnapshot, dark_mode: bool) -> View<Msg> {
    let win_id = win.id;
    let tab_id = tab.id;
    let opts = PreviewViewOpts {
        dark_mode,
        font_size: win.settings.preview_font_size(),
        content_width: win.content_width as f32,
        text_font: win.settings.optional_text_font(),
        monospace_font: win.settings.optional_monospace_font(),
        details_open: &tab.details_open,
        search: &tab.search.preview_search,
        active_match: tab.search.preview_active,
        on_link: Rc::new(move |href| Msg::PreviewLink(win_id, href)),
        on_toggle_task: Rc::new(move |offset| Msg::ToggleTask(win_id, tab_id, offset)),
        on_toggle_details: Rc::new(move |id, next_open| {
            Msg::ToggleDetails(win_id, tab_id, id, next_open)
        }),
        on_copy_code: Rc::new(Msg::CopyCode),
    };
    let rendered = match &tab.preview {
        Some(doc) => render_preview(doc, &opts),
        None => empty(),
    };
    scroll(Axis::Down, rendered)
        .expand()
        .key(("preview-scroll", tab_id))
        .into()
}

fn build_status_bar(tab: &TabSnapshot, show_doc_title: bool, window_width: f32) -> View<Msg> {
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
            tab.title.clone()
        };
        label(caption)
            .font(Font::SMALL.bold())
            .ellipsize()
            .opacity(if tab.modified { 0.92 } else { DIM })
            .align(Align::Start, Align::Center)
            .into()
    });
    let pos = crate::tr!(
        "cursor-position",
        line = tab.cursor_line,
        col = tab.cursor_col
    );
    let bar = row![
        ..doc_label,
        label(stats)
            .font(Font::SMALL)
            .opacity(DIM)
            .align(Align::Start, Align::Center),
        empty().expand_width(),
        label(pos)
            .font(Font::SMALL.tabular())
            .opacity(DIM)
            .align(Align::End, Align::Center),
    ]
    .spacing(12.0)
    .padding(Insets::xy(16.0, 5.0))
    .background(Paint::Foreground(0.03));

    col![
        empty()
            .min_size(0.0, 1.0)
            .background(Paint::Foreground(0.1))
            .expand_width()
            .hidden_from_access(),
        bar,
    ]
    .expand_width()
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

    let filter_entry = search_entry(
        &folder_state.search,
        crate::tr!("search-files"),
        move |query| Msg::FolderSearchChanged(win_id, query),
    )
    .margin(Insets::x(8.0))
    .key(("folder-search", win_id));

    let shown = if folder_state.search.trim().is_empty() {
        folder_state.listing.entries.clone()
    } else {
        folder::filter(&folder_state.listing.entries, folder_state.search.trim())
    };

    let body: View<Msg> = if folder_state.listing.entries.is_empty() {
        empty_state("folder-symbolic", crate::tr!("no-markdown-files"))
            .description(crate::tr!("no-markdown-files-desc"))
            .expand()
            .into()
    } else if shown.is_empty() {
        empty_state("edit-find-symbolic", crate::tr!("no-results-found"))
            .description(crate::tr!("try-different-search"))
            .expand()
            .into()
    } else {
        let mut rows = Vec::new();
        collect_folder_rows(win_id, &shown, 0, folder_state, active_path, &mut rows);
        scroll(
            Axis::Down,
            column(rows).spacing(2.0).margin(Insets::xy(6.0, 6.0)),
        )
        .expand()
        .into()
    };

    let truncated_note: Option<View<Msg>> = folder_state.listing.truncated.then(|| {
        label(crate::tr!("folder-truncated", count = folder::MAX_FILES))
            .font(Font::SMALL)
            .opacity(DIM)
            .wrap()
            .margin(Insets::xy(12.0, 6.0))
            .into()
    });

    col![header, filter_entry, body, ..truncated_note]
        .spacing(4.0)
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
            .padding(Insets::new(5.0, 10.0, 5.0, 8.0 + indent))
            .radius(8.0)
            .hover_background(Paint::Foreground(0.06))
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
            let file_row = row![
                icon("text-x-generic-symbolic", 14.0).align(Align::Center, Align::Center),
                label(entry.name.clone())
                    .ellipsize()
                    .align(Align::Start, Align::Center)
                    .expand_width(),
            ]
            .spacing(6.0)
            .padding(Insets::new(6.0, 10.0, 6.0, 12.0 + indent))
            .radius(8.0)
            .hover_background(Paint::Foreground(0.06))
            .on_press(Msg::OpenFilePath(win_id, path, false))
            .context_menu(move || {
                let p = path_menu.clone();
                menu(vec![vec![
                    MenuItem::new(
                        crate::tr!("open-in-new-window"),
                        Msg::OpenFilePath(win_id, p.clone(), true),
                    ),
                    MenuItem::new(crate::tr!("copy-path"), Msg::CopyPath(p.clone())),
                    MenuItem::new(crate::tr!("show-in-files"), Msg::ShowInFiles(p)),
                ]])
            })
            .role(Role::Button)
            .accessible_name(entry.name.clone())
            .key(("folder-file", entry.path.clone()));
            let styled_row: View<Msg> = if is_active {
                file_row.background(Paint::Foreground(0.1)).into()
            } else {
                file_row.into()
            };
            out.push(styled_row);
        }
    }
}

fn build_window_menu(win: &WindowSnapshot, is_main: bool) -> Vec<Vec<MenuItem<Msg>>> {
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

    let has_tab = win.tabs.get(win.active_tab).is_some();
    let recent_menu = build_recent_submenu(win_id, &win.settings);
    let mut sections = vec![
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
    ];
    if is_main || win_id == MAIN_WINDOW {
        sections.push(vec![
            MenuItem::new(crate::tr!("preferences"), Msg::OpenPreferences)
                .shortcut("<Control>comma"),
        ]);
    }
    sections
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

pub(super) fn build_preferences_dialog(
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

pub(super) fn build_unsaved_alert(pending: &PendingClose) -> View<Msg> {
    let name = match pending {
        PendingClose::Tab { name, .. } | PendingClose::Window { name, .. } => name.clone(),
    };
    alert(crate::tr!("unsaved-changes-title"))
        .body(crate::tr!("unsaved-changes-body", name = name))
        .answer(crate::tr!("cancel"), Answer::Plain, Msg::CancelClose)
        .answer(
            crate::tr!("close-without-saving"),
            Answer::Destructive,
            Msg::ConfirmCloseDiscard,
        )
        .answer(crate::tr!("save"), Answer::Suggested, Msg::ConfirmCloseSave)
        .escape(Msg::CancelClose)
        .into()
}

pub(super) fn build_recovery_alert(record: &BackupRecord) -> View<Msg> {
    alert(crate::tr!("recover-title"))
        .body(crate::tr!(
            "recover-body",
            name = record.display_name.clone()
        ))
        .answer(
            crate::tr!("discard"),
            Answer::Destructive,
            Msg::DiscardRecovery,
        )
        .answer(
            crate::tr!("restore"),
            Answer::Suggested,
            Msg::RestoreRecovery,
        )
        .into()
}
