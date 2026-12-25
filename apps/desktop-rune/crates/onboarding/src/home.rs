//! What the home page shows before there is anything to write in.

use rune::{Cx, El, Tx, col, el, row, text};
use t3_backend::Phase;
use t3_core::intent::Navigate;
use t3_core::{App, EnvironmentId, Route};
use t3_prefs::{server, t};
use t3_store::Store;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font, motion};

use crate::connection;
use crate::welcome_view::HEADLINE;

/// A computer that keeps a folder for threads without a project.
fn scratch_environment(app: &App) -> Option<EnvironmentId> {
    let has = |id: &EnvironmentId| {
        let root = server::config(app, id).and_then(|config| config.get("scratchWorkspaceRoot"));
        app.environments.contains_key(id) && root.is_some_and(|root| root.is_string())
    };
    server::primary_environment(app).filter(has).or_else(|| {
        let mut offering = app.environments.keys().filter(|id| has(id));
        let only = offering.next().cloned();
        only.filter(|_| offering.next().is_none())
    })
}

/// Whether the home route has nothing to write in, so [`page`] stands in for the composer.
pub fn shows(app: &App) -> bool {
    app.route == Route::Home && app.get::<Store>().projects().next().is_none()
}

/// The home page while there are no projects.
pub fn page(app: &App, _: &mut Cx<App>) -> El {
    let c = &app.colors;
    if app.environments.is_empty() {
        return col().w_full().h_full().fill(c.canvas).children(unreachable(app));
    }
    let store = app.get::<Store>();
    let known = |id: &EnvironmentId| store.shell(id).is_some_and(|shell| shell.is_loaded());
    if !app.environments.keys().any(known) {
        return el().w_full().h_full().fill(c.canvas);
    }
    let scratch = scratch_environment(app).is_some();
    let help = if scratch {
        "Add a project, or start without one."
    } else {
        "Add a project to start your first thread."
    };
    let run = |command: &'static str| {
        move |app: &mut App, tx: &mut Tx| {
            app.run_command(command, tx);
        }
    };
    let add = Button::new(t(app, "Add project", &[]))
        .key("add-project")
        .size(ButtonSize::Md)
        .lead(Icon::Plus)
        .primary()
        .on_press(run("project.add"))
        .build(app);
    let without = scratch.then(|| {
        Button::new(t(app, "Start without a project", &[]))
            .key("start-without-project")
            .kind(ButtonKind::Secondary)
            .size(ButtonSize::Md)
            .lead(Icon::MessageSquareDashed)
            .on_press(run("chat.newWithoutProject"))
            .build(app)
            .transition(motion::swap())
    });
    let title = text(t(app, "What should we work on?", &[]));
    let column = col()
        .max_w(448.0)
        .px(32.0)
        .py(48.0)
        .items_center()
        .child(title.font(HEADLINE).color(c.text).role("heading"))
        .child(text(t(app, help, &[])).font(font::BODY).color(c.text_muted).mt(8.0).wrap())
        .child(row().mt(24.0).gap(8.0).child(add).children(without))
        .transition(motion::rise());
    col().key("no-projects").w_full().h_full().fill(c.canvas).center().child(column)
}

/// Why there is no computer to work on.
fn unreachable(app: &App) -> Option<El> {
    let Some(info) = t3_backend::connections(app).find(|info| info.enabled) else {
        let environments = Button::new(t(app, "Open Environments", &[]))
            .key("open-environments")
            .size(ButtonSize::Md)
            .primary()
            .on_press(|app, tx| app.emit(tx, Navigate(Route::Settings("connections"))));
        let words = t(app, "Turn it back on, or connect a different computer.", &[]);
        let title = t(app, "This computer is off", &[]);
        return Some(connection::message(app, "off", title, Some(words), vec![environments]));
    };
    if info.status.phase == Phase::Connected {
        return None;
    }
    let trying = matches!(info.status.phase, Phase::Connecting | Phase::Reconnecting);
    let (title, retry) = if trying {
        ("{environment} is reconnecting", "Retry now")
    } else {
        ("{environment} is offline", "Reconnect")
    };
    let title = t(app, title, &[("environment", info.label.as_str().into())]);
    let reason = info.status.failure.as_ref().map(|failure| failure.message.show(app));
    let retry = connection::retry(app, info, retry);
    Some(connection::message(app, "unreachable", title, reason, vec![retry]))
}
