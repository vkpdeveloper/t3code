use rune::Tx;
use serde_json::{Value, json};
use t3_core::{App, RpcError, ThreadRef};

use crate::shell::{Applied, Shell, ShellEvent};
use crate::*;

fn shell(events: impl IntoIterator<Item = Value>) -> Shell {
    let mut shell = Shell::default();
    for event in events {
        assert_eq!(apply(&mut shell, event), Applied::Yes);
    }
    shell
}

fn apply(shell: &mut Shell, event: Value) -> Applied {
    shell.apply(ShellEvent::read(event))
}

// Captured from a server, with the folder renamed.
fn project_updated() -> Value {
    json!({"compactShell":true,"kind":"project.updated","sequence":1,"project":{"archivedAt":null,
        "autoPull":false,"createdAt":"2026-12-25T01:36:03.127Z","defaultThreadEnvMode":null,
        "faviconPath":null,"hasCustomTitle":false,"id":"p1","pinnedAt":null,"projectIcon":null,
        "repositoryIdentity":null,"title":"Demo","trackedFolders":[],"workspaceRoot":"/work/demo"}})
}

fn thread_updated() -> Value {
    json!({"compactShell":true,"kind":"thread.updated","location":"active","sequence":2,"thread":{
        "createdAt":"2026-12-25T01:36:03.816Z","id":"t1",
        "modelSelection":{"instanceId":"codex","model":"gpt-5"},"projectId":"p1",
        "pullRequests":[],"title":"First"}})
}

fn empty_snapshot() -> Value {
    json!({"compactShell":true,"kind":"snapshot","snapshot":{"eventLogId":"f4d8f026e9de7a41",
        "schemaVersion":2,"snapshotSequence":0}})
}

fn patched(sequence: u64, patch: Value) -> Value {
    json!({"kind":"thread.patched","location":"active","patch":patch,"sequence":sequence,"threadId":"t1"})
}

fn demo() -> Shell {
    shell([empty_snapshot(), project_updated(), thread_updated()])
}

#[test]
fn compact_rows_are_filled_in() {
    let shell = demo();
    let thread = shell.thread("t1").unwrap();
    assert_eq!(&*thread.provider_instance_id, "codex");
    assert_eq!(thread.updated_at, thread.created_at);
    assert_eq!(&*thread.lineage.root_thread_id, "t1");
    assert_eq!((thread.runtime_mode, thread.status), (RuntimeMode::FullAccess, Status::Idle));
    assert_eq!(shell.project("p1").unwrap().title, "Demo");
}

#[test]
fn background_work_is_stoppable_even_when_the_turn_failed() {
    let mut shell = demo();
    let failure =
        json!({"latestRunId": "a", "status": "failed", "lastErrorCode": "background_work_running"});
    apply(&mut shell, patched(3, failure));
    assert!(shell.thread("t1").unwrap().can_stop());
    let tasks = json!({"pendingBackgroundTasks":[{"kind":"command","taskId":"build"}]});
    apply(&mut shell, patched(4, tasks));
    let thread = shell.thread("t1").unwrap();
    assert!(thread.can_stop());
    assert!(!thread.is_working(), "failed turns cannot be steered");
    apply(&mut shell, patched(5, json!({"pendingBackgroundTasks":[]})));
    assert!(!shell.thread("t1").unwrap().can_stop());
}

#[test]
fn a_rejected_command_offers_stop_until_it_succeeds_or_a_new_run_starts() {
    let mut shell = demo();
    let refused = Err(RpcError::Failed(json!({"code":"background_work_running"})));
    let send = json!({"type":"message.dispatch"});
    let stop = json!({"type":"thread.stop"});
    shell.command_result("t1", &send, &refused);
    shell.command_result("t1", &stop, &Err(RpcError::Interrupted));
    assert!(shell.thread("t1").unwrap().can_stop());
    shell.command_result("t1", &stop, &Ok(json!({})));
    assert!(!shell.thread("t1").unwrap().can_stop());
    shell.command_result("t1", &send, &refused);
    apply(&mut shell, patched(3, json!({"latestRunId":"b","status":"completed"})));
    assert!(!shell.thread("t1").unwrap().can_stop());
}

