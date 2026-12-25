//! The dialog with the last requests to an automation's webhook URL.

use rune::{El, Tx, col, row, text};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::{now_ms, parse_time, t, t_in, tr};
use t3_store::Id;
use t3_ui::{Button, ButtonKind, Dialog, Tone, close, font, motion, open, status_dot};

use crate::automation::Automations;
use crate::schedule::relative_run;

const DIALOG: &str = "automation-deliveries";

pub struct Deliveries {
    environment: EnvironmentId,
    task: Id,
    title: String,
    list: Option<Vec<Delivery>>,
    loading: bool,
    /// The request being read, and all of it once it arrived.
    selected: Option<(Id, Option<Delivery>)>,
    error: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Delivery {
    id: Id,
    received_at: String,
    method: String,
    outcome: String,
    #[serde(default)]
    signature_verified: bool,
    #[serde(default)]
    pending_window: bool,
    #[serde(default)]
    missing_fields: Vec<String>,
    error: Option<String>,
    #[serde(default)]
    query: String,
    #[serde(default)]
    headers: serde_json::Map<String, Value>,
    #[serde(default)]
    body: String,
    #[serde(default)]
    body_truncated: bool,
    rendered_prompt: Option<String>,
}

/// Opens the dialog for one automation that a webhook starts.
pub fn open_deliveries(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, id: &Id) {
    let Some(task) = app.get::<Automations>().get(environment, id) else {
        return;
    };
    let title = task.title.clone();
    app.get_mut::<Automations>().deliveries = Some(Deliveries {
        environment: environment.clone(),
        task: id.clone(),
        title,
        list: None,
        loading: false,
        selected: None,
        error: None,
    });
    refresh(app, tx);
    open(app, tx, DIALOG);
}

fn state(app: &mut App) -> Option<&mut Deliveries> {
    app.get_mut::<Automations>().deliveries.as_mut()
}

fn refresh(app: &mut App, _: &mut Tx) {
    let Some(shown) = state(app) else { return };
    shown.loading = true;
    let (environment, task) = (shown.environment.clone(), shown.task.clone());
    let request = json!({ "id": task, "acceptAnyOutcome": true });
    app.call(
        &environment,
        "scheduledTasks.listWebhookDeliveries",
        request,
        move |app, tx, result| {
            let Some(shown) = state(app).filter(|shown| shown.task == task) else { return };
            shown.loading = false;
            match result {
                Ok(mut answer) => {
                    let read = |row| serde_json::from_value(row).ok();
                    let rows = serde_json::from_value::<Vec<Value>>(answer["deliveries"].take());
                    shown.list =
                        Some(rows.unwrap_or_default().into_iter().filter_map(read).collect());
                    shown.error = None;
                }
                Err(error) => shown.error = Some(error.to_string()),
            }
            tx.animated();
        },
    );
}

fn read(app: &mut App, tx: &mut Tx, delivery: Id) {
    let Some(shown) = state(app) else { return };
    shown.selected = Some((delivery.clone(), None));
    shown.error = None;
    tx.animated();
    let environment = shown.environment.clone();
    let request = json!({ "id": shown.task, "deliveryId": delivery, "acceptAnyOutcome": true });
    app.call(&environment, "scheduledTasks.getWebhookDelivery", request, move |app, tx, result| {
        let Some(shown) = state(app) else { return };
        let Some((id, found)) = &mut shown.selected else { return };
        if *id != delivery {
            return;
        }
        let answer = result.map_err(|error| error.to_string());
        let answer = answer.and_then(|mut answer| {
            serde_json::from_value(answer["delivery"].take()).map_err(|error| error.to_string())
        });
        match answer {
            Ok(delivery) => *found = Some(delivery),
            Err(error) => shown.error = Some(error),
        }
        tx.animated();
    });
}

pub fn dialog(app: &App) {
    let Some(shown) = &app.get::<Automations>().deliveries else {
        return;
    };
    let title = format!("{} · {}", t(app, "Deliveries", &[]), shown.title);
    Dialog::new(DIALOG, title)
        .description(t(app, "Recent requests to this task's webhook URL.", &[]))
        .width(672.0)
        .build(app, |dialog| {
            let (key, content) = match &shown.selected {
                None => ("list", list(app, shown)),
                Some((_, found)) => ("one", one(app, shown, found.as_ref())),
            };
            let back = match &shown.selected {
                Some(_) => Button::new(t(app, "Back", &[])).key("back").on_press(|app, tx| {
                    if let Some(shown) = state(app) {
                        (shown.selected, shown.error) = (None, None);
                    }
                    tx.animated();
                }),
                None => Button::new(t(app, "Refresh", &[]))
                    .key("refresh")
                    .disabled(shown.loading)
                    .on_press(refresh),
            };
            let done = Button::new(t(app, "Done", &[]))
                .key("done")
                .primary()
                .on_press(|app, tx| close(app, tx, DIALOG));
            dialog
                .child(content.key(key).transition(motion::rise()))
                .action(back.kind(ButtonKind::Ghost))
                .action(done)
        });
}

fn note(app: &App, line: &str) -> El {
    text(t(app, line, &[])).font(font::BODY).color(app.colors.text_muted).key(line.to_owned())
}

fn error(app: &App, line: &str) -> El {
    text(line).font(font::BODY).color(app.colors.error).wrap().selectable(true)
}

fn outcome(app: &App, delivery: &Delivery) -> El {
    const CONTEXT: &str = "webhook delivery outcome";
    let (label, tone) = match &*delivery.outcome {
        _ if delivery.pending_window => (t(app, "Opened window", &[]), Tone::Warning),
        "accepted" => (t_in(app, CONTEXT, "Ran", &[]), Tone::Success),
        "dispatch_failed" => (t(app, "Run failed", &[]), Tone::Error),
        "duplicate" => (t_in(app, CONTEXT, "Duplicate", &[]), Tone::Warning),
        "coalesced" => (t(app, "Coalesced", &[]), Tone::Warning),
        "filtered" => (t_in(app, CONTEXT, "Filtered", &[]), Tone::Neutral),
        "rejected_signature" => (t(app, "Bad signature", &[]), Tone::Error),
        "disabled" => (t(app, "Task paused", &[]), Tone::Warning),
        "rate_limited" => (t(app, "Rate limited", &[]), Tone::Warning),
        "expired" => (t(app, "Too old", &[]), Tone::Warning),
        other => (other.replace('_', " "), Tone::Neutral),
    };
    let color = tone.color(app);
    row()
        .gap(8.0)
        .items_center()
        .child(status_dot(color, 7.0))
        .child(text(label).font(font::ROW).color(app.colors.text).truncate().shrink())
}

fn list(app: &App, shown: &Deliveries) -> El {
    let c = &app.colors;
    let mut column = col().w_full();
    if let Some(why) = &shown.error {
        return column.child(error(app, why));
    }
    let Some(rows) = &shown.list else {
        return column.child(note(app, "Loading deliveries…"));
    };
    if rows.is_empty() {
        return column.child(note(app, "No requests yet."));
    }
    let tr = tr(app);
    for (index, delivery) in rows.iter().enumerate() {
        let id = delivery.id.clone();
        let muted = |line: String| text(line).font(font::ROW).color(c.text_muted);
        let when = relative_run(&tr, parse_time(&delivery.received_at), now_ms());
        let reason = delivery.error.clone().filter(|_| delivery.outcome == "filtered");
        let empty = (!delivery.missing_fields.is_empty()).then(|| {
            let line = "{count, plural, one {{count} empty placeholder} other {{count} empty placeholders}}";
            muted(t(app, line, &[("count", delivery.missing_fields.len().into())]))
        });
        let line = row()
            .key(format!("delivery-{id}"))
            .w_full()
            .h(32.0)
            .px(8.0)
            .gap(12.0)
            .items_center()
            .radius(8.0)
            .hover_fill(c.hover())
            .role("button")
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, -1.5, c.focus)
            .on_press(move |app: &mut App, tx: &mut Tx| read(app, tx, id.clone()))
            .child(row().w(140.0).child(outcome(app, delivery)))
            .child(row().w(48.0).child(muted(delivery.method.clone())))
            .child(
                row()
                    .grow(1.0)
                    .w(0.0)
                    .gap(12.0)
                    .children(reason.map(|why| muted(why).truncate().shrink()))
                    .children(empty),
            )
            .child(muted(when));
        column = column.child(motion::list_item(line, index));
    }
    column
}

