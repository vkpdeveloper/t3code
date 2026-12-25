//! What happened to the conversation itself: stops, handoffs, forks, merges and new threads.

use std::rc::Rc;

use rune::{Cx, El, Tx, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, Route, ThreadRef};
use t3_prefs::{t, tr};
use t3_store::{
    Compaction, ForkItem, HandoffItem, InterruptResult, Item, ItemBody, ModelSwitch, Run, Status,
    Store, ThreadCreated, ThreadDetail, ThreadReference,
};
use t3_ui::{Button, ButtonSize, Icon, Toast, font, icon, text_button, toast};

use crate::line::{self, Line, Note, note_row};
use crate::{names, state};

pub(crate) fn go(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    app.emit(tx, Navigate(Route::Thread(thread.clone())));
}

/// Where a reference leads, when this app is connected there.
pub(crate) fn resolve(app: &App, from: &ThreadRef, to: &ThreadReference) -> Option<ThreadRef> {
    let environment = to.environment_id.as_ref().unwrap_or(&from.environment);
    let known = *environment == from.environment || app.environments.contains_key(environment);
    known.then(|| ThreadRef { environment: environment.clone(), thread: to.thread_id.clone() })
}

/// A thread's name that opens it.
pub(crate) fn thread_link(app: &App, key: &str, from: &ThreadRef, to: &ThreadReference) -> El {
    let target = resolve(app, from, to);
    let known = target.as_ref().and_then(|target| app.get::<Store>().thread(target));
    let title = known.map(|thread| thread.title.clone()).or_else(|| to.title.clone());
    let title = title.unwrap_or_else(|| t(app, "another thread", &[]));
    let Some(target) = target else { return line::words(app, title) };
    // `text_button` keeps its full width, and a title has to give way in a narrow window.
    row()
        .key(format!("{key}-thread-{}", to.thread_id))
        .shrink()
        .hover_group()
        .role("button")
        .label(title.clone())
        .focusable(true)
        .press_on_return()
        .radius(3.0)
        .focus_ring(1.5, 0.0, app.colors.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| go(app, tx, &target))
        .child(
            text(title)
                .font(font::SMALL_MEDIUM)
                .color(app.colors.text_muted)
                .group_color(app.colors.text)
                .truncate()
                .shrink(),
        )
}

pub(crate) fn interrupted(
    app: &App,
    thread: &ThreadRef,
    item: &Item,
    stop: &InterruptResult,
) -> El {
    let c = &app.colors;
    let reason = match stop.message.trim() {
        "" => None,
        known @ ("Stopped by user" | "Stopped by the provider") => Some(t(app, known, &[])),
        other => Some(other.to_owned()),
    };
    let label = t(app, "Run interrupted", &[]);
    let detail = app.get::<Store>().detail(thread);
    let stopped_by = detail.and_then(|detail| stopped_by(detail, item));
    let content = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .flex_wrap()
        .child(text(label.clone()).font(line::TEXT).color(c.text_muted).group_color(c.text))
        .children(reason.map(|reason| line::prose(reason, c.text_faint)))
        .children(stopped_by.map(|by| thread_link(app, &item.id, thread, by)));
    Line::new(format!("stop-{}", item.id), line::mark(app, Icon::CircleStop), content, label)
        .end_opt(retry(app, thread, item))
        .build(app)
}

/// The thread whose agent stopped the run, when no person did.
fn stopped_by<'a>(detail: &'a ThreadDetail, item: &Item) -> Option<&'a ThreadReference> {
    detail.items().rev().filter(|other| other.run_id == item.run_id).find_map(|other| match &other
        .body
    {
        ItemBody::RunInterruptRequest(request) => request.stopped_by.as_ref(),
        _ => None,
    })
}

