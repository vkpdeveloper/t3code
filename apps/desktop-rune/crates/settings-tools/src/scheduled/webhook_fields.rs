//! The form's part for tasks a web request starts.

use rune::{El, Tx, col, el, row, text};
use serde_json::json;
use t3_core::{App, EnvironmentId};
use t3_prefs::t_in;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Confirm, FieldSize, Icon, Select, confirm, copy_marked, font,
    input, is_copied,
};

use super::editor::{change, form as form_mut};
use super::fields::{Entry, HEIGHT, entry, field, pair, switch_line};
use super::form::Form;
use super::logic::{Endpoint, Task};
use super::webhook::{Filter, MOST_FILTERS, TESTS};
use super::{act, is_busy};
use crate::common::{muted, t};

pub fn view(app: &App, form: &Form, live: Option<&Task>) -> El {
    let hook = &form.webhook;
    let uses = "Each request runs the prompt. Use {bodyPath}, {headerName}, {queryName}, {body} or \
                {request} in the prompt; only what it names reaches the agent.";
    let uses = t(
        app,
        uses,
        &[
            ("bodyPath", "{{body.path}}"),
            ("headerName", "{{headers.name}}"),
            ("queryName", "{{query.name}}"),
            ("body", "{{body}}"),
            ("request", "{{request}}"),
        ],
    );
    let template = t(app, "template, optional", &[]);
    let age = Entry {
        key: "task-max-age",
        label: "Skip requests older than",
        hint: Some(t(app, "minutes, optional", &[])),
        placeholder: t(app, "Run every request", &[]),
        about: None,
        edit: |form| &mut form.webhook.max_age,
    };
    let replay = Entry {
        key: "task-replay-key",
        label: "Duplicate request key",
        hint: Some(template.clone()),
        placeholder: "{{headers.delivery-id}}".into(),
        about: Some("Requests with the same key run only once within 7 days."),
        edit: |form| &mut form.webhook.replay_key,
    };
    let coalesce = Entry {
        key: "task-coalesce-key",
        label: "Coalesce key",
        hint: Some(template),
        placeholder: "{{body.id}}".into(),
        about: None,
        edit: |form| &mut form.webhook.coalesce_key,
    };
    let window = Entry {
        key: "task-coalesce-window",
        label: "Coalesce window",
        hint: Some(t(app, "seconds, 10\u{2013}3600", &[])),
        placeholder: "120".into(),
        about: Some(
            "Coalescing runs the latest payload once when the window from the first delivery \
             closes. Empty keys run normally.",
        ),
        edit: |form| &mut form.webhook.coalesce_window,
    };
    let about = "Reject requests without a valid HMAC-SHA256 signature of the body.";
    let sign =
        |app: &mut App, on: bool, tx: &mut Tx| change(app, tx, |form| form.webhook.signed = on);
    let signed = switch_line(app, "task-signature", "Require signature", about, hook.signed, sign);
    let endpoint = live.and_then(|task| Some((task, task.webhook.as_ref()?)));
    let url = match endpoint {
        Some((task, endpoint)) => address(app, &form.environment, task, endpoint),
        None => muted(app, t(app, "The URL appears after you save.", &[])),
    };
    let has_secret = endpoint.is_some_and(|(task, found)| task.is_webhook() && found.has_secret);
    col()
        .key("task-webhook")
        .w_full()
        .gap(16.0)
        .child(url)
        .child(muted(app, uses))
        .child(entry(app, &hook.max_age, age))
        .child(filters(app, &hook.filters))
        .child(entry(app, &hook.replay_key, replay))
        .child(entry(app, &hook.coalesce_key, coalesce))
        .child(entry(app, &hook.coalesce_window, window))
        .child(signed)
        .children(hook.signed.then(|| signature(app, form, has_secret)))
}

