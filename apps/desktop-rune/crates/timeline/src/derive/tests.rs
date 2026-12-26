use std::collections::HashSet;
use std::sync::Arc;

use serde_json::{Value, json};
use t3_prefs::client::ToolCallVisibility;
use t3_store::{Attempt, Item, Node, Run, Status, Timestamp, Visibility};
use t3_timeline_cards::SetupSnapshot;

use super::{Input, Key, Row, RowKind, derive};

/// A thread built one item at a time, a second apart.
#[derive(Default)]
struct Script {
    items: Vec<Arc<Item>>,
    runs: Vec<Run>,
    attempts: Vec<Attempt>,
    nodes: Vec<Node>,
    toggled: HashSet<Key>,
    pending: HashSet<&'static str>,
    tools: ToolCallVisibility,
    setup: Option<SetupSnapshot>,
    clock: i64,
    node: Option<&'static str>,
}

impl Script {
    fn run(&mut self, id: &str, status: Status) -> &mut Self {
        self.runs.push(Run {
            id: id.into(),
            ordinal: self.runs.len() as i64,
            status,
            completed_at: status.is_terminal().then_some(Timestamp(self.clock * 1000)),
            ..Run::default()
        });
        self
    }

    fn item(&mut self, id: &str, kind: &str, status: &str, more: Value) -> &mut Self {
        self.clock += 1;
        let at = Timestamp(self.clock * 1000).to_iso();
        let run = self.runs.last().map(|run| run.id.clone());
        let mut item = json!({
            "id": id, "type": kind, "status": status, "runId": run, "nodeId": self.node,
            "startedAt": at, "updatedAt": at, "providerTurnId": run,
        });
        let fields = more.as_object().cloned().unwrap_or_default();
        item.as_object_mut().unwrap().extend(fields);
        self.items.push(Arc::new(Item::from_wire(item).unwrap()));
        self
    }

    fn ask(&mut self, id: &str) -> &mut Self {
        self.item(
            id,
            "user_message",
            "completed",
            json!({
                "messageId": id, "text": "Please", "inputIntent": "turn_start",
            }),
        )
    }

    fn steer(&mut self, id: &str, status: &str) -> &mut Self {
        self.item(
            id,
            "user_message",
            status,
            json!({
                "messageId": id, "text": "Rather this", "inputIntent": "steer",
            }),
        )
    }

    fn say(&mut self, id: &str, text: &str) -> &mut Self {
        self.item(id, "assistant_message", "completed", json!({ "messageId": id, "text": text }))
    }

    fn command(&mut self, id: &str, status: &str) -> &mut Self {
        self.item(id, "command_execution", status, json!({ "input": "ls" }))
    }

    fn rows(&self) -> Vec<Row> {
        let is_working = |run: &Run| matches!(run.status, Status::Running | Status::Preparing);
        let working = self.runs.iter().any(is_working);
        derive(&Input {
            items: self.items.iter().map(|item| (item, Visibility::Local)).collect(),
            runs: &self.runs,
            attempts: &self.attempts,
            nodes: &self.nodes,
            sending: &[],
            live_agents: HashSet::new(),
            pending: self.pending.clone(),
            working,
            since: working.then_some(Timestamp(0)),
            tools: self.tools,
            setup: self.setup.as_ref(),
            toggled: &self.toggled,
        })
    }

    /// The rows in short: `fold`, `group(2)`, `live:cmd`, `say:answer+footer`.
    fn shown(&self) -> Vec<String> {
        self.rows().iter().map(short).collect()
    }
}

