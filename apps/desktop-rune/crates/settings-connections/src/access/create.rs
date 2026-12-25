//! The dialog that makes a one-time pairing link.

use rune::{El, TextEdit, Tx, col, row, text};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::{t, tr};
use t3_ui::{Button, ButtonSize, Dialog, FieldSize, Icon, Toggle, font};

use super::scopes::{self, Preset, SCOPES};
use super::{live, rows, state};
use crate::http;

pub const DIALOG: &str = "create-pairing-link";

#[derive(Default)]
pub struct Create {
    environment: Option<EnvironmentId>,
    label: TextEdit,
    /// `None` until the person changes the standard set.
    picked: Option<Vec<String>>,
    busy: bool,
}

pub fn open(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    state(app).create = Create { environment: Some(environment.clone()), ..Create::default() };
    t3_ui::open(app, tx, DIALOG);
}

/// What this app may hand out there, and what is picked of it.
fn grant(app: &App) -> (Vec<String>, Vec<String>) {
    let create = &app.get::<super::Access>().create;
    let env = create.environment.as_ref().and_then(|id| live::environment(app, id));
    let held = env.and_then(|env| env.scopes).unwrap_or_default().to_vec();
    let picked = match &create.picked {
        Some(picked) => picked.iter().filter(|id| scopes::has(&held, id)).cloned().collect(),
        None => Preset::Standard.scopes(&held),
    };
    (held, picked)
}

pub fn dialog(app: &App) {
    let title = t(app, "Create pairing link", &[]);
    let busy = app.get::<super::Access>().create.busy;
    Dialog::new(DIALOG, title).width(448.0).locked(busy).build(app, |dialog| {
        let create = &app.get::<super::Access>().create;
        let (held, picked) = grant(app);
        let label = t(app, "Client label (optional)", &[]);
        let field = t3_ui::input(&create.label, label.clone(), FieldSize::Md)
            .placeholder(t(app, "e.g. Living room iPad", &[]))
            .disabled(busy)
            .autofocus()
            .on_edit(|app: &mut App| &mut state(app).create.label)
            .on_submit(submit);
        let field = field.build(&app.kit).key("client-label");
        let submit_label = if busy { "Creating…" } else { "Create link" };
        dialog
            .description(t(
                app,
                "Generate a one-time link that another device can use to pair with this backend as an authorized client.",
                &[],
            ))
            .child(t3_ui::labelled(app, label, field, None))
            .child(permissions(app, &held, &picked, busy))
            .cancel(t(app, "Cancel", &[]))
            .action(
                Button::new(t(app, submit_label, &[]))
                    .key("create-link")
                    .primary()
                    .busy(busy)
                    .disabled(picked.is_empty())
                    .on_press(submit),
            )
    });
}

