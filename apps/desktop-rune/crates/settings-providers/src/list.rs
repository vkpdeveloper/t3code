//! The instances of a server, one row each.

use rune::{Cursor, El, Side, Tx, col, el, row, text};
use rune_kit::Placement;
use t3_core::App;
use t3_prefs::server::{self, ServerProvider};
use t3_prefs::{t, t_in};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, Popover, Toggle, agent_icon, font, icon, motion,
    status_dot,
};

use crate::instances::{Row, Target, is_enabled};
use crate::scoped::{self, Enablement};
use crate::status::{status, version_label};
use crate::{add, page, policy, updates};

pub fn view(app: &App, env: &t3_core::EnvironmentId, rows: &[Row], selected: Option<&str>) -> El {
    let c = &app.colors;
    let mut list = col().w_full().padding(6.0).gap(2.0);
    for (index, row) in rows.iter().enumerate() {
        let line = item(app, &Target::new(env, &row.id), row, selected == Some(&row.id));
        list = list.child(motion::list_item(line, index));
    }
    if !add::drivers(app, env).is_empty() {
        let to = env.clone();
        let plus = icon(Icon::Plus, 16.0).color(c.text_muted).group_color(c.text);
        let add_label = text(t!(app, "Add provider")).font(font::BODY);
        let add_label = add_label.color(c.text_muted).group_color(c.text);
        let more = row()
            .key("providers-add-row")
            .w_full()
            .h(40.0)
            .px(10.0)
            .radius(8.0)
            .gap(12.0)
            .items_center()
            .hover_fill(c.hover())
            .hover_group()
            .focusable(true)
            .focus_ring(1.5, -1.5, c.focus)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .role("button")
            .child(row().w(20.0).justify_center().child(plus))
            .child(add_label)
            .on_press(move |app: &mut App, tx: &mut Tx| add::open(app, tx, &to));
        list = list.child(more.animate_layout());
    }
    list
}

fn item(app: &App, target: &Target, row_now: &Row, selected: bool) -> El {
    let c = &app.colors;
    let provider = server::provider(app, &target.env, &target.id);
    let name = row_now.label(provider);
    let on = scoped::enablement(app, target, row_now);
    let to = target.clone();
    let words = col()
        .grow(1.0)
        .w(0.0)
        .gap(2.0)
        .child(heading(app, target, row_now, provider, &name))
        .child(summary(app, target, row_now, provider));
    let words = row()
        .grow(1.0)
        .w(0.0)
        .gap(12.0)
        .items_start()
        .opacity(if on.enabled || on.mixed || selected { 1.0 } else { 0.6 })
        .child(agent_icon(app, row_now.driver(), 20.0))
        .child(words);
    row()
        .key(target.key("row"))
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(12.0)
        .items_center()
        .radius(8.0)
        .hover_fill(c.hover())
        .focusable(true)
        .focus_ring(1.5, -1.5, c.focus)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .role("button")
        .label(t!(app, "Select {provider}", provider = &name))
        .a11y_selected(selected)
        .on_press(move |app: &mut App, tx: &mut Tx| page::select(app, tx, &to))
        .children(selected.then(|| motion::selection(app, "providers", 8.0)))
        .child(words.key("words"))
        .child(switches(app, target, row_now, &name, &on).key("switches"))
}

fn heading(
    app: &App,
    target: &Target,
    row_now: &Row,
    provider: Option<&ServerProvider>,
    name: &str,
) -> El {
    let c = &app.colors;
    let version = provider.and_then(|provider| provider.version.as_deref()).map(version_label);
    let enabled = is_enabled(&row_now.instance);
    let mark = provider.and_then(|p| updates::advisory_mark(app, target, p, enabled, "list"));
    row()
        .w_full()
        .h(20.0)
        .gap(8.0)
        .items_center()
        .child(text(name).font(font::BODY_MEDIUM).color(c.text).truncate().shrink())
        .children(version.map(|version| {
            text(version).font(font::SMALL).color(c.text_muted).max_w(80.0).truncate()
        }))
        .children(mark)
}

