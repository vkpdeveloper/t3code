//! The page: every task with its state, and a start for the first one.

use std::sync::Arc;

use rune::{Cx, El, Tx, col, el, row, text};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, Route, ThreadRef, intent};
use t3_prefs::t_in;
use t3_store::Store;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Confirm, Empty, Icon, MenuItem, Placement, SettingsSection,
    Toggle, Tone, badge, confirm, error_state, font, icon, menu, outline_badge, settings_card,
};

use super::form::{Form, When};
use super::logic::{Task, ThreadMode, relative, schedule_label};
use super::{Tasks, act, deliveries, editor, feed, follow, is_busy};
use crate::common::{Load, muted, narrow, page, problem, t};
use crate::scope;

pub fn view(app: &App, _: &mut Cx<App>) -> El {
    deliveries::dialog(app);
    editor::dialog(app);
    page("scheduled-tasks-page", sections(app), super::load)
}

fn sections(app: &App) -> Vec<(&'static str, El)> {
    let title = "";
    let empty = |mark: Icon, title: &str, line: &str| {
        Empty::new(t(app, title, &[])).description(t(app, line, &[])).icon(mark).build(app)
    };
    let Some(environment) = scope::environment(app) else {
        let line = "Connect an environment to manage scheduled tasks.";
        let empty = empty(Icon::CalendarClock, "No environments available", line);
        return vec![("scheduled-tasks", SettingsSection::new(title).row(empty).build(app))];
    };
    let add = new_button(app, &environment);
    let section = SettingsSection::new(title);
    let tasks = match feed(app, &environment) {
        None | Some(Load::Loading) => {
            let line = muted(app, t(app, "Loading scheduled tasks\u{2026}", &[]));
            let line = row().w_full().px(16.0).py(14.0).child(line);
            return vec![("scheduled-tasks", section.row(line).build(app))];
        }
        Some(Load::Failed(why)) => {
            let title = t(app, "Could not load scheduled tasks", &[]);
            let retry = move |app: &mut App, _: &mut Tx| follow(app, &environment);
            let error = error_state(app, &title, why, retry);
            return vec![("scheduled-tasks", section.row(error).build(app))];
        }
        Some(Load::Ready(tasks)) => tasks,
    };
    if tasks.tasks.is_empty() {
        let line = "A task runs a prompt on a schedule, in a project checkout or a new worktree, \
                    and shows up in the sidebar as a thread when it runs.";
        let empty = empty(Icon::CalendarClock, "No scheduled tasks yet", line);
        return vec![
            ("scheduled-tasks", section.action(add).row(empty).build(app)),
            ("templates", templates(app, &environment)),
            ("runs", tiles(app)),
        ];
    }
    let project = scope::project(app);
    let wanted =
        |task: &&Arc<Task>| project.as_deref().is_none_or(|project| task.project_id == project);
    let shown: Vec<_> = tasks.tasks.iter().filter(wanted).collect();
    if shown.is_empty() {
        let line = "No tasks match this environment and project selection.";
        let empty = empty(Icon::CalendarClock, "No scheduled tasks", line);
        return vec![("scheduled-tasks", section.action(add).row(empty).build(app))];
    }
    let rows = shown.into_iter().map(|task| task_row(app, &environment, tasks, task));
    vec![("scheduled-tasks", section.action(add).rows(rows).build(app))]
}

fn new_button(app: &App, environment: &EnvironmentId) -> El {
    let environment = environment.clone();
    Button::new(t(app, "New task", &[]))
        .key("new-task")
        .disabled(!super::can_operate(app, &environment))
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .lead(Icon::Plus)
        .on_press(move |app, tx| {
            let project = editor::first_project(app, &environment);
            editor::begin(app, tx, Form::new(environment.clone(), project), None);
        })
        .build(app)
}