fn permissions(app: &App, held: &[String], picked: &[String], busy: bool) -> El {
    let c = &app.colors;
    let current = Preset::matching(picked, held);
    let preset = |label: &str, preset: Preset| {
        Button::new(t(app, label, &[]))
            .key(label.to_owned())
            .size(ButtonSize::Xs)
            .pressed(current == Some(preset))
            .disabled(busy || preset.scopes(held).is_empty())
            .on_press(move |app, tx| {
                let scopes = preset.scopes(&grant(app).0);
                state(app).create.picked = Some(scopes);
                tx.animated();
            })
            .build(app)
    };
    let words = col()
        .grow(1.0)
        .shrink()
        .gap(2.0)
        .child(text(t(app, "Permissions", &[])).font(font::BODY_MEDIUM).color(c.text))
        .child(crate::note(app, t(app, "Limit what the paired client can do.", &[])));
    let presets = row()
        .gap(6.0)
        .child(preset("Read only", Preset::ReadOnly))
        .child(preset("Standard", Preset::Standard));
    let offered = SCOPES.iter().filter(|scope| scopes::has(held, scope.id));
    let list = offered.map(|scope| {
        let on = scopes::has(picked, scope.id);
        let toggle = Toggle::new(format!("scope-{}", scope.id), t(app, scope.title, &[]), on)
            .description(t(app, scope.description, &[]))
            .disabled(busy)
            .on_change(|app, on, tx| {
                let mut picked = grant(app).1;
                scopes::toggle(&mut picked, scope.id, on);
                state(app).create.picked = Some(picked);
                tx.animated();
            })
            .checkbox(app);
        // Said under the list, where it stays in view.
        let warning = scope.warning.filter(|_| scope.id != "access:write");
        let warning = warning.map(|warning| {
            t3_ui::motion::expand(
                format!("warn-{}", scope.id),
                on,
                row().pl(26.0).pt(4.0).child(warn(app, warning)),
            )
        });
        col().w_full().px(12.0).py(9.0).child(toggle).children(warning)
    });
    let list = t3_ui::settings_card(app).w_full().py(3.0).children(list);
    let access = SCOPES.iter().find(|scope| scope.id == "access:write");
    let access = access.and_then(|scope| scope.warning).map(|warning| {
        let on = scopes::has(picked, "access:write");
        t3_ui::motion::expand("warn-access", on, row().child(warn(app, warning)))
    });
    let none = t3_ui::motion::expand(
        "warn-none",
        picked.is_empty(),
        text(t(app, "Select at least one permission.", &[])).font(font::SMALL).color(c.error),
    );
    col()
        .w_full()
        .gap(10.0)
        .child(row().w_full().gap(12.0).items_center().child(words).child(presets))
        .child(list)
        .child(col().w_full().children(access).child(none))
}

fn warn(app: &App, words: &str) -> El {
    let ink = app.colors.attention;
    row()
        .w_full()
        .gap(6.0)
        .items_start()
        .child(row().pt(2.0).child(t3_ui::icon(Icon::TriangleAlert, 12.0).color(ink)))
        .child(text(t(app, words, &[])).font(font::SMALL).color(ink).wrap().shrink())
}

fn submit(app: &mut App, tx: &mut Tx) {
    let (_, scopes) = grant(app);
    let create = &mut state(app).create;
    let Some(environment) = create.environment.clone() else { return };
    if create.busy || scopes.is_empty() {
        return;
    }
    create.busy = true;
    let label = create.label.text.trim().to_owned();
    tx.animated();
    let mut body = json!({ "scopes": scopes });
    if !label.is_empty() {
        body["label"] = label.into();
    }
    let env = environment.clone();
    http::post(app, &environment, "/api/auth/pairing-token", body, move |app, tx, result| {
        state(app).create.busy = false;
        let made = result.and_then(|reply| {
            let field = |key: &str| reply[key].as_str().map(str::to_owned);
            let made = field("id").zip(field("credential"));
            made.ok_or_else(|| tr(app).t("Failed to create pairing URL.", &[]))
        });
        match made {
            Ok((id, credential)) => {
                let access = state(app);
                access.created.insert(id.clone(), credential);
                access.share_open = true;
                access.share_choice = None;
                access.open = Some(rows::link_key(&env, &id));
                t3_ui::close(app, tx, DIALOG);
                t3_ui::open(app, tx, super::details::DIALOG);
            }
            Err(reason) => http::failed(app, tx, "Could not create pairing URL", &reason),
        }
        tx.animated();
    });
}

/// The code another machine links itself with, at `access`. Only the reply knows it.
pub fn mint_link_code(
    app: &App,
    environment: &str,
    access: &str,
    reply: impl FnOnce(&mut App, &mut Tx, Result<String, String>) + Send + 'static,
) {
    let body = json!({ "label": "T3 Code link", "access": access, "purpose": "peer-link" });
    let access = access.to_owned();
    http::post(app, environment, "/api/auth/pairing-token", body, move |app, tx, result| {
        let code = result.ok().and_then(|made: Value| {
            let right = made["purpose"] == "peer-link" && made["access"] == access.as_str();
            made["credential"].as_str().filter(|_| right).map(str::to_owned)
        });
        let words = "Could not get a pairing code from there. Paste a code from there instead.";
        let code = code.ok_or_else(|| t(app, words, &[]));
        reply(app, tx, code);
    });
}
