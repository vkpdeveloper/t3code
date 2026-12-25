use rune::Tx;
use serde_json::{Value, json};
use t3_core::App;

use super::*;
use crate::shell::Applied;
use crate::{Store, fixtures, register};

const AT: &str = "2026-12-25T01:36:05.215Z";

fn item(id: &str, ordinal: i64, kind: &str, more: Value) -> Value {
    let mut item = json!({"id":id,"threadId":"t1","runId":"r1","ordinal":ordinal,"type":kind,
        "status":"running","startedAt":AT,"completedAt":null,"updatedAt":AT});
    item.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    item
}

fn reply(text: &str) -> Value {
    item("i2", 2, "assistant_message", json!({"messageId":"m2","text":text,"streaming":true}))
}

fn snapshot(items: Vec<Value>, more: Value) -> Value {
    let rows: Vec<_> = items
        .iter()
        .map(|item| json!({"item":item,"visibility":"local","sourceThreadId":"t1"}))
        .collect();
    let mut event = json!({"kind":"snapshot","snapshotSequence":2,"hasMoreHistory":false,
        "historyCursor":null,"projection":{
            "thread":{"id":"t1","title":"First","createdAt":AT,"updatedAt":AT},
            "runs":[{"id":"r1","threadId":"t1","ordinal":1,"status":"running","requestedAt":AT}],
            "messages":[{"id":"m2","threadId":"t1","role":"assistant","text":"Olé 🎉","streaming":true,
                "createdAt":AT,"updatedAt":AT}],
            "visibleTurnItems":rows,"turnItems":items,"updatedAt":AT}});
    event.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    event
}

fn event(sequence: u64, kind: &str, payload: Value) -> Value {
    json!({"kind":"event","sequence":sequence,"event":{"id":"e","threadId":"t1","type":kind,
        "occurredAt":AT,"payload":payload}})
}

fn apply(detail: &mut ThreadDetail, value: Value) -> Applied {
    detail.apply(DetailEvent::read(value).expect("a known event"))
}

fn opened() -> ThreadDetail {
    let mut detail = ThreadDetail::default();
    let tool = item("i1", 1, "command_execution", json!({"input":"ls"}));
    apply(&mut detail, snapshot(vec![tool, reply("Olé 🎉")], json!({})));
    detail
}

fn delta(sequence: u64, offset: usize, chunk: &str, done: bool) -> Value {
    json!({"kind":"text-delta","sequence":sequence,"target":"message","id":"m2",
        "mirrorItemId":"i2","offset":offset,"chunk":chunk,"occurredAt":AT,"done":done})
}

fn order(detail: &ThreadDetail) -> Vec<&str> {
    detail.rows().iter().map(|row| &*row.item).collect()
}

#[test]
fn text_streams_into_one_item_only() {
    let mut detail = opened();
    let tool = detail.item("i1").unwrap().revision;
    let (reply, rows) = (detail.item("i2").unwrap().revision, detail.rows_revision);
    // JavaScript counts the emoji as two, so the text so far is six long.
    assert_eq!(apply(&mut detail, delta(3, 6, " and", false)), Applied::Yes);
    assert_eq!(apply(&mut detail, delta(4, 10, " more", true)), Applied::Yes);
    let item = detail.item("i2").unwrap();
    assert_eq!((item.text(), item.status), (Some("Olé 🎉 and more"), Status::Completed));
    assert_ne!(item.revision, reply);
    assert_eq!(detail.message("m2").unwrap().text, "Olé 🎉 and more");
    assert_eq!((detail.item("i1").unwrap().revision, detail.rows_revision), (tool, rows));
}

#[test]
fn a_gap_in_the_text_asks_for_a_new_snapshot() {
    let mut detail = opened();
    assert_eq!(apply(&mut detail, delta(3, 9, "lost", false)), Applied::Resync);
    // Already applied before a reconnect, so not a gap.
    assert_eq!(apply(&mut detail, delta(2, 0, "old", false)), Applied::Yes);
}

#[test]
fn unknown_kinds_are_kept_whole() {
    let mut detail = opened();
    let sent = item("i3", 3, "hologram", json!({"projector":3}));
    apply(&mut detail, event(3, "turn-item.updated", sent.clone()));
    apply(&mut detail, event(4, "thread.levitated", json!({})));
    // A known kind with a field of another type.
    apply(
        &mut detail,
        event(5, "turn-item.updated", item("i4", 4, "web_search", json!({"patterns":7}))),
    );
    assert_eq!(detail.item("i3").unwrap().body, ItemBody::Other(sent));
    assert!(
        matches!(&detail.item("i4").unwrap().body, ItemBody::Other(raw) if raw["patterns"] == 7)
    );
    assert_eq!(order(&detail), ["i1", "i2", "i3", "i4"]);
}