/// The button that sets up a run's worktree again, when that is what failed or was stopped.
pub(crate) fn retry(app: &App, thread: &ThreadRef, item: &Item) -> Option<El> {
    let detail = app.get::<Store>().detail(thread)?;
    let run = detail.run(item.run_id.as_deref()?)?;
    if !can_prepare_again(detail, run) {
        return None;
    }
    let key = format!("prepare-{}", item.id);
    let busy = state::is_busy(app, &key);
    let (thread, run, busy_key) = (thread.clone(), run.id.clone(), key.clone());
    let button = Button::new(t(app, "Retry", &[]))
        .key(key)
        .size(ButtonSize::Xs)
        .lead(Icon::RotateCcw)
        .busy(busy)
        .on_press(move |app, tx| {
            if !state::begin(app, tx, &busy_key) {
                return;
            }
            let key = busy_key.clone();
            t3_store::retry_preparation(app, tx, &thread, &run, move |app, tx, result| {
                state::end(app, tx, &key);
                if let Err(error) = result {
                    let title = t(app, "Could not retry", &[]);
                    toast(app, tx, Toast::error(title).description(error.to_string()));
                }
            });
        });
    Some(button.build(app))
}

fn can_prepare_again(detail: &ThreadDetail, run: &Run) -> bool {
    let Some(preparation) = &run.workspace_preparation else { return false };
    let mut items = detail.items().filter(|item| item.run_id.as_ref() == Some(&run.id));
    match run.status {
        Status::Failed => items.any(|item| match &item.body {
            ItemBody::Error(error) => {
                item.status == Status::Failed
                    && error.failure.code.as_deref() == Some("workspace_preparation_failed")
            }
            _ => false,
        }),
        Status::Interrupted => {
            run.started_at.is_none()
                && preparation["type"] == "worktree"
                && items.any(|item| match &item.body {
                    ItemBody::CommandExecution(command) => {
                        item.status == Status::Interrupted && command.input == "Preparing workspace"
                    }
                    _ => false,
                })
        }
        _ => false,
    }
}

pub(crate) fn handoff(app: &App, thread: &ThreadRef, item: &Item, handoff: &HandoffItem) -> El {
    let c = &app.colors;
    let environment = &thread.environment;
    let runs = app.get::<Store>().detail(thread).map_or(&[][..], |detail| &detail.runs);
    let run = runs.iter().find(|run| Some(&run.id) == item.run_id.as_ref());
    let failed = item.status == Status::Failed;
    let ink = if failed { c.error } else { c.text_muted };

    let mut from: Vec<(&str, Option<&str>)> = handoff
        .from_model_selections
        .iter()
        .map(|from| (&*from.instance_id, Some(&*from.model)))
        .collect();
    if let (true, Some(instance)) = (from.is_empty(), &handoff.from_provider_instance_id) {
        let earlier = runs.iter().filter(|earlier| {
            earlier.provider_instance_id == *instance
                && run.is_none_or(|run| earlier.ordinal < run.ordinal)
        });
        let last = earlier.max_by_key(|run| run.ordinal);
        from.push((instance, last.map(|run| &*run.model_selection.model)));
    }
    let to = handoff.to_provider_instance_id.as_deref().map(|instance| {
        let own = run.filter(|run| &*run.provider_instance_id == instance);
        (instance, handoff.to_model.as_deref().or(own.map(|run| &*run.model_selection.model)))
    });
    let endpoint = |(instance, model): (&str, Option<&str>)| {
        let name = names::endpoint(app, environment, instance, model);
        row()
            .gap(4.0)
            .items_center()
            .child(names::mark(app, environment, instance, None, 14.0))
            .child(text(name).font(line::TEXT).color(ink))
    };
    let arrow = to.is_some() && !from.is_empty();
    let ends = row()
        .gap(6.0)
        .items_center()
        .flex_wrap()
        .shrink()
        .children(from.into_iter().map(endpoint))
        .children(arrow.then(|| icon(Icon::ArrowRight, 12.0).color(ink)))
        .children(to.map(endpoint));
    let label = if item.status.is_active() { "Context handoff pending" } else { "Context handoff" };
    let note = Note {
        key: format!("handoff-{}", item.id),
        glyph: Icon::ArrowRightLeft,
        label: t(app, label, &[]),
        failed,
        detail: Some(ends),
        action: None,
    };
    note_row(app, note)
}