#[test]
fn a_quiet_check_preserves_only_an_unseen_report() {
    let mut shell = demo();
    let check = json!({
        "status": "completed", "latestRunId": "check", "latestRunQuiet": true,
        "latestRunCompletedAt": Timestamp(300), "lastVisitedAt": Timestamp(100)
    });
    apply(&mut shell, patched(3, check));
    assert!(!shell.thread("t1").unwrap().is_unread(), "old server, no report time");
    apply(&mut shell, patched(4, json!({"lastResultAt": Timestamp(200)})));
    assert!(shell.thread("t1").unwrap().is_unread());
    apply(&mut shell, patched(5, json!({"lastVisitedAt": Timestamp(200)})));
    assert!(!shell.thread("t1").unwrap().is_unread());
    apply(&mut shell, patched(6, json!({"latestRunQuiet": false})));
    assert!(shell.thread("t1").unwrap().is_unread());
}

#[test]
fn patches_change_only_what_they_name() {
    let mut shell = demo();
    let before = shell.thread("t1").unwrap().revision;
    apply(
        &mut shell,
        patched(4, json!({"title":"Renamed","updatedAt":"2026-12-25T01:36:05.913Z"})),
    );
    let thread = shell.thread("t1").unwrap().clone();
    assert_eq!((&*thread.title, &*thread.model_selection.model), ("Renamed", "gpt-5"));
    assert_ne!(thread.revision, before);

    // Sent again after a reconnect, and one that changes nothing.
    apply(&mut shell, patched(3, json!({"title":"Old news"})));
    apply(&mut shell, patched(5, json!({"title":"Renamed"})));
    assert_eq!(shell.thread("t1").unwrap().revision, thread.revision);
    assert_eq!(shell.sequence(), 5);

    let unknown = json!({"kind":"thread.patched","location":"active","patch":{},"sequence":6,"threadId":"t9"});
    assert_eq!(apply(&mut shell, unknown), Applied::Resync);
}

#[test]
fn a_repository_found_late_survives_the_next_update() {
    let mut shell = demo();
    let mut found = project_updated()["project"].clone();
    found["repositoryIdentity"] = json!({"canonicalKey":"github.com/acme/demo"});
    apply(
        &mut shell,
        json!({"compactShell":true,"kind":"snapshot",
        "resolvedRepositoryIdentityRoots":["/work/demo"],
        "snapshot":{"projects":[found],"schemaVersion":2,"snapshotSequence":1}}),
    );
    assert!(shell.thread("t1").is_some(), "a late report is not a new snapshot");

    let mut update = project_updated();
    (update["sequence"], update["project"]["title"]) = (json!(9), json!("Renamed"));
    apply(&mut shell, update);
    let project = shell.project("p1").unwrap();
    assert_eq!(project.title, "Renamed");
    assert_eq!(
        &*project.repository_identity.as_ref().unwrap().canonical_key,
        "github.com/acme/demo"
    );
}

#[test]
fn a_change_shows_until_the_stream_catches_up_or_it_fails() {
    let mut shell = demo();
    let rename = |thread: &mut Thread, _: Timestamp, _: bool| thread.title = "Mine".into();
    shell.show(1, "t1".into(), rename);
    assert_eq!(shell.thread("t1").unwrap().title, "Mine");
    let shown = shell.thread("t1").unwrap().revision;

    shell.settled(1, Some(4));
    assert_eq!(shell.thread("t1").unwrap().revision, shown);
    apply(&mut shell, patched(3, json!({"branch":"main"})));
    assert_eq!(shell.thread("t1").unwrap().title, "Mine", "event 4 is still to come");
    apply(&mut shell, patched(4, json!({"title":"Theirs"})));
    assert_eq!(shell.thread("t1").unwrap().title, "Theirs");

    shell.show(2, "t1".into(), rename);
    shell.settled(2, None);
    assert_eq!(shell.thread("t1").unwrap().title, "Theirs");
}

#[test]
fn unreadable_rows_do_not_take_the_snapshot_along() {
    let shell = shell([json!({"compactShell":true,"kind":"snapshot","snapshot":{
        "snapshotSequence":3,"threads":[{"id":"bad","createdAt":7},thread_updated()["thread"],
        {"id":"new","projectId":"p1","status":"levitating","shape":{"unknown":true}}]}})]);
    assert_eq!(shell.threads().len(), 2);
    assert_eq!(shell.thread("new").unwrap().status, Status::Unknown);
}

