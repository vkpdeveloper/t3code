//! A new worktree on its way: each step with its time, what the setup script says, and a way to
//! call it off. The server sends it apart from the thread and forgets it soon after it ends.

use rune::{El, TextStyle, Tx, col, row, text};
use rune_kit::Placement;
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::intent::{Connected, OpenPanel, Panel};
use t3_core::{App, StreamEvent, Subscription, ThreadRef};
use t3_prefs::{t, t_in, tr};
use t3_store::{Id, Timestamp};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, Popover, Toast, disclosure_chevron, font, icon, motion,
    toast,
};

use crate::line::{self, Line};
use crate::{clock, state};

const CODE: TextStyle = TextStyle::new(11.0, 400.0).lh(17.0).mono();
/// What the server keeps of a step's output.
const TAIL: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SetupPhase {
    #[default]
    Running,
    Done,
    Failed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum StageStatus {
    #[default]
    Pending,
    Running,
    Done,
    Skipped,
    Warning,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stage {
    id: Id,
    status: StageStatus,
    started_at: Option<Timestamp>,
    ended_at: Option<Timestamp>,
    percent: Option<u32>,
    detail: Option<String>,
    tail: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Script {
    name: String,
    command: String,
    terminal_id: Id,
}

/// Where a setup stands. Mirrors `packages/contracts/src/worktreeSetup.ts`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SetupSnapshot {
    pub phase: SetupPhase,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
    branch: Option<String>,
    base_ref: Option<String>,
    worktree_path: Option<String>,
    setup_script: Option<Script>,
    stages: Vec<Stage>,
    error: Option<String>,
    sequence: u64,
    /// Sequences only order the snapshots of one attempt.
    attempt_id: Option<Id>,
}

impl SetupSnapshot {
    fn stage(&self, id: &str) -> Option<&Stage> {
        self.stages.iter().find(|stage| &*stage.id == id)
    }

    /// The agent works while the setup script still runs.
    pub fn agent_started(&self) -> bool {
        self.stage("agent").is_some_and(|stage| stage.status == StageStatus::Done)
    }

    pub fn has_failed_stage(&self) -> bool {
        self.stages.iter().any(|stage| stage.status == StageStatus::Failed)
    }
}

/// The open thread's setup changed.
pub struct SetupChanged(pub ThreadRef);

/// The setup of the thread a window shows.
#[derive(Default)]
pub(crate) struct Setup {
    thread: Option<ThreadRef>,
    stream: Option<Subscription>,
    held: Option<SetupSnapshot>,
    /// The server has let go of `held`, so whatever comes next is news.
    released: bool,
    /// Tells a stream's own events from those of the one before it.
    generation: u64,
}

pub(crate) fn register(app: &mut App) {
    app.insert_per_window::<Setup>();
    app.on_per_window::<Connected>(|app, _, Connected(environment)| {
        let thread = app.get::<Setup>().thread.clone();
        if let Some(thread) = thread.filter(|thread| thread.environment == *environment) {
            subscribe(app, &thread);
        }
    });
}

/// Follows the setup of the thread this window shows, and lets go of the one before it.
pub fn follow_setup(app: &mut App, thread: Option<&ThreadRef>) {
    let setup = app.get_mut::<Setup>();
    *setup = Setup { generation: setup.generation, ..Setup::default() };
    setup.thread = thread.cloned();
    if let Some(thread) = thread {
        subscribe(app, thread);
    }
}

/// The last known setup of the thread this window shows.
pub fn setup<'a>(app: &'a App, thread: &ThreadRef) -> Option<&'a SetupSnapshot> {
    let setup = app.get::<Setup>();
    setup.held.as_ref().filter(|_| setup.thread.as_ref() == Some(thread))
}

fn subscribe(app: &mut App, thread: &ThreadRef) {
    let setup = app.get_mut::<Setup>();
    setup.generation += 1;
    let (generation, place) = (setup.generation, thread.clone());
    let payload = json!({ "threadId": thread.thread, "includeProjectCheck": true });
    let method = "subscribeWorktreeSetup";
    let stream = app.subscribe(&thread.environment, method, payload, move |app, tx, event| {
        // An older server without the method ends the stream, and then there is nothing to show.
        let StreamEvent::Values(values) = event else { return };
        if app.get::<Setup>().generation != generation {
            return;
        }
        for value in values {
            app.get_mut::<Setup>().take(value);
        }
        app.emit(tx, SetupChanged(place.clone()));
    });
    app.get_mut::<Setup>().stream = stream;
}

