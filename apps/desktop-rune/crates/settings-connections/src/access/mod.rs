//! Who can reach each environment: clients, pairing links and devices waiting for approval.

mod approvals;
mod clients;
mod connect;
pub mod create;
mod details;
mod environment;
mod host;
mod link;
pub mod live;
mod model;
mod revoke;
mod rows;
pub mod scopes;
mod settings;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use rune::{Cx, El, Pixels, TextEdit, Tx, col, el, row};
use t3_core::{App, EnvironmentId, Route, intent};
use t3_prefs::{now_ms, t, tr};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, MenuItem, Select, SettingsRow, SettingsSection};

use crate::machine;

const MINUTE: i64 = 60_000;

#[derive(Default)]
struct Access {
    /// The one environment the page is about, or all of them.
    chosen: Option<EnvironmentId>,
    /// The row whose details are open.
    open: Option<String>,
    create: create::Create,
    /// Codes of links made here, by link id. The server never shows them again.
    created: HashMap<String, String>,
    share_open: bool,
    /// The address picked to share a link with, by origin.
    share_choice: Option<String>,
    revoke: Option<revoke::Ask>,
    /// Pairing links and device requests being answered.
    answering: HashSet<String>,
    permissions_open: bool,
    tailscale_port: TextEdit,
    qr: RefCell<Option<(String, Pixels)>>,
    announced: approvals::Announced,
    connect: connect::Connect,
}

pub fn register(app: &mut App) {
    app.insert(Access::default());
    app.insert(live::Live::default());
    connect::register(app);
}

pub use environment::granted_word;

fn state(app: &mut App) -> &mut Access {
    app.get_mut::<Access>()
}

/// Takes away what was asked about an environment that went away.
pub fn left(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    live::forget(app, environment);
    approvals::announce(app, tx, environment);
}

pub fn show(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    state(app).chosen = Some(environment.clone());
    app.emit(tx, intent::Navigate(Route::Settings("access")));
    tx.animated();
}

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    let now = now_ms();
    let envs = live::environments(app);
    let chosen = app.get::<Access>().chosen.clone();
    let shown: Vec<_> = match &chosen {
        Some(id) => envs.iter().filter(|env| env.id == *id).cloned().collect(),
        None => envs.clone(),
    };
    let tr = tr(app);
    let rows = rows::build(&tr, &shown, now);
    if rows.iter().any(|row| row.states.iter().any(|state| matches!(state, rows::State::Time(_)))) {
        cx.wake_at_unix((now / MINUTE + 1) * MINUTE);
    }
    if let Some(end) = rows.iter().filter_map(|row| row.link.map(|link| link.expires_at)).min() {
        cx.wake_at_unix(end + 1);
    }
    create::dialog(app);
    details::dialog(app, &shown, &rows, now);
    revoke::dialog(app);
    host::dialog(app);
    machine::rename_dialog(app);
    // Another machine or account has more to read.
    let read = format!("connect-{}-{}", envs.len(), t3_cloud::account(app).is_some());
    let follow = el().key(read).absolute(0.0, 0.0).size(0.0, 0.0).on_mount(connect::follow);
    let mut page = col().key("access-page").w_full().gap(28.0).child(follow);
    if envs.len() > 1 {
        page = page.child(picker(app, &envs, chosen.as_ref()));
    }
    match (shown.as_slice(), chosen) {
        ([], Some(_)) if !envs.is_empty() => page.child(gone(app)),
        ([], _) => page.child(nothing(app)),
        ([env], _) => page
            .child(clients::view(app, cx, &shown, &rows))
            .children(approvals::section(app, env, now))
            .child(
                col().key("connections-environment").w_full().child(environment::view(app, env)),
            ),
        _ => {
            page.child(clients::view(app, cx, &shown, &rows)).child(settings::view(app, cx, &shown))
        }
    }
}

fn picker(app: &App, envs: &[live::Env], chosen: Option<&EnvironmentId>) -> El {
    const ALL: &str = "";
    let mut select = Select::new("access-environment", t(app, "Environment", &[]))
        .option(ALL, t(app, "All environments", &[]))
        .current(chosen.map_or(ALL, |id| &**id))
        .on_change(|app, id, tx| {
            state(app).chosen = (id != ALL).then(|| id.into());
            tx.animated();
        });
    for env in envs {
        select = select.option(env.id.to_string(), env.label.to_owned());
    }
    row().w_full().px(16.0).child(select.build(app))
}

fn gone(app: &App) -> El {
    let back = Button::new(t(app, "All environments", &[]))
        .key("access-all")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Xs)
        .on_press(|app, tx| {
            state(app).chosen = None;
            tx.animated();
        })
        .build(app);
    let title = t(app, "This environment is no longer available.", &[]);
    t3_ui::settings_card(app).child(SettingsRow::new("access-gone", title).control(back).build(app))
}

fn nothing(app: &App) -> El {
    let title = t(app, "No environment selected", &[]);
    let words = t(app, "Connect an environment to view its settings and access.", &[]);
    SettingsSection::new(t(app, "Clients", &[]))
        .row(SettingsRow::new("access-none", title).description(words).build(app))
        .build(app)
}

/// "Create link", straight to the dialog for one environment and through a menu for several.
fn create_button(app: &App, envs: &[live::Env]) -> Option<El> {
    let able: Vec<_> = envs.iter().filter(|env| env.online && env.can_create_link).collect();
    let button = Button::new(t(app, "Create link", &[]))
        .key("access-create")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .lead(Icon::Plus);
    match able[..] {
        [] => None,
        [env] if envs.len() == 1 => {
            let id = env.id.clone();
            Some(button.on_press(move |app, tx| create::open(app, tx, &id)).build(app))
        }
        _ => Some(t3_ui::menu(app, "access-create-menu", button.build(app), |menu| {
            menu.placement(t3_ui::Placement::BottomEnd).items(able.iter().map(|env| {
                let id = env.id.clone();
                MenuItem::new(env.label.to_owned())
                    .key(id.to_string())
                    .lead(machine::icon(app, env.machine, 14.0))
                    .on_select(move |app, tx| {
                        state(app).chosen = Some(id.clone());
                        create::open(app, tx, &id);
                    })
            }))
        })),
    }
}
