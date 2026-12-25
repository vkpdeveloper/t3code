//! How changes look, and where pull requests open.

use rune::{Cx, El};
use t3_core::App;
use t3_prefs::client::{DiffColorScheme, DiffLayout};
use t3_prefs::{t, t_in};

use super::page;
use crate::rows::{device_choice, device_switch, field, section};

pub fn view(app: &App, _cx: &mut Cx<App>) -> El {
    let say = |source: &str| t(app, source, &[]);
    let layouts = vec![
        (DiffLayout::Stacked, t_in(app, "diff layout", "Stacked", &[])),
        (DiffLayout::Split, t_in(app, "diff layout", "Split", &[])),
    ];
    let states = vec![(false, say("Expanded")), (true, say("Collapsed"))];
    let colors = vec![
        (DiffColorScheme::RedGreen, say("Red & green (default)")),
        (DiffColorScheme::BlueOrange, say("Blue & orange")),
    ];
    let diffs = [
        device_choice(app, "diff-layout", field!(diff_layout), layouts, 130.0)
            .description(say(
                "Show diffs stacked or side by side. The toggle in the diff toolbar changes this too.",
            ))
            .build(app),
        device_switch(
            app,
            "hide-whitespace-changes",
            "Set whether the diff panel ignores whitespace-only edits by default.",
            field!(diff_ignore_whitespace),
        ),
        device_choice(app, "default-diff-file-state", field!(diff_files_collapsed), states, 130.0)
            .description(say(
                "Start with files expanded or collapsed when opening diffs or a pull request's Code tab.",
            ))
            .build(app),
        device_choice(app, "diff-color-scheme", field!(diff_color_scheme), colors, 200.0)
            .description(say("Choose colors for additions and deletions, including change counts."))
            .build(app),
    ];
    let pull_requests = [
        device_switch(
            app,
            "proactive-panels",
            "Open active subagents and linked pull requests first. Otherwise, open Changes for edits to at least 3 files or 50 lines.",
            field!(proactive_panels_enabled),
        ),
        device_switch(
            app,
            "pull-request-links-open-in-app",
            "Clicking a pull request link opens it in T3 Code. Turn off to open pull request links like any other link, on your git host.",
            field!(pull_request_links_open_in_app),
        ),
    ];
    page([section(app, "Diffs", diffs), section(app, "Pull requests", pull_requests)])
}
