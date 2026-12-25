//! A pairing link's page: how long it works, and the address or QR code to hand on.

use rune::{El, Pixels, col, row, text};
use serde_json::json;
use t3_core::{App, EnvironmentId};
use t3_prefs::{t, tr};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font};

use super::live::Env;
use super::model::PairingLink;
use super::{Access, details, state};
use crate::http;
use crate::share::{self, Way};

pub fn view(app: &App, env: &Env, link: &PairingLink, now: i64) -> El {
    let c = &app.colors;
    let tr = tr(app);
    let access = app.get::<Access>();
    let code = access.created.get(&link.id);
    let ways = code.map(|code| share::ways(app, &env.id, code)).unwrap_or_default();
    let hint = match code {
        None => Some("Create a new link to share from this client."),
        Some(_) if ways.is_empty() => {
            Some("Copy the token and pair from another client using this backend's reachable host.")
        }
        Some(_) => None,
    };
    let created = tr.date_time(link.created_at);
    let created = tr.t("Link created at {time}", &[("time", created.into())]);
    let name = link.label.clone().unwrap_or_else(|| tr.t("Pairing link", &[]));
    let title = row()
        .gap(6.0)
        .items_center()
        .child(t3_ui::status_dot(c.attention, 6.0).help(created))
        .child(text(name).font(font::BODY_MEDIUM).color(c.text).truncate().shrink());
    let expiry = text(tr.expires(link.expires_at, now)).font(font::SMALL).color(c.text_muted);
    let facts = row()
        .gap(4.0)
        .flex_wrap()
        .child(expiry.help(tr.date_time(link.expires_at)))
        .child(text("·").font(font::SMALL).color(c.text_muted).a11y_hidden())
        .child(details::scope_count(app, "link-scopes", link.scopes().to_vec()));
    let words = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(3.0)
        .child(title)
        .child(facts)
        .children(hint.map(|hint| crate::note(app, tr.t(hint, &[]))));
    let share = (!ways.is_empty()).then(|| {
        Button::new(tr.t("Share", &[]))
            .key("link-share")
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Xs)
            .lead(Icon::QrCode)
            .expanded(access.share_open)
            .on_press(|app, tx| {
                let access = state(app);
                access.share_open = !access.share_open;
                tx.animated();
            })
            .build(app)
    });
    let copy = code.filter(|_| ways.is_empty()).map(|code| copy(app, "Copy code", code));
    let busy = access.answering.contains(&link.id);
    let (environment, id) = (env.id.clone(), link.id.clone());
    let revoke = Button::new(tr.t(if busy { "Revoking…" } else { "Revoke" }, &[]))
        .key("link-revoke")
        .kind(ButtonKind::DangerOutline)
        .size(ButtonSize::Xs)
        .disabled(busy || !env.can_write)
        .on_press(move |app, tx| {
            revoke(app, tx, &environment, &id, "Could not revoke pairing link");
        })
        .build(app);
    let actions = row().gap(8.0).children(share).children(copy).child(revoke);
    let head =
        row().w_full().px(16.0).py(12.0).gap(12.0).items_center().child(words).child(actions);
    let mut body = t3_ui::settings_card(app).child(head);
    if let Some(code) = code.filter(|_| !ways.is_empty()) {
        body = body.child(t3_ui::motion::expand(
            "link-share-panel",
            access.share_open,
            panel(app, &ways, access.share_choice.as_deref(), code),
        ));
    }
    body
}

/// Ends an unused link, or turns down the device that waits behind one.
pub fn revoke(
    app: &mut App,
    tx: &mut rune::Tx,
    environment: &EnvironmentId,
    id: &str,
    failure: &'static str,
) {
    if !state(app).answering.insert(id.to_owned()) {
        return;
    }
    tx.animated();
    let link = id.to_owned();
    let path = "/api/auth/pairing-links/revoke";
    http::post(app, environment, path, json!({ "id": id }), move |app, tx, result| {
        state(app).answering.remove(&link);
        if let Err(reason) = result {
            http::failed(app, tx, failure, &reason);
        }
        tx.animated();
    });
}

fn copy(app: &App, label: &str, value: &str) -> El {
    let key = format!("copy-{label}");
    let value = value.to_owned();
    let copied = t3_ui::is_copied(app, &key);
    Button::new(t(app, if copied { "Copied" } else { label }, &[]))
        .key(key.clone())
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Xs)
        .lead(if copied { Icon::Check } else { Icon::Copy })
        .on_press(move |app, tx| t3_ui::copy_marked(app, tx, &key, value.clone()))
        .build(app)
}

fn panel(app: &App, ways: &[Way], choice: Option<&str>, code: &str) -> El {
    let c = &app.colors;
    let picked = ways.iter().find(|way| Some(way.origin.as_str()) == choice).unwrap_or(&ways[0]);
    let options = (ways.len() > 1).then(|| {
        let options = ways.iter().map(|way| {
            let on = way.origin == picked.origin;
            let origin = way.origin.clone();
            row()
                .key(way.origin.clone())
                .w_full()
                .px(10.0)
                .py(6.0)
                .gap(8.0)
                .radius(8.0)
                .border(1.0, if on { c.accent } else { c.hairline })
                .fill(if on { c.accent_soft() } else { c.text.alpha(0.0) })
                .hover_fill(if on { c.accent_soft() } else { c.hover() })
                .focusable(true)
                .press_on_return()
                .focus_ring(1.5, 0.0, c.focus)
                .role("radio")
                .label(way.label.clone())
                .checked(on)
                .on_press(move |app: &mut App, tx: &mut rune::Tx| {
                    state(app).share_choice = Some(origin.clone());
                    tx.animated();
                })
                .child(text(way.label.clone()).font(font::SMALL_MEDIUM).color(c.text))
                .child(
                    text(way.detail.clone())
                        .font(font::SMALL)
                        .color(c.text_muted)
                        .truncate()
                        .shrink(),
                )
        });
        col()
            .w_full()
            .gap(6.0)
            .role("radiogroup")
            .label(t(app, "Endpoint the pairing QR code and URL use", &[]))
            .child(crate::note(app, t(app, "Reach this machine via", &[])))
            .children(options)
    });
    let url = text(picked.url.clone())
        .font(font::MONO)
        .color(c.text_muted)
        .wrap_anywhere()
        .selectable(true);
    let copies = row().gap(8.0).flex_wrap().child(copy(app, "Copy link", &picked.url)).child(copy(
        app,
        "Copy code only",
        code,
    ));
    let left =
        col().grow(1.0).shrink().min_w(0.0).gap(12.0).children(options).child(url).child(copies);
    let label = t(app, "Pairing link. Scan to open on another device", &[]);
    let code = qr(app, &picked.url).map(|code| t3_ui::qr_card(&code, 176.0, label));
    row()
        .w_full()
        .px(16.0)
        .py(14.0)
        .gap(16.0)
        .items_start()
        .border_sides([1.0, 0.0, 0.0, 0.0], c.hairline)
        .child(left)
        .children(code)
}

/// The code last drawn is kept, since the same one is on screen for many frames.
fn qr(app: &App, url: &str) -> Option<Pixels> {
    let mut last = app.get::<Access>().qr.borrow_mut();
    if last.as_ref().is_none_or(|(drawn, _)| drawn != url) {
        *last = t3_ui::qr(url).map(|code| (url.to_owned(), code));
    }
    last.as_ref().map(|(_, code)| code.clone())
}
