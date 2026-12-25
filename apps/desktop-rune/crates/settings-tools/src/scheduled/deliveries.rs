//! What called a task's webhook lately, and what came of it.

use std::collections::BTreeMap;
use std::sync::Arc;

use rune::{El, ScrollSpec, Tx, col, row, text};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_ui::{Button, Dialog, Tone, badge, close, font, is_open, open, outline_badge};

use super::logic::{Task, relative};
use super::{Scheduled, state};
use crate::common::{Load, muted, problem, t};

const DIALOG: &str = "webhook-deliveries";

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Delivery {
    id: String,
    received_at: String,
    method: String,
    outcome: String,
    signature_verified: bool,
    /// It opened a window that is still collecting requests.
    pending_window: bool,
    missing_fields: Vec<String>,
    error: Option<String>,
    // The rest comes only with a single delivery.
    query: String,
    headers: BTreeMap<String, String>,
    body: String,
    body_truncated: bool,
    rendered_prompt: Option<String>,
}

pub struct Deliveries {
    environment: EnvironmentId,
    task: Arc<Task>,
    list: Load<Vec<Delivery>>,
    asking: bool,
    /// The one being read. Requests can hold private data, so it goes when the dialog closes.
    shown: Option<(String, Load<Delivery>)>,
}

pub fn begin(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, task: &Arc<Task>) {
    state(app).deliveries = Some(Deliveries {
        environment: environment.clone(),
        task: task.clone(),
        list: Load::Loading,
        asking: false,
        shown: None,
    });
    open(app, tx, DIALOG);
    refresh(app, tx);
}

pub fn end(app: &mut App, tx: &mut Tx) {
    if state(app).deliveries.take().is_some() {
        close(app, tx, DIALOG);
    }
}

/// The dialog's state while it still shows `task`.
fn current<'a>(app: &'a mut App, task: &str) -> Option<&'a mut Deliveries> {
    state(app).deliveries.as_mut().filter(|deliveries| deliveries.task.id == task)
}

fn refresh(app: &mut App, tx: &mut Tx) {
    let Some(deliveries) = state(app).deliveries.as_mut().filter(|d| !d.asking) else { return };
    deliveries.asking = true;
    let (environment, id) = (deliveries.environment.clone(), deliveries.task.id.clone());
    tx.animated();
    let input = json!({"id": id, "acceptAnyOutcome": true});
    app.call(
        &environment,
        "scheduledTasks.listWebhookDeliveries",
        input,
        move |app, tx, answer| {
            let Some(deliveries) = current(app, &id) else { return };
            deliveries.asking = false;
            let read = |answer: Value| Vec::deserialize(&answer["deliveries"]).unwrap_or_default();
            deliveries.list.settle(answer.map(read));
            tx.animated();
        },
    );
}

fn show(app: &mut App, tx: &mut Tx, delivery: String) {
    let Some(deliveries) = state(app).deliveries.as_mut() else { return };
    deliveries.shown = Some((delivery.clone(), Load::Loading));
    let (environment, id) = (deliveries.environment.clone(), deliveries.task.id.clone());
    tx.animated();
    let input = json!({"id": id, "deliveryId": delivery, "acceptAnyOutcome": true});
    app.call(&environment, "scheduledTasks.getWebhookDelivery", input, move |app, tx, answer| {
        let shown = current(app, &id).and_then(|deliveries| deliveries.shown.as_mut());
        let Some((_, load)) = shown.filter(|(shown, _)| *shown == delivery) else { return };
        let read = |answer: Value| Delivery::deserialize(&answer["delivery"]).unwrap_or_default();
        load.settle(answer.map(read));
        tx.animated();
    });
}

fn outcome(app: &App, delivery: &Delivery) -> El {
    use Tone::{Error, Success, Warning};
    let (label, tone) = match &*delivery.outcome {
        "accepted" if delivery.pending_window => ("Opened window", Warning),
        "accepted" => ("Ran", Success),
        "dispatch_failed" => ("Run failed", Error),
        "duplicate" => ("Duplicate", Warning),
        "coalesced" => ("Coalesced", Warning),
        "rejected_signature" => ("Bad signature", Error),
        "disabled" => ("Task paused", Warning),
        "rate_limited" => ("Rate limited", Warning),
        "expired" => ("Too old", Warning),
        "filtered" => return outline_badge(app, &t(app, "Filtered", &[])),
        other => return outline_badge(app, &other.replace('_', " ")),
    };
    badge(app, &t(app, label, &[]), tone)
}

fn delivery_row(app: &App, delivery: &Delivery) -> El {
    let c = &app.colors;
    let filtered = delivery.error.as_ref().filter(|_| delivery.outcome == "filtered");
    let empty = delivery.missing_fields.len();
    let empty = (empty > 0).then(|| {
        let line = "{count, plural, one {{count} empty placeholder} other {{count} empty \
                    placeholders}}";
        muted(app, t3_prefs::t(app, line, &[("count", (empty as i64).into())]))
    });
    let id = delivery.id.clone();
    row()
        .key(format!("delivery-{id}"))
        .w_full()
        .px(8.0)
        .py(8.0)
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .radius(6.0)
        .hover_fill(c.row_hover)
        .focusable(true)
        .focus_ring(1.5, -1.5, c.focus)
        .role("button")
        .child(outcome(app, delivery))
        .child(text(delivery.method.clone()).font(font::SMALL).color(c.text))
        .child(muted(app, relative(app, &delivery.received_at)))
        .children(filtered.map(|why| muted(app, why)))
        .children(empty)
        .on_press(move |app: &mut App, tx: &mut Tx| show(app, tx, id.clone()))
}

