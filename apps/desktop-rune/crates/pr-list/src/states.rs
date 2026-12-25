//! What the page says when there is little or nothing to list.

use rune::{El, col, el, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, Route};
use t3_prefs::t;
use t3_store::Store;
use t3_ui::{Button, ButtonSize, Empty, Icon, Tone, busy, font, notice};

use crate::header;
use crate::load::{self, environment_label};
use crate::merge::Merged;
use crate::model::{ListState, needs_setup};
use crate::read::{AWAY, Part};
use crate::state::state;

/// What went wrong, and whether signing in or setting up a host would fix it.
fn trouble(app: &App) -> Option<(String, bool)> {
    let read = state(app).active()?;
    let failed =
        |part: &&Part| part.failure.as_ref().is_some_and(|f| !is_away(f.reason.as_deref()));
    let part = read.parts.iter().find(failed)?;
    let failure = part.failure.as_ref()?;
    let place = environment_label(app, &part.share.environment);
    Some((format!("{place}: {}", failure.message), failure.needs_setup()))
}

fn is_away(reason: Option<&str>) -> bool {
    reason == Some(AWAY)
}

fn remedy(app: &App, setup: bool) -> Button {
    if setup {
        Button::new(t(app, "Open settings", &[])).on_press(|app, tx| {
            app.emit(tx, Navigate(Route::Settings("source-control")));
        })
    } else {
        Button::new(t(app, "Retry", &[])).on_press(load::refresh)
    }
}

/// Above rows that are older than the last, failed, read.
pub fn banner(app: &App) -> Option<El> {
    let (message, setup) = trouble(app)?;
    let words =
        t(app, "{error} Showing the last pull requests loaded.", &[("error", message.into())]);
    let action = remedy(app, setup).size(ButtonSize::Xs);
    Some(el().w_full().px(12.0).pt(10.0).child(notice(app, Tone::Warning, words, Some(action))))
}

fn waiting(app: &App, words: String) -> El {
    col().w_full().grow(1.0).center().child(busy(app, words))
}

fn unsearched(app: &App, merged: Option<&Merged>) -> Option<String> {
    let count = merged.map_or(0, |merged| merged.errors.len());
    let words = match count {
        0 => return None,
        1 => "{count} more project could not be searched.",
        _ => "{count} more projects could not be searched.",
    };
    Some(t(app, words, &[("count", (count as i64).into())]))
}

