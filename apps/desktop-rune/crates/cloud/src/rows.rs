//! The account's environments with whether they answer, and a way to add each one here.

use rune::{El, Tx, col, row, text};
use t3_core::App;
use t3_prefs::server::primary_environment;
use t3_prefs::t;
use t3_ui::{
    Button, ButtonSize, Confirm, Icon, busy, error_state, font, icon, settings_card, settings_line,
    status_dot,
};

use crate::account::Query;
use crate::connections::{Phase, announce, connect, phase, reconnect, remove_connection};
use crate::environments::{Environments, check_environments, is_tunnelled};
use crate::relay::{LinkedEnvironment, Reach};

/// The environments that can be added, without the one this app runs on.
fn listed(app: &App) -> Vec<&LinkedEnvironment> {
    let own = primary_environment(app).filter(|id| phase(app, id).is_none());
    let list = app.get::<Environments>().list.data.iter().flatten();
    list.filter(|it| is_tunnelled(it) && own.as_deref() != Some(it.environment_id.as_str()))
        .collect()
}

pub(crate) fn has_rows(app: &App) -> bool {
    !listed(app).is_empty()
}

/// The account's other environments, for settings and the setup window. Call
/// [`check_environments`] when it comes on screen.
pub fn connect_rows(app: &App) -> El {
    let query = &app.get::<Environments>().list;
    let rows = listed(app);
    let list = settings_card(app).key("connect-rows").w_full();
    if rows.is_empty() {
        return list.child(nothing(app, query));
    }
    let mut out = Vec::with_capacity(rows.len() * 2);
    for (index, environment) in rows.into_iter().enumerate() {
        if index > 0 {
            out.push(settings_line(app).key(format!("line-{}", environment.environment_id)));
        }
        out.push(connect_row(app, environment));
    }
    list.children(out)
}

/// [`connect_rows`] one by one, for a list that has a card of its own.
pub fn connect_items(app: &App) -> Vec<El> {
    listed(app).into_iter().map(|environment| connect_row(app, environment)).collect()
}

/// What to show while the environments are not known yet, or could not be read.
pub fn connect_problem(app: &App) -> Option<El> {
    problem(app, &app.get::<Environments>().list)
}

fn problem<T>(app: &App, query: &Query<T>) -> Option<El> {
    if let Some(failure) = query.error.as_ref().filter(|_| !query.pending) {
        let title = t!(app, "Could not load T3 Connect environments");
        return Some(error_state(app, title, failure.text(app), check_environments));
    }
    let waiting = busy(app, t!(app, "Loading environments…"));
    query.data.is_none().then(|| row().w_full().padding(16.0).child(waiting))
}

fn nothing<T>(app: &App, query: &Query<T>) -> El {
    if let Some(problem) = problem(app, query) {
        return problem;
    }
    let body = row().w_full().padding(16.0);
    let line = t!(
        app,
        "No other environments are published to your account yet. Publish one from another device and it will show up here."
    );
    body.child(text(line).font(font::BODY).color(app.colors.text_muted).wrap().grow(1.0).w(0.0))
}

fn connect_row(app: &App, environment: &LinkedEnvironment) -> El {
    let c = &app.colors;
    let id = &environment.environment_id;
    let phase = phase(app, id);
    let reach = app.get::<Environments>().reach.get(id);
    let status = status(app, id, phase, reach);
    let (dot, ink) = match status.tone {
        Mood::Good => (c.success, c.text_muted),
        Mood::Waiting => (c.attention, c.text_muted),
        Mood::Bad => (c.error, c.error),
        Mood::Quiet => (c.text_faint, c.text_muted),
    };
    let name = text(environment.label.clone()).font(font::BODY_MEDIUM).color(c.text).truncate();
    let head = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(status_dot(dot, 8.0))
        .child(icon(Icon::Server, 16.0).color(c.text_muted))
        .child(name.shrink());
    let line = text(status.line).font(font::SMALL).color(ink).wrap();
    row()
        .key(format!("connect-{id}"))
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(16.0)
        .items_center()
        .child(col().grow(1.0).w(0.0).gap(4.0).child(head).child(line))
        .children(buttons(app, environment, phase))
}