fn summary(app: &App, target: &Target, row_now: &Row, provider: Option<&ServerProvider>) -> El {
    let c = &app.colors;
    let status = status(app, row_now, provider);
    let progress = provider.and_then(|provider| updates::progress(app, target, provider));
    let words = match (&progress, &status.detail, status.tone) {
        (Some(progress), ..) => t!(app, "Updating · {progress}", progress = progress),
        (_, Some(detail), Some(_)) => format!("{} · {detail}", status.headline),
        _ => status.headline,
    };
    let dot = status.tone.filter(|_| progress.is_none());
    let line = text(words).font(font::SMALL).color(c.text_muted).truncate().shrink();
    let line = match status.detail {
        Some(detail) => line.help(detail),
        None => line,
    };
    row()
        .w_full()
        .gap(6.0)
        .items_center()
        .children(dot.map(|tone| status_dot(tone.color(app), 6.0)))
        .child(line)
}

pub fn switches(app: &App, target: &Target, row_now: &Row, name: &str, on: &Enablement) -> El {
    // Turning a provider off stays possible when the policy refuses turning it on.
    let refused =
        (!on.enabled).then(|| policy::enable_denial(app, &target.env, row_now.driver())).flatten();
    let denial = on.denial.clone().or(refused);
    let to = target.clone();
    let toggle = Toggle::new(
        target.key("enabled"),
        t!(app, "Enable {provider}", provider = name),
        on.enabled,
    )
    .mixed(on.mixed)
    .hide_label()
    .disabled(denial.is_some() || row_now.driver() == "grok")
    .on_change(move |app, on, tx| scoped::switch(app, tx, &to, Some(on)))
    .switch(app);
    let toggle = match denial {
        Some(why) => el().help(why).child(toggle),
        None => toggle,
    };
    let own = on.overridden.then(|| {
        let to = target.clone();
        let label = t!(app, "Reset {provider} enablement to default", provider = name);
        let reset = Button::icon(Icon::Undo2, label)
            .key(target.key("enabled-reset"))
            .size(ButtonSize::Micro)
            .kind(ButtonKind::GhostMuted)
            .tooltip(t!(app, "Reset to the device setting"))
            .tooltip_side(Side::Top)
            .on_press(move |app, tx| scoped::switch(app, tx, &to, None));
        row().items_center().child(layers(app, target, on)).child(reset.build(app))
    });
    row().gap(4.0).items_center().children(own).child(toggle)
}

/// Where the value of an overridden switch comes from.
fn layers(app: &App, target: &Target, on: &Enablement) -> El {
    let c = &app.colors;
    let trigger = row()
        .w(20.0)
        .h(20.0)
        .center()
        .radius(6.0)
        .hover_fill(c.hover())
        .focusable(true)
        .focus_ring(1.5, 0.0, c.focus)
        .role("button")
        .label(t!(app, "Overridden for this project. Show where this value comes from"))
        .help(t!(app, "Overridden for this project"))
        .child(icon(Icon::Layers, 12.0).color(c.link));
    let say = |on: bool| t_in(app, "setting state", if on { "On" } else { "Off" }, &[]);
    let own = if on.mixed {
        t_in(app, "values differ across targets", "Mixed", &[])
    } else {
        say(on.enabled)
    };
    let line = |label: &str, value: String, wins: bool| {
        let color = if wins { c.text } else { c.text_muted };
        let label = t_in(app, "settings layer", label, &[]);
        row()
            .w_full()
            .h(28.0)
            .px(8.0)
            .gap(12.0)
            .items_center()
            .radius(6.0)
            .children(wins.then(|| {
                el().absolute(0.0, 0.0).w_full().h_full().radius(6.0).fill(c.row_highlight)
            }))
            .child(text(label).font(font::ROW).color(color).grow(1.0))
            .child(text(value).font(font::ROW).color(color))
            .child(if wins { icon(Icon::Check, 14.0).color(c.link) } else { el().w(14.0) })
    };
    Popover::new(target.key("layers"))
        .placement(Placement::BottomEnd)
        .padding(8.0)
        .width(240.0)
        .build(app, trigger, || {
            col().w_full().child(line("Project", own, true)).child(line(
                "Device",
                say(on.on_server),
                false,
            ))
        })
}
