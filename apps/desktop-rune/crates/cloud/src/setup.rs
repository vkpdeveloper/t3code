//! The window after a sign-in: publish this machine, then add the others.

use std::time::Duration;

use rune::{El, Tx, col, text};
use serde_json::json;
use t3_core::App;
use t3_prefs::server::{self, primary_environment};
use t3_prefs::{t, ui_state};
use t3_ui::{
    Button, Dialog, SettingsRow, Toast, Toggle, close, font, is_open, open, settings_card,
    settings_line, tabs, toast,
};

use crate::account::{AccountChanged, account};
use crate::connections::phase;
use crate::environments::{check_environments, repeat, tunnel_limit_notice};
use crate::link::{
    LinkLoaded, LinkSettled, LinkWish, can_change_access, can_link, is_link_busy,
    is_out_of_tunnels, link_error, link_state, load_link, set_link,
};
use crate::rows::{connect_rows, has_rows};

const DIALOG: &str = "cloud-setup";
const HIDDEN: &str = "cloud.setup_hidden_for";
const POLL: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Step {
    Publish,
    #[default]
    Devices,
}

#[derive(Default)]
struct Setup {
    /// The machine to publish. `None` when this app may not.
    environment: Option<String>,
    /// Waits for the machine to say what may be changed before it opens.
    waiting: bool,
    step: Step,
    tunnel: bool,
    publish: bool,
    approval: bool,
    hide: bool,
    /// Turning approval on comes before publishing.
    saving: bool,
    /// The link that was asked for here is on its way.
    linking: bool,
}

pub(crate) fn register(app: &mut App) {
    app.insert(Setup::default());
    app.on::<AccountChanged>(|app, tx, changed| {
        *state(app) = Setup::default();
        close(app, tx, DIALOG);
        if changed.fresh && !is_hidden(app) {
            begin(app, tx);
        }
    });
    app.on::<LinkLoaded>(|app, tx, LinkLoaded(environment)| {
        let setup = state(app);
        if setup.waiting && setup.environment.as_deref() == Some(environment.as_str()) {
            decide(app, tx);
        }
    });
    app.on::<LinkSettled>(|app, tx, settled| {
        let setup = state(app);
        if setup.environment.as_deref() != Some(settled.environment.as_str())
            || !std::mem::take(&mut setup.linking)
            || !settled.ok
        {
            return;
        }
        let line = if setup.tunnel {
            t!(app, "This environment is available to your other devices through T3 Connect.")
        } else {
            t!(app, "This environment publishes agent activity to your mobile clients.")
        };
        toast(app, tx, Toast::success(t!(app, "T3 Connect enabled")).description(line));
        go(app, tx, Step::Devices);
    });
}

fn state(app: &mut App) -> &mut Setup {
    app.get_mut::<Setup>()
}

fn is_hidden(app: &App) -> bool {
    let hidden: Vec<String> = ui_state::get(app, HIDDEN).unwrap_or_default();
    account(app).is_some_and(|account| hidden.contains(&account.id))
}

fn begin(app: &mut App, tx: &mut Tx) {
    // One reached through T3 Connect is already published.
    let own = primary_environment(app).filter(|id| phase(app, id).is_none());
    match own {
        Some(id) => {
            let setup = state(app);
            setup.environment = Some(id.to_string());
            setup.waiting = true;
            load_link(app, &id);
        }
        None => show(app, tx, Step::Devices),
    }
}

fn decide(app: &mut App, tx: &mut Tx) {
    let Some(id) = state(app).environment.clone() else { return };
    let known = link_state(app, &id);
    if !can_link(app, &id) || known.is_none() {
        state(app).environment = None;
        return show(app, tx, Step::Devices);
    }
    let me = account(app).map(|account| account.id.as_str());
    let mine = known.filter(|link| {
        link.linked && link.link_revoked != Some(true) && link.cloud_user_id.as_deref() == me
    });
    let (tunnel, publish) =
        mine.map_or((true, true), |link| (link.has_tunnel(), link.publish_agent_activity));
    let setup = state(app);
    (setup.tunnel, setup.publish) = (tunnel, publish);
    show(app, tx, Step::Publish);
}

fn show(app: &mut App, tx: &mut Tx, step: Step) {
    state(app).waiting = false;
    open(app, tx, DIALOG);
    go(app, tx, step);
}

fn go(app: &mut App, tx: &mut Tx, step: Step) {
    state(app).step = step;
    if step == Step::Devices {
        check_environments(app, tx);
        repeat(app, POLL, is_waiting_for_devices, |app| {
            if let Some(handle) = app.handle.clone() {
                handle.update(|app: &mut App, tx: &mut Tx| check_environments(app, tx));
            }
        });
    }
    tx.animated();
}

fn is_waiting_for_devices(app: &App) -> bool {
    is_open(app, DIALOG) && app.get::<Setup>().step == Step::Devices && !has_rows(app)
}

fn is_busy(app: &App) -> bool {
    let setup = app.get::<Setup>();
    setup.saving || setup.environment.as_ref().is_some_and(|id| is_link_busy(app, id))
}

/// Closes the window, and keeps it closed next time if the box is ticked.
pub(crate) fn finish(app: &mut App, tx: &mut Tx) {
    let hide = std::mem::take(&mut state(app).hide);
    close(app, tx, DIALOG);
    let Some(id) = account(app).filter(|_| hide).map(|account| account.id.clone()) else { return };
    let mut hidden: Vec<String> = ui_state::get(app, HIDDEN).unwrap_or_default();
    if !hidden.contains(&id) {
        hidden.push(id);
        ui_state::set(app, HIDDEN, &hidden);
    }
}