fn buttons(app: &App, environment: &LinkedEnvironment, phase: Option<&Phase>) -> Vec<El> {
    let id = environment.environment_id.clone();
    let button = |key: &str, label: String| {
        Button::new(label).key(format!("{key}-{id}")).size(ButtonSize::Sm)
    };
    let Some(phase) = phase else {
        // Connected some other way, so there is nothing to add.
        if app.environments.contains_key(id.as_str()) {
            return Vec::new();
        }
        let label = environment.label.clone();
        let add = t3_prefs::t_in(app, "verb, adds an environment", "Add", &[]);
        let target = id.clone();
        let add = button("add", add).on_press(move |app, tx| {
            connect(app, tx, &target, &label);
            announce(app, tx, &label);
        });
        return vec![add.build(app)];
    };
    let mut out = Vec::new();
    if matches!(phase, Phase::Failed(_) | Phase::Reconnecting(_)) {
        let target = id.clone();
        let retry =
            button("retry", t!(app, "Retry")).on_press(move |app, tx| reconnect(app, tx, &target));
        out.push(retry.build(app));
    }
    let (target, label) = (id.clone(), environment.label.clone());
    let remove = button("remove", t!(app, "Remove"))
        .ghost()
        .on_press(move |app, tx| ask_remove(app, tx, target.clone(), &label));
    out.push(remove.build(app));
    out
}

fn ask_remove(app: &mut App, tx: &mut Tx, id: String, label: &str) {
    let forgets = t!(app, "This forgets its pairing, credentials, and cached threads here.");
    let stays = t!(app, "It stays on your T3 Connect account and keeps its host space.");
    let question =
        Confirm::new(t!(app, "Remove {environment} from this device?", environment = label))
            .body(format!("{forgets} {stays}"))
            .action(t!(app, "Remove from this device"))
            .cancel_label(t!(app, "Cancel"))
            .danger()
            .on_confirm(move |app, tx| remove_connection(app, tx, &id));
    t3_ui::confirm(app, tx, question);
}

#[derive(Clone, Copy)]
enum Mood {
    Good,
    Waiting,
    Bad,
    Quiet,
}

struct Shown {
    line: String,
    tone: Mood,
}

fn status(app: &App, id: &str, phase: Option<&Phase>, reach: Option<&Query<Reach>>) -> Shown {
    if let Some(phase) = phase {
        let (line, tone) = match phase {
            Phase::Connected => {
                (t3_prefs::t_in(app, "connection status", "Connected", &[]), Mood::Good)
            }
            Phase::Connecting => (t!(app, "Connecting..."), Mood::Waiting),
            Phase::WaitingForApproval(failure) => (failure.text(app), Mood::Waiting),
            Phase::Reconnecting(failure) => {
                let reason = failure.text(app);
                let line =
                    t!(app, "Failed to connect. Reconnecting... Reason: {error}", error = reason);
                (line, Mood::Bad)
            }
            Phase::Failed(failure) => {
                let reason = failure.text(app);
                (t!(app, "Connection failed. Reason: {error}", error = reason), Mood::Bad)
            }
        };
        return Shown { line, tone };
    }
    let added = if app.environments.contains_key(id) {
        t!(app, "Saved without T3 Connect")
    } else {
        t!(app, "Not added")
    };
    let (word, tone) = match reach.map(|query| (&query.data, &query.error)) {
        Some((Some(Reach::Online), _)) => (t!(app, "Relay online"), Mood::Good),
        Some((Some(Reach::Offline { tunnel_released: true }), _)) => {
            let line = t!(
                app,
                "Offline for a while, so its T3 Connect tunnel was removed. Start T3 Code on that computer and update it to the latest version to reconnect."
            );
            return Shown { line, tone: Mood::Quiet };
        }
        Some((Some(_), _)) => (t!(app, "Relay offline"), Mood::Quiet),
        Some((None, Some(failure))) => {
            return Shown { line: failure.text(app), tone: Mood::Bad };
        }
        _ => (t!(app, "Checking relay status…"), Mood::Waiting),
    };
    Shown { line: format!("T3 Connect · {added} · {word}"), tone }
}