fn short(row: &Row) -> String {
    match &row.kind {
        RowKind::User { item, .. } => format!("user:{item}"),
        RowKind::Sending { id } => format!("sending:{id}"),
        RowKind::Assistant { item, footer } => {
            format!("say:{item}{}", if *footer { "+footer" } else { "" })
        }
        RowKind::Footer { item } => format!("footer:{item}"),
        RowKind::Work { item } => format!("work:{item}"),
        RowKind::Group { items, active } => {
            format!("{}({})", if *active { "live" } else { "group" }, items.join(" "))
        }
        RowKind::Thinking { waiting_on: 0 } => "thinking".into(),
        RowKind::Thinking { waiting_on } => format!("waiting({waiting_on})"),
        RowKind::TurnFold { label, elapsed, .. } => {
            format!("fold:{label:?}:{}", elapsed.unwrap_or(-1) / 1000)
        }
        RowKind::AttemptFold { .. } => "attempt".into(),
        RowKind::Working { waiting: true, .. } => "waiting".into(),
        RowKind::Working { preparing: true, .. } => "preparing".into(),
        RowKind::Working { carries_setup: true, .. } => "working+setup".into(),
        RowKind::Working { .. } => "working".into(),
        RowKind::Setup { embedded: true } => "setup-note".into(),
        RowKind::Setup { .. } => "setup".into(),
        RowKind::Compaction { item, active, .. } => {
            format!("compaction:{item}{}", if *active { "..." } else { "" })
        }
        RowKind::Subagents { items, more } => match more {
            Some(more) => format!("agents({})+{}", items.len(), more.count),
            None => format!("agents({})", items.len()),
        },
        RowKind::Card { item } => format!("card:{item}"),
    }
}

#[test]
fn an_open_question_waits_even_after_the_server_gave_up_on_its_run() {
    let mut it = Script::default();
    it.run("a", Status::Running).ask("q").command("ls", "completed").item(
        "ask",
        "user_input_request",
        "waiting",
        json!({ "requestId": "r", "questions": [] }),
    );
    it.pending.insert("r");
    assert!(it.shown().contains(&"waiting".to_owned()));

    it.clock += 3600;
    it.item("gone", "system_notice", "completed", json!({ "message": "Cancelled" }));
    it.runs[0].status = Status::Cancelled;
    it.runs[0].started_at = Some(Timestamp(1000));
    it.runs[0].completed_at = Some(Timestamp(it.clock * 1000));
    assert_eq!(it.shown(), ["user:q", "fold:Waiting:0"]);

    it.pending.clear();
    assert_eq!(it.shown(), ["user:q", "fold:Worked:2", "work:gone"]);
}

#[test]
fn a_finished_turn_folds_to_its_answer() {
    let mut it = Script::default();
    it.run("a", Status::Completed)
        .ask("q")
        .command("ls", "completed")
        .say("note", "Now I am checking.")
        .command("cat", "completed")
        .say("answer", "Done.");
    assert_eq!(it.shown(), ["user:q", "fold:Worked:4", "say:answer+footer"]);

    it.toggled.insert("turn-fold:a".into());
    let open =
        ["user:q", "fold:Worked:4", "group(ls)", "say:note", "group(cat)", "say:answer+footer"];
    assert_eq!(it.shown(), open);
}

#[test]
fn a_turn_of_only_an_answer_has_nothing_to_fold() {
    let mut it = Script::default();
    it.run("a", Status::Completed).ask("q").say("answer", "Yes.");
    assert_eq!(it.shown(), ["user:q", "say:answer+footer"]);
}

#[test]
fn live_work_is_one_row() {
    let mut it = Script::default();
    it.run("a", Status::Running)
        .ask("q")
        .command("one", "completed")
        .item("why", "reasoning", "completed", json!({ "text": "Because." }))
        .command("two", "running");
    assert_eq!(it.shown(), ["user:q", "working", "live(one why two)"]);

    let key = it.rows()[2].key.clone();
    it.command("three", "running");
    assert_eq!(it.rows()[2].key, key, "the row stays the same one as calls come and go");
}

#[test]
fn a_failed_call_leaves_the_agent_thinking() {
    let mut it = Script::default();
    it.run("a", Status::Running).ask("q").item(
        "bad",
        "command_execution",
        "completed",
        json!({ "input": "ls", "exitCode": 2 }),
    );
    assert_eq!(it.shown(), ["user:q", "working", "group(bad)", "thinking"]);
}

#[test]
fn streaming_text_ends_the_live_work() {
    let mut it = Script::default();
    it.run("a", Status::Running)
        .ask("q")
        .command("one", "completed")
        .command("two", "completed")
        .item("reply", "assistant_message", "running", json!({ "text": "So", "streaming": true }));
    assert_eq!(it.shown(), ["user:q", "working", "group(one two)", "say:reply"]);
}

