//! One thread or agent in the lineage and side chat lists.

use rune::{El, Side, Tx, col, text};
use t3_core::{App, Route, ThreadRef, intent};
use t3_prefs::server::model_name;
use t3_prefs::t;
use t3_store::{
    Status, Store, Subagent, ThreadDetail, ThreadReference, merge_back, stop_subagent,
    stop_workflow,
};
use t3_ui::{Icon, Toast, agent_icon, font, icon, motion, toast};

use crate::lineage::{Kind, Relation, run_to_merge, title_of};
use crate::row::{action, line, lines, mark, name, note, pressable, split};
use crate::state::{begin, finish, is_busy, is_unfolded, set_unfolded};
use crate::subagents::{
    About, Timing, display_title, end, open_beside, status_label, stop_button, trailing, with_card,
    workflow_body, workflow_fold,
};

const MERGE: &str = "merge-back";

fn hint(relation: &Relation) -> &'static str {
    match relation.kind {
        Kind::SideChat => "Open side chat",
        Kind::Transfer => "Open context transfer in this chat",
        Kind::Subagent => "Open subagent",
        Kind::ParentAgent => "Open parent agent in this chat",
        Kind::Fork => "Open fork in this chat",
        Kind::ForkedFrom => "Open parent thread in this chat",
    }
}

/// None for a thread nobody can name: it was deleted, or its name is still on the way.
pub(crate) fn row_of(app: &App, thread: &ThreadRef, relation: &Relation) -> Option<El> {
    let c = &app.colors;
    let title = title_of(app, relation)?;
    let key = format!("related-{}", relation.id);
    let glyph = match relation.kind {
        Kind::ParentAgent | Kind::ForkedFrom => Icon::CornerLeftUp,
        Kind::Fork | Kind::Transfer => Icon::GitFork,
        Kind::SideChat => Icon::MessagesSquare,
        Kind::Subagent => Icon::Bot,
    };
    let owner = thread.clone();
    let target = relation.id.clone();
    let opens_beside = matches!(relation.kind, Kind::Subagent | Kind::SideChat);
    let open = move |app: &mut App, tx: &mut Tx| {
        if opens_beside {
            open_beside(app, tx, &owner, &target);
            return;
        }
        let environment = owner.environment.clone();
        let target = ThreadRef { environment, thread: target.clone() };
        app.emit(tx, intent::Navigate(Route::Thread(target)));
    };

    if let (Some(agent), Some(timing)) = (relation.agent, relation.timing()) {
        let row = agent_row(app, thread, relation, agent, timing, &key, &title);
        let row = pressable(app, row, title.clone(), open);
        return Some(finished_agent_row(app, thread, agent, timing, key, title, row));
    }

    let detail = app.get::<Store>().detail(thread);
    let is_target = detail.and_then(ThreadDetail::merge_target) == Some(&relation.id);
    let status = match relation.kind {
        Kind::Transfer => detail.and_then(|detail| {
            let mut transfers = detail.transfers.iter();
            let own = transfers.find(|it| {
                it.source_thread_id == relation.id || it.target_thread_id == relation.id
            });
            own.map(|it| it.status.to_string())
        }),
        _ => None,
    };
    let status = status.unwrap_or_else(|| relation.status().as_str().to_owned());
    let color = if status == "failed" { c.error } else { c.text_muted };
    let arrow = icon(Icon::ArrowRight, 12.0).color(c.text_muted).group_opacity(0.0, 1.0);
    let row = line(key.clone())
        .hover_group()
        .help(lines([Some(title.clone()), Some(t(app, hint(relation), &[]))]))
        .help_side(Side::Left)
        .child(mark(app, glyph))
        .child(name(app, title.clone()))
        .child(arrow)
        .child(text(status_label(app, &status)).font(font::TINY).color(color));
    let row = pressable(app, row, title.clone(), open);
    let Some(detail) = detail.filter(|_| is_target) else { return Some(row) };
    Some(split(
        app,
        &format!("{key}-merge-row"),
        row,
        merge_button(app, thread, detail, relation, title),
    ))
}

