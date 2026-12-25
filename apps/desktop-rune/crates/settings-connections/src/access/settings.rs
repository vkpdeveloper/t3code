//! Settings that several environments share, and what this app may do on each.

use rune::{Cx, El, col, row, text};
use t3_core::{App, EnvironmentId};
use t3_prefs::server::{self, ServerSettings};
use t3_prefs::{t, t_in, tr};
use t3_ui::{Button, ButtonKind, ButtonSize, Dialog, SettingsRow, SettingsSection, Toggle, font};

use super::clients::framed;
use super::connect::{self, Switch};
use super::environment::{APPROVAL, PREVIEW, granted_word, has_approval};
use super::live::Env;
use super::scopes::{self, SCOPES};
use crate::machine;

const PERMISSIONS: &str = "access-permissions";
const COLUMN: f32 = 120.0;

pub fn view(app: &App, cx: &Cx<App>, envs: &[Env]) -> El {
    let writable = || envs.iter().filter(|env| env.online && env.can_write);
    let approval: Vec<_> = writable().filter(|env| has_approval(app, env)).collect();
    let preview: Vec<_> = writable()
        .filter(|env| server::capability(app, &env.id, "previewTunnelSetting"))
        .filter(|env| machine::policy_denies(app, &env.id, "previewTunnel").is_none())
        .collect();
    permissions_dialog(app, cx, envs);
    let summary = summary(app, envs).unwrap_or_else(|| t(app, "Checking…", &[]));
    let show = Button::new(t(app, "Show", &[]))
        .key("permissions-show")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Xs)
        .on_press(|app, tx| t3_ui::open(app, tx, PERMISSIONS))
        .build(app);
    let words = "A change applies to every environment that is connected and allows it.";
    SettingsSection::new(t(app, "Settings", &[]))
        .description(t(app, words, &[]))
        .rows(shared(
            app,
            "connect-device-approval",
            APPROVAL,
            "Devices that sign in to your T3 Connect account wait until someone already connected approves them.",
            &approval,
            |settings| &mut settings.require_connect_device_approval,
        ))
        .rows(connect::shared(app, envs, Switch::Tunnel))
        .rows(shared(
            app,
            "preview-tunnel",
            PREVIEW,
            "Lets other devices open an environment's local servers. Off: browser tabs stream from it instead.",
            &preview,
            |settings| &mut settings.enable_preview_tunnel,
        ))
        .rows(connect::shared(app, envs, Switch::Activity))
        .rows(connect::shared(app, envs, Switch::Webhooks))
        .rows(connect::problems(app, envs))
        .row(
            SettingsRow::new("session-permissions", t(app, "Your permissions", &[]))
                .description(summary)
                .control(show)
                .build(app),
        )
        .build(app)
        .key("access-settings")
}

/// One switch for the same setting on every environment that has it.
fn shared(
    app: &App,
    key: &str,
    title: &str,
    words: &str,
    envs: &[&Env],
    field: fn(&mut ServerSettings) -> &mut bool,
) -> Option<El> {
    if envs.is_empty() {
        return None;
    }
    let is_on = |env: &&&Env| *field(&mut server::settings(app, &env.id).clone());
    let count = envs.iter().filter(is_on).count();
    let mixed = count > 0 && count < envs.len();
    let ids: Vec<EnvironmentId> = envs.iter().map(|env| env.id.clone()).collect();
    let title = t(app, title, &[]);
    let switch = Toggle::new(format!("{key}-switch"), title.clone(), count == envs.len())
        .mixed(mixed)
        .on_change(move |app, on, tx| {
            for id in &ids {
                server::update(app, tx, id, |settings| *field(settings) = on);
            }
        })
        .switch(app);
    Some(SettingsRow::new(key, title).description(t(app, words, &[])).control(switch).build(app))
}

/// What this app may do, in a word when every environment agrees.
fn summary(app: &App, envs: &[Env]) -> Option<String> {
    let mut known = envs.iter().filter_map(|env| env.scopes);
    let first = known.next()?;
    if known.any(|scopes| !scopes::same(scopes, first)) {
        return Some(t_in(app, "values differ across targets", "Mixed", &[]));
    }
    Some(scopes::summary(&tr(app), first))
}

fn permissions_dialog(app: &App, cx: &Cx<App>, envs: &[Env]) {
    let c = &app.colors;
    let name_width = if cx.window_width() < 640.0 { 150.0 } else { 220.0 };
    let width = (name_width + COLUMN * envs.len() as f32 + 48.0).clamp(448.0, 760.0);
    Dialog::new(PERMISSIONS, t(app, "Your permissions", &[])).width(width).build(app, |dialog| {
        let line = |name: El, cells: Vec<El>| {
            let cells = cells
                .into_iter()
                .map(|cell| row().w(COLUMN).grow(1.0).px(8.0).items_center().child(cell));
            row()
                .w_full()
                .min_h(34.0)
                .items_center()
                .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
                .child(row().w(name_width).px(12.0).items_center().child(name))
                .children(cells)
        };
        let small = |words: String| text(words).font(font::SMALL_MEDIUM).color(c.text);
        let heads = envs.iter().map(|env| small(env.label.to_owned()).truncate()).collect();
        let head = line(small(t(app, "Permission", &[])), heads);
        let rows = SCOPES.iter().map(|scope| {
            let cells = envs.iter().map(|env| {
                let granted = env.scopes.is_some_and(|held| scopes::has(held, scope.id));
                granted_word(app, env, granted)
            });
            let name = text(t(app, scope.title, &[])).font(font::SMALL).color(c.text).wrap();
            line(name, cells.collect())
        });
        let table = col()
            .grow(1.0)
            .min_w(name_width + COLUMN * envs.len() as f32)
            .child(head)
            .children(rows);
        dialog
            .description(t(app, "What this client may do on each environment.", &[]))
            .child(t3_ui::settings_card(app).child(framed("permissions-table", table)))
    });
}
