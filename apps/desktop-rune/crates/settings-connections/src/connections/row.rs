//! One saved environment: how it is reached, how that goes, and what can be done about it.

use rune::{El, Tx, col, row, text};
use t3_backend::{ConnectionInfo, ConnectionKind, FailureKind, Phase};
use t3_core::App;
use t3_prefs::server::EnvironmentIcon;
use t3_prefs::{t, t_in};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Confirm, Icon, MenuItem, Placement, Toast, font, motion,
};

use super::{Connections, address, state};
use crate::access::scopes::{self, SCOPES};
use crate::access::{granted_word, live};
use crate::machine;

pub fn label<'a>(app: &'a App, info: &'a ConnectionInfo) -> &'a str {
    let known = info.environment.as_deref().filter(|id| app.environments.contains_key(*id));
    known.map_or(&info.label, |id| machine::label(app, id))
}

pub fn is_pinned(app: &App, info: &ConnectionInfo) -> bool {
    info.environment.as_ref().is_some_and(|id| machine::is_pinned(app, id))
}

fn transport(app: &App, info: &ConnectionInfo) -> String {
    let address = info.address.as_deref().unwrap_or_default().trim_end_matches('/');
    match &info.kind {
        ConnectionKind::Ssh(_) => format!("SSH {address}"),
        ConnectionKind::Wsl => "WSL".to_owned(),
        _ if address.is_empty() => t(app, "Remote link", &[]),
        _ => address.to_owned(),
    }
}

/// The state in a few words, and whether it is a problem.
fn status(app: &App, info: &ConnectionInfo) -> (String, bool) {
    if !info.enabled {
        return (t_in(app, "environment switched off", "Off", &[]), false);
    }
    let failure = info.status.failure.as_ref();
    let because = |words: &str, plain: &str| match failure {
        Some(failure) => {
            let reason = failure.message.show(app);
            t(app, words, &[("error", reason.as_str().into())])
        }
        None => t(app, plain, &[]),
    };
    match info.status.phase {
        Phase::Connected => (t(app, "Connected", &[]), false),
        Phase::Connecting if failure.is_none() => (t(app, "Connecting", &[]), false),
        _ if failure.is_some_and(|failure| failure.kind == FailureKind::ApprovalPending) => {
            (t(app, "Waiting for approval", &[]), false)
        }
        Phase::Connecting | Phase::Reconnecting => {
            (because("Reconnecting: {error}", "Reconnecting"), failure.is_some())
        }
        Phase::Blocked => (because("Connection failed: {error}", "Connection failed"), true),
        Phase::Available => (t(app, "Not connected", &[]), false),
    }
}

pub fn view(app: &App, info: &ConnectionInfo) -> El {
    let c = &app.colors;
    let online = info.environment.as_deref().filter(|id| app.environments.contains_key(*id));
    let label = label(app, info);
    let kind = online.map_or(EnvironmentIcon::Server, |id| machine::kind(app, id));
    let update = info.environment.as_ref().filter(|_| info.enabled);
    // A server that restarts to update is expected to be away.
    let is_updating = update.is_some_and(|id| t3_server_updates::is_running(app, id));
    let (words, wrong) = status(app, info);
    let wrong = wrong && !is_updating;
    let version = online.and_then(|id| machine::version(app, id));
    let is_told = !wrong && !(is_updating && info.status.phase != Phase::Connected);
    let facts = [Some(transport(app, info)), is_told.then(|| words.clone()), version];
    let facts = facts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let facts = text(facts).font(font::SMALL).color(c.text_muted).wrap().shrink().min_w(0.0);
    let unfolded = app.get::<Connections>().unfolded.contains(&*info.id);
    let mut subtitle = row().gap(4.0).items_center().child(facts);
    if online.is_some() {
        subtitle = subtitle
            .child(text("·").font(font::SMALL).color(c.text_muted).a11y_hidden())
            .child(permissions_toggle(app, info, unfolded));
    }
    let name = text(label.to_owned()).font(font::BODY_MEDIUM).color(c.text).truncate();
    let problem = wrong.then(|| {
        text(words)
            .font(font::SMALL)
            .color(c.error)
            .wrap()
            .selectable(true)
            .key("problem")
            .transition(motion::rise())
    });
    let head = row()
        .w_full()
        .gap(12.0)
        .items_center()
        .child(machine::icon(app, kind, 16.0))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(name)
                .child(subtitle)
                .children(problem)
                .children(update.and_then(|id| t3_server_updates::line(app, id))),
        )
        .children(update.and_then(|id| t3_server_updates::action(app, id)))
        .children((!is_updating).then(|| retry(app, info)).flatten())
        .children(pin(app, info, label))
        .child(power(app, info, label))
        .child(more(app, info, label));
    let details = online.map(|id| {
        motion::expand(format!("permissions-{}", info.id), unfolded, permissions(app, id))
    });
    col()
        .w_full()
        .px(16.0)
        .py(11.0)
        .child(head.opacity(if info.enabled { 1.0 } else { 0.65 }))
        .children(details)
}

fn permissions_toggle(app: &App, info: &ConnectionInfo, open: bool) -> El {
    let c = &app.colors;
    let id = info.id.to_string();
    row()
        .key(format!("permissions-toggle-{id}"))
        .gap(3.0)
        .items_center()
        .radius(4.0)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, c.focus)
        .role("button")
        .label(t(app, "Permissions", &[]))
        .expanded(open)
        .cursor(rune::Cursor::Pointer)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            let unfolded = &mut state(app).unfolded;
            if !unfolded.remove(&id) {
                unfolded.insert(id.clone());
            }
            tx.animated();
        })
        .child(text(t(app, "Permissions", &[])).font(font::SMALL).color(c.text_muted))
        .child(t3_ui::disclosure_chevron(app, open, 12.0))
}

