//! Every agent a thread started, and the agents those started.

use std::sync::Arc;

use rune::{Cx, El, ScrollSpec, Tx, col, el, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, Route, ThreadRef};
use t3_prefs::{t, t_in, tr};
use t3_store::{ChildRequest, Status, Store, Subagent, TaskKind, Thread, Timestamp};
use t3_ui::{Button, ButtonSize, Icon, Toast, agent_icon, font};

use crate::state::Surface;
use crate::{show, titles};

/// Deeper than this is a loop in the data, not a team of agents.
const DEEPEST: usize = 8;

/// The subagents under a thread that have a conversation of their own, each after its parent.
pub fn descendants(app: &App, owner: &ThreadRef) -> Vec<(ThreadRef, usize)> {
    fn walk(store: &Store, parent: &ThreadRef, depth: usize, found: &mut Vec<(ThreadRef, usize)>) {
        for child in store.children(parent).into_iter().filter(|child| child.is_subagent()) {
            let child =
                ThreadRef { environment: parent.environment.clone(), thread: child.id.clone() };
            found.push((child.clone(), depth));
            if depth < DEEPEST {
                walk(store, &child, depth + 1, found);
            }
        }
    }
    let mut found = Vec::new();
    walk(app.get::<Store>(), owner, 0, &mut found);
    found
}

/// Ones the provider runs by itself, known only from the parent's own conversation.
fn native<'a>(app: &'a App, owner: &'a ThreadRef) -> impl Iterator<Item = &'a Subagent> {
    let store = app.get::<Store>();
    let detail = store.detail(owner).into_iter();
    detail.flat_map(|detail| &detail.subagents).filter(move |agent| {
        let child = agent.child_thread_id.clone();
        let thread =
            child.map(|thread| ThreadRef { environment: owner.environment.clone(), thread });
        thread.is_none_or(|thread| store.thread(&thread).is_none())
    })
}

pub fn is_empty(app: &App, owner: &ThreadRef) -> bool {
    let store = app.get::<Store>();
    !is_expected(app, owner)
        && !store.children(owner).iter().any(|child| child.is_subagent())
        && native(app, owner).next().is_none()
}

/// The thread's row counts subagents before their own data arrives.
fn is_expected(app: &App, owner: &ThreadRef) -> bool {
    app.get::<Store>().thread(owner).is_some_and(|thread| {
        thread.running_subagent_count.is_some_and(|count| count > 0)
            || thread.pending_background_tasks.iter().any(|task| task.kind == TaskKind::Subagent)
    })
}

struct Agent {
    key: String,
    depth: usize,
    title: String,
    driver: String,
    status: Status,
    request: Option<ChildRequest>,
    started: Option<Timestamp>,
    ended: Option<Timestamp>,
    updated: Timestamp,
    meta: Vec<String>,
    child: Option<ThreadRef>,
    /// What stops it, when it is the provider's own.
    native: Option<Subagent>,
}

pub fn status_of(thread: &Thread) -> Status {
    thread.activity().unwrap_or(Status::Idle)
}

fn agents(app: &App, owner: &ThreadRef) -> Vec<Agent> {
    let store = app.get::<Store>();
    let branch = store.thread(owner).and_then(|thread| thread.branch.clone());
    let own = descendants(app, owner).into_iter().filter_map(|(child, depth)| {
        let thread: &Arc<Thread> = store.thread(&child)?;
        let said = thread.latest_visible_message.as_ref().map(|message| one_line(&message.text));
        let elsewhere = thread.branch.clone().filter(|own| Some(own) != branch.as_ref());
        let meta = [Some(thread.model_selection.model.to_string()), elsewhere, said];
        Some(Agent {
            key: child.thread.to_string(),
            depth,
            title: titles::thread_title(thread),
            driver: titles::driver(app, &child.environment, &thread.provider_instance_id).into(),
            status: status_of(thread),
            request: store
                .shell(&child.environment)
                .and_then(|shell| shell.child_request(&child.thread)),
            started: thread.working_since().or(thread.latest_run_started_at),
            ended: thread.latest_run_completed_at,
            updated: thread.updated_at,
            meta: meta.into_iter().flatten().filter(|part| !part.is_empty()).collect(),
            child: Some(child),
            native: None,
        })
    });
    let native = native(app, owner).map(|agent| {
        let title = agent.title.clone().filter(|title| !title.trim().is_empty());
        let title = title.or_else(|| Some(one_line(&agent.prompt)).filter(|line| !line.is_empty()));
        let said = agent.result.as_ref().or(agent.progress.as_ref()).map(|said| one_line(said));
        let model = agent.model.as_ref().map(|model| model.to_string());
        Agent {
            key: agent.id.to_string(),
            depth: 0,
            title: title
                .map_or_else(|| t(app, "Subagent", &[]), |title| titles::subagent_title(&title)),
            driver: agent.driver.to_string(),
            status: if agent.parked == Some(true) { Status::Waiting } else { agent.status },
            request: None,
            started: agent.started_at,
            ended: agent.completed_at,
            updated: agent.updated_at,
            meta: [model, said].into_iter().flatten().filter(|part| !part.is_empty()).collect(),
            child: None,
            native: Some(agent.clone()),
        }
    });
    own.chain(native).collect()
}