#[test]
fn a_waiting_approval_has_its_own_row_and_nothing_else_moves() {
    let mut it = Script::default();
    it.pending.insert("ask");
    it.run("a", Status::Running).ask("q").command("one", "completed").item(
        "may-i",
        "approval_request",
        "waiting",
        json!({ "requestId": "ask" }),
    );
    assert_eq!(it.shown(), ["user:q", "waiting", "group(one)", "work:may-i"]);
}

#[test]
fn a_stopped_turn_stays_open_until_the_next_one() {
    let mut it = Script::default();
    it.run("a", Status::Interrupted)
        .ask("q")
        .command("one", "completed")
        .say("part", "I was about to")
        .item("asked", "run_interrupt_request", "completed", json!({}))
        .item("stopped", "run_interrupt_result", "completed", json!({}));
    let open = ["user:q", "group(one)", "say:part", "card:stopped", "footer:part"];
    assert_eq!(it.shown(), open);

    it.run("b", Status::Completed).ask("again").say("ok", "Done.");
    let shown = it.shown();
    assert_eq!(shown[..3], ["user:q", "fold:Stopped:4", "say:part"]);
}

#[test]
fn a_steer_starts_a_second_fold_and_keeps_the_answer_before_it() {
    let long = "The index is stale because the watcher misses renames. ".repeat(4);
    let mut it = Script::default();
    it.run("a", Status::Completed)
        .ask("q")
        .command("one", "completed")
        .say("first", &long)
        .steer("s", "completed")
        .command("two", "completed")
        .say("answer", &long);
    let shown =
        ["user:q", "fold:Worked:5", "say:first", "user:s", "fold:Continued:2", "say:answer+footer"];
    assert_eq!(it.shown(), shown);
}

#[test]
fn a_steer_the_agent_has_not_read_waits_at_the_end() {
    let mut it = Script::default();
    it.run("a", Status::Running).ask("q").steer("s", "pending").command("one", "running");
    assert_eq!(it.shown(), ["user:q", "working", "live(one)", "user:s"]);
}

#[test]
fn a_real_answer_stays_beside_a_short_sign_off() {
    let answer = "The search was slow since it walked every folder on each keystroke. ".repeat(4);
    let mut it = Script::default();
    it.run("a", Status::Completed)
        .ask("q")
        .command("one", "completed")
        .say("answer", &answer)
        .item(
            "watch",
            "dynamic_tool",
            "completed",
            json!({ "toolName": "mcp__x__watch_pull_request" }),
        )
        .say("bye", "All set.");
    assert_eq!(it.shown(), ["user:q", "fold:Worked:4", "say:answer", "say:bye+footer"]);

    let mut it = Script::default();
    it.run("a", Status::Completed)
        .ask("q")
        .say(
            "note",
            &format!("Let me check the tests first. {}", "It may be the walker. ".repeat(8)),
        )
        .say("bye", "All set.");
    assert_eq!(it.shown(), ["user:q", "fold:Worked:2", "say:bye+footer"]);
}

#[test]
fn a_superseded_attempt_folds_on_its_own() {
    let attempts = ["superseded", "running"]
        .iter()
        .enumerate()
        .map(|(at, status)| Attempt {
            id: format!("try-{at}").into(),
            run_id: "a".into(),
            root_node_id: format!("node-{at}").into(),
            status: (*status).into(),
            ..Attempt::default()
        })
        .collect();
    let mut it = Script { attempts, ..Script::default() };
    it.run("a", Status::Running).ask("q");
    it.node = Some("node-0");
    it.command("one", "completed").command("two", "cancelled");
    it.node = Some("node-1");
    it.steer("s", "completed").command("three", "running");
    assert_eq!(it.shown(), ["user:q", "working", "attempt", "user:s", "live(three)"]);
}

#[test]
fn many_agents_wait_behind_a_button_but_never_a_failed_one() {
    let mut it = Script::default();
    it.run("a", Status::Running).ask("q");
    for at in 0..6 {
        let status = if at == 5 { "failed" } else { "completed" };
        let id = format!("agent-{at}");
        it.item(&id, "subagent", status, json!({ "subagentId": id }));
    }
    assert_eq!(it.shown(), ["user:q", "working", "agents(4)+2", "thinking"]);
}

#[test]
fn waiting_for_agents_says_so() {
    let mut it = Script::default();
    it.run("a", Status::Running)
        .ask("q")
        .item("one", "subagent", "running", json!({ "subagentId": "one" }))
        .item("two", "subagent", "running", json!({ "subagentId": "two" }));
    assert_eq!(it.shown(), ["user:q", "working", "agents(2)", "waiting(2)"]);
}

