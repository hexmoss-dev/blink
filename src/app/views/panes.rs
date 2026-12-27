use std::{collections::HashMap, rc::Rc};

use meridian_toolkit::{
    paint,
    prelude::*,
    style::{self, DIM},
};

use super::{
    ActiveTabSnapshot, NARROW_SEARCH_WIDTH, NARROW_SPLIT_WIDTH, SEARCH_FIELD_HEIGHT,
    SEARCH_FIELD_RADIUS, TOGGLE_PILL_MIN_WIDTH, WindowSnapshot,
};
use crate::{
    app::message::Msg,
    doc::{DiskConflict, ViewMode},
    preview::{
        PreviewDoc, PreviewSearch,
        render::{PreviewViewOpts, render_preview},
    },
};

pub(super) fn build_conflict_banner(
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
                    scroll(
                        Axis::Across,
                        row![empty().expand_width(), reload, overwrite, save_as].spacing(8.0),
                    )
                    .hide_scrollbar()
                    .expand_width()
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

pub(super) fn build_search_bar(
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
    .on_key(move |keystroke| {
        if !keystroke.pressed
            || keystroke.modifiers.control
            || keystroke.modifiers.alt
            || keystroke.modifiers.logo
            || !matches!(
                keystroke.keysym,
                Keysym::Return | Keysym::KP_Enter | Keysym::ISO_Enter
            )
        {
            return None;
        }
        Some(if keystroke.modifiers.shift {
            Msg::FindPrev(win_id)
        } else {
            Msg::FindNext(win_id)
        })
    })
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

pub(super) fn build_main_content(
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
    let (highlights, active_highlight) = crate::doc::window_source_highlights(
        &tab.search.source_matches,
        tab.search.source_active,
        tab.handle.visible_line_range(),
    );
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
        .highlights(highlights, active_highlight)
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

pub(super) fn build_status_bar(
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
