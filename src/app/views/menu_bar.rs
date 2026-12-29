//! Global menu bar definition for Blink windows, published over
//! `meridian-app-menu-v1` and folded into the in-window menu when no panel
//! host is active.

use meridian_toolkit::{MenuItem, TopMenu};

use super::WindowSnapshot;
use super::chrome::{build_recent_submenu, content_width_items};
use crate::{app::message::Msg, config, doc::ViewMode, tr};

pub(super) fn app_menu_preferences() -> MenuItem<Msg> {
    MenuItem::new(tr!("preferences"), Msg::OpenPreferences).shortcut("<Control>comma")
}

pub(super) fn build(win: &WindowSnapshot) -> Vec<TopMenu<Msg>> {
    vec![
        file_menu(win),
        edit_menu(win),
        view_menu(win),
        window_menu(win),
    ]
}

fn file_menu(win: &WindowSnapshot) -> TopMenu<Msg> {
    let win_id = win.id;
    let has_tab = win.active.is_some();
    TopMenu::new(
        tr!("menu-file"),
        [
            vec![
                MenuItem::new(tr!("new-document"), Msg::NewTab(win_id)).shortcut("<Control>n"),
                MenuItem::new(tr!("open-document"), Msg::PromptOpenFile(win_id))
                    .shortcut("<Control>o"),
                MenuItem::new(tr!("open-folder"), Msg::PromptOpenFolder(win_id))
                    .shortcut("<Control><Shift>o"),
                build_recent_submenu(win_id, &win.settings),
            ],
            vec![
                MenuItem::new(tr!("save"), Msg::Save(win_id))
                    .shortcut("<Control>s")
                    .enabled(has_tab),
                MenuItem::new(tr!("save-as"), Msg::PromptSaveAs(win_id))
                    .shortcut("<Control><Shift>s")
                    .enabled(has_tab),
            ],
            vec![
                MenuItem::new(tr!("export-html"), Msg::PromptExportHtml(win_id)).enabled(has_tab),
                MenuItem::new(tr!("export-pdf"), Msg::PromptExportPdf(win_id)).enabled(has_tab),
            ],
            vec![
                MenuItem::new(tr!("close-active-tab"), Msg::CloseActiveTab(win_id))
                    .shortcut("<Control>w")
                    .enabled(has_tab),
                MenuItem::new(tr!("close-window"), Msg::RequestCloseWindow(win_id)),
            ],
        ],
    )
    .mnemonic('f')
}

fn edit_menu(win: &WindowSnapshot) -> TopMenu<Msg> {
    let win_id = win.id;
    let active = win.active.as_ref();
    let has_tab = active.is_some();
    let can_edit = has_tab && win.view_mode.shows_source();
    let can_undo = can_edit && active.is_some_and(|tab| tab.can_undo);
    let can_redo = can_edit && active.is_some_and(|tab| tab.can_redo);
    let has_selection = can_edit && active.is_some_and(|tab| tab.has_selection);
    let can_select_all = can_edit && active.is_some_and(|tab| !tab.is_empty);
    let has_matches = active.is_some_and(|tab| tab.search.total_for(win.view_mode) > 0);

    TopMenu::new(
        tr!("menu-edit"),
        [
            vec![
                MenuItem::new(tr!("undo"), Msg::Undo(win_id))
                    .shortcut("<Control>z")
                    .enabled(can_undo),
                MenuItem::new(tr!("redo"), Msg::Redo(win_id))
                    .shortcut("<Control><Shift>z")
                    .enabled(can_redo),
            ],
            vec![
                MenuItem::new(tr!("cut"), Msg::Cut(win_id))
                    .shortcut("<Control>x")
                    .enabled(has_selection),
                MenuItem::new(tr!("copy"), Msg::Copy(win_id))
                    .shortcut("<Control>c")
                    .enabled(has_selection),
                MenuItem::new(tr!("paste"), Msg::RequestPaste(win_id))
                    .shortcut("<Control>v")
                    .enabled(can_edit),
                MenuItem::new(tr!("select-all"), Msg::SelectAll(win_id))
                    .shortcut("<Control>a")
                    .enabled(can_select_all),
            ],
            edit_format_section(win_id, can_edit),
            edit_find_section(win_id, has_tab, can_edit, has_matches),
        ],
    )
    .mnemonic('e')
}

fn edit_format_section(win_id: u64, can_edit: bool) -> Vec<MenuItem<Msg>> {
    vec![
        MenuItem::new(tr!("shortcut-bold"), Msg::FormatBold(win_id))
            .shortcut("<Control>b")
            .enabled(can_edit),
        MenuItem::new(tr!("shortcut-italic"), Msg::FormatItalic(win_id))
            .shortcut("<Control>i")
            .enabled(can_edit),
        MenuItem::new(tr!("shortcut-link"), Msg::FormatLink(win_id))
            .shortcut("<Control>k")
            .enabled(can_edit),
    ]
}