fn agent_row(
    app: &App,
    thread: &ThreadRef,
    relation: &Relation,
    agent: &Subagent,
    timing: Timing,
    key: &str,
    title: &str,
) -> El {
    let is_native_claude = &*agent.origin == "provider_native" && &*agent.driver == "claudeAgent";
    let can_stop = |status| matches!(status, Status::Pending | Status::Running | Status::Waiting);
    let stop = if agent.workflow.is_some() {
        (is_native_claude && agent.status == Status::Running).then(|| {
            let (thread, id) = (thread.clone(), agent.id.clone());
            let label = t3_prefs::t!(app, "Stop workflow {title}", title = title.to_owned());
            let tip = t(app, "Stop entire workflow", &[]);
            let what = format!("stop-{id}");
            stop_button(
                app,
                format!("{key}-stop"),
                label,
                tip,
                is_busy(app, &what),
                move |app, tx| {
                    if !begin(app, tx, &what) {
                        return;
                    }
                    let what = what.clone();
                    stop_workflow(app, tx, &thread, &id, move |app, tx, done| {
                        finish(app, tx, &what);
                        if done.is_err() {
                            toast(app, tx, Toast::error(t(app, "Could not stop workflow", &[])));
                        }
                    });
                },
            )
        })
    } else {
        let is_ours = &*agent.origin == "app_owned";
        let is_theirs = is_native_claude && agent.run_id.is_some() && can_stop(agent.status);
        let runs = timing.started.is_some() && can_stop(timing.status);
        ((is_ours || is_theirs) && runs).then(|| {
            let (thread, agent) = (thread.clone(), agent.clone());
            let label = t3_prefs::t!(app, "Stop subagent {title}", title = title.to_owned());
            let tip = t(app, "Stop subagent", &[]);
            let what = format!("stop-{}", agent.id);
            stop_button(
                app,
                format!("{key}-stop"),
                label,
                tip,
                is_busy(app, &what),
                move |app, tx| {
                    if !begin(app, tx, &what) {
                        return;
                    }
                    let what = what.clone();
                    stop_subagent(app, tx, &thread, &agent, move |app, tx, done| {
                        finish(app, tx, &what);
                        if done.is_err() {
                            toast(app, tx, Toast::error(t(app, "Could not stop subagent", &[])));
                        }
                    });
                },
            )
        })
    };
    let driver = driver_of(app, thread, relation, agent);
    let (words, color) = trailing(app, &timing);
    line(key.to_owned())
        .hover_group()
        .child(agent_icon(app, &driver, 16.0))
        .child(name(app, title.to_owned()))
        .child(end(key, words, color, stop))
}

/// An agent this app runs may have been moved to another provider since it was started.
fn driver_of(app: &App, thread: &ThreadRef, relation: &Relation, agent: &Subagent) -> String {
    let own = relation.thread.filter(|_| &*agent.origin == "app_owned");
    let instance = own.map_or(&agent.provider_instance_id, |it| &it.model_selection.instance_id);
    let provider = t3_prefs::server::provider(app, &thread.environment, instance);
    provider.map_or_else(|| agent.driver.to_string(), |provider| provider.driver.clone())
}

/// Adds what an agent's row carries around it: its card and, for a workflow, the agents inside.
fn finished_agent_row(
    app: &App,
    thread: &ThreadRef,
    agent: &Subagent,
    timing: Timing,
    key: String,
    title: String,
    row: El,
) -> El {
    let preview = agent.progress.clone().filter(|_| timing.status.is_active());
    let model = agent
        .executed_model
        .as_ref()
        .or(agent.model.as_ref())
        .map(|model| model_name(app, &thread.environment, &agent.provider_instance_id, model));
    let about = About {
        title: title.clone(),
        driver: agent.driver.to_string(),
        model,
        timing,
        preview: preview.or_else(|| agent.result.clone()),
    };
    let row = with_card(app, &key, row, &about);
    let Some(workflow) = &agent.workflow else { return row };
    let fold = workflow_fold(thread, &agent.id);
    let open = is_unfolded(app, &fold, false);
    let label = if open {
        t3_prefs::t!(app, "Collapse {title}", title = title)
    } else {
        t3_prefs::t!(app, "Expand {title}", title = title)
    };
    let toggle = {
        let fold = fold.clone();
        let button = action(format!("{key}-toggle"), Icon::ChevronDown, label).expanded(open);
        button.on_press(move |app, tx| set_unfolded(app, tx, &fold, !open, false)).build(app)
    };
    let head = split(app, &format!("{key}-workflow"), row, toggle);
    let body = workflow_body(app, thread, agent, workflow);
    col().w_full().child(head).child(motion::expand(format!("{fold}-body"), open, body))
}

