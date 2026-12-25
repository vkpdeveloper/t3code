//! One environment's own settings: its version, address, and what this app may do there.

use rune::{El, Tx, col, row, text};
use t3_core::App;
use t3_prefs::{server, t, t_in};
use t3_ui::{Button, ButtonKind, ButtonSize, SettingsRow, SettingsSection, font, motion};

use super::live::Env;
use super::scopes::{self, SCOPES};
use super::{Access, state};
use crate::{machine, share};

pub const APPROVAL: &str = "Require approval for new devices";
pub const PREVIEW: &str = "Preview tunnel";

pub fn view(app: &App, env: &Env) -> El {
    let more = machine::more_button(app, "access-environment");
    let more = t3_ui::menu(app, "access-environment-menu", more, |menu| {
        menu.placement(t3_ui::Placement::BottomEnd).items(machine::menu_items(app, &env.id))
    });
    SettingsSection::new(env.label)
        .action(more)
        .rows(version(app, env))
        .rows(super::host::rows(app, env))
        .rows(super::connect::rows(app, env))
        .rows(approval(app, env))
        .rows(mcp_url(app, env))
        .rows(preview_tunnel(app, env))
        .row(permissions(app, env))
        .build(app)
        .key("access-settings")
}

fn version(app: &App, env: &Env) -> Option<El> {
    let version = machine::version(app, &env.id)?;
    let base = app.environments.get(&env.id)?.http_base.trim_end_matches('/');
    let mut row = SettingsRow::new("server-version", t(app, "Version", &[]))
        .description(format!("{version} · {base}"));
    if let Some(update) = t3_server_updates::action(app, &env.id) {
        row = row.control(update);
    }
    if let Some(line) = t3_server_updates::line(app, &env.id) {
        row = row.below(line);
    }
    Some(row.build(app))
}

/// Only with a tunnel: without one there is nobody to approve. Older servers list no devices.
pub fn has_approval(app: &App, env: &Env) -> bool {
    env.lists.is_some_and(|lists| lists.connect_devices.is_some())
        && t3_cloud::has_active_tunnel(app, &env.id)
}

fn approval(app: &App, env: &Env) -> Option<El> {
    if !has_approval(app, env) {
        return None;
    }
    let title = t(app, APPROVAL, &[]);
    let id = env.id.clone();
    let words = "Devices that sign in to your T3 Connect account wait until someone already connected here approves them.";
    let switch = t3_ui::Toggle::new("approval-switch", title.clone(), env.approval_required)
        .disabled(!env.can_write)
        .on_change(move |app, on, tx| {
            server::update(app, tx, &id, |settings| {
                settings.require_connect_device_approval = on;
            });
        })
        .switch(app);
    let row = SettingsRow::new("connect-device-approval", title)
        .description(t(app, words, &[]))
        .control(switch);
    Some(row.build(app))
}

fn mcp_url(app: &App, env: &Env) -> Option<El> {
    let url = machine::mcp_url(app, &env.id)?;
    let words = if share::is_loopback(&url) {
        "Give this URL to an agent running on this machine: {url}"
    } else {
        "Give this URL to an agent that can reach this environment: {url}"
    };
    let words = t(app, words, &[("url", url.as_str().into())]);
    let label = t(app, "Copy", &[]);
    let copied = t3_ui::is_copied(app, "mcp-url");
    let copy = Button::new(if copied { t(app, "Copied", &[]) } else { label })
        .key("copy-mcp-url")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .on_press(move |app, tx| t3_ui::copy_marked(app, tx, "mcp-url", url.clone()))
        .build(app);
    let row = SettingsRow::new("mcp-url", t(app, "MCP URL", &[])).description(words).control(copy);
    Some(row.build(app))
}

fn preview_tunnel(app: &App, env: &Env) -> Option<El> {
    if !server::capability(app, &env.id, "previewTunnelSetting") {
        return None;
    }
    let denied = machine::policy_denies(app, &env.id, "previewTunnel");
    let on = denied.is_none() && server::settings(app, &env.id).enable_preview_tunnel;
    let id = env.id.clone();
    let words = "Lets other devices open this machine's local servers: browser tabs loaded on the device, Open on this device, and port forwarding. Off: browser tabs stream from this machine.";
    let switch =
        t3_ui::Toggle::new("preview-tunnel-switch", t(app, "Allow the preview tunnel", &[]), on)
            .disabled(!env.can_write)
            .on_change(move |app, on, tx| {
                server::update(app, tx, &id, |settings| settings.enable_preview_tunnel = on);
            })
            .switch(app);
    let row = SettingsRow::new("preview-tunnel", t(app, PREVIEW, &[]))
        .description(t(app, words, &[]))
        .locked(denied)
        .control(switch);
    Some(row.build(app))
}

fn permissions(app: &App, env: &Env) -> El {
    let c = &app.colors;
    let open = app.get::<Access>().permissions_open;
    let header = row()
        .key("permissions-toggle")
        .w_full()
        .h(44.0)
        .px(16.0)
        .gap(8.0)
        .items_center()
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, c.focus)
        .role("button")
        .label(t(app, "Permissions", &[]))
        .expanded(open)
        .on_press(|app: &mut App, tx: &mut Tx| {
            let access = state(app);
            access.permissions_open = !access.permissions_open;
            tx.animated();
        })
        .child(text(t(app, "Permissions", &[])).font(font::BODY_MEDIUM).color(c.text))
        .child(t3_ui::disclosure_chevron(app, open, 12.0));
    let lines = SCOPES.iter().map(|scope| {
        let granted = env.scopes.is_some_and(|held| scopes::has(held, scope.id));
        let title = text(t(app, scope.title, &[])).font(font::SMALL).color(c.text).wrap().shrink();
        row()
            .w_full()
            .min_h(28.0)
            .gap(16.0)
            .items_center()
            .child(col().grow(1.0).shrink().child(title))
            .child(granted_word(app, env, granted))
    });
    let words = "These permissions apply to this client’s current connection.";
    let list = col()
        .w_full()
        .px(16.0)
        .pb(12.0)
        .gap(2.0)
        .child(crate::note(app, t(app, words, &[])))
        .children(lines);
    col().key("session-permissions").w_full().child(header).child(motion::expand(
        "permissions-list",
        open,
        list,
    ))
}

pub fn granted_word(app: &App, env: &Env, granted: bool) -> El {
    let c = &app.colors;
    let (words, ink) = if env.scopes.is_none() {
        let words = if env.failure.is_some() { "Couldn't check" } else { "Checking…" };
        (t(app, words, &[]), c.text_muted)
    } else if granted {
        (t_in(app, "a permission a client has", "Allowed", &[]), c.text)
    } else {
        (t_in(app, "a permission a client lacks", "Not granted", &[]), c.text_faint)
    };
    text(words).font(font::SMALL).color(ink)
}
