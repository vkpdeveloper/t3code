//! T3 Connect devices that wait to be let in: a toast wherever the user is, and a section here.

use std::collections::HashMap;
use std::time::Duration;

use rune::{El, Tx, col, row, text};
use serde_json::json;
use t3_core::{App, EnvironmentId};
use t3_prefs::{now_ms, t, tr};
use t3_ui::{Button, ButtonKind, ButtonSize, SettingsSection, Toast, font};

use super::live::{self, Env};
use super::model::PairingLink;
use super::{Access, link, rows, show, state};
use crate::http;

/// Requests a toast was shown for, with the environment each waits on.
pub type Announced = HashMap<String, EnvironmentId>;

const DENIED: &str = "Could not deny the device";

struct Request {
    id: String,
    device: String,
    code: String,
    expires_at: i64,
}

/// Offers every new request on `environment` once, and takes down toasts nobody can answer.
pub fn announce(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    let now = now_ms();
    let tr = tr(app);
    let env = live::environment(app, environment).filter(|env| env.can_write);
    let label = env.as_ref().map(|env| env.label.to_owned()).unwrap_or_default();
    let lists = env.and_then(|env| env.lists);
    let waiting: Vec<_> = lists.map(|lists| lists.requests(now)).unwrap_or_default();
    let waiting = waiting.into_iter().filter_map(|link| {
        let request = link.connect_device_request.as_ref()?;
        Some(Request {
            id: link.id.clone(),
            device: rows::device_name(&tr, request.client.as_ref()),
            code: request.verification_code.clone(),
            expires_at: link.expires_at,
        })
    });
    let waiting: Vec<_> = waiting.collect();
    let announced = &mut state(app).announced;
    let over: Vec<_> = announced
        .iter()
        .filter(|(id, on)| *on == environment && !waiting.iter().any(|request| request.id == **id))
        .map(|(id, _)| id.clone())
        .collect();
    announced.retain(|id, _| !over.contains(id));
    let new: Vec<_> =
        waiting.into_iter().filter(|request| !announced.contains_key(&request.id)).collect();
    announced.extend(new.iter().map(|request| (request.id.clone(), environment.clone())));
    for id in over {
        t3_ui::dismiss_toast(app, tx, &toast_key(&id));
    }
    for request in new {
        let title = tr.t(
            "A device wants to connect to {environmentLabel}",
            &[("environmentLabel", label.as_str().into())],
        );
        let words = tr.t(
            "{device}. Approve only if it shows code {code}.",
            &[("device", request.device.into()), ("code", request.code.into())],
        );
        let left = Duration::from_millis((request.expires_at - now).max(0) as u64);
        let (id, env, review) = (request.id.clone(), environment.clone(), environment.clone());
        t3_ui::toast(
            app,
            tx,
            Toast::info(title)
                .key(toast_key(&request.id))
                .description(words)
                .duration(left)
                .action(tr.t("Approve", &[]), move |app, tx| approve(app, tx, &env, &id))
                .action(tr.t("Review", &[]), move |app, tx| show(app, tx, &review)),
        );
    }
}

fn toast_key(id: &str) -> String {
    format!("connect-device-{id}")
}

fn approve(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, id: &str) {
    if !state(app).answering.insert(id.to_owned()) {
        return;
    }
    tx.animated();
    let (env, link) = (environment.clone(), id.to_owned());
    let path = "/api/auth/connect-devices/approve";
    http::post(app, environment, path, json!({ "pairingLinkId": id }), move |app, tx, result| {
        state(app).answering.remove(&link);
        tx.animated();
        if let Err(reason) = result {
            http::failed(app, tx, "Could not approve the device", &reason);
            state(app).announced.remove(&link);
            announce(app, tx, &env);
        }
    });
}

pub fn section(app: &App, env: &Env, now: i64) -> Option<El> {
    let requests = env.lists?.requests(now);
    if requests.is_empty() {
        return None;
    }
    let requests = requests.into_iter().filter_map(|request| waiting(app, env, request));
    Some(
        SettingsSection::new(t(app, "T3 Connect devices", &[]))
            .rows(requests)
            .build(app)
            .key("connect-devices")
            .transition(t3_ui::motion::rise()),
    )
}

fn waiting(app: &App, env: &Env, link: &PairingLink) -> Option<El> {
    let c = &app.colors;
    let request = link.connect_device_request.as_ref()?;
    let device = rows::device_name(&tr(app), request.client.as_ref());
    let busy = app.get::<Access>().answering.contains(&link.id);
    let title = row()
        .gap(6.0)
        .child(text(t(app, "Waiting for approval", &[])).font(font::BODY_MEDIUM).color(c.text))
        .child(text("·").font(font::BODY).color(c.text_muted).a11y_hidden())
        .child(text(request.verification_code.clone()).font(font::MONO).color(c.text_strong));
    let words = t(
        app,
        "{device}. Approve only if the device in front of you shows this code.",
        &[("device", device.into())],
    );
    let (deny_env, deny_id) = (env.id.clone(), link.id.clone());
    let deny = Button::new(t(app, "Deny", &[]))
        .key("deny")
        .kind(ButtonKind::DangerOutline)
        .size(ButtonSize::Xs)
        .disabled(busy || !env.can_write)
        .on_press(move |app, tx| link::revoke(app, tx, &deny_env, &deny_id, DENIED))
        .build(app);
    let (approve_env, approve_id) = (env.id.clone(), link.id.clone());
    let allow = Button::new(t(app, if busy { "Saving…" } else { "Approve" }, &[]))
        .key("approve")
        .primary()
        .size(ButtonSize::Xs)
        .disabled(busy || !env.can_write)
        .on_press(move |app, tx| approve(app, tx, &approve_env, &approve_id))
        .build(app);
    let words =
        col().grow(1.0).shrink().min_w(0.0).gap(2.0).child(title).child(crate::note(app, words));
    let line = row()
        .key(link.id.clone())
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(12.0)
        .items_center()
        .child(words)
        .child(deny)
        .child(allow);
    Some(line)
}