fn status(app: &App, tasks: &Tasks, task: &Task) -> String {
    let next = match (&task.blocked_by_policy, task.enabled, &task.next_run_at) {
        (Some(why), ..) => why.clone(),
        (_, false, _) => t(app, "Paused", &[]),
        _ if task.is_webhook() => t(app, "Listening", &[]),
        (_, _, Some(next)) => t(app, "Next run {time}", &[("time", &relative(app, next))]),
        _ => t(app, "Not scheduled", &[]),
    };
    let label = schedule_label(app, &task.schedule, tasks.time_zone.as_deref());
    format!("{label} \u{b7} {next}")
}

fn run_badge(app: &App, task: &Task) -> Option<El> {
    let (label, tone) = match task.run_status() {
        "never" => return None,
        "queued" => return Some(outline_badge(app, t(app, "Queued", &[]))),
        "running" => ("Running", Tone::Info),
        "succeeded" => ("Succeeded", Tone::Success),
        "failed" => ("Failed", Tone::Error),
        other => return Some(outline_badge(app, other)),
    };
    Some(badge(app, t(app, label, &[]), tone))
}

fn task_row(app: &App, environment: &EnvironmentId, tasks: &Tasks, task: &Arc<Task>) -> El {
    let c = &app.colors;
    let id = &task.id;
    let title = text(task.title.clone()).font(font::BODY_MEDIUM).color(c.text).truncate().shrink();
    let head = row().w_full().gap(8.0).items_center().child(title).children(run_badge(app, task));
    let prompt = text(task.prompt.trim().to_owned())
        .font(font::SMALL)
        .color(c.text_muted)
        .wrap()
        .max_lines(2);
    let state = text(status(app, tasks, task)).font(font::SMALL).color(c.text_faint).wrap();
    let own = task.thread_id.as_ref().filter(|_| task.thread_mode() != ThreadMode::NewThread);
    let own = own.map(|thread| {
        thread_link(app, environment, format!("task-thread-{id}"), thread, None, |_, title| title)
    });
    let from = task.created_from.as_ref().and_then(|from| {
        let thread = from["threadId"].as_str()?;
        let title = from["title"].as_str();
        let said =
            |app: &App, title: String| t(app, "Scheduled by {thread}", &[("thread", &title)]);
        (task.thread_id.as_deref() != Some(thread))
            .then(|| thread_link(app, environment, format!("task-from-{id}"), thread, title, said))
    });
    let about = col()
        .grow(1.0)
        .w(0.0)
        .gap(4.0)
        .child(head)
        .child(prompt)
        .child(state)
        .children(own)
        .children(from)
        .children(task.last_run_error.as_ref().map(|why| problem(app, why)));
    row()
        .key(format!("task-{id}"))
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(16.0)
        .items_start()
        .child(about)
        .child(controls(app, environment, task))
}

/// A thread by its current name, which opens it.
fn thread_link(
    app: &App,
    environment: &EnvironmentId,
    key: String,
    thread: &str,
    title: Option<&str>,
    say: fn(&App, String) -> String,
) -> El {
    let c = &app.colors;
    let thread = ThreadRef { environment: environment.clone(), thread: thread.into() };
    let known = app.get::<Store>().thread(&thread).map(|thread| thread.title.trim());
    let title = known.or(title).filter(|title| !title.is_empty());
    let title = title.map_or_else(|| t(app, "Open thread", &[]), str::to_owned);
    let label = say(app, title);
    let line = text(label.clone()).font(font::SMALL).color(c.text_muted).truncate().shrink();
    let link = row()
        .key(key)
        .gap(5.0)
        .min_w(0.0)
        .shrink()
        .items_center()
        .radius(3.0)
        .focusable(true)
        .focus_ring(1.5, 1.0, c.focus)
        .role("link")
        .label(label)
        .child(icon(Icon::MessageSquare, 13.0).color(c.text_faint))
        .child(line)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.emit(tx, intent::Navigate(Route::Thread(thread.clone())));
        });
    row().w_full().child(link)
}

