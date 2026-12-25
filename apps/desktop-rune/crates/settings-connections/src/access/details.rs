//! One client's page: what each environment knows about it, and ending its access there.

use rune::{El, Tx, col, row, text};
use t3_core::App;
use t3_prefs::{Translator, t, t_in, tr};
use t3_ui::{Button, ButtonKind, ButtonSize, Dialog, Placement, font};

use super::live::{Env, Read};
use super::rows::{self, Kind, Place, Row, State};
use super::{Access, link, revoke, state};
use crate::machine;

pub const DIALOG: &str = "access-client";

pub fn open(app: &mut App, tx: &mut Tx, key: String) {
    let access = state(app);
    access.open = Some(key);
    access.share_open = false;
    access.share_choice = None;
    t3_ui::open(app, tx, DIALOG);
}

pub fn dialog(app: &App, envs: &[Env], rows: &[Row], now: i64) {
    let Some(key) = &app.get::<Access>().open else { return };
    let tr = tr(app);
    let Some(client) = rows.iter().find(|row| row.key == *key) else {
        let (title, words) = if key.starts_with("link:") {
            ("Pairing link", "This pairing link has been used, revoked, or has expired.")
        } else {
            ("Client", "This client isn't listed by any connected environment.")
        };
        return Dialog::new(DIALOG, tr.t(title, &[]))
            .width(512.0)
            .build(app, |dialog| dialog.description(tr.t(words, &[])).cancel(tr.t("Close", &[])));
    };
    if let (Kind::Link, Some(pairing)) = (client.kind, client.link) {
        let env = client.places[0].env;
        return Dialog::new(DIALOG, tr.t("Pairing link", &[])).width(560.0).build(app, |dialog| {
            dialog.description(env.label).child(link::view(app, env, pairing, now))
        });
    }
    let separate = client.kind == Kind::Sessions && client.places.len() > 1;
    let words = if separate {
        "Separate sessions with the same name"
    } else {
        "What each environment says about this client"
    };
    Dialog::new(DIALOG, client.name.clone()).width(560.0).build(app, |dialog| {
        let (targets, locked) = revoke::device_places(client);
        let mut list = t3_ui::settings_card(app);
        for (index, place) in client.places.iter().enumerate() {
            if index > 0 {
                list = list.child(t3_ui::settings_line(app));
            }
            let ask = match client.kind {
                _ if !place.env.can_write || place.env.read != Read::Ready => None,
                Kind::Sessions => revoke::ask_session(&tr, client, place),
                Kind::Device => revoke::ask_device(&tr, client, &[place.env], &[]),
                _ => None,
            };
            list = list.child(place_row(app, client.kind, place, ask, now, index));
        }
        let note = note(&tr, client, &locked);
        let body = col().w_full().gap(10.0).child(list).children(
            note.into_iter()
                .map(|line| row().w_full().px(16.0).child(crate::note(app, line).shrink())),
        );
        let dialog = dialog.description(tr.t(words, &[])).child(body);
        if client.kind != Kind::Device || targets.len() < 2 {
            return dialog;
        }
        let unknown = envs.iter().filter(|env| env.read != Read::Ready);
        let kept: Vec<_> = unknown.chain(locked).collect();
        let Some(ask) = revoke::ask_device(&tr, client, &targets, &kept) else { return dialog };
        let words = tr.t("Revoke on {count} environments", &[("count", targets.len().into())]);
        dialog.action(
            Button::new(words)
                .key("revoke-everywhere")
                .kind(ButtonKind::DangerOutline)
                .on_press(move |app, tx| revoke::open(app, tx, ask.clone())),
        )
    });
}