fn permissions(app: &App, environment: &str) -> El {
    let c = &app.colors;
    let env = live::environment(app, environment);
    let lines = env.iter().flat_map(|env| {
        SCOPES.iter().map(move |scope| {
            let granted = env.scopes.is_some_and(|held| scopes::has(held, scope.id));
            let title = text(t(app, scope.title, &[])).font(font::SMALL).color(c.text).wrap();
            let title = col().grow(1.0).shrink().child(title);
            row()
                .w_full()
                .min_h(26.0)
                .gap(16.0)
                .items_center()
                .child(title)
                .child(granted_word(app, env, granted))
        })
    });
    let words = "These permissions apply to this client’s current connection.";
    col()
        .w_full()
        .pl(28.0)
        .pt(10.0)
        .gap(2.0)
        .child(crate::note(app, t(app, words, &[])))
        .children(lines)
}

/// Only while it waits or has given up: an open connection has nothing to retry.
fn retry(app: &App, info: &ConnectionInfo) -> Option<El> {
    let waits = matches!(info.status.phase, Phase::Reconnecting | Phase::Blocked);
    let id = info.id.clone();
    (info.enabled && waits).then(|| {
        Button::new(t(app, "Retry now", &[]))
            .key(format!("retry-{id}"))
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Xs)
            .on_press(move |app, tx| t3_backend::retry(app, tx, &id))
            .build(app)
    })
}

fn pin(app: &App, info: &ConnectionInfo, label: &str) -> Option<El> {
    let environment = info.environment.clone()?;
    let pinned = machine::is_pinned(app, &environment);
    let words = if pinned { "Unpin {label}" } else { "Pin {label}" };
    let button = Button::icon(
        if pinned { Icon::PinOff } else { Icon::Pin },
        t(app, words, &[("label", label.into())]),
    );
    let button = button
        .key(format!("pin-{}", info.id))
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .on_press(move |app, tx| machine::toggle_pin(app, tx, &environment));
    Some(button.build(app))
}

fn power(app: &App, info: &ConnectionInfo, label: &str) -> El {
    let words = if info.enabled { "Switch off {label}" } else { "Switch on {label}" };
    let words = t(app, words, &[("label", label.into())]);
    let id = info.id.clone();
    t3_ui::switch(app, format!("power-{id}"), words, info.enabled, move |app, on, tx| {
        t3_backend::set_enabled(app, tx, &id, on);
        tx.animated();
    })
}

fn more(app: &App, info: &ConnectionInfo, label: &str) -> El {
    let words = t(app, "More actions for {label}", &[("label", label.into())]);
    let trigger = Button::icon(Icon::Ellipsis, words)
        .key(format!("more-{}", info.id))
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .build(app);
    t3_ui::menu(app, &format!("more-menu-{}", info.id), trigger, |menu| {
        let machine_items = info.environment.as_ref().map(|id| machine::menu_items(app, id));
        let url = info.environment.as_deref().and_then(|id| machine::mcp_url(app, id));
        let copy_url = url.map(|url| {
            MenuItem::new(t(app, "Copy MCP URL", &[])).key("mcp").icon(Icon::Copy).on_select(
                move |app, tx| {
                    t3_ui::copy(tx, url.clone());
                    let words = "Add it to an agent, e.g. claude mcp add --transport http t3 {url}";
                    let words = t(app, words, &[("url", url.as_str().into())]);
                    let toast = Toast::success(t(app, "MCP URL copied", &[])).description(words);
                    t3_ui::toast(app, tx, toast);
                },
            )
        });
        let edit = (info.kind == ConnectionKind::Remote).then(|| {
            let info = info.clone();
            MenuItem::new(t(app, "Change address…", &[]))
                .key("address")
                .icon(Icon::Link)
                .on_select(move |app, tx| address::open(app, tx, &info))
        });
        let menu = menu
            .placement(Placement::BottomEnd)
            .items(machine_items.into_iter().flatten())
            .items(copy_url)
            .items(edit);
        // The server inside WSL belongs to this app: it can be switched off, not forgotten.
        if info.kind == ConnectionKind::Wsl {
            return menu;
        }
        let (id, name) = (info.id.clone(), label.to_owned());
        menu.separator().item(
            MenuItem::new(t(app, "Remove from this device…", &[]))
                .key("remove")
                .icon(Icon::Trash2)
                .danger()
                .on_select(move |app, tx| ask_remove(app, tx, id.to_string(), &name)),
        )
    })
}

fn ask_remove(app: &mut App, tx: &mut Tx, id: String, label: &str) {
    let title = "Remove {environment} from this device?";
    let words = "This forgets its pairing, credentials, and cached threads here. Switch it off instead to keep it saved.";
    let question = Confirm::new(t(app, title, &[("environment", label.into())]))
        .body(t(app, words, &[]))
        .action(t(app, "Remove", &[]))
        .cancel_label(t(app, "Cancel", &[]))
        .danger()
        .on_confirm(move |app, tx| {
            t3_backend::remove(app, tx, &id);
            t3_store::forget_environment(app, tx, &id.as_str().into());
            tx.animated();
        });
    t3_ui::confirm(app, tx, question);
}