fn next(app: &mut App, tx: &mut Tx) {
    let setup = app.get::<Setup>();
    let Some(id) = setup.environment.clone().filter(|_| !is_busy(app)) else { return };
    let required = server::settings(app, &id).require_connect_device_approval;
    if !setup.approval || required {
        return publish(app, tx, &id);
    }
    // Publishing waits for this, so the machine is never reachable without approval.
    state(app).saving = true;
    let patch = json!({ "patch": { "requireConnectDeviceApproval": true } });
    let environment = id.clone();
    app.call(&environment, "server.updateSettings", patch, move |app, tx, result| {
        state(app).saving = false;
        match result {
            Ok(_) => publish(app, tx, &id),
            Err(_) => toast(app, tx, Toast::error(t!(app, "Could not save settings"))),
        }
        tx.animated();
    });
    tx.animated();
}

fn publish(app: &mut App, tx: &mut Tx, environment: &str) {
    let setup = app.get::<Setup>();
    let wish = LinkWish { tunnel: setup.tunnel, publish: setup.publish, hold_webhooks: None };
    // With both off an existing link stays as it is: this window only turns things on.
    if !wish.tunnel && !wish.publish {
        return go(app, tx, Step::Devices);
    }
    state(app).linking = true;
    set_link(app, tx, environment, wish);
}

pub(crate) fn dialog(app: &App) {
    let setup = app.get::<Setup>();
    let busy = is_busy(app);
    let line = t!(
        app,
        "Mesh your devices together. Publish this environment and connect the rest, all in one place."
    );
    Dialog::new(DIALOG, t!(app, "Set up T3 Connect"))
        .description(line)
        .width(560.0)
        .locked(busy)
        .on_close(finish)
        .build(app, |dialog| {
            let hide = Toggle::new("setup-hide", t!(app, "Don't show this again"), setup.hide)
                .on_change(|app, on, _| state(app).hide = on)
                .checkbox(app);
            let dialog = dialog.footer_lead(hide);
            let steps = setup.environment.as_ref().map(|_| {
                let labels = [t!(app, "Publish"), t!(app, "Connect devices")];
                let at = usize::from(setup.step == Step::Devices);
                tabs(app, "setup-steps", &labels, at, |app: &mut App, at, tx: &mut Tx| {
                    if !is_busy(app) {
                        go(app, tx, if at == 0 { Step::Publish } else { Step::Devices });
                    }
                })
            });
            let dialog = match steps {
                Some(steps) => dialog.child(steps),
                None => dialog,
            };
            match (&setup.environment, setup.step) {
                (Some(id), Step::Publish) => {
                    let skip = Button::new(t!(app, "Not now"))
                        .key("setup-skip")
                        .ghost()
                        .disabled(busy)
                        .on_press(|app, tx| go(app, tx, Step::Devices));
                    let label = if busy { t!(app, "Enabling…") } else { t!(app, "Continue") };
                    let next =
                        Button::new(label).key("setup-next").primary().busy(busy).on_press(next);
                    dialog.child(publish_step(app, setup, id, busy)).action(skip).action(next)
                }
                _ => {
                    let done =
                        Button::new(t!(app, "Done")).key("setup-done").primary().on_press(finish);
                    dialog.child(connect_rows(app)).action(done)
                }
            }
        });
}

fn publish_step(app: &App, setup: &Setup, environment: &str, busy: bool) -> El {
    let choice = |key: &str, title: String, line: String, on, off, set: fn(&mut Setup, bool)| {
        let toggle = Toggle::new(key, title.clone(), on)
            .disabled(off)
            .on_change(move |app, on, _| set(state(app), on));
        SettingsRow::new(format!("{key}-row"), title)
            .description(line)
            .control(toggle.switch(app))
            .build(app)
    };
    let mut rows = vec![
        choice(
            "setup-tunnel",
            t!(app, "Publish this environment"),
            t!(app, "Make this environment available to your other devices through T3 Connect."),
            setup.tunnel,
            busy,
            |setup, on| setup.tunnel = on,
        ),
        choice(
            "setup-publish",
            t!(app, "Publish agent activity"),
            t!(
                app,
                "Send activity from this environment to your mobile clients for push notifications and Live Activities."
            ),
            setup.publish,
            busy,
            |setup, on| setup.publish = on,
        ),
    ];
    if can_change_access(app, environment) {
        let required = server::settings(app, environment).require_connect_device_approval;
        rows.push(choice(
            "setup-approval",
            t!(app, "Require approval for new devices"),
            t!(
                app,
                "Devices that sign in to your T3 Connect account wait until someone already connected here approves them."
            ),
            setup.approval || required,
            busy || required,
            |setup, on| setup.approval = on,
        ));
    }
    let mut list = settings_card(app).w_full();
    for (index, row) in rows.into_iter().enumerate() {
        if index > 0 {
            list = list.child(settings_line(app));
        }
        list = list.child(row);
    }
    let out = is_out_of_tunnels(app, environment);
    let error = link_error(app, environment)
        .filter(|_| !out)
        .map(|line| text(line).font(font::SMALL).color(app.colors.error).wrap());
    let limit = out.then(|| tunnel_limit_notice(app));
    col().w_full().gap(12.0).child(list).children(error).children(limit)
}