fn app() -> App {
    let mut app = App::default();
    register(&mut app);
    app
}

#[test]
fn commands_without_a_connection_fail_and_change_nothing() {
    let (mut app, mut tx) = (app(), Tx::default());
    let shown = fixtures::fill(&mut app);
    app.insert(Vec::<String>::new());
    let title = app.get::<Store>().thread(&shown.long).unwrap().title.clone();
    let failed = |app: &mut App, _: &mut Tx, result: Result<(), RpcError>| {
        app.get_mut::<Vec<String>>().push(result.unwrap_err().to_string());
    };
    rename(&mut app, &mut tx, &shown.long, "Other", failed);
    send_message(&mut app, &mut tx, &shown.long, NewMessage::text("Hello"), |app, _, result| {
        app.get_mut::<Vec<String>>().push(result.unwrap_err().to_string());
    });
    assert_eq!(app.get::<Vec<String>>().len(), 2);
    let store = app.get::<Store>();
    assert_eq!(store.thread(&shown.long).unwrap().title, title);
    assert_eq!(store.sending(&shown.long).count(), 0);
}

#[test]
fn rows_say_what_their_threads_do() {
    let mut app = app();
    fixtures::fill(&mut app);
    let store = app.get::<Store>();
    let status = |thread: &str| {
        let environment = fixtures::ENVIRONMENT.into();
        store.status(&ThreadRef { environment, thread: thread.into() })
    };
    for (thread, expected) in [
        ("long", ThreadStatus::Working),
        ("asking", ThreadStatus::Approval),
        ("question", ThreadStatus::Input),
        ("failed", ThreadStatus::Failed),
        ("limited", ThreadStatus::Limited),
        ("background", ThreadStatus::Waiting),
        ("preparing", ThreadStatus::Preparing),
        ("waiting", ThreadStatus::Waiting),
        ("unread", ThreadStatus::Ready),
        ("new", ThreadStatus::Ready),
    ] {
        assert_eq!(status(thread), expected, "{thread}");
    }
    let shell = store.shell(fixtures::ENVIRONMENT).unwrap();
    let now = Timestamp::now();
    assert!(shell.thread("unread").unwrap().is_unread());
    assert!(shell.is_snoozed(shell.thread("snoozed").unwrap(), now));
    assert!(shell.woke_at(shell.thread("woke").unwrap(), now).is_some());
    let listed = store.threads_of(fixtures::ENVIRONMENT, "atlas");
    assert!(listed.iter().all(|thread| &*thread.id != "agent"), "subagents are not listed");
    assert!(listed.is_sorted_by_key(|thread| std::cmp::Reverse(thread.active_at())));
}

#[test]
fn message_modes_match_the_wire() {
    let sent = |mode| {
        let message = NewMessage { mode, ..NewMessage::text("Hi") };
        let fields = commands::message_fields(&"m".into(), &message);
        (fields["dispatchMode"]["type"].clone(), fields.get("deliveryIntent").cloned())
    };
    assert_eq!(sent(SendMode::Auto), (json!("start_immediately"), Some(json!("auto"))));
    assert_eq!(sent(SendMode::Queue), (json!("queue_after_active"), None));
    assert_eq!(sent(SendMode::Start), (json!("start_immediately"), None));
    let resumed = NewMessage { continues_run: Some("r".into()), ..NewMessage::default() };
    let fields = commands::message_fields(&"m".into(), &resumed);
    assert_eq!(fields["text"], "Continue where you left off.");
    assert!(fields.get("context").is_none(), "absent, as the server refuses null");
}

#[test]
fn opening_a_thread_whose_preload_failed_asks_again() {
    let mut app = App::default();
    register(&mut app);
    let thread = ThreadRef { environment: "local".into(), thread: "t1".into() };
    open_thread(&mut app, &thread);
    let open = app.get_mut::<Store>().details.get_mut(&thread).unwrap();
    open.detail.state = DetailState::Failed("busy".into());
    open_thread(&mut app, &thread);
    let state = &app.get::<Store>().detail(&thread).unwrap().state;
    assert!(!matches!(state, DetailState::Failed(_)));
}
