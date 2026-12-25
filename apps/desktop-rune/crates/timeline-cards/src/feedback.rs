//! An agent's report for the T3 team, which only the person can send.

use rune::{El, ScrollSpec, Tx, col, row, text};
use serde_json::{Value, json};
use t3_core::{App, ThreadRef};
use t3_prefs::{t, t_in};
use t3_store::{FeedbackRequest, Item};
use t3_ui::{Button, ButtonKind, Icon, Toggle, font};

use crate::line::{self, Line, sheet};
use crate::state::{self, cards};

pub(crate) fn card(app: &App, thread: &ThreadRef, item: &Item, request: &FeedbackRequest) -> El {
    let inherited = item.thread_id != thread.thread;
    if &*request.feedback_status == "pending" && !inherited {
        return pending(app, thread, item, request);
    }
    let (glyph, outcome) = match &*request.feedback_status {
        "pending" => (Icon::Lock, "Waiting in the original thread"),
        "sent" => (Icon::Check, "Sent"),
        "declined" => (Icon::Minus, "Not sent"),
        _ => (Icon::Minus, "Closed without sending"),
    };
    let label = t(app, "Feedback for the T3 team", &[]);
    let label = format!("{label} \u{b7} {}", t(app, outcome, &[]));
    let key = format!("feedback-{}", item.id);
    Line::new(key.clone(), line::mark(app, glyph), line::words(app, label.clone()), label)
        .detail(app, || preview(app, &key, &request.preview, &request.preview["trace"]))
        .build(app)
}

fn pending(app: &App, thread: &ThreadRef, item: &Item, request: &FeedbackRequest) -> El {
    let c = &app.colors;
    let key = format!("feedback-{}", item.id);
    let include_key = format!("{key}-include");
    let includes = state::is_open(app, &include_key, false);
    let busy = state::is_busy(app, &key);
    let conversation = request.conversation_trace.as_ref();
    let trace = conversation.filter(|_| includes).unwrap_or(&request.preview["trace"]);

    let note =
        "This is everything that leaves your machine. Nothing is sent unless you press Send.";
    let include = conversation.map(|trace| {
        let label = t(app, "Include the conversation", &[]);
        let words = col()
            .grow(1.0)
            .shrink()
            .gap(2.0)
            .child(text(label.clone()).font(font::BODY).color(c.text).wrap())
            .child(
                text(conversation_hint(app, trace)).font(font::SMALL).color(c.text_muted).wrap(),
            );
        let switch = Toggle::new(include_key.clone(), label, includes)
            .disabled(busy)
            .on_change(move |app, on, tx| state::set_open(app, tx, &include_key, on))
            .switch(app);
        row().w_full().gap(12.0).items_center().child(words).child(switch)
    });
    let button = |answer: &'static str, label: &str, kind| {
        let (thread, id, key) = (thread.clone(), item.id.clone(), key.clone());
        Button::new(t(app, label, &[]))
            .key(format!("{key}-{answer}"))
            .kind(kind)
            .disabled(busy)
            .on_press(move |app, tx| {
                let payload = json!({
                    "threadId": thread.thread,
                    "turnItemId": id,
                    "answer": answer,
                    "includeConversation": includes,
                });
                send(app, tx, &thread, &key, payload);
            })
            .build(app)
    };
    let failed = app.get::<state::Cards>().failed.get(&key);
    let body = col()
        .w_full()
        .gap(12.0)
        .child(text(t(app, note, &[])).font(font::SMALL).color(c.text_muted).wrap())
        .children(include)
        .child(preview(app, &key, &request.preview, trace))
        .children(
            failed
                .map(|why| text(why.clone()).font(font::SMALL).color(c.error).wrap().role("alert")),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .justify_end()
                .child(button("decline", "Don't send", ButtonKind::Ghost))
                .child(button("send", "Send", ButtonKind::Primary)),
        );
    sheet(app, key, Icon::MessageSquare, &t(app, "Send this report to the T3 team?", &[]), body)
}

fn send(app: &mut App, tx: &mut Tx, thread: &ThreadRef, key: &str, payload: Value) {
    if !app.environments.contains_key(&thread.environment) || !state::begin(app, tx, key) {
        return;
    }
    let key = key.to_owned();
    app.call(
        &thread.environment,
        "agentFeedback.answerRequest",
        payload,
        move |app, tx, result| {
            state::end(app, tx, &key);
            if let Err(error) = result {
                let why = match error.to_string() {
                    why if why.is_empty() => t(app, "Could not send your answer. Try again.", &[]),
                    why => why,
                };
                cards(app).failed.insert(key, why);
            }
        },
    );
}

