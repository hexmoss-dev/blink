use std::path::Path;

use meridian_toolkit::{paint, prelude::*, style::DIM};

use super::WindowSnapshot;
use crate::{
    app::{
        message::{Msg, PendingClose},
        window::FolderState,
    },
    backup::BackupRecord,
    config::{self, Settings},
    folder,
};

pub(super) fn build_folder_search(win_id: u64, query: &str) -> View<Msg> {
    let has_query = !query.is_empty();
    search_entry(query, crate::tr!("search-files"), move |query| {
        Msg::FolderSearchChanged(win_id, query)
    })
    .on_key(move |keystroke| {
        (keystroke.pressed && keystroke.keysym == Keysym::Escape && has_query)
            .then(|| Msg::FolderSearchChanged(win_id, String::new()))
    })
    .key(("folder-search", win_id))
    .into()
}

pub(super) fn build_folder_sidebar(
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

pub(super) fn build_window_menu(win: &WindowSnapshot) -> Vec<Vec<MenuItem<Msg>>> {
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

pub(super) fn build_recovery_alert(record: &BackupRecord) -> View<Msg> {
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
