//! The table of clients: one row each, one column per environment.

use rune::{Cx, El, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::{t, t_in, tr};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, SettingsRow, SettingsSection, font, motion,
    settings_card, settings_line_ink,
};

use super::live::{self, Env, Read};
use super::model::DeviceType;
use super::rows::{self, Kind, Row, State};
use super::{details, revoke, state};
use crate::machine;

const COLUMN: f32 = 128.0;
const LINE_ABOVE: [f32; 4] = [1.0, 0.0, 0.0, 0.0];

pub fn view(app: &App, cx: &Cx<App>, envs: &[Env], rows: &[Row]) -> El {
    let c = &app.colors;
    let name_width = if cx.window_width() < 640.0 { 160.0 } else { 288.0 };
    let mut notes = rows::notes(&tr(app), envs, rows.is_empty());
    let content = if rows.is_empty() {
        let lead = (!notes.is_empty()).then(|| notes.remove(0));
        lead.map(|lead| {
            text(lead).px(16.0).py(12.0).font(font::SMALL).color(c.text_muted).wrap().key("empty")
        })
    } else {
        Some(table(app, envs, rows, name_width))
    };
    let targets = revoke::others(envs);
    let sign_out = (!targets.is_empty()).then(|| {
        let asked = revoke::ask_others(&tr(app), &targets);
        Button::new(t(app, "Sign out all other clients", &[]))
            .key("access-sign-out")
            .kind(ButtonKind::GhostDanger)
            .size(ButtonSize::Sm)
            .on_press(move |app, tx| revoke::open(app, tx, asked.clone()))
            .build(app)
    });
    let actions = row().gap(8.0).children(sign_out).children(super::create_button(app, envs));
    let words = "Every device and browser that can connect, and when each environment last saw it.";
    let section = SettingsSection::new(t(app, "Clients", &[]))
        .description(t(app, words, &[]))
        .action(actions)
        .rows(envs.iter().filter(|env| env.read == Read::Failed).map(|env| unread(app, env)))
        .rows(content)
        .build(app);
    let notes = (!notes.is_empty()).then(|| {
        col()
            .w_full()
            .px(16.0)
            .gap(4.0)
            .children(notes.into_iter().map(|line| crate::note(app, line)))
    });
    col().key("all-clients").w_full().gap(8.0).child(section).children(notes)
}

fn unread(app: &App, env: &Env) -> El {
    let id = env.id.clone();
    let retry = if env.retrying { "Checking…" } else { "Try again" };
    let retry = Button::new(t(app, retry, &[]))
        .key("retry")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Xs)
        .disabled(env.retrying)
        .on_press(move |app, tx| {
            live::follow(app, &id);
            tx.animated();
        })
        .build(app);
    let reason = env.failure.unwrap_or_default().to_owned();
    SettingsRow::new(format!("unread-{}", env.id), env.label)
        .description(t(app, "Couldn't check who has access", &[]))
        .status(text(reason).font(font::SMALL).color(app.colors.error).wrap())
        .control(retry)
        .build(app)
}

fn table(app: &App, envs: &[Env], rows: &[Row], name_width: f32) -> El {
    let c = &app.colors;
    let columns = rows::columns(envs);
    let heads = columns.iter().map(|env| {
        let label = text(env.label.to_owned()).font(font::SMALL_MEDIUM).color(c.text);
        row()
            .w(COLUMN)
            .grow(1.0)
            .px(12.0)
            .gap(6.0)
            .items_center()
            .child(machine::icon(app, env.machine, 14.0))
            .child(label.truncate().shrink())
    });
    let client = text(t(app, "Client", &[])).font(font::SMALL_MEDIUM).color(c.text);
    let header = row()
        .w_full()
        .h(36.0)
        .items_center()
        .child(pinned(app, name_width, client, [0.0; 4]))
        .children(heads);
    let groups = [
        ("Devices", rows.iter().filter(|row| row.kind < Kind::Sessions).collect::<Vec<_>>()),
        ("Other clients", rows.iter().filter(|row| row.kind == Kind::Sessions).collect()),
        ("Pairing links", rows.iter().filter(|row| row.kind == Kind::Link).collect()),
    ];
    let titled = groups.iter().filter(|(_, rows)| !rows.is_empty()).count() > 1;
    let mut body = col()
        .grow(1.0)
        .min_w(name_width + COLUMN * columns.len() as f32)
        .role("table")
        .label(t(app, "Clients", &[]))
        .child(header);
    for (group, rows) in groups.into_iter().filter(|(_, rows)| !rows.is_empty()) {
        if titled {
            let title = text(t(app, group, &[])).font(font::SMALL_MEDIUM).color(c.text_muted);
            body = body.child(
                row()
                    .key(format!("group-{group}"))
                    .w_full()
                    .h(30.0)
                    .items_center()
                    .border_sides(LINE_ABOVE, settings_line_ink(app))
                    .child(row().sticky_left(0.0).px(16.0).child(title)),
            );
        }
        for (index, row) in rows.into_iter().enumerate() {
            body = body.child(motion::list_item(line(app, &columns, row, name_width), index));
        }
    }
    framed("clients-table", body)
}