pub(crate) fn open_beside(app: &mut App, tx: &mut Tx, target: &ThreadRef) {
    if let Route::Thread(owner) = app.route.clone() {
        crate::subagent::open(app, tx, &owner, target);
    } else {
        go(app, tx, target);
    }
}

pub(crate) fn moved(app: &App, thread: &ThreadRef, item: &Item, from: &ThreadReference) -> El {
    let machine = |id: &str| app.environments.get(id).map(|env| env.label.clone());
    let source = from.environment_id.as_deref().and_then(machine);
    let destination = machine(&thread.environment)
        .filter(|_| from.environment_id.as_ref() != Some(&thread.environment));
    let label = if source.is_some() && destination.is_none() {
        "Thread moved from"
    } else {
        "Thread moved"
    };
    let source = source.unwrap_or_else(|| t(app, "from another machine", &[]));
    let detail = row().gap(6.0).items_center().shrink().child(line::words(app, source)).children(
        destination.map(|name| {
            row()
                .gap(6.0)
                .items_center()
                .shrink()
                .child(line::mark(app, Icon::ArrowRight))
                .child(line::words(app, name))
        }),
    );
    let action = resolve(app, thread, from).filter(|target| target != thread).map(|target| {
        // Navigating to a departed thread follows its handoff straight back here.
        let press: t3_ui::Handler = Rc::new(move |app, tx| open_beside(app, tx, &target));
        (t(app, "Open original thread", &[]), press)
    });
    note_row(
        app,
        Note {
            key: format!("moved-{}", item.id),
            glyph: Icon::MonitorUp,
            label: t(app, label, &[]),
            failed: false,
            detail: Some(detail),
            action,
        },
    )
}

pub(crate) fn fork(app: &App, thread: &ThreadRef, item: &Item, fork: &ForkItem) -> El {
    let forked_here = &*fork.source.kind == "run";
    let (label, open) = match forked_here {
        true => ("Forked from conversation", "Open source conversation"),
        false => ("Conversation fork", "Open fork"),
    };
    let target = if forked_here {
        fork.source.thread_id.clone()
    } else {
        Some(fork.target_thread_id.clone())
    };
    let action = target.filter(|target| *target != thread.thread).map(|target| {
        let target = ThreadRef { environment: thread.environment.clone(), thread: target };
        let press: t3_ui::Handler = Rc::new(move |app, tx| go(app, tx, &target));
        (t(app, open, &[]), press)
    });
    let note = Note {
        key: format!("fork-{}", item.id),
        glyph: Icon::GitFork,
        label: t(app, label, &[]),
        failed: false,
        detail: None,
        action,
    };
    note_row(app, note)
}

fn plain_note(app: &App, key: &str, glyph: Icon, label: &str) -> El {
    let label = t(app, label, &[]);
    let key = key.to_owned();
    note_row(app, Note { key, glyph, label, failed: false, detail: None, action: None })
}

/// Shown at the end of a thread whose fork was merged back, until the next message takes it along.
pub fn merge_back_row(app: &App) -> El {
    let label = "Context merged back. Your next message will include it.";
    plain_note(app, "merge-back", Icon::GitMerge, label)
}

/// Shown above a message that started a new provider session. `key` names that message.
pub fn fresh_session_row(app: &App, key: &str) -> El {
    plain_note(app, &format!("fresh-{key}"), Icon::Eraser, "New session")
}

/// The note under a message that switched models, such as `Opus → Sonnet` or `Medium → High`.
/// None when nothing visible changed.
pub fn model_switch_note(app: &App, environment: &str, change: &ModelSwitch) -> Option<String> {
    names::switch(app, environment, &change.from, &change.to)
}