/// Exact text from a request, which scrolls on its own when long.
fn block(app: &App, key: &'static str, title: &str, content: String) -> El {
    let c = &app.colors;
    let content = text(content).font(font::MONO).color(c.text).wrap();
    let content = col()
        .key(key)
        .w_full()
        .max_h(256.0)
        .radius(8.0)
        .fill(c.code_background)
        .border(1.0, c.hairline)
        .scroll(ScrollSpec::default())
        .child(col().w_full().px(10.0).py(8.0).child(content));
    let title = text(t(app, title, &[])).font(font::BODY_MEDIUM).color(c.text);
    col().w_full().gap(6.0).child(title).child(content)
}

fn detail(app: &App, delivery: &Delivery) -> El {
    let signed = delivery.signature_verified.then(|| muted(app, t(app, "Signature verified", &[])));
    let at = format!("{} \u{b7} {}", delivery.method, relative(app, &delivery.received_at));
    let head = row()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .child(outcome(app, delivery))
        .child(text(at).font(font::SMALL).color(app.colors.text))
        .children(signed);
    let error = delivery.error.as_ref().map(|why| match &*delivery.outcome {
        "filtered" => muted(app, why),
        _ => problem(app, why),
    });
    let (title, none) = if delivery.pending_window {
        ("Scheduled run", "Run scheduled when the window closes; no run started yet.")
    } else {
        ("Prompt sent to the agent", "No run was started for this request.")
    };
    let prompt = delivery.rendered_prompt.clone().unwrap_or_else(|| t(app, none, &[]));
    let empty = (!delivery.missing_fields.is_empty()).then(|| {
        let fields = delivery.missing_fields.join(", ");
        muted(app, t(app, "Empty placeholders: {fields}", &[("fields", &fields)]))
    });
    let headers = delivery.headers.iter().map(|(name, value)| format!("{name}: {value}"));
    let headers = headers.collect::<Vec<_>>().join("\n");
    let query = (!delivery.query.is_empty())
        .then(|| block(app, "delivery-query", "Query", delivery.query.clone()));
    let body = match &*delivery.body {
        "" => t(app, "(empty)", &[]),
        body => body.to_owned(),
    };
    let body_title = if delivery.body_truncated { "Body (truncated)" } else { "Body" };
    col()
        .key("delivery")
        .w_full()
        .gap(16.0)
        .child(head)
        .children(error)
        .child(block(app, "delivery-prompt", title, prompt))
        .children(empty)
        .child(block(app, "delivery-headers", "Headers", headers))
        .children(query)
        .child(block(app, "delivery-body", body_title, body))
}

pub fn dialog(app: &App) {
    let open = app.get::<Scheduled>().deliveries.as_ref().filter(|_| is_open(app, DIALOG));
    let Some(deliveries) = open else { return };
    let content = match (&deliveries.shown, &deliveries.list) {
        (Some((_, Load::Loading)), _) => muted(app, t(app, "Loading delivery\u{2026}", &[])),
        (Some((_, Load::Failed(why))), _) | (None, Load::Failed(why)) => problem(app, why),
        (Some((_, Load::Ready(delivery))), _) => detail(app, delivery),
        (None, Load::Loading) => muted(app, t(app, "Loading deliveries\u{2026}", &[])),
        (None, Load::Ready(list)) if list.is_empty() => muted(app, t(app, "No requests yet.", &[])),
        (None, Load::Ready(list)) => {
            let rows = list.iter().map(|delivery| delivery_row(app, delivery));
            col().key("deliveries").w_full().children(rows)
        }
    };
    let side = if deliveries.shown.is_some() {
        Button::new(t(app, "Back", &[])).key("deliveries-back").on_press(|app, tx| {
            if let Some(deliveries) = &mut state(app).deliveries {
                deliveries.shown = None;
                tx.animated();
            }
        })
    } else {
        Button::new(t(app, "Refresh", &[]))
            .key("deliveries-refresh")
            .disabled(deliveries.asking)
            .on_press(refresh)
    };
    let done = Button::new(t(app, "Done", &[])).key("deliveries-done").primary().on_press(end);
    Dialog::new(DIALOG, t(app, "Deliveries \u{b7} {title}", &[("title", &deliveries.task.title)]))
        .description(t(app, "Recent requests to this task's webhook URL.", &[]))
        .width(672.0)
        .child(content)
        .action(side)
        .action(done)
        .on_close(|app: &mut App, _: &mut Tx| state(app).deliveries = None)
        .build(app, |dialog| dialog);
}
