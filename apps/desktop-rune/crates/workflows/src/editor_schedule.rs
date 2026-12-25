//! The part of the automation form that says what starts a run.

use rune::{El, Tx, col, row, text};
use rune_kit::{DateTimeField, TimeField};
use t3_core::App;
use t3_prefs::{t, t_in, tr};
use t3_store::Id;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Confirm, FieldSize, Icon, Select, confirm, copy_button, font,
    input, labelled, motion,
};

use crate::automation::{Automation, Automations, rotate_url};
use crate::draft::{Draft, Mode, Offers};
use crate::editor::{draft, half, hint, minutes, mode_picker, toggle_row};
use crate::schedule::{Schedule, weekday_label, zone_label};
use crate::webhook::{FilterDraft, FilterOp};

pub fn section(app: &App, form: &Draft, live: Option<&Automation>, offers: Offers) -> El {
    let c = &app.colors;
    let head = row()
        .w_full()
        .gap(12.0)
        .flex_wrap()
        .items_center()
        .justify_between()
        .child(text(t(app, "Schedule", &[])).font(font::BODY_MEDIUM).color(c.text))
        .child(mode_picker(app, form, offers));
    let mut section = col().w_full().gap(12.0);
    let short = form.saved.as_ref().is_some_and(
        |saved| matches!(saved.schedule, Schedule::Interval { every_ms } if every_ms < 60_000),
    );
    if short {
        let why = "This task uses a legacy interval below one minute. Saving updates it to at least one minute.";
        section = section.child(hint(app, t(app, why, &[])));
    }
    let (key, body) = match form.mode {
        Mode::Fixed => ("fixed", fixed(app, form)),
        Mode::Once => ("once", once(app, form)),
        Mode::Interval => ("interval", interval(app, form)),
        Mode::Webhook => ("webhook", webhook(app, form, live)),
    };
    section.child(head).child(body.key(key).transition(motion::rise()))
}

fn caption(app: &App, label: String) -> El {
    text(label).font(font::BODY).color(app.colors.text_muted)
}

fn fixed(app: &App, form: &Draft) -> El {
    let label = t(app, "Run at", &[]);
    let field = TimeField::new(&form.time)
        .key("time")
        .label(label.clone())
        .width(Some(120.0))
        .on_edit(|app: &mut App| &mut draft(app).time)
        .build(&app.kit);
    let zone = app.get::<Automations>().list(&form.environment).and_then(|l| l.zone.as_deref());
    let zone = zone.and_then(|zone| zone_label(zone, None));
    let on = "between the run time and the weekday buttons, as in Run at 9:00 on Mon Wed";
    let days = [1, 2, 3, 4, 5, 6, 0].map(|day| weekday(app, form, day));
    row()
        .w_full()
        .gap(10.0)
        .flex_wrap()
        .items_center()
        .child(caption(app, label))
        .child(field)
        .children(zone.map(|zone| caption(app, zone)))
        .child(caption(app, t_in(app, on, "on", &[])))
        .child(row().gap(4.0).children(days))
}

fn weekday(app: &App, form: &Draft, day: u8) -> El {
    let c = &app.colors;
    let short = [
        ("two-letter Sunday", "Su"),
        ("two-letter Monday", "Mo"),
        ("two-letter Tuesday", "Tu"),
        ("two-letter Wednesday", "We"),
        ("two-letter Thursday", "Th"),
        ("two-letter Friday", "Fr"),
        ("two-letter Saturday", "Sa"),
    ][usize::from(day)];
    let on = form.weekdays.contains(&day);
    row()
        .key(format!("day-{day}"))
        .size(32.0, 28.0)
        .center()
        .radius(7.0)
        .fill(if on { c.row_selected } else { c.canvas })
        .hover_fill(if on { c.row_selected } else { c.row_hover })
        .border(1.0, if on { c.row_selected_border } else { c.hairline })
        .label(weekday_label(&tr(app), day))
        .role("checkbox")
        .checked(on)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            draft(app).toggle_weekday(day);
            tx.animated();
        })
        .child(text(t_in(app, short.0, short.1, &[])).font(font::SMALL_MEDIUM).color(if on {
            c.text
        } else {
            c.text_faint
        }))
}

fn once(app: &App, form: &Draft) -> El {
    let label = t_in(app, "a date and time", "Run on", &[]);
    let field = DateTimeField::new(&form.run_at)
        .key("run-at")
        .label(label.clone())
        .width(Some(260.0))
        .on_edit(|app: &mut App| &mut draft(app).run_at);
    let field = app.popups(|layer| field.build_with_picker(&app.kit, layer));
    row().w_full().gap(10.0).items_center().child(caption(app, label)).child(field)
}

fn interval(app: &App, form: &Draft) -> El {
    let label = t(app, "Run every", &[]);
    let field = input(&form.interval, label.clone(), FieldSize::Md)
        .on_edit(|app: &mut App| &mut draft(app).interval)
        .build(&app.kit)
        .key("interval");
    row()
        .w_full()
        .gap(10.0)
        .items_center()
        .child(caption(app, label))
        .child(col().w(88.0).child(field))
        .child(caption(app, minutes(app, &form.interval.text)))
}