impl Setup {
    fn take(&mut self, value: Value) {
        if value.is_null() {
            // The server only drops a setup once it has ended, so a running one is out of date.
            self.held.take_if(|held| held.phase == SetupPhase::Running);
            self.released = true;
            return;
        }
        let Ok(next) = serde_json::from_value::<SetupSnapshot>(value) else { return };
        let is_old = self.held.as_ref().is_some_and(|held| {
            !self.released && held.attempt_id == next.attempt_id && held.sequence > next.sequence
        });
        if !is_old {
            self.held = Some(next);
            self.released = false;
        }
    }
}

fn stage_label(app: &App, snapshot: &SetupSnapshot, stage: &Stage) -> String {
    let words = match &*stage.id {
        "check-project" => "Check project and base branch",
        "fetch" => "Fetch base branch",
        "checkout" => "Check out files",
        "submodules" => "Init submodules",
        "setup-script" => match &snapshot.setup_script {
            Some(script) => return script.name.clone(),
            None => "Run setup script",
        },
        "agent" => "Start agent",
        other => return other.to_owned(),
    };
    t(app, words, &[])
}

fn title(app: &App, snapshot: &SetupSnapshot) -> String {
    let words = match snapshot.phase {
        SetupPhase::Running => "Setting up worktree…",
        SetupPhase::Done if snapshot.has_failed_stage() => "Worktree ready, setup script failed",
        SetupPhase::Done => "Worktree ready",
        SetupPhase::Failed => "Worktree setup failed",
        SetupPhase::Cancelled => "Worktree setup cancelled",
    };
    t(app, words, &[])
}

fn elapsed(
    app: &App,
    started: Option<Timestamp>,
    ended: Option<Timestamp>,
    live: bool,
) -> Option<El> {
    let spent = match ended {
        Some(ended) => tr(app).duration((ended.0 - started?.0).max(0)),
        None => clock::elapsed(app, started, None, live, false)?,
    };
    Some(line::note(app, spent))
}

/// Quiet while all is well, so only trouble has a colour.
fn stage_line(app: &App, key: String, status: StageStatus, label: String, end: Vec<El>) -> El {
    let c = &app.colors;
    let (glyph, ink) = match status {
        StageStatus::Pending => (Icon::Circle, c.text_faint),
        StageStatus::Running => (Icon::LoaderCircle, c.text),
        StageStatus::Done => (Icon::Check, c.text_muted),
        StageStatus::Skipped => (Icon::Minus, c.text_muted),
        StageStatus::Warning => (Icon::CircleAlert, c.attention),
        StageStatus::Failed => (Icon::X, c.error),
    };
    let mark = match status {
        StageStatus::Warning | StageStatus::Failed => ink,
        StageStatus::Running => c.text_muted,
        _ => c.text_faint,
    };
    // A step that moves on swaps its mark in place.
    let mark = icon(glyph, 16.0).key(format!("{key}-{status:?}")).color(mark);
    let words = text(label.clone()).font(line::TEXT).color(ink).truncate().shrink();
    let line = Line::new(key, mark.transition(motion::pop()), words, label);
    end.into_iter().fold(line, Line::end).build(app)
}

fn stage_row(app: &App, thread: &ThreadRef, snapshot: &SetupSnapshot, stage: &Stage) -> El {
    let is_running = stage.status == StageStatus::Running;
    let note = match (stage.status, stage.percent) {
        (StageStatus::Pending, _) => None,
        (StageStatus::Skipped, _) => Some(
            stage
                .detail
                .clone()
                .unwrap_or_else(|| t_in(app, "worktree setup stage status", "skipped", &[])),
        ),
        (StageStatus::Running, Some(percent)) if &*stage.id == "checkout" => {
            Some(format!("{percent}%"))
        }
        _ => stage.detail.clone(),
    };
    let note = note.map(|note| line::note(app, note).truncate().max_w(280.0));
    let timed = !matches!(stage.status, StageStatus::Pending | StageStatus::Skipped);
    // A step cut short by the end of the setup stops with it.
    let ended = stage.ended_at.or(snapshot.ended_at);
    let live = is_running && snapshot.phase == SetupPhase::Running;
    let spent = timed.then(|| elapsed(app, stage.started_at, ended, live)).flatten();
    let key = format!("setup-{}-{}", thread.thread, stage.id);
    let label = stage_label(app, snapshot, stage);
    stage_line(app, key, stage.status, label, note.into_iter().chain(spent).collect())
}