/// The start of a message, on one line.
fn one_line(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    line.chars().take(160).collect()
}

pub fn status_label(app: &App, status: Status) -> String {
    let label = match status {
        Status::Preparing | Status::Starting => "Starting",
        Status::Running => "Running",
        Status::Queued | Status::Pending => "Queued",
        Status::Waiting => "Waiting",
        Status::Completed => "Done",
        Status::Failed => "Failed",
        Status::Interrupted | Status::Cancelled => "Stopped",
        Status::RolledBack => "Reverted",
        Status::Idle => "Idle",
        Status::Unknown => "Unknown",
    };
    t_in(app, "agent status", label, &[])
}

/// How long it has run or ran. Asks for the next frame when the number would change.
pub fn elapsed(
    app: &App,
    cx: &mut Cx<App>,
    status: Status,
    started: Option<Timestamp>,
    ended: Option<Timestamp>,
) -> Option<String> {
    let started = started?.0;
    if status.is_active() {
        let ran = (cx.unix_ms() - started).max(0);
        cx.wake_at_unix(started + (ran / 1000 + 1) * 1000);
        return Some(tr(app).duration(ran / 1000 * 1000));
    }
    let ran = ended?.0 - started;
    (ran > 0).then(|| tr(app).duration(ran))
}

pub fn panel(app: &App, cx: &mut Cx<App>, owner: &ThreadRef) -> El {
    let c = &app.colors;
    let agents = agents(app, owner);
    if agents.is_empty() {
        return if is_expected(app, owner) {
            col().w_full().h_full().center().child(t3_ui::busy(app, t(app, "Loading…", &[])))
        } else {
            t3_ui::Empty::new(t(app, "No subagents yet", &[])).icon(Icon::Bot).compact().build(app)
        };
    }
    let mut counts = [0i64; 5];
    for agent in &agents {
        counts[match agent.status {
            Status::Completed => 1,
            Status::Failed => 2,
            Status::Interrupted | Status::Cancelled | Status::RolledBack => 3,
            Status::Idle => 4,
            _ => 0,
        }] += 1;
    }
    let names =
        ["{count} working", "{count} done", "{count} failed", "{count} stopped", "{count} idle"];
    let mut summary: Vec<String> = counts
        .iter()
        .zip(names)
        .filter(|(count, _)| **count > 0)
        .map(|(count, name)| t(app, name, &[("count", (*count).into())]))
        .collect();
    summary.push(t(
        app,
        "{count, plural, one {{count} subagent} other {{count} subagents}}",
        &[("count", (agents.len() as i64).into())],
    ));
    let rows: Vec<El> = agents.into_iter().map(|agent| line(app, cx, owner, agent)).collect();
    let list = col().w_full().padding(6.0).gap(2.0).role("list").label(t(app, "Subagents", &[]));
    col()
        .w_full()
        .h_full()
        .child(
            col()
                .key("subagents-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(list.children(rows)),
        )
        .child(el().w_full().h(1.0).fill(c.hairline))
        .child(row().w_full().px(10.0).py(6.0).child(
            text(summary.join(" · ")).font(font::TINY).color(c.text_muted).truncate().shrink(),
        ))
}

fn line(app: &App, cx: &mut Cx<App>, owner: &ThreadRef, agent: Agent) -> El {
    let c = &app.colors;
    let active = agent.status.is_active();
    let (label, ink) = match agent.request {
        Some(ChildRequest::Approval) => (t(app, "Needs approval", &[]), c.link),
        Some(_) => (t(app, "Needs input", &[]), c.link),
        None if agent.status == Status::Failed => (status_label(app, agent.status), c.error),
        None => (status_label(app, agent.status), c.text_muted),
    };
    let ran = elapsed(app, cx, agent.status, agent.started, agent.ended);
    let trailing: Vec<String> = std::iter::once(label).chain(ran).collect();
    let updated = (!active).then(|| tr(app).ago_short(agent.updated.0, cx.unix_ms()));
    let small = |value: String| text(value).font(font::TINY).color(c.text_faint);
    // The buttons take the place of these on hover, so they fade as one.
    let quiet = |content: El| content.group_opacity(1.0, 0.0);
    let lines = col()
        .grow(1.0)
        .min_w(0.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(
                    text(agent.title.clone())
                        .font(font::ROW_MEDIUM)
                        .color(c.text)
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(quiet(
                    text(trailing.join(" · ")).font(font::TINY.features("'tnum' 1")).color(ink),
                )),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(small(agent.meta.join(" · ")).truncate().grow(1.0).min_w(0.0))
                .children(updated.map(|updated| quiet(small(updated)))),
        );
    let stop = active.then(|| {
        let (owner, child, native) = (owner.clone(), agent.child.clone(), agent.native.clone());
        Button::icon(Icon::Square, t(app, "Stop subagent", &[]))
            .key(format!("subagent-stop-{}", agent.key))
            .size(ButtonSize::Xs)
            .on_press(move |app, tx| stop(app, tx, &owner, child.as_ref(), native.as_ref()))
            .build(app)
    });
    let main_view = agent.child.clone().map(|child| {
        Button::icon(Icon::ArrowUpRight, t(app, "Open in main view", &[]))
            .key(format!("subagent-main-{}", agent.key))
            .size(ButtonSize::Xs)
            .on_press(move |app, tx| app.emit(tx, Navigate(Route::Thread(child.clone()))))
            .build(app)
    });
    let key = format!("subagent-{}", agent.key);
    let has_actions = stop.is_some() || main_view.is_some();
    let actions = row().gap(2.0).children(stop).children(main_view);
    let actions = has_actions.then(|| {
        el().pin(None, Some(0.0), Some(6.0), Some(0.0)).child(t3_ui::motion::reveal_on_hover(
            row().h_full().items_center().child(actions),
            key.clone(),
        ))
    });
    let line = row()
        .key(key)
        .w_full()
        .pl(8.0 + 20.0 * agent.depth.min(3) as f32)
        .pr(8.0)
        .py(6.0)
        .gap(10.0)
        .items_center()
        .radius(8.0)
        .hover_group()
        .role("listitem")
        .child(agent_icon(app, &agent.driver, 16.0))
        .child(lines)
        .children(actions);
    match agent.child {
        Some(child) => {
            let owner = owner.clone();
            line.hover_fill(c.row_hover).label(agent.title).on_press(
                move |app: &mut App, tx: &mut Tx| show(app, tx, &owner, Surface::thread(&child)),
            )
        }
        None => line,
    }
}

pub fn stop(
    app: &mut App,
    tx: &mut Tx,
    owner: &ThreadRef,
    child: Option<&ThreadRef>,
    native: Option<&Subagent>,
) {
    let failed = |app: &mut App, tx: &mut Tx, result: Result<(), t3_core::RpcError>| {
        if result.is_err() {
            let title = t(app, "Could not stop subagent", &[]);
            t3_ui::toast(app, tx, Toast::error(title));
        }
    };
    match (child, native) {
        (Some(child), _) => t3_store::interrupt(app, tx, child, None, failed),
        (None, Some(agent)) => t3_store::stop_subagent(app, tx, owner, agent, failed),
        (None, None) => {}
    }
}