fn preview(app: &App, key: &str, preview: &Value, trace: &Value) -> El {
    let c = &app.colors;
    let kind = match preview["kind"].as_str() {
        Some("bug") => "Bug",
        Some("confusing") => "Confusing",
        Some("missing_capability") => "Missing capability",
        Some("wrong_docs") => "Wrong docs",
        _ => "Other",
    };
    let said = |name: &str| preview[name].as_str().unwrap_or_default().to_owned();
    let fields = [
        (t(app, "Kind", &[]), t(app, kind, &[])),
        (t_in(app, "feedback report field: its subject", "About", &[]), said("subject")),
        (t(app, "Expected", &[]), said("expected")),
        (t(app, "Happened", &[]), said("actual")),
        (t(app, "Did instead", &[]), said("workaround")),
    ];
    let fields = fields.into_iter().filter(|(_, value)| !value.is_empty()).map(|(label, value)| {
        row()
            .w_full()
            .gap(12.0)
            .items_start()
            .child(text(label).font(line::TEXT).color(c.text_faint).w(84.0))
            .child(line::prose(value, c.text).grow(1.0))
    });
    let outline = trace["entries"].is_array().then(|| {
        let summary = summary(app, trace);
        let words = text(summary.clone()).font(font::SMALL).color(c.text_muted).wrap().shrink();
        Line::new(format!("{key}-trace"), line::mark(app, Icon::ListTodo), words, summary)
            .detail(app, || entries(app, key, trace))
            .build(app)
    });
    col().w_full().gap(4.0).children(fields).children(outline)
}

fn entries(app: &App, key: &str, trace: &Value) -> El {
    let c = &app.colors;
    let lines = trace["entries"].as_array().into_iter().flatten().map(|entry| {
        let args = [
            ("turn", entry["turn"].as_u64().unwrap_or(0).into()),
            ("what", what(app, entry).into()),
        ];
        let head = t(app, "Turn {turn} \u{b7} {what}", &args);
        let said = entry["text"]
            .as_str()
            .map(|said| text(said).font(font::MONO).color(c.text).wrap().w_full().selectable(true));
        col()
            .w_full()
            .gap(2.0)
            .child(text(head).font(font::MONO).color(c.text_muted).wrap())
            .children(said)
    });
    let list = col().w_full().gap(4.0).children(lines);
    col()
        .key(format!("{key}-entries"))
        .w_full()
        .max_h(320.0)
        .scroll(ScrollSpec::default())
        .child(list)
}

fn what(app: &App, entry: &Value) -> String {
    if entry["type"] == "tool" {
        let spent = entry["durationMs"].as_f64().map(|ms| {
            let places = if ms < 10_000.0 { 1 } else { 0 };
            format!("{:.places$} s", ms / 1000.0)
        });
        let tool = entry["tool"].as_str().unwrap_or("tool").to_owned();
        let parts = [Some(tool), entry["outcome"].as_str().map(str::to_owned), spent];
        return parts.into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ");
    }
    let speaker = t(app, if entry["type"] == "user" { "You" } else { "Agent" }, &[]);
    let count = entry["length"].as_u64().unwrap_or(0);
    let words = if count == 1 { "{count} character" } else { "{count} characters" };
    format!("{speaker} \u{b7} {}", t(app, words, &[("count", count.into())]))
}

/// How many of the latest turns the text reaches back over. A newer turn without any counts.
fn text_turns(trace: &Value) -> u64 {
    let entries = trace["entries"].as_array().into_iter().flatten();
    let with_text = entries.filter(|entry| entry["text"].is_string());
    let oldest = with_text.filter_map(|entry| entry["turn"].as_u64()).min();
    oldest.map_or(0, |oldest| (trace["turns"].as_u64().unwrap_or(0) + 1).saturating_sub(oldest))
}

fn summary(app: &App, trace: &Value) -> String {
    let turns = trace["turns"].as_u64().unwrap_or(0);
    let outline =
        if turns == 1 { "Outline of {n} recent turn" } else { "Outline of {n} recent turns" };
    let reach = text_turns(trace);
    let texts = match reach {
        0 => "no message text",
        1 => "message text of the last turn",
        _ => "message text of the last {n} turns",
    };
    let outline = t(app, outline, &[("n", turns.into())]);
    let texts = t(app, texts, &[("n", reach.into())]);
    let cut =
        if trace["truncated"] == true { t(app, ", shortened to fit", &[]) } else { String::new() };
    format!("{outline}, {texts}{cut}")
}

fn conversation_hint(app: &App, trace: &Value) -> String {
    let turns = text_turns(trace);
    let words = match turns {
        1 => "Adds the text of your messages and the agent's replies in the last turn.",
        _ => "Adds the text of your messages and the agent's replies in the last {n} turns.",
    };
    t(app, words, &[("n", turns.into())])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_reaches_back_to_the_oldest_turn_that_has_any() {
        let entry = |turn: u64, text: Option<&str>| json!({ "turn": turn, "text": text });
        let trace = |entries: Vec<Value>| json!({ "turns": 5, "entries": entries });
        assert_eq!(
            text_turns(&trace(vec![entry(1, None), entry(3, Some("a")), entry(5, None)])),
            3
        );
        assert_eq!(text_turns(&trace(vec![entry(5, Some("a"))])), 1);
        assert_eq!(text_turns(&trace(vec![entry(5, None)])), 0);
    }
}
