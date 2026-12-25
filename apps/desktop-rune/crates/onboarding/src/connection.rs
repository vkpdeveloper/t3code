//! Covers the window until the first server answers, and says why when none does.

use std::time::Duration;

use rune::{Align, Cx, El, Icon as Glyph, Transition, Tx, col, el, row, text};
use t3_backend::{Blocked, ConnectionInfo, ConnectionKind, FailureKind, LOCAL, Phase, WSL};
use t3_core::intent::Navigate;
use t3_core::{App, Route};
use t3_prefs::{Arg, server, t};
use t3_ui::{Button, ButtonSize, after, font, motion};

use crate::first_run::{self, Decision, FirstRun};
use crate::welcome_view::HEADLINE;

/// A quick start shows only the mark.
const QUIET: Duration = Duration::from_millis(800);
/// How long a connected server may take to say whether this is a first run.
const PATIENCE: Duration = Duration::from_secs(4);

const WORDMARK: Glyph = Glyph::svg(
    "t3-onboarding-wordmark",
    r#"<svg viewBox="15.5309 37 94.3941 56.96" fill="currentColor"><path d="M33.4509 93V47.56H15.5309V37H64.3309V47.56H46.4109V93H33.4509ZM86.7253 93.96C82.832 93.96 78.9653 93.4533 75.1253 92.44C71.2853 91.3733 68.032 89.88 65.3653 87.96L70.4053 78.04C72.5386 79.5867 75.0186 80.8133 77.8453 81.72C80.672 82.6267 83.5253 83.08 86.4053 83.08C89.6586 83.08 92.2186 82.44 94.0853 81.16C95.952 79.88 96.8853 78.12 96.8853 75.88C96.8853 73.7467 96.0586 72.0667 94.4053 70.84C92.752 69.6133 90.0853 69 86.4053 69H80.4853V60.44L96.0853 42.76L97.5253 47.4H68.1653V37H107.365V45.4L91.8453 63.08L85.2853 59.32H89.0453C95.9253 59.32 101.125 60.8667 104.645 63.96C108.165 67.0533 109.925 71.0267 109.925 75.88C109.925 79.0267 109.099 81.9867 107.445 84.76C105.792 87.48 103.259 89.6933 99.8453 91.4C96.432 93.1067 92.0586 93.96 86.7253 93.96Z"/></svg>"#,
);

#[derive(Default)]
pub struct Start {
    /// A server has answered in this run. From then on each page speaks for itself.
    opened: bool,
    /// The start is slow enough to say what it waits for.
    slow: bool,
    /// Connected, but the server never said what it holds.
    stalled: bool,
}

pub fn register(app: &mut App) {
    app.insert(Start::default());
    after(app, QUIET, |app, tx| {
        app.get_mut::<Start>().slow = true;
        tx.animated();
    });
}

pub fn connected(app: &mut App, tx: &mut Tx) {
    app.get_mut::<Start>().opened = true;
    watch(app);
    tx.animated();
}

fn watch(app: &App) {
    if app.get::<FirstRun>().decision != Decision::Pending {
        return;
    }
    after(app, PATIENCE, |app, tx| {
        app.get_mut::<Start>().stalled = app.get::<FirstRun>().decision == Decision::Pending;
        tx.animated();
    });
}

/// Asks the server again, from the beginning.
fn reload(app: &mut App, tx: &mut Tx) {
    app.get_mut::<Start>().stalled = false;
    if let Some(home) = server::primary_environment(app) {
        t3_backend::retry(app, tx, &home);
        first_run::connected(app, &home);
    }
    watch(app);
    tx.animated();
}

/// The server this app runs itself, unless it is turned off.
fn own(app: &App) -> Option<&ConnectionInfo> {
    let own = [LOCAL, WSL].into_iter().filter_map(|id| t3_backend::connection(app, id));
    own.into_iter().find(|info| info.enabled)
}

pub fn overlay(app: &App, _: &mut Cx<App>) -> El {
    // It keeps its place while empty, or what fades out of it slides away.
    let root = el().key("connection").absolute(0.0, 0.0).w_full().h_full();
    let Some(content) = content(app) else { return root };
    // Other pages, such as Settings, stay in reach: a dead server is often fixed there.
    let cover = col()
        .key("start")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(app.colors.canvas)
        .window_drag()
        .modal(false, |_: &mut App| {})
        .transition(Transition::opacity().springs(motion::PANEL))
        .child(content);
    root.child(cover)
}

fn content(app: &App) -> Option<El> {
    let start = app.get::<Start>();
    let undecided = app.get::<FirstRun>().decision == Decision::Pending && app.route == Route::Home;
    if !matches!(app.route, Route::Home | Route::Thread(_)) || start.opened && !undecided {
        return None;
    }
    if start.opened {
        return Some(if start.stalled { stuck(app) } else { splash(app, None) });
    }
    let own = own(app)?;
    Some(match own.status.phase {
        Phase::Blocked => blocked(app, own),
        _ => splash(app, start.slow.then_some(own)),
    })
}