/// A field whose name is followed by its unit, and `why` below.
fn optional(app: &App, label: String, unit: String, field: El, why: Option<&str>) -> El {
    let c = &app.colors;
    let name = row()
        .gap(6.0)
        .child(text(label).font(font::BODY_MEDIUM).color(c.text))
        .child(text(unit).font(font::BODY).color(c.text_faint));
    let why = why.map(|why| hint(app, t(app, why, &[])));
    col().w_full().gap(6.0).child(name).child(field).children(why)
}

fn webhook(app: &App, form: &Draft, live: Option<&Automation>) -> El {
    let hook = &form.webhook;
    let template = t(app, "template, optional", &[]);
    type Field = fn(&mut App) -> &mut rune::TextEdit;
    let edit = |key: &'static str, edit, label: &str, placeholder: String, of: Field| {
        input(edit, label.to_owned(), FieldSize::Md)
            .placeholder(placeholder)
            .on_edit(of)
            .build(&app.kit)
            .key(key)
    };
    let uses = t(
        app,
        "Each request runs the prompt. Use {bodyPath}, {headerName}, {queryName}, {body} or {request} in the prompt; only what it names reaches the agent.",
        &[
            ("bodyPath", "{{body.path}}".into()),
            ("headerName", "{{headers.name}}".into()),
            ("queryName", "{{query.name}}".into()),
            ("body", "{{body}}".into()),
            ("request", "{{request}}".into()),
        ],
    );
    let (age, replay, coalesce, window) = (
        t(app, "Skip requests older than", &[]),
        t(app, "Duplicate request key", &[]),
        t(app, "Coalesce key", &[]),
        t(app, "Coalesce window", &[]),
    );
    let every = t(app, "Run every request", &[]);
    let age_field = edit("max-age", &hook.max_age, &age, every, |app: &mut App| {
        &mut draft(app).webhook.max_age
    });
    let replay_field =
        edit("replay", &hook.replay_key, &replay, "{{headers.delivery-id}}".into(), |app| {
            &mut draft(app).webhook.replay_key
        });
    let coalesce_field =
        edit("coalesce", &hook.coalesce_key, &coalesce, "{{body.id}}".into(), |app| {
            &mut draft(app).webhook.coalesce_key
        });
    let window_field = edit("window", &hook.coalesce_window, &window, "120".into(), |app| {
        &mut draft(app).webhook.coalesce_window
    });
    let mut form_el = col()
        .w_full()
        .gap(16.0)
        .child(address(app, form, live))
        .child(hint(app, uses))
        .child(optional(app, age, t(app, "minutes, optional", &[]), age_field, None))
        .child(filters(app, &hook.filters))
        .child(optional(
            app,
            replay,
            template.clone(),
            replay_field,
            Some("Requests with the same key run only once within 7 days."),
        ))
        .child(optional(app, coalesce, template, coalesce_field, None))
        .child(optional(
            app,
            window,
            t(app, "seconds, 10–3600", &[]),
            window_field,
            Some("Coalescing runs the latest payload once when the window from the first delivery closes. Empty keys run normally."),
        ))
        .child(toggle_row(
            app,
            "Require signature",
            "Reject requests without a valid HMAC-SHA256 signature of the body.",
            hook.signed,
            |draft, on| draft.webhook.signed = on,
        ));
    if hook.signed {
        form_el =
            form_el.child(signature(app, form, live).key("signature").transition(motion::rise()));
    }
    form_el
}

fn signature(app: &App, form: &Draft, live: Option<&Automation>) -> El {
    let hook = &form.webhook;
    let stored = live
        .filter(|live| live.schedule.is_webhook())
        .and_then(|live| live.webhook.as_ref())
        .is_some_and(|webhook| webhook.has_secret);
    let field = |label: &str, field: El| half(labelled(app, t(app, label, &[]), field, None));
    let header = input(&hook.header, t(app, "Header", &[]), FieldSize::Md)
        .on_edit(|app: &mut App| &mut draft(app).webhook.header)
        .build(&app.kit)
        .key("header");
    let prefix = input(&hook.prefix, t(app, "Prefix", &[]), FieldSize::Md)
        .placeholder(t(app, "None", &[]))
        .on_edit(|app: &mut App| &mut draft(app).webhook.prefix)
        .build(&app.kit)
        .key("prefix");
    let encoding = Select::new("automation-encoding", t(app, "Encoding", &[]))
        .option("hex", "hex")
        .option("base64", "base64")
        .current(if hook.base64 { "base64" } else { "hex" })
        .fill_width()
        .on_change(|app, id, _| draft(app).webhook.base64 = id == "base64")
        .build(app);
    let secret = input(&hook.secret, t(app, "Secret", &[]), FieldSize::Md)
        .placeholder(t(app, if stored { "Unchanged" } else { "Shared secret" }, &[]))
        .secure()
        .on_edit(|app: &mut App| &mut draft(app).webhook.secret)
        .build(&app.kit)
        .key("secret");
    col()
        .w_full()
        .gap(12.0)
        .child(
            row().w_full().gap(12.0).child(field("Header", header)).child(field("Prefix", prefix)),
        )
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(field("Encoding", encoding))
                .child(field("Secret", secret)),
        )
}