/// The last lines of a script, in a box that keeps its height while they roll by.
fn output(app: &App, lines: &[String], failed: bool) -> El {
    let c = &app.colors;
    let (ink, fill) =
        if failed { (c.error, c.error.alpha(0.08)) } else { (c.text_muted, c.code_background) };
    let missing = TAIL.saturating_sub(lines.len());
    let blank = (0..missing).map(|_| "\u{a0}");
    let kept = lines[lines.len().saturating_sub(TAIL)..].iter().map(|line| match line.as_str() {
        "" => "\u{a0}",
        line => line,
    });
    let kept = blank.chain(kept);
    let kept = kept.map(|line| text(line.to_owned()).font(CODE).color(ink).truncate().w_full());
    let whole = col()
        .w_full()
        .px(10.0)
        .py(6.0)
        .radius(8.0)
        .fill(fill)
        .border(1.0, c.hairline)
        .selection_group(true)
        .children(kept);
    col().w_full().pl(line::INDENT).pb(4.0).child(whole)
}

fn details(app: &App, snapshot: &SetupSnapshot) -> El {
    let c = &app.colors;
    let script = snapshot.setup_script.as_ref().map(|script| &script.command);
    let facts = [
        (t(app, "Branch", &[]), snapshot.branch.as_ref(), true),
        (t_in(app, "git base branch", "Base", &[]), snapshot.base_ref.as_ref(), true),
        (t(app, "Path", &[]), snapshot.worktree_path.as_ref(), true),
        (t_in(app, "setup script", "Setup", &[]), script, false),
    ];
    let facts = facts.into_iter().filter_map(|(label, value, middle)| {
        let value = text(value?.clone()).font(CODE).color(c.text_muted).truncate().shrink();
        let value = if middle { value.elide_middle() } else { value };
        let label = text(label).font(font::SMALL).color(c.text).w(56.0);
        Some(row().w_full().gap(12.0).items_center().child(label).child(value))
    });
    col().w_full().pl(line::INDENT).pt(4.0).pb(6.0).gap(2.0).children(facts)
}

/// The setup in the timeline. `embedded` once the agent is at work: what is left is a note, told
/// in one line when it has ended.
pub fn setup_card(app: &App, thread: &ThreadRef, snapshot: &SetupSnapshot, embedded: bool) -> El {
    let c = &app.colors;
    let is_running = snapshot.phase == SetupPhase::Running;
    let key = format!("setup-{}", thread.thread);
    let script = snapshot.stage("setup-script");
    let script_failed = script.is_some_and(|stage| stage.status == StageStatus::Failed);
    let ended_in_trouble = matches!(snapshot.phase, SetupPhase::Failed | SetupPhase::Cancelled);
    let folded = embedded && !is_running;
    let spent = || elapsed(app, Some(snapshot.started_at), snapshot.ended_at, is_running);

    let head = (!embedded && ended_in_trouble).then(|| {
        let failed = snapshot.phase == SetupPhase::Failed;
        let ink = if failed { c.error } else { c.text_muted };
        let words = row()
            .w_full()
            .min_h(line::LINE)
            .pb(6.0)
            .items_center()
            .justify_between()
            .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
            .child(text(title(app, snapshot)).font(line::TEXT).color(ink))
            .children(spent());
        col().key("head").w_full().pb(8.0).child(words)
    });
    let steps = if folded {
        let trouble = ended_in_trouble || script_failed;
        let status = if trouble { StageStatus::Failed } else { StageStatus::Done };
        let end = spent().into_iter().collect();
        vec![stage_line(app, format!("{key}-summary"), status, title(app, snapshot), end)]
    } else {
        let row = |stage: &Stage| {
            let shows_output = &*stage.id == "setup-script"
                && (stage.status == StageStatus::Failed
                    || stage.status == StageStatus::Running && !stage.tail.is_empty());
            let output =
                shows_output.then(|| output(app, &stage.tail, stage.status == StageStatus::Failed));
            col()
                .key(format!("step-{}", stage.id))
                .w_full()
                .child(stage_row(app, thread, snapshot, stage))
                .children(output)
        };
        snapshot.stages.iter().map(row).collect()
    };
    let error = snapshot.error.as_ref().filter(|_| snapshot.phase == SetupPhase::Failed);
    let error = error.map(|error| {
        col().key("error").w_full().pl(line::INDENT).py(4.0).child(line::prose(error, c.text_muted))
    });

    let details_key = format!("{key}-details");
    let open = state::is_open(app, &details_key, false);
    let quiet = |label: &str| {
        Button::new(t(app, label, &[])).kind(ButtonKind::GhostMuted).size(ButtonSize::Xs)
    };
    let toggle = details_key.clone();
    let mut buttons = vec![
        quiet("Details")
            .key(format!("{key}-toggle"))
            .trail_el(disclosure_chevron(app, open, 12.0))
            .expanded(open)
            .on_press(move |app, tx| state::set_open(app, tx, &toggle, !open)),
    ];
    let began = script.is_some_and(|stage| stage.status != StageStatus::Pending);
    if let Some(script) = snapshot.setup_script.as_ref().filter(|_| began) {
        let (thread, terminal) = (thread.clone(), script.terminal_id.clone());
        buttons.push(
            quiet("Open terminal").key(format!("{key}-terminal")).lead(Icon::Terminal).on_press(
                move |app, tx| {
                    let panel = Panel::Terminal { terminal: Some(terminal.clone()) };
                    app.emit(tx, OpenPanel { thread: thread.clone(), panel });
                },
            ),
        );
    }
    let checking =
        snapshot.stage("check-project").is_some_and(|stage| stage.status == StageStatus::Running);
    if is_running && !embedded && !checking {
        let cancel_key = format!("{key}-cancel");
        let thread = thread.clone();
        buttons.push(
            quiet("Cancel")
                .key(cancel_key.clone())
                .lead(Icon::X)
                .busy(state::is_busy(app, &cancel_key))
                .on_press(move |app, tx| cancel(app, tx, &thread, &cancel_key)),
        );
    }
    let more = state::was_opened(app, &details_key, false).then(|| {
        let failed = script.filter(|_| folded && script_failed);
        let why = failed.and_then(|stage| stage.detail.clone()).map(|why| {
            col().w_full().pl(line::INDENT).pb(4.0).child(line::prose(why, c.text_muted))
        });
        let said = failed.filter(|stage| !stage.tail.is_empty());
        let said = said.map(|stage| output(app, &stage.tail, true));
        col().w_full().child(details(app, snapshot)).children(why).children(said)
    });
    // The buttons' own padding sits in the margin, so their words line up with the steps.
    let buttons = row()
        .key("buttons")
        .pl(line::INDENT - 7.0)
        .gap(2.0)
        .flex_wrap()
        .children(buttons.into_iter().map(|button| button.build(app)));
    col()
        .key(key)
        .w_full()
        .role("group")
        .label(t(app, "Worktree setup", &[]))
        .children(head)
        .children(steps)
        .children(error)
        .child(buttons)
        .child(motion::expand(details_key, open, more.unwrap_or_else(rune::el)))
}