fn splash(app: &App, waiting: Option<&ConnectionInfo>) -> El {
    let c = &app.colors;
    let words = waiting.map(|own| {
        let reason = own.status.failure.as_ref().map(|failure| failure.message.show(app));
        let retry = (own.status.phase == Phase::Reconnecting).then(|| retry(app, own, "Retry now"));
        let upgrade = t3_backend::server(app, &own.id).and_then(|it| steps(it.progress.as_ref()?));
        let (line, reason) = match upgrade {
            Some(Upgrade { current, total, long }) => {
                let args = [("current", Arg::from(current)), ("total", Arg::from(total))];
                let line = t(app, "Finishing update · step {current} of {total}", &args);
                (line, long.then(|| t(app, "This step can take a while.", &[])))
            }
            None if own.kind == ConnectionKind::Wsl && reason.is_none() => {
                (t(app, "Connecting to WSL…", &[]), None)
            }
            None => (own.status.title(app), reason),
        };
        col()
            .key("words")
            .max_w(420.0)
            .center_y()
            .gap(6.0)
            .role("status")
            .child(motion::label(line, font::ROW, c.text_muted))
            .children(reason.map(|reason| {
                text(reason).font(font::SMALL).color(c.text_faint).wrap().align(Align::Center)
            }))
            .children(retry.map(|retry| row().mt(10.0).child(retry.build(app))))
            .transition(motion::rise())
    });
    // The mark holds the centre: words come in below it without moving it.
    let below = col().absolute(0.0, 44.0).w(420.0).items_center().children(words);
    let mark = row().w_full().justify_center().child(rune::icon(&WORDMARK, 28.0).color(c.text));
    col()
        .key("splash")
        .w_full()
        .h_full()
        .center()
        .px(24.0)
        .child(el().w(420.0).h(28.0).child(mark).child(below))
}

/// A database upgrade the server does before it answers.
#[derive(Debug, PartialEq)]
struct Upgrade {
    current: i64,
    total: i64,
    long: bool,
}

/// Reads "Upgrading database (2 of 5)", which says more after the numbers of a long step.
fn steps(line: &str) -> Option<Upgrade> {
    let (_, rest) = line.split_once('(')?;
    let (current, rest) = rest.split_once(" of ")?;
    let end = rest.find(|c: char| !c.is_ascii_digit())?;
    let (total, rest) = rest.split_at(end);
    Some(Upgrade {
        current: current.parse().ok()?,
        total: total.parse().ok()?,
        long: !rest.starts_with(')'),
    })
}

fn blocked(app: &App, own: &ConnectionInfo) -> El {
    let failure = own.status.failure.as_ref();
    let broken = t3_backend::server(app, &own.id).is_some_and(|server| server.failure.is_some());
    let unsupported =
        failure.is_some_and(|it| it.kind == FailureKind::Blocked(Blocked::Unsupported));
    let (title, again) = match () {
        () if broken => (t(app, "T3 Code could not start", &[]), "Try again"),
        () => (own.status.title(app), if unsupported { "Try again" } else { "Retry now" }),
    };
    let environments = Button::new(t(app, "Open Environments", &[]))
        .key("start-environments")
        .size(ButtonSize::Md)
        .on_press(|app, tx| app.emit(tx, Navigate(Route::Settings("connections"))));
    let reason = failure.map(|failure| failure.message.show(app));
    message(app, "blocked", title, reason, vec![retry(app, own, again).primary(), environments])
}

fn stuck(app: &App) -> El {
    let reload = Button::new(t(app, "Reload", &[]))
        .key("start-reload")
        .size(ButtonSize::Md)
        .on_press(reload);
    let reason = t(app, "T3 Code could not confirm this workspace.", &[]);
    message(app, "stuck", t(app, "Still connecting", &[]), Some(reason), vec![reload])
}

pub fn retry(app: &App, info: &ConnectionInfo, label: &str) -> Button {
    let id = info.id.clone();
    Button::new(t(app, label, &[]))
        .key("start-retry")
        .size(ButtonSize::Md)
        .on_press(move |app, tx| t3_backend::retry(app, tx, &id))
}

/// A full page with one thing to say.
pub fn message(
    app: &App,
    key: &str,
    title: String,
    reason: Option<String>,
    actions: Vec<Button>,
) -> El {
    let c = &app.colors;
    let title = text(title).font(HEADLINE).color(c.text).wrap().align(Align::Center);
    let reason = reason.map(|reason| {
        text(reason)
            .font(font::BODY)
            .color(c.text_muted)
            .wrap()
            .align(Align::Center)
            .selectable(true)
            .mt(8.0)
            .key("reason")
    });
    let actions = actions.into_iter().map(|button| button.build(app).no_window_drag());
    let column = col()
        .key(key.to_owned())
        .max_w(440.0)
        .center_y()
        .child(title.role("heading"))
        .children(reason)
        .child(row().key("actions").mt(24.0).gap(8.0).children(actions))
        .transition(motion::rise());
    col().w_full().h_full().center().px(24.0).child(column)
}

#[cfg(test)]
mod tests {
    use super::{Upgrade, steps};

    #[test]
    fn reads_the_upgrade_line() {
        let step = |current, total, long| Some(Upgrade { current, total, long });
        assert_eq!(steps("Upgrading database (2 of 5)"), step(2, 5, false));
        assert_eq!(steps("Upgrading database (12 of 40, long step)"), step(12, 40, true));
        assert_eq!(steps("Upgrading database"), None);
    }
}