fn signature(app: &App, form: &Form, has_secret: bool) -> El {
    let hook = &form.webhook;
    let header = Entry {
        key: "task-signature-header",
        label: "Header",
        hint: None,
        placeholder: String::new(),
        about: None,
        edit: |form| &mut form.webhook.header,
    };
    let prefix = Entry {
        key: "task-signature-prefix",
        label: "Prefix",
        hint: None,
        placeholder: t(app, "None", &[]),
        about: None,
        edit: |form| &mut form.webhook.prefix,
    };
    let encoding = Select::new("task-signature-encoding", t(app, "Encoding", &[]))
        .option("hex", "hex")
        .option("base64", "base64")
        .current(if hook.base64 { "base64" } else { "hex" })
        .fill_width()
        .on_change(|app, chosen, _| {
            if let Some(form) = form_mut(app) {
                form.webhook.base64 = chosen == "base64";
            }
        })
        .build(app);
    let secret_label = t(app, "Secret", &[]);
    let placeholder = if has_secret { "Unchanged" } else { "Shared secret" };
    let secret = input(&hook.secret, secret_label.clone(), FieldSize::Md)
        .secure()
        .placeholder(t(app, placeholder, &[]))
        .on_edit_opt(|app: &mut App| form_mut(app).map(|form| &mut form.webhook.secret))
        .build(&app.kit)
        .key("task-signature-secret");
    let first = pair(entry(app, &hook.header, header), entry(app, &hook.prefix, prefix));
    let encoding = field(app, t(app, "Encoding", &[]), None, encoding);
    let second = pair(encoding, field(app, secret_label, None, secret));
    col().key("task-signature-fields").w_full().gap(12.0).child(first).child(second)
}

fn address(app: &App, environment: &EnvironmentId, task: &Task, endpoint: &Endpoint) -> El {
    let c = &app.colors;
    let base = app.environments.get(environment).map(|found| found.http_base.as_str());
    let base = base.unwrap_or_default().trim_end_matches('/');
    let (url, note) = match &endpoint.url {
        Some(url) => (url.clone(), None),
        None if is_loopback(base) => (
            format!("{base}{}", endpoint.path),
            Some("Only this computer can call this address. Link T3 Connect for a public URL."),
        ),
        None => (
            format!("{base}{}", endpoint.path),
            Some(
                "Works wherever this environment's address is reachable, for example over \
                 Tailscale or your own proxy. Link T3 Connect for a public URL.",
            ),
        ),
    };
    let shown = row()
        .grow(1.0)
        .w(0.0)
        .h(HEIGHT)
        .px(11.0)
        .items_center()
        .radius(8.0)
        .border(1.0, c.border)
        .label(t(app, "Webhook URL", &[]))
        .child(text(url.clone()).font(font::MONO).color(c.text).truncate_middle().shrink());
    let copied = is_copied(app, "webhook-url");
    let copy = Button::new(t(app, if copied { "Copied" } else { "Copy" }, &[]))
        .key("webhook-url-copy")
        .kind(ButtonKind::Outline)
        .lead(if copied { Icon::Check } else { Icon::Copy })
        .on_press(move |app, tx| copy_marked(app, tx, "webhook-url", url.clone()))
        .build(app);
    let rotate = {
        let (environment, id) = (environment.clone(), task.id.clone());
        Button::new(t_in(app, "verb, replace the webhook URL", "Rotate", &[]))
            .key("webhook-url-rotate")
            .kind(ButtonKind::Outline)
            .disabled(
                !super::can_operate(app, &environment) || is_busy(app, &environment, &task.id),
            )
            .on_press(move |app, tx| ask_to_rotate(app, tx, &environment, &id))
            .build(app)
    };
    // With everything painted in tree order, Rune ranks two open dialogs by memory slot, so the
    // question over this form could be the one that takes no input. One reordered pair avoids it.
    let line = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(shown.paint_order(1))
        .child(copy)
        .child(rotate);
    let label = t(app, "Webhook URL", &[]);
    let note = note.map(|note| muted(app, t(app, note, &[])));
    field(app, label, None, col().w_full().gap(6.0).child(line).children(note))
}

/// Whether only this computer can reach an address.
fn is_loopback(base: &str) -> bool {
    let host = base.split_once("://").map_or(base, |(_, rest)| rest);
    let host = host.split('/').next().unwrap_or_default();
    let host = match host.strip_prefix('[') {
        Some(host) => host.split(']').next().unwrap_or_default(),
        None => host.split(':').next().unwrap_or_default(),
    };
    host == "localhost"
        || host.ends_with(".localhost")
        || host.parse::<std::net::IpAddr>().is_ok_and(|address| address.is_loopback())
}