/// A table that scrolls sideways inside a card, clear of the card's border.
pub fn framed(key: &str, table: El) -> El {
    let view = row().key(key.to_owned()).w_full().clip_rounded(11.0).scroll_x().child(table);
    el().w_full().padding(1.0).child(view)
}

/// Stays put while the environments scroll under it. It covers the row, so it draws the row's `line` again.
fn pinned(app: &App, width: f32, content: El, line: [f32; 4]) -> El {
    let c = &app.colors;
    let cell = row()
        .w_full()
        .h_full()
        .px(16.0)
        .items_center()
        .group_fill(c.hover())
        .border_sides(line, settings_line_ink(app))
        .child(content);
    // The card again over the window's own fill, so nothing shows through.
    el().sticky_left(0.0)
        .w(width)
        .h_full()
        .fill(c.overlay)
        .child(settings_card(app).h_full().radius(0.0).child(cell))
}

fn line(app: &App, columns: &[&Env], client: &Row, name_width: f32) -> El {
    let c = &app.colors;
    let cells = columns.iter().zip(&client.states).map(|(env, state)| {
        row().w(COLUMN).grow(1.0).px(12.0).items_center().child(cell(app, env, state))
    });
    let key = client.key.clone();
    let waiting = (client.kind == Kind::Request).then(|| client.places[0].env.id.clone());
    row()
        .key(client.key.clone())
        .w_full()
        .h(52.0)
        .items_center()
        .hover_group()
        .hover_fill(c.hover())
        .border_sides(LINE_ABOVE, settings_line_ink(app))
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, c.focus)
        .role("button")
        .label(client.name.clone())
        .on_press(move |app: &mut App, tx: &mut Tx| {
            match &waiting {
                Some(environment) => state(app).chosen = Some(environment.clone()),
                None => details::open(app, tx, key.clone()),
            }
            tx.animated();
        })
        .child(pinned(app, name_width, name(app, client), LINE_ABOVE))
        .children(cells)
}

fn name(app: &App, client: &Row) -> El {
    let c = &app.colors;
    let mark = match (client.kind, client.machine, client.device) {
        (Kind::Link, ..) => t3_ui::icon(Icon::Link, 16.0),
        (_, Some(machine), _) => machine::icon(app, machine, 16.0),
        (_, _, DeviceType::Desktop) => t3_ui::icon(Icon::Monitor, 16.0),
        (_, _, DeviceType::Mobile) => t3_ui::icon(Icon::Smartphone, 16.0),
        (_, _, DeviceType::Tablet) => t3_ui::icon(Icon::Tablet, 16.0),
        (_, _, DeviceType::Bot) => t3_ui::icon(Icon::Bot, 16.0),
        (_, _, DeviceType::Unknown) => t3_ui::icon(Icon::Globe, 16.0),
    };
    let ink = if client.kind == Kind::Request { c.attention } else { c.text_muted };
    let detail = client.detail.clone();
    let detail = detail.map(|line| text(line).font(font::SMALL).color(ink).truncate());
    let words = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(1.0)
        .child(text(client.name.clone()).font(font::BODY_MEDIUM).color(c.text).truncate())
        .children(detail);
    row().w_full().gap(10.0).items_center().child(mark.color(c.text_muted)).child(words)
}

fn cell(app: &App, env: &Env, state: &State) -> El {
    let c = &app.colors;
    let words = |line: String, ink| text(line).font(font::SMALL).color(ink).truncate();
    match state {
        State::Absent => words("–".to_owned(), c.text_faint).label(t(app, "Not added", &[])),
        State::Unknown if env.read == Read::Failed && !env.retrying => {
            words(t(app, "Couldn't check", &[]), c.text_muted)
        }
        State::Unknown => words(t(app, "Checking…", &[]), c.text_muted),
        State::Waiting => words(t(app, "Wants access", &[]), c.attention),
        State::Allowed => words(t(app, "Can connect", &[]), c.text_muted),
        State::Time(line) => words(line.clone(), c.text_muted),
        State::Now => {
            let now = t_in(app, "a client is connected", "Now", &[]);
            let now = text(now).font(font::SMALL_MEDIUM).color(c.text);
            row().gap(6.0).items_center().child(t3_ui::status_dot(c.success, 6.0)).child(now)
        }
    }
}