fn change(app: &mut App, tx: &mut Tx, environment: &str, id: &str, method: &str, input: Value) {
    let failure = t(app, "Could not update scheduled task", &[]);
    act(app, tx, environment, id, method, input, failure);
}

fn controls(app: &App, environment: &EnvironmentId, task: &Arc<Task>) -> El {
    let named = [("title", &*task.title)];
    let busy = !super::can_operate(app, environment) || is_busy(app, environment, &task.id);
    let toggle = {
        let (environment, id) = (environment.clone(), task.id.clone());
        let label = t(app, "Enable {title}", &named);
        let flip = move |app: &mut App, on: bool, tx: &mut Tx| {
            let input = json!({"id": id, "enabled": on});
            change(app, tx, &environment, &id, "scheduledTasks.setEnabled", input);
        };
        Toggle::new(format!("enable-{}", task.id), label, task.enabled)
            .hide_label()
            .disabled(busy)
            .on_change(flip)
            .switch(app)
    };
    let trigger = Button::icon(Icon::Ellipsis, t(app, "Actions for {title}", &named))
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .disabled(busy)
        .build(app);
    let edit = {
        let (environment, task) = (environment.clone(), task.clone());
        MenuItem::new(t(app, "Edit", &[])).icon(Icon::Pencil).on_select(move |app, tx| {
            editor::begin(app, tx, Form::edit(environment.clone(), task.clone()), None);
        })
    };
    let run = {
        let (environment, task) = (environment.clone(), task.clone());
        if task.is_webhook() {
            let item = MenuItem::new(t(app, "Deliveries", &[])).icon(Icon::Webhook);
            item.on_select(move |app, tx| deliveries::begin(app, tx, &environment, &task))
        } else {
            let item = MenuItem::new(t(app, "Run now", &[])).icon(Icon::Play);
            item.on_select(move |app, tx| {
                let input = json!({"id": task.id});
                change(app, tx, &environment, &task.id, "scheduledTasks.runNow", input);
            })
        }
    };
    let delete = {
        let (environment, task) = (environment.clone(), task.clone());
        let item = MenuItem::new(t(app, "Delete", &[])).icon(Icon::Trash2).danger();
        item.on_select(move |app, tx| ask_to_delete(app, tx, &environment, &task))
    };
    let actions = menu(app, &format!("task-actions-{}", task.id), trigger, |menu| {
        menu.item(edit).item(run).separator().item(delete).placement(Placement::BottomEnd)
    });
    row().gap(8.0).items_center().child(toggle).child(actions)
}

fn ask_to_delete(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, task: &Arc<Task>) {
    let (environment, id) = (environment.clone(), task.id.clone());
    let question = Confirm::new(t(app, "Delete \"{title}\"?", &[("title", &task.title)]))
        .body(t(app, "This cannot be undone.", &[]))
        .action(t(app, "Delete", &[]))
        .cancel_label(t(app, "Cancel", &[]))
        .danger()
        .on_confirm(move |app, tx| {
            change(app, tx, &environment, &id, "scheduledTasks.delete", json!({"id": id}));
        });
    confirm(app, tx, question);
}

struct Template {
    id: &'static str,
    mark: Icon,
    when: &'static str,
    title: &'static str,
    prompt: &'static str,
    /// Hour, minute and whether weekends count, or `None` for every six hours.
    at: Option<(u8, u8, bool)>,
}

const TEMPLATES: [Template; 3] = [
    Template {
        id: "dependencies",
        mark: Icon::Package,
        when: "Daily at 02:00",
        title: "Nightly dependency check",
        prompt: "Update outdated dependencies and open a PR if tests pass.",
        at: Some((2, 0, true)),
    },
    Template {
        id: "triage",
        mark: Icon::ListChecks,
        when: "Weekdays at 09:30",
        title: "Triage new issues",
        prompt: "Label and summarize issues opened since yesterday.",
        at: Some((9, 30, false)),
    },
    Template {
        id: "flaky-tests",
        mark: Icon::RefreshCw,
        when: "Every 6 hours",
        title: "Watch flaky tests",
        prompt: "Rerun the flaky suite and report tests that failed twice.",
        at: None,
    },
];