#[test]
fn news_from_an_agent_continues_the_turn_that_started_it() {
    let mut it = Script::default();
    it.run("a", Status::Completed)
        .ask("q")
        .item(
            "one",
            "subagent",
            "completed",
            json!({ "subagentId": "x", "childThreadId": "child" }),
        )
        .say("wait", "I will report back.");
    it.run("b", Status::Completed)
        .item(
            "news",
            "notification",
            "completed",
            json!({
                "source": { "kind": "subagent", "childThreadId": "child" }, "outcome": "completed",
            }),
        )
        .command("ls", "completed")
        .say("answer", "It is done.");
    assert_eq!(it.shown(), ["user:q", "fold:Worked:4", "say:answer+footer"]);
}

#[test]
fn compactions_in_a_row_share_a_divider() {
    let mut it = Script::default();
    it.run("a", Status::Completed)
        .ask("q")
        .item("one", "compaction", "completed", json!({}))
        .item("two", "compaction", "completed", json!({}))
        .say("answer", "Done.");
    assert_eq!(it.shown(), ["user:q", "compaction:two", "say:answer+footer"]);

    let mut it = Script::default();
    it.run("a", Status::Completed)
        .item("cmd", "user_message", "completed", json!({ "text": "/compact", "messageId": "cmd" }))
        .item("one", "compaction", "completed", json!({}));
    assert_eq!(it.shown(), ["compaction:one"]);
}

#[test]
fn settings_hide_calls() {
    let mut it = Script::default();
    it.run("a", Status::Running)
        .ask("q")
        .command("one", "completed")
        .say("note", "Half way.")
        .item("bad", "command_execution", "failed", json!({ "input": "ls" }));
    it.tools = ToolCallVisibility::HideSuccessful;
    assert_eq!(it.shown(), ["user:q", "working", "say:note", "group(bad)", "thinking"]);
    it.tools = ToolCallVisibility::HideAll;
    assert_eq!(it.shown(), ["user:q", "working", "say:note", "thinking"]);
    it.tools = ToolCallVisibility::Zen;
    assert_eq!(it.shown(), ["user:q", "working", "thinking"]);
}

#[test]
fn work_after_the_answer_moves_its_footer_down() {
    let mut it = Script::default();
    it.run("a", Status::Completed).ask("q").say("answer", "Done.").item(
        "late",
        "command_execution",
        "failed",
        json!({ "input": "ls" }),
    );
    assert_eq!(it.shown(), ["user:q", "say:answer", "group(late)", "footer:answer"]);
}

#[test]
fn a_worktree_setup_follows_the_message_and_makes_way_for_the_agent() {
    let setup = |phase: &str, agent: &str, script: &str, ended: Option<i64>| {
        let snapshot = json!({
            "phase": phase, "startedAt": Timestamp(500).to_iso(),
            "endedAt": ended.map(|at| Timestamp(at).to_iso()),
            "stages": [{ "id": "setup-script", "status": script }, { "id": "agent", "status": agent }],
        });
        Some(serde_json::from_value::<SetupSnapshot>(snapshot).unwrap())
    };
    let mut it = Script::default();
    it.run("a", Status::Preparing).ask("q");
    it.setup = setup("running", "pending", "running", None);
    assert_eq!(it.shown(), ["user:q", "preparing", "setup"]);

    it.runs[0].status = Status::Running;
    it.runs[0].started_at = Some(Timestamp(1500));
    it.setup = setup("running", "done", "running", None);
    assert_eq!(it.shown(), ["user:q", "working+setup", "thinking"]);

    it.setup = setup("done", "done", "done", Some(3000));
    assert_eq!(it.shown(), ["user:q", "working", "thinking"]);
    it.setup = setup("done", "done", "failed", Some(3000));
    assert_eq!(it.shown(), ["user:q", "setup-note", "working", "thinking"]);

    // Trouble that is over goes with the next message.
    it.runs[0].status = Status::Completed;
    it.say("answer", "Done.").command("wait", "completed").run("b", Status::Running).ask("again");
    assert!(!it.shown().contains(&"setup-note".to_owned()));
}