fn one(app: &App, shown: &Deliveries, delivery: Option<&Delivery>) -> El {
    let c = &app.colors;
    let mut column = col().w_full().gap(14.0);
    if let Some(why) = &shown.error {
        return column.child(error(app, why));
    }
    let Some(delivery) = delivery else {
        return column.child(note(app, "Loading delivery…"));
    };
    let when = relative_run(&tr(app), parse_time(&delivery.received_at), now_ms());
    let verified = delivery.signature_verified.then(|| note(app, "Signature verified"));
    column = column.child(
        row()
            .gap(10.0)
            .items_center()
            .child(outcome(app, delivery))
            .child(text(format!("{} · {when}", delivery.method)).font(font::BODY).color(c.text))
            .children(verified),
    );
    if let Some(why) = &delivery.error {
        let line = error(app, why);
        column = column.child(if delivery.outcome == "filtered" {
            line.color(c.text_muted)
        } else {
            line
        });
    }
    let prompt = delivery.rendered_prompt.clone().unwrap_or_else(|| {
        let why = if delivery.pending_window {
            "Run scheduled when the window closes; no run started yet."
        } else {
            "No run was started for this request."
        };
        t(app, why, &[])
    });
    let sent = if delivery.pending_window { "Scheduled run" } else { "Prompt sent to the agent" };
    column = column.child(block(app, sent, prompt));
    if !delivery.missing_fields.is_empty() {
        let fields = delivery.missing_fields.join(", ");
        let line = t(app, "Empty placeholders: {fields}", &[("fields", fields.into())]);
        column = column.child(text(line).font(font::BODY).color(c.text_muted).wrap());
    }
    let headers = delivery.headers.iter();
    let headers: Vec<_> = headers
        .map(|(name, value)| match value.as_str() {
            Some(value) => format!("{name}: {value}"),
            None => format!("{name}: {value}"),
        })
        .collect();
    column = column.child(block(app, "Headers", headers.join("\n")));
    if !delivery.query.is_empty() {
        column = column.child(block(app, "Query", delivery.query.clone()));
    }
    let title = if delivery.body_truncated { "Body (truncated)" } else { "Body" };
    let body = match &*delivery.body {
        "" => t(app, "(empty)", &[]),
        body => body.to_owned(),
    };
    column.child(block(app, title, body))
}

fn block(app: &App, title: &str, content: String) -> El {
    let c = &app.colors;
    col()
        .key(format!("block-{title}"))
        .w_full()
        .gap(6.0)
        .child(text(t(app, title, &[])).font(font::ROW_MEDIUM).color(c.text))
        .child(
            col()
                .w_full()
                .padding(10.0)
                .radius(8.0)
                .fill(c.code_background)
                .child(text(content).font(font::MONO).color(c.text_prose).wrap().selectable(true)),
        )
}