fn filters(app: &App, rows: &[FilterDraft]) -> El {
    let c = &app.colors;
    let add = Button::new(t(app, "Add filter", &[]))
        .key("add-filter")
        .lead(Icon::Plus)
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .on_press(|app, tx| {
            draft(app).webhook.add_filter();
            tx.animated();
        })
        .build(app);
    let name = text(t(app, "Filters", &[])).font(font::BODY_MEDIUM).color(c.text);
    let lines = rows.iter().enumerate().map(|(index, row)| filter(app, index, row));
    col()
        .w_full()
        .gap(8.0)
        .child(row().w_full().items_center().justify_between().child(name).child(add))
        .children(lines)
}

fn filter(app: &App, index: usize, line: &FilterDraft) -> El {
    let id = line.id;
    let path = input(&line.path, t(app, "Path", &[]), FieldSize::Sm)
        .placeholder("body.action")
        .on_edit(move |app: &mut App| &mut draft(app).webhook.filters[index].path)
        .build(&app.kit)
        .key("path");
    let op = Select::new(format!("automation-filter-{id}"), t(app, "Condition", &[]))
        .items(FilterOp::ALL.map(|op| t3_ui::SelectOption::new(op.id(), t(app, op.label(), &[]))))
        .current(line.op.id())
        .size(FieldSize::Sm)
        .width(140.0)
        .on_change(move |app, picked, tx| {
            let op = FilterOp::ALL.into_iter().find(|op| op.id() == picked);
            draft(app).webhook.filters[index].op = op.unwrap_or(FilterOp::Equals);
            tx.animated();
        })
        .build(app);
    let value = (line.op != FilterOp::Exists).then(|| {
        let hint = if line.op == FilterOp::In { "opened, reopened" } else { "opened" };
        let field = input(&line.value, t(app, "Value", &[]), FieldSize::Sm)
            .placeholder(hint)
            .on_edit(move |app: &mut App| &mut draft(app).webhook.filters[index].value)
            .build(&app.kit)
            .key("value");
        half(field)
    });
    let remove = Button::icon(Icon::X, t(app, "Remove filter", &[]))
        .key("remove")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .on_press(move |app, tx| {
            draft(app).webhook.filters.retain(|row| row.id != id);
            tx.animated();
        })
        .build(app);
    row()
        .key(format!("filter-{id}"))
        .w_full()
        .gap(6.0)
        .items_center()
        .transition(motion::rise())
        .animate_layout()
        .child(half(path))
        .child(op)
        .children(value)
        .child(remove)
}

/// Where requests go, once the server has made an address.
fn address(app: &App, form: &Draft, live: Option<&Automation>) -> El {
    let c = &app.colors;
    let Some((task, hook)) = live.and_then(|live| Some((live, live.webhook.as_ref()?))) else {
        return hint(app, t(app, "The URL appears after you save.", &[]));
    };
    let base = app.environments.get(&form.environment).map(|e| e.http_base.trim_end_matches('/'));
    let (url, note) = match (&hook.url, base) {
        (Some(url), _) => (url.clone(), None),
        (None, None) => {
            (hook.path.clone(), Some("Link this environment to T3 Connect for a public URL."))
        }
        (None, Some(base)) => {
            let here = ["//localhost", "//127.0.0.1", "//[::1]"].iter().any(|at| base.contains(at));
            let note = if here {
                "Only this computer can call this address. Link T3 Connect for a public URL."
            } else {
                "Works wherever this environment's address is reachable, for example over Tailscale or your own proxy. Link T3 Connect for a public URL."
            };
            (format!("{base}{}", hook.path), Some(note))
        }
    };
    let shown = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(32.0)
        .px(10.0)
        .items_center()
        .radius(8.0)
        .border(1.0, c.border)
        .label(t(app, "Webhook URL", &[]))
        .child(text(url.clone()).font(font::MONO).color(c.text).truncate().selectable(true));
    let label = t(app, "Copy", &[]);
    let copy = copy_button(app, "automation-url", &label, ButtonSize::Md, move |_| url.clone());
    let (environment, id): (_, Id) = (form.environment.clone(), task.id.clone());
    let rotate = Button::new(t_in(app, "verb, replace the webhook URL", "Rotate", &[]))
        .key("rotate")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Md)
        .on_press(move |app, tx| {
            let (environment, id) = (environment.clone(), id.clone());
            let question = Confirm::new(t(app, "Rotate this webhook URL?", &[]))
                .body(t(app, "The current URL stops working.", &[]))
                .action(t_in(app, "verb, replace the webhook URL", "Rotate", &[]))
                .danger()
                .on_confirm(move |app, _| rotate_url(app, &environment, &id));
            confirm(app, tx, question);
        })
        .build(app);
    let line = row().w_full().gap(8.0).items_center().child(shown).child(copy).child(rotate);
    let note = note.map(|note| hint(app, t(app, note, &[])));
    col().w_full().gap(6.0).child(line).children(note)
}