/// The mark on the working line of a setup that goes on behind the agent.
pub fn setup_chip(app: &App, thread: &ThreadRef, snapshot: &SetupSnapshot) -> El {
    let script = snapshot.setup_script.as_ref().map(|script| script.name.clone());
    let name = script.unwrap_or_else(|| t(app, "Setup script", &[]));
    let words = "Background setup is still running: {scriptName}. Show setup progress.";
    let label = t(app, words, &[("scriptName", name.into())]);
    let trigger = Button::new(t(app, "Background setup", &[]))
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Micro)
        .lead(Icon::LoaderCircle)
        .build(app)
        .label(label);
    Popover::new(format!("setup-chip-{}", thread.thread))
        .label(t(app, "Worktree setup", &[]))
        .placement(Placement::BottomEnd)
        .padding(12.0)
        .width(384.0)
        .build(app, trigger, || setup_card(app, thread, snapshot, true))
}

fn cancel(app: &mut App, tx: &mut Tx, thread: &ThreadRef, key: &str) {
    if !state::begin(app, tx, key) {
        return;
    }
    let key = key.to_owned();
    let payload = json!({ "threadId": thread.thread });
    app.call(&thread.environment, "worktreeSetup.cancel", payload, move |app, tx, result| {
        state::end(app, tx, &key);
        if let Err(error) = result {
            let title = t(app, "Could not cancel", &[]);
            toast(app, tx, Toast::error(title).description(error.to_string()));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(sequence: u64, attempt: &str, phase: &str) -> Value {
        json!({ "sequence": sequence, "attemptId": attempt, "phase": phase,
            "startedAt": "2026-01-01T00:00:00.000Z", "stages": [] })
    }

    #[test]
    fn a_setup_outlives_the_server_forgetting_it() {
        let mut setup = Setup::default();
        let phase = |setup: &Setup| setup.held.as_ref().map(|held| (held.sequence, held.phase));
        setup.take(snapshot(4, "a", "running"));
        setup.take(snapshot(3, "a", "running"));
        assert_eq!(phase(&setup), Some((4, SetupPhase::Running)));
        setup.take(snapshot(5, "a", "failed"));
        setup.take(Value::Null);
        assert_eq!(phase(&setup), Some((5, SetupPhase::Failed)));
        // The next attempt counts from the start again.
        setup.take(snapshot(0, "b", "running"));
        assert_eq!(phase(&setup), Some((0, SetupPhase::Running)));
        setup.take(Value::Null);
        assert_eq!(phase(&setup), None);
    }
}