fn ask_to_rotate(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, id: &str) {
    let (environment, id) = (environment.clone(), id.to_owned());
    let question = Confirm::new(t(app, "Rotate this webhook URL?", &[]))
        .body(t(app, "The current URL stops working.", &[]))
        .action(t_in(app, "verb, replace the webhook URL", "Rotate", &[]))
        .cancel_label(t(app, "Cancel", &[]))
        .danger()
        .on_confirm(move |app, tx| {
            let title = t(app, "Could not rotate webhook URL", &[]);
            let method = "scheduledTasks.rotateWebhookToken";
            act(app, tx, &environment, &id, method, json!({"id": id}), title);
        });
    confirm(app, tx, question);
}

fn filters(app: &App, filters: &[Filter]) -> El {
    let c = &app.colors;
    let about = "Run only when every filter matches. Other requests are logged as filtered. \
                 Separate \u{201c}is one of\u{201d} values with commas; a value can't contain a comma.";
    let title = text(t(app, "Filters", &[])).font(font::BODY_MEDIUM).color(c.text);
    let words = col().grow(1.0).w(0.0).gap(4.0).child(title).child(muted(app, t(app, about, &[])));
    let add = Button::new(t(app, "Add filter", &[]))
        .key("add-filter")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .lead(Icon::Plus)
        .disabled(filters.len() >= MOST_FILTERS)
        .on_press(|app, tx| {
            if let Some(form) = form_mut(app) {
                form.webhook.add_filter("", "equals", "");
                tx.animated();
            }
        })
        .build(app);
    let head = row().w_full().gap(12.0).items_center().child(words).child(add);
    let rows = filters.iter().enumerate().map(|(at, filter)| filter_row(app, at + 1, filter));
    col().w_full().gap(12.0).child(head).children(rows)
}

fn filter(app: &mut App, id: u64) -> Option<&mut Filter> {
    form_mut(app)?.webhook.filters.iter_mut().find(|filter| filter.id == id)
}

fn filter_row(app: &App, number: usize, shown: &Filter) -> El {
    let id = shown.id;
    let named = |source: &str| t(app, source, &[("number", &number.to_string())]);
    let path = input(&shown.path, named("Filter {number} path"), FieldSize::Md)
        .placeholder("body.action")
        .on_edit_opt(move |app: &mut App| filter(app, id).map(|filter| &mut filter.path))
        .build(&app.kit)
        .key(format!("filter-{id}-path"));
    let remove = Button::icon(Icon::Trash2, named("Remove filter {number}"))
        .key(format!("filter-{id}-remove"))
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .on_press(move |app, tx| {
            if let Some(form) = form_mut(app) {
                form.webhook.filters.retain(|filter| filter.id != id);
                tx.animated();
            }
        })
        .build(app);
    let test = Select::new(format!("filter-{id}-test"), named("Filter {number} test"))
        .width(176.0)
        .current(shown.test);
    let test = TESTS
        .iter()
        .fold(test, |select, (test, label)| select.option(*test, t(app, label, &[])))
        .on_change(move |app, chosen, tx| {
            let known = TESTS.iter().find(|(test, _)| *test == chosen);
            if let (Some(filter), Some((test, _))) = (filter(app, id), known) {
                filter.test = test;
                tx.animated();
            }
        })
        .build(app);
    let value = (shown.test != "exists").then(|| {
        let many = shown.test == "in";
        input(&shown.value, named("Filter {number} value"), FieldSize::Md)
            .placeholder(if many { "opened, reopened" } else { "opened" })
            .on_edit_opt(move |app: &mut App| filter(app, id).map(|filter| &mut filter.value))
            .build(&app.kit)
            .key(format!("filter-{id}-value"))
    });
    let value = value.unwrap_or_else(el);
    let wide = |content: El| row().grow(1.0).w(0.0).child(content);
    let first = row().w_full().gap(8.0).items_center().child(wide(path)).child(remove);
    let second = row().w_full().gap(8.0).items_center().child(test).child(wide(value));
    col().key(format!("filter-{id}")).w_full().gap(8.0).child(first).child(second)
}
