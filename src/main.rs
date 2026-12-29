mod app;
mod backup;
mod config;
mod conflict;
mod doc;
mod export;
mod folder;
mod i18n;
mod markdown;
mod math;
mod pdf;
mod picture;
mod preview;
mod syntax;
#[cfg(test)]
mod ui_tests;

use std::process::ExitCode;

use meridian_toolkit::prelude::*;
use tracing_subscriber::EnvFilter;

use crate::app::{BlinkApp, message::Msg};

pub(crate) fn about() -> About {
    let translators = tr!("translator-credits");
    let translators = if translators == "translator-credits" {
        String::new()
    } else {
        translators
    };
    About::default()
        .icon(config::APP_ID)
        .name(tr!("app-title"))
        .version(config::VERSION)
        .license("GPL-3.0-or-later")
        .website("https://github.com/hexmoss-dev/blink")
        .issues("https://github.com/hexmoss-dev/blink/issues")
        .comments(tr!("app-summary"))
        .translators(translators)
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn")),
        )
        .init();

    let locks_dir = backup::locks_dir();
    let pid = std::process::id();
    if let Err(err) = backup::create_lock(&locks_dir, pid) {
        tracing::warn!("could not create backup lock: {err}");
    }

    let settings = config::Settings::load();
    let about = about();

    let shortcuts = vec![
        ShortcutSection::new(
            tr!("shortcuts-documents"),
            [
                (tr!("new-document"), "<Control>n"),
                (tr!("open-document"), "<Control>o"),
                (tr!("open-folder"), "<Control><Shift>o"),
                (tr!("save-document"), "<Control>s"),
                (tr!("save-as"), "<Control><Shift>s"),
                (tr!("close-tab"), "<Control>w"),
            ],
        ),
        ShortcutSection::new(
            tr!("shortcuts-editing"),
            [
                (tr!("shortcut-bold"), "<Control>b"),
                (tr!("shortcut-italic"), "<Control>i"),
                (tr!("shortcut-link"), "<Control>k"),
                (tr!("find"), "<Control>f"),
                (tr!("find-replace"), "<Control>h"),
                (tr!("next-match"), "<Control>g"),
                (tr!("previous-match"), "<Control><Shift>g"),
            ],
        ),
        ShortcutSection::new(
            tr!("shortcuts-view"),
            [
                (tr!("mode-edit-tooltip"), "<Control>1"),
                (tr!("mode-preview-tooltip"), "<Control>2"),
                (tr!("mode-split-tooltip"), "<Control>3"),
                (tr!("shortcut-next-tab"), "<Control>Tab"),
                (tr!("shortcut-prev-tab"), "<Control><Shift>Tab"),
                (tr!("shortcut-zoom-in"), "<Control>plus"),
                (tr!("shortcut-zoom-out"), "<Control>minus"),
                (tr!("shortcut-zoom-reset"), "<Control>0"),
                (tr!("focus-mode"), "F11"),
                (tr!("preferences"), "<Control>comma"),
            ],
        ),
    ];

    let exit = Program::new(config::APP_ID)
        .name(tr!("app-title"))
        .size(settings.window_width, settings.window_height)
        .min_size(360, 294)
        .maximized(settings.window_maximized)
        .about(about)
        .shortcuts(shortcuts)
        .on_open(|targets| vec![Msg::OpenTargets(targets.to_vec())])
        .run(BlinkApp::new);

    backup::remove_lock(&locks_dir, pid);
    exit
}