pub(crate) fn compaction(
    app: &App,
    cx: &mut Cx<App>,
    thread: &ThreadRef,
    item: &Item,
    compaction: &Compaction,
) -> El {
    let c = &app.colors;
    let failed = item.status == Status::Failed;
    let why = compaction.summary.as_deref().map(str::trim).filter(|text| !text.is_empty());
    let label = match item.status {
        Status::Completed => {
            let done = t(app, "Context compacted", &[]);
            match (compaction.before_token_count, compaction.after_token_count) {
                (Some(before), Some(after)) => {
                    let words = tr(app);
                    let (before, after) =
                        (words.context_tokens(before), words.context_tokens(after));
                    let args = [("before", before.into()), ("after", after.into())];
                    format!("{done} {}", t(app, "({before} \u{2192} {after} tokens)", &args))
                }
                _ => done,
            }
        }
        Status::Failed => {
            let failed = t(app, "Context compaction failed", &[]);
            why.map_or(failed.clone(), |why| format!("{failed} \u{b7} {why}"))
        }
        status if status.is_active() => t(app, "Compacting context", &[]),
        _ => t(app, "Context compaction stopped", &[]),
    };
    let mark = match failed {
        true => icon(Icon::CircleAlert, 16.0).color(c.error),
        false => line::mark(app, Icon::Minimize2),
    };
    let words = match failed {
        true => text(label.clone()).font(line::TEXT).color(c.error).wrap().shrink(),
        false => line::words(app, label.clone()),
    };
    let key = format!("compaction-{}", item.id);
    let line = Line::new(key.clone(), mark, words, label);
    let line = match why.filter(|_| !failed) {
        Some(summary) => line.detail(app, || {
            t3_markdown::markdown(app, cx, &format!("{key}-summary"), summary, false, Some(thread))
        }),
        None => line,
    };
    line.build(app)
}

pub(crate) fn created(app: &App, thread: &ThreadRef, item: &Item, created: &ThreadCreated) -> El {
    let title = item.title.as_deref().map(str::trim).filter(|title| !title.is_empty());
    let label = match title {
        Some(title) => t(app, "Created thread \u{b7} {title}", &[("title", title.into())]),
        None => t(app, "Created thread", &[]),
    };
    let target = ThreadRef {
        environment: thread.environment.clone(),
        thread: created.target_thread_id.clone(),
    };
    let spoken = match title {
        Some(title) => t(app, "Open {title}", &[("title", title.into())]),
        None => t(app, "Open created thread", &[]),
    };
    let key = format!("created-{}", item.id);
    let open = text_button(app, format!("{key}-open"), t(app, "Open chat", &[]), move |app, tx| {
        go(app, tx, &target);
    });
    let words = line::words(app, label.clone());
    Line::new(key, line::mark(app, Icon::MessageSquare), words, label)
        .end(open.label(spoken))
        .build(app)
}

/// A created thread as a card, for the summary at the end of a turn. Empty for other items.
pub fn created_thread_card(app: &App, thread: &ThreadRef, item: &Item) -> El {
    let ItemBody::ThreadCreated(created) = &item.body else { return rune::el() };
    let title = item.title.clone().filter(|title| !title.trim().is_empty());
    let title = title.unwrap_or_else(|| t(app, "Created thread", &[]));
    let target = ThreadRef {
        environment: thread.environment.clone(),
        thread: created.target_thread_id.clone(),
    };
    let key = format!("created-card-{}", item.id);
    let open = Button::new(t(app, "Open chat", &[]))
        .key(format!("{key}-open"))
        .size(ButtonSize::Xs)
        .on_press(move |app, tx| go(app, tx, &target))
        .build(app)
        .label(t(app, "Open {title}", &[("title", (&title).into())]));
    let named = text(title.clone()).truncate().shrink();
    line::card(app, key, Icon::MessageSquare, named, &title, Some(open), None)
}