/// The whole pane, when no row fits.
pub fn nothing(app: &App) -> El {
    let list = state(app);
    let read = list.active();
    let is_busy = read.is_none_or(|read| read.is_busy());
    let query = list.search.text.trim();
    let quoted = [("query", query.into())];
    let settled = list.sent.trim() == query;
    let store = app.get::<Store>();

    if app.environments.is_empty() && !is_busy {
        let words = "Connect to a server to see its pull requests.";
        return Empty::new(t(app, "Pull requests unavailable", &[]))
            .description(t(app, words, &[]))
            .icon(Icon::GitPullRequestArrow)
            .build(app);
    }
    let loaded =
        store.shells().next().is_some() && store.shells().all(|(_, shell)| shell.is_loaded());
    if loaded && store.projects().next().is_none() {
        let words = "Add a project, and the pull requests from its repository appear here.";
        let add = Button::new(t(app, "Add project", &[])).primary().on_press(|app, tx| {
            app.run_command("commandPalette.toggle", tx);
        });
        return Empty::new(t(app, "No projects in this workspace", &[]))
            .description(t(app, words, &[]))
            .icon(Icon::GitPullRequestArrow)
            .action(add)
            .build(app);
    }
    if !query.is_empty() && (is_busy || !settled) {
        return waiting(app, t(app, "Searching every host for “{query}”", &quoted));
    }
    if is_busy {
        return waiting(app, t(app, "Loading pull requests…", &[]));
    }
    let clear = || Button::new(t(app, "Clear search", &[])).on_press(header::clear);
    if let Some((message, setup)) = trouble(app) {
        let title = if query.is_empty() {
            t(app, "Could not load pull requests", &[])
        } else {
            t(app, "Could not finish searching for “{query}”", &quoted)
        };
        let empty = Empty::new(title)
            .description(message)
            .icon(Icon::TriangleAlert)
            .tone(Tone::Error)
            .action(remedy(app, setup));
        return if query.is_empty() { empty } else { empty.action(clear()) }.build(app);
    }
    let merged = list.current().map(|(merged, _)| merged);
    if !query.is_empty() {
        let more = read.is_some_and(|read| read.has_more());
        let words = if more {
            "Nothing loaded so far matches it. Load more pull requests to search older ones, or try fewer words."
        } else {
            "The hosts were searched for it. Try fewer words, or search by number, author or branch."
        };
        let words = [Some(t(app, words, &[])), unsearched(app, merged)];
        let words: Vec<String> = words.into_iter().flatten().collect();
        let empty = Empty::new(t(app, "Nothing matches “{query}”", &quoted))
            .description(words.join(" "))
            .icon(Icon::Search);
        let empty = if more { empty.action(more_button(app)) } else { empty };
        return empty.action(clear()).build(app);
    }
    if let Some(error) = merged.and_then(|merged| merged.errors.first()) {
        return Empty::new(t(app, "Could not load pull requests", &[]))
            .description(format!("{}: {}", error.project_title, error.message))
            .icon(Icon::TriangleAlert)
            .tone(Tone::Error)
            .action(remedy(app, needs_setup(error.reason.as_deref())))
            .build(app);
    }
    let prefs = &list.prefs;
    let narrowed = prefs.state != ListState::Open
        || prefs.involvement != Default::default()
        || prefs.project_id.is_some()
        || prefs.environment_id.is_some()
        || prefs.host.is_some()
        || !prefs.menu().is_empty();
    let (title, words) = if narrowed {
        (
            "Nothing under these filters",
            "Widen the state, involvement or project filter to see more.",
        )
    } else {
        ("No pull requests", "Pull requests from every project in this workspace appear here.")
    };
    let empty = Empty::new(t(app, title, &[]))
        .description(t(app, words, &[]))
        .icon(Icon::GitPullRequestArrow)
        .action(Button::new(t(app, "Check again", &[])).on_press(load::refresh));
    let more = read.is_some_and(|read| read.has_more());
    if more { empty.action(more_button(app)) } else { empty }.build(app)
}

fn more_button(app: &App) -> Button {
    let busy = state(app).active().is_some_and(|read| read.is_busy());
    let words = if busy { "Loading more" } else { "Load more pull requests" };
    Button::new(t(app, words, &[]))
        .key("pull-requests-more")
        .size(ButtonSize::Sm)
        .busy(busy)
        .on_press(load::load_more)
}

/// Under the last row.
pub fn end(app: &App) -> El {
    let c = &app.colors;
    let list = state(app);
    let faint = |words: String| text(words).font(font::SMALL).color(c.text_faint).wrap();
    let merged = list.current().map(|(merged, _)| merged);
    let read = list.active();
    let content = if read.is_some_and(|read| read.has_more()) {
        Some(more_button(app).build(app))
    } else if merged.is_some_and(|merged| merged.truncated) {
        Some(faint(t(app, "Narrow your search to find more pull requests.", &[])))
    } else {
        None
    };
    let missed = if list.sent.trim().is_empty() {
        merged
            .and_then(|merged| merged.errors.first())
            .map(|error| format!("{}: {}", error.project_title, error.message))
    } else {
        unsearched(app, merged)
    };
    col()
        .w_full()
        .px(20.0)
        .py(if content.is_some() || missed.is_some() { 14.0 } else { 0.0 })
        .gap(10.0)
        .children(missed.map(faint))
        .children(content.map(|content| row().w_full().center().child(content)))
}