/// Cards in a row, or under one another where they would be too narrow to read.
fn cards(key: &'static str, cards: impl Iterator<Item = El>) -> El {
    if narrow(key, 600.0) {
        return col().key(key).w_full().gap(12.0).children(cards.map(El::w_full));
    }
    let cards = cards.map(|card| card.grow(1.0).w(0.0));
    row().key(key).w_full().gap(12.0).items_stretch().children(cards)
}

fn templates(app: &App, environment: &EnvironmentId) -> El {
    let c = &app.colors;
    let template = |template: &'static Template| {
        let use_it = {
            let environment = environment.clone();
            Button::new(t(app, "Use template", &[]))
                .key(format!("use-{}", template.id))
                .disabled(!super::can_operate(app, &environment))
                .kind(ButtonKind::Ghost)
                .size(ButtonSize::Xs)
                .trail(Icon::ArrowRight)
                .on_press(move |app, tx| {
                    let project = editor::first_project(app, &environment);
                    let mut form = Form::new(environment.clone(), project);
                    form.title = rune::TextEdit::new(t(app, template.title, &[]));
                    form.prompt = rune::TextEdit::new(t(app, template.prompt, &[]));
                    match template.at {
                        Some((_, _, weekends)) => {
                            (form.weekdays[0], form.weekdays[6]) = (weekends, weekends);
                        }
                        None => {
                            form.when = When::Interval;
                            form.minutes = rune::TextEdit::new("360");
                        }
                    }
                    let time = template.at.map(|(hour, minute, _)| (hour, minute));
                    editor::begin(app, tx, form, time);
                })
                .build(app)
        };
        let when = row()
            .w_full()
            .items_center()
            .child(icon(template.mark, 16.0).color(c.text_muted))
            .child(el().grow(1.0))
            .child(badge(app, t(app, template.when, &[]), Tone::Neutral));
        let title = text(t(app, template.title, &[])).font(font::BODY_MEDIUM).color(c.text).wrap();
        settings_card(app)
            .key(template.id)
            .padding(16.0)
            .gap(8.0)
            .child(when)
            .child(title)
            .child(muted(app, t(app, template.prompt, &[])))
            .child(el().grow(1.0))
            .child(row().pt(4.0).child(use_it))
    };
    SettingsSection::new(t(app, "Start from an example", &[]))
        .plain()
        .row(cards("task-templates", TEMPLATES.iter().map(template)))
        .build(app)
}

fn tiles(app: &App) -> El {
    let c = &app.colors;
    let tile = |(mark, title, line): (Icon, El, &str)| {
        col()
            .px(16.0)
            .gap(6.0)
            .child(icon(mark, 16.0).color(c.text_muted))
            .child(title.font(font::BODY_MEDIUM).color(c.text))
            .child(muted(app, t(app, line, &[])))
    };
    let tiles = [
        (
            Icon::Clock,
            text(t(app, "On schedule", &[])),
            "The task starts at its time as long as the environment is running.",
        ),
        (
            Icon::GitBranch,
            text(t(app, "In its workspace", &[])),
            "A project checkout or a fresh worktree, with the model you chose.",
        ),
        (
            Icon::MessageSquare,
            text(t(app, "As a thread", &[])),
            "It lands in the sidebar as a thread, like any other run.",
        ),
    ];
    let title = t_in(app, "section title", "How a run works", &[]);
    SettingsSection::new(title)
        .plain()
        .row(cards("run-tiles", tiles.into_iter().map(tile)))
        .build(app)
}