#[test]
fn a_queued_message_joins_the_timeline_when_its_run_starts() {
    let mut detail = opened();
    let run = |status: &str| {
        json!({"id":"r2","threadId":"t1","ordinal":2,"status":status,"requestedAt":AT,
            "userMessageId":"m3","queuePosition":1})
    };
    let body = json!({"runId":"r2","messageId":"m3","text":"Next","inputIntent":"queued_turn"});
    apply(&mut detail, event(3, "run.created", run("queued")));
    apply(&mut detail, event(4, "turn-item.updated", item("i3", 3, "user_message", body)));
    assert_eq!(order(&detail), ["i1", "i2"]);
    assert_eq!(detail.queued_runs().len(), 1);
    apply(&mut detail, event(5, "run.updated", run("starting")));
    assert_eq!(order(&detail), ["i1", "i2", "i3"]);
    apply(&mut detail, event(6, "run.updated", run("rolled_back")));
    assert_eq!(order(&detail), ["i1", "i2"]);
}

#[test]
fn older_pages_stay_when_the_newest_window_comes_again() {
    let window = |from: i64, sequence: u64| {
        let items =
            (from..from + 2).map(|n| item(&format!("i{n}"), n, "reasoning", json!({"text":"?"})));
        snapshot(
            items.collect(),
            json!({"snapshotSequence":sequence,"hasMoreHistory":true,
            "historyCursor":"c","latestLocalTurnOrdinal":from + 1}),
        )
    };
    let mut detail = ThreadDetail::default();
    apply(&mut detail, window(5, 2));
    let old = item("i4", 4, "reasoning", json!({"text":"!"}));
    apply(
        &mut detail,
        event(
            3,
            "turn-item.updated",
            item("i1", 1, "reasoning", json!({"text":"late","runId":null})),
        ),
    );
    assert_eq!(order(&detail), ["i5", "i6"], "history not paged in yet stays out");

    let row = |item: &Value| json!({"item":item,"visibility":"local","sourceThreadId":"t1"});
    let (rows, items) = read_rows(vec![row(&old)]);
    let (messages, subagents) = (Vec::new(), Vec::new());
    detail.add_older(HistoryPage {
        rows,
        items,
        messages,
        subagents,
        cursor: None,
        has_more: false,
    });
    assert_eq!(order(&detail), ["i4", "i5", "i6"]);
    let kept = detail.item("i5").unwrap().revision;

    apply(&mut detail, window(5, 9));
    assert_eq!(order(&detail), ["i4", "i5", "i6"]);
    assert_eq!(detail.item("i5").unwrap().revision, kept);
    assert!(!detail.has_older());
    // Too much happened for the two to meet, so what is held starts over.
    apply(&mut detail, window(20, 30));
    assert_eq!(order(&detail), ["i20", "i21"]);
    assert!(detail.has_older());
}

#[test]
fn fixtures_cover_what_views_ask_for() {
    let mut app = App::default();
    register(&mut app);
    let shown = fixtures::fill(&mut app);
    let store = app.get::<Store>();
    let long = store.detail(&shown.long).unwrap();
    assert!(long.rows().len() > 200);
    assert_eq!(long.state, DetailState::Live);
    assert_eq!((long.queued_runs().len(), long.running_subagents().count()), (2, 1));
    assert_eq!(long.context_usage().unwrap().used_tokens, 124_500);
    assert_eq!(long.todo_list().unwrap().steps.len(), 3);
    let unknown = long.items().filter(|item| matches!(item.body, ItemBody::Other(_)));
    assert_eq!(unknown.count(), 1, "every other fixture must decode");
    let asking = store.detail(&shown.asking).unwrap();
    assert_eq!((asking.pending_requests().len(), asking.pending_questions().len()), (1, 1));

    let before = long.revision;
    fixtures::stream_text(&mut app, &mut Tx::default(), &shown.long, " done");
    let long = app.get::<Store>().detail(&shown.long).unwrap();
    assert_ne!(long.revision, before);
    let writing = long.items().rev().find(|item| item.is_streaming()).unwrap();
    assert!(writing.text().unwrap().ends_with("I am done"));
}