fn merge_button(
    app: &App,
    thread: &ThreadRef,
    detail: &ThreadDetail,
    relation: &Relation,
    title: String,
) -> El {
    let run = run_to_merge(detail).map(|run| run.id.clone());
    let tip = match run {
        Some(_) => {
            t3_prefs::t!(app, "Merge this conversation back into {title}", title = title.clone())
        }
        None => t(app, "Complete a run in this fork before merging it back", &[]),
    };
    let label = t3_prefs::t!(app, "Merge back to {title}", title = title);
    let button = action("merge-back", Icon::GitMerge, label)
        .tooltip(tip)
        .tooltip_side(Side::Left)
        .disabled(run.is_none())
        .busy(is_busy(app, MERGE));
    let Some(run) = run else { return button.build(app) };
    let (source, target) = (thread.clone(), relation.id.clone());
    button
        .on_press(move |app, tx| {
            if !begin(app, tx, MERGE) {
                return;
            }
            let environment = source.environment.clone();
            let target = ThreadRef { environment, thread: target.clone() };
            merge_back(app, tx, &source, &target.thread.clone(), &run, move |app, tx, done| {
                finish(app, tx, MERGE);
                match done {
                    Ok(()) => app.emit(tx, intent::Navigate(Route::Thread(target))),
                    Err(error) => {
                        let title = t(app, "Could not merge back", &[]);
                        toast(app, tx, Toast::error(title).description(error.to_string()));
                    }
                }
            });
        })
        .build(app)
}

pub(crate) fn remote_row(app: &App, agent: &Subagent) -> El {
    let title = agent.remote_child.as_ref().and_then(|child| {
        let environment = child.environment_id.clone();
        let there = ThreadRef { environment, thread: child.thread_id.clone() };
        let known = app.get::<Store>().thread(&there).map(|thread| thread.title.clone());
        known.or_else(|| child.title.clone())
    });
    let title = title.or_else(|| agent.title.clone());
    let title = display_title(&title.unwrap_or_else(|| t(app, "Subagent", &[])));
    let label = agent.remote_child.as_ref().map(|child| child.label.clone()).unwrap_or_default();
    let (words, color) = trailing(app, &Timing::of(agent));
    let on = t3_prefs::t!(app, "on {label}", label = label.clone());
    let driver = agent.remote_child.as_ref().and_then(|child| {
        let instance = &agent.provider_instance_id;
        t3_prefs::server::provider(app, &child.environment_id, instance)
    });
    let glyph = match driver {
        Some(provider) => agent_icon(app, &provider.driver, 16.0),
        None => mark(app, Icon::Bot),
    };
    let row =
        line(format!("remote-{}", agent.id)).child(glyph).child(name(app, title.clone())).child(
            text(format!("{on} · {words}")).font(font::TINY).color(color).truncate().max_w(140.0),
        );
    let Some(child) = &agent.remote_child else { return row };
    if !app.environments.contains_key(&child.environment_id) {
        return row.help(title).help_side(Side::Left);
    }
    let hint = t3_prefs::t!(app, "Open on {label}", label = label);
    let environment = child.environment_id.clone();
    let there = ThreadRef { environment, thread: child.thread_id.clone() };
    let row = row.help(lines([Some(title.clone()), Some(hint)])).help_side(Side::Left);
    pressable(app, row, title, move |app: &mut App, tx: &mut Tx| {
        app.emit(tx, intent::Navigate(Route::Thread(there.clone())));
    })
}

/// The agent on another machine that started this thread.
pub(crate) fn delegated_row(app: &App, from: &ThreadReference) -> Option<El> {
    let environment = from.environment_id.clone()?;
    let there = ThreadRef { environment, thread: from.thread_id.clone() };
    let known = app.get::<Store>().thread(&there).map(|thread| thread.title.clone());
    let title = known.or_else(|| from.title.clone())?;
    let label = app.environments.get(&there.environment).map(|it| it.label.clone());
    let on = label.clone().map(|label| {
        note(t3_prefs::t!(app, "on {label}", label = label), app.colors.text_muted).max_w(140.0)
    });
    let row = line("delegated-from")
        .child(mark(app, Icon::CornerLeftUp))
        .child(name(app, title.clone()))
        .children(on);
    let Some(label) = label else {
        return Some(row.help(title).help_side(Side::Left));
    };
    let hint = t3_prefs::t!(app, "Open parent agent on {label}", label = label);
    let row = row.help(lines([Some(title.clone()), Some(hint)])).help_side(Side::Left);
    Some(pressable(app, row, title, move |app: &mut App, tx: &mut Tx| {
        app.emit(tx, intent::Navigate(Route::Thread(there.clone())));
    }))
}