fn edit_find_section(
    win_id: u64,
    has_tab: bool,
    can_edit: bool,
    has_matches: bool,
) -> Vec<MenuItem<Msg>> {
    vec![
        MenuItem::new(tr!("find"), Msg::OpenFind(win_id))
            .shortcut("<Control>f")
            .enabled(has_tab),
        MenuItem::new(tr!("find-replace"), Msg::OpenReplace(win_id))
            .shortcut("<Control>h")
            .enabled(can_edit),
        MenuItem::new(tr!("next-match"), Msg::FindNext(win_id))
            .shortcut("<Control>g")
            .enabled(has_matches),
        MenuItem::new(tr!("previous-match"), Msg::FindPrev(win_id))
            .shortcut("<Control><Shift>g")
            .enabled(has_matches),
    ]
}

fn view_mode_section(win: &WindowSnapshot) -> Vec<MenuItem<Msg>> {
    let win_id = win.id;
    vec![
        MenuItem::new(tr!("mode-edit"), Msg::SetViewMode(win_id, ViewMode::Source))
            .radio(win.view_mode == ViewMode::Source)
            .shortcut("<Control>1"),
        MenuItem::new(
            tr!("mode-preview"),
            Msg::SetViewMode(win_id, ViewMode::Preview),
        )
        .radio(win.view_mode == ViewMode::Preview)
        .shortcut("<Control>2"),
        MenuItem::new(tr!("mode-split"), Msg::SetViewMode(win_id, ViewMode::Split))
            .radio(win.view_mode == ViewMode::Split)
            .shortcut("<Control>3"),
    ]
}

fn view_menu(win: &WindowSnapshot) -> TopMenu<Msg> {
    let win_id = win.id;
    let zoom = win.settings.zoom;
    TopMenu::new(
        tr!("menu-view"),
        [
            view_mode_section(win),
            vec![
                MenuItem::submenu(
                    tr!("content-width"),
                    [content_width_items(win_id, win.content_width)],
                ),
                MenuItem::new(tr!("prefs-wrap-text"), Msg::ToggleWrapText)
                    .checked(win.settings.wrap_text),
                MenuItem::new(tr!("prefs-line-numbers"), Msg::ToggleLineNumbers)
                    .checked(win.settings.show_line_numbers),
            ],
            vec![
                MenuItem::new(tr!("shortcut-zoom-in"), Msg::ZoomIn)
                    .shortcut("<Control>plus")
                    .enabled(zoom < config::MAX_ZOOM),
                MenuItem::new(tr!("shortcut-zoom-out"), Msg::ZoomOut)
                    .shortcut("<Control>minus")
                    .enabled(zoom > config::MIN_ZOOM),
                MenuItem::new(tr!("shortcut-zoom-reset"), Msg::ZoomReset)
                    .shortcut("<Control>0")
                    .enabled(zoom != 0),
            ],
            vec![
                MenuItem::new(tr!("sidebar"), Msg::ToggleSidebar(win_id))
                    .checked(win.sidebar_open)
                    .shortcut("F9")
                    .enabled(win.folder.is_some() && !win.focus_mode),
                MenuItem::new(tr!("focus-mode"), Msg::ToggleFocusMode(win_id))
                    .checked(win.focus_mode)
                    .shortcut("F11"),
            ],
        ],
    )
    .mnemonic('v')
}

fn window_menu(win: &WindowSnapshot) -> TopMenu<Msg> {
    let win_id = win.id;
    let multi_tab = win.tabs.len() > 1;
    TopMenu::new(
        tr!("menu-window"),
        [
            vec![
                MenuItem::new(tr!("shortcut-next-tab"), Msg::StepTab(win_id, 1))
                    .shortcut("<Control>Tab")
                    .enabled(multi_tab),
                MenuItem::new(tr!("shortcut-prev-tab"), Msg::StepTab(win_id, -1))
                    .shortcut("<Control><Shift>Tab")
                    .enabled(multi_tab),
            ],
            vec![
                MenuItem::new(
                    tr!("move-to-new-window"),
                    Msg::MoveTabToNewWindow(win_id, win.active_tab),
                )
                .enabled(multi_tab),
                MenuItem::new(
                    tr!("close-other-tabs"),
                    Msg::CloseOtherTabs(win_id, win.active_tab),
                )
                .enabled(multi_tab),
            ],
        ],
    )
    .mnemonic('w')
}

#[cfg(test)]
mod tests;