fn place_row(
    app: &App,
    kind: Kind,
    place: &Place,
    ask: Option<revoke::Ask>,
    now: i64,
    index: usize,
) -> El {
    let c = &app.colors;
    let tr = tr(app);
    let session = place.sessions.first();
    let mut facts = Vec::new();
    if kind != Kind::Sessions {
        facts.push(rows::place_name(&tr, place));
    }
    facts.extend(session.and_then(|session| session.client.ip_address.clone()));
    if let (Kind::Sessions, Some(session)) = (kind, session) {
        let paired = tr.date_time(session.issued_at);
        facts.push(tr.t("Paired {date}", &[("date", paired.into())]));
    }
    if place.sessions.len() > 1 {
        facts.push(rows::session_count(&tr, place.sessions.len()));
    }
    let mut scopes: Vec<String> = Vec::new();
    for scope in place.sessions.iter().flat_map(|session| session.scopes()) {
        if !scopes.contains(scope) {
            scopes.push(scope.clone());
        }
    }
    let facts =
        text(facts.join(" · ")).font(font::SMALL).color(c.text_muted).wrap().selectable(true);
    let mut line = row().w_full().flex_wrap().gap(4.0).child(facts);
    if !scopes.is_empty() {
        line = line
            .child(text("·").font(font::SMALL).color(c.text_muted).a11y_hidden())
            .child(scope_count(app, &format!("client-scopes-{index}"), scopes));
    }
    let when = match rows::place_state(&tr, place, now) {
        _ if place.env.read != Read::Ready => {
            t_in(app, "whether a client still has access", "Unknown", &[])
        }
        State::Now => t_in(app, "a client is connected", "Now", &[]),
        State::Time(when) => when,
        _ => t(app, "Can connect", &[]),
    };
    let revoke = ask.map(|ask| {
        Button::new(t(app, "Revoke", &[]))
            .key("revoke")
            .kind(ButtonKind::DangerOutline)
            .size(ButtonSize::Xs)
            .on_press(move |app, tx| revoke::open(app, tx, ask.clone()))
            .build(app)
    });
    let title = text(place.env.label.to_owned()).font(font::BODY_MEDIUM).color(c.text).truncate();
    row()
        .key(session.map_or_else(|| place.env.id.to_string(), |session| session.session_id.clone()))
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(12.0)
        .items_center()
        .child(machine::icon(app, place.env.machine, 16.0))
        .child(col().grow(1.0).shrink().min_w(0.0).gap(2.0).child(title).child(line))
        .child(text(when).font(font::SMALL).color(c.text_muted))
        .children(revoke)
}

/// "17 scopes", with their codes on hover.
pub fn scope_count(app: &App, key: &str, scopes: Vec<String>) -> El {
    let c = &app.colors;
    let words = "{count, plural, one {{count} scope} other {{count} scopes}}";
    let words = t(app, words, &[("count", scopes.len().into())]);
    let trigger = text(words).font(font::SMALL).color(c.text_muted);
    t3_ui::hover_card(app, key, trigger, Placement::TopStart, || {
        let title = t(app, "Granted scopes", &[]);
        let codes =
            scopes.iter().map(|scope| text(scope.clone()).font(font::MONO).color(c.text_muted));
        col()
            .padding(10.0)
            .gap(3.0)
            .child(text(title).font(font::SMALL_MEDIUM).color(c.text))
            .children(codes)
    })
}

fn note(tr: &Translator, client: &Row, locked: &[&Env]) -> Vec<String> {
    let mut lines = Vec::new();
    let mut unanswered: Vec<&Env> = client.places.iter().map(|place| place.env).collect();
    unanswered.retain(|env| env.read != Read::Ready);
    if !unanswered.is_empty() {
        let names = rows::labels(unanswered);
        lines.push(
            tr.t("May still have access to {environments}.", &[("environments", names.into())]),
        );
    }
    if client.kind == Kind::Me {
        lines.push(tr.t("You can't revoke the device you're using.", &[]));
    } else if client.kind == Kind::Sessions && client.machine.is_none() && client.places.len() > 1 {
        lines.push(tr.t("They look the same, but may be different devices.", &[]));
    } else if !locked.is_empty() {
        let names = rows::labels(locked.iter().copied());
        lines.push(
            tr.t("You can't revoke clients on {environments}.", &[("environments", names.into())]),
        );
    }
    lines
}
