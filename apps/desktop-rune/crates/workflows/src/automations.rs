//! The Automations page: what runs in the next day, then every machine's automations.

use std::sync::Arc;
use std::time::Duration;

use rune::{Color, Cx, El, Tx, col, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, EnvironmentId, Route, ThreadRef};
use t3_prefs::{next_ago_change, now_ms, server, t, t_in, tr};
use t3_store::Store;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Empty, Icon, Menu, MenuItem, Toggle, context_menu, font, icon,
    machine_icon, menu, motion, status_dot,
};

use crate::automation::{
    Automation, AutomationList, Automations, LastRun, ThreadMode, can_operate, delete, follow,
    run_now, set_enabled,
};
use crate::common::{environments, is_connected, machine_kind, page_header, scroller};
use crate::deliveries::open_deliveries;
use crate::editor;
use crate::schedule::relative_run;

const DAY: i64 = 24 * 60 * 60_000;
const HOUR: i64 = 60 * 60_000;
/// The widest a label under the day's track gets.
const LABEL: f32 = 150.0;
const UPCOMING: &str = "upcoming";
/// Where the words of a line and of the page's title start.
const PAD: f32 = 20.0;
/// Under this width the next run stands with the schedule, not in a column.
const COLUMNS: f32 = 720.0;

pub fn page(app: &App, cx: &mut Cx<App>) -> El {
    let state = app.get::<Automations>();
    state.visit.begin(app, follow);
    let now = now_ms();
    let machines = environments(app);
    let tasks: Vec<_> = machines
        .iter()
        .filter(|(id, _)| is_connected(app, id))
        .filter_map(|(id, _)| state.list(id))
        .flat_map(|list| &list.tasks)
        .collect();
    tick(app, &tasks, now);

    let on = tasks.iter().filter(|task| task.enabled).count();
    let paused = tasks.len() - on;
    let count = (!tasks.is_empty()).then(|| {
        let label = if paused > 0 {
            t(app, "{on} on · {paused} paused", &[("on", on.into()), ("paused", paused.into())])
        } else {
            t_in(app, "count of enabled automations", "{on} on", &[("on", on.into())])
        };
        text(label).font(font::SMALL).color(app.colors.text_muted)
    });
    let title = t_in(app, "page title, list of scheduled and webhook tasks", "Automations", &[]);
    let can_create = machines.iter().any(|(id, _)| can_operate(app, id));
    let add = Button::new(t(app, "New automation", &[]))
        .key("new")
        .lead(Icon::Plus)
        .primary()
        .size(ButtonSize::Sm)
        .disabled(!can_create)
        .on_press(|app, tx| editor::create(app, tx, None))
        .build(app);
    let header = page_header(app, cx, &title).children(count).child(row().grow(1.0)).child(add);

    let width = cx.layout_with(UPCOMING, |[_, _, width, _]| width).unwrap_or(900.0);
    let is_new = tasks.is_empty()
        && machines.iter().all(|(id, _)| {
            let list = state.list(id).filter(|list| list.loaded && list.error.is_none());
            is_connected(app, id) && list.is_some()
        });
    let body = if machines.is_empty() {
        col().w_full().grow(1.0).center().child(
            Empty::new(t(app, "No machines connected", &[]))
                .description(t(app, "Connect a machine to run automations on it.", &[]))
                .icon(Icon::Clock)
                .build(app),
        )
    } else if is_new {
        let about = "Run a prompt automatically on an interval, at a fixed time, once at a set date, or when a webhook is called.";
        col().w_full().grow(1.0).center().child(
            Empty::new(t(app, "No automations yet", &[]))
                .description(t(app, about, &[]))
                .icon(Icon::Repeat)
                .action(
                    Button::new(t(app, "New automation", &[]))
                        .key("first")
                        .disabled(!can_create)
                        .on_press(|app, tx| editor::create(app, tx, None)),
                )
                .build(app),
        )
    } else {
        let columns = width >= COLUMNS;
        let groups = machines.iter().map(|(id, environment)| {
            group(app, id, &environment.label, state.list(id), columns, now)
        });
        let content = col()
            .w_full()
            .pt(4.0)
            .pb(40.0)
            .gap(20.0)
            .child(upcoming(app, &tasks, now, width))
            .children(groups);
        scroller("automations").child(content)
    };
    col().w_full().h_full().min_h(0.0).fill(app.colors.canvas).child(header).child(body)
}

/// Asks to be drawn again when the first of the times on the page reads differently.
fn tick(app: &App, tasks: &[&Arc<Automation>], now: i64) {
    let minute = 60_000 - now.rem_euclid(60_000);
    let shown = tasks.iter().filter_map(|task| task.next_run());
    let next = shown.map(|at| (next_ago_change(at, now) - now).max(1_000)).min();
    let delay = next.unwrap_or(minute).min(minute).max(1_000);
    let delay = Duration::from_millis(delay.unsigned_abs());
    app.get::<Automations>().clock.tick(app, delay, |app| &app.get::<Automations>().clock);
}

struct Stop {
    /// Where on the track, from 0 to 1.
    share: f32,
    at: i64,
    titles: Vec<String>,
}

/// How far a stop's label reaches to its left and right. Near an end it hangs inward, so the page
/// never clips it.
fn reach(share: f32) -> (f32, f32) {
    match share {
        ..0.1 => (0.0, LABEL),
        0.9.. => (LABEL, 0.0),
        _ => (LABEL / 2.0, LABEL / 2.0),
    }
}

/// One stop per upcoming run on a track `width` wide. Runs whose labels would touch are merged
/// into the earliest.
fn stops(tasks: &[&Arc<Automation>], now: i64, width: f32) -> Vec<Stop> {
    let due = |task: &&&Arc<Automation>| task.enabled && task.blocked_by_policy.is_none();
    let mut runs: Vec<_> = tasks
        .iter()
        .filter(due)
        .filter_map(|task| Some((task.next_run()?, task.title.clone())))
        .filter(|(at, _)| (0..=DAY).contains(&(at - now)))
        .collect();
    runs.sort_by_key(|(at, _)| *at);
    let mut stops: Vec<Stop> = Vec::new();
    for (at, title) in runs {
        let share = (at - now) as f32 / DAY as f32;
        let touches = |last: &&mut Stop| {
            (share - last.share) * width < reach(last.share).1 + reach(share).0 + 8.0
        };
        match stops.last_mut().filter(touches) {
            Some(last) => last.titles.push(title),
            None => stops.push(Stop { share, at, titles: vec![title] }),
        }
    }
    stops
}

fn upcoming(app: &App, tasks: &[&Arc<Automation>], now: i64, width: f32) -> El {
    let c = &app.colors;
    let tr = tr(app);
    let now_at = t(app, "now {time}", &[("time", tr.time(now).into())]);
    let title = text(t(app, "Next 24 hours", &[])).font(font::SMALL_MEDIUM).color(c.text_muted);
    let head = row()
        .w_full()
        .justify_between()
        .child(title)
        .child(text(now_at).font(font::SMALL).color(c.text_faint));
    let stops = stops(tasks, now, width - 2.0 * PAD);
    let track = if stops.is_empty() {
        let line = text(t(app, "Nothing is due to run.", &[])).font(font::SMALL);
        row().key("none").pt(12.0).child(line.color(c.text_faint))
    } else {
        let mut line = row().w_full().absolute(0.0, 5.0);
        let mut from = 0.0;
        for stop in &stops {
            line = line.child(row().flex_basis(0.0).grow(stop.share - from));
            from = stop.share;
            line = line.child(stop_mark(app, stop, now));
        }
        line = line.child(row().flex_basis(0.0).grow((1.0 - from).max(0.0001)));
        let rail = row().w_full().h(1.0).fill(c.border).absolute(0.0, 9.0);
        let start = row().size(2.0, 11.0).radius(1.0).fill(c.accent).absolute(0.0, 4.0);
        col().key("track").w_full().h(60.0).mt(8.0).child(rail).child(start).child(line)
    };
    col().key(UPCOMING).w_full().px(PAD).child(head).child(track)
}

/// A dot with its label under it. It takes no width, so the gaps on both sides are the times.
fn stop_mark(app: &App, stop: &Stop, now: i64) -> El {
    let c = &app.colors;
    let tr = tr(app);
    let when =
        if stop.at - now < HOUR { relative_run(&tr, Some(stop.at), now) } else { tr.time(stop.at) };
    let more = (stop.titles.len() > 1)
        .then(|| text(format!("+{}", stop.titles.len() - 1)).font(font::SMALL).color(c.text_muted));
    let title = text(stop.titles[0].clone()).font(font::SMALL).color(c.text).truncate();
    let title = row().max_w(LABEL).gap(4.0).child(title).children(more);
    let label = col()
        .gap(3.0)
        .child(title.help(stop.titles.join("\n")))
        .child(text(when).font(font::SMALL).color(c.text_faint));
    let dot = row().size(9.0, 9.0).radius(4.5).fill(c.accent).flex_basis(9.0);
    let (mark, label) = match reach(stop.share) {
        (0.0, _) => (col().items_start(), label.items_start()),
        (_, 0.0) => (col().items_end(), label.items_end()),
        _ => (col().items_center(), label.items_center()),
    };
    mark.key(format!("stop-{}", stop.titles[0]))
        .w(0.0)
        .gap(5.0)
        .animate_layout()
        .child(dot)
        .child(label)
}

fn group(
    app: &App,
    environment: &EnvironmentId,
    label: &str,
    list: Option<&AutomationList>,
    columns: bool,
    now: i64,
) -> El {
    let c = &app.colors;
    let connected = is_connected(app, environment);
    let here = server::primary_environment(app).as_ref() == Some(environment);
    let here =
        here.then(|| text(t(app, "this machine", &[])).font(font::SMALL).color(c.text_faint));
    let state = if connected {
        row().label(t(app, "Connected", &[])).help(t(app, "Connected", &[]))
    } else {
        let words = text(t(app, "Disconnected", &[])).font(font::SMALL).color(c.text_faint);
        row().gap(6.0).items_center().child(words)
    };
    let dot = status_dot(if connected { c.success } else { c.text_faint }, 6.0);
    let head = row()
        .w_full()
        .h(32.0)
        .px(PAD)
        .gap(8.0)
        .items_center()
        .child(machine_icon(app, machine_kind(app, environment), 14.0))
        .child(text(label).font(font::SMALL_MEDIUM).color(c.text_muted).truncate().shrink())
        .children(here)
        .child(state.child(dot));
    let note = |line: String, color| {
        let line = text(line).font(font::ROW).color(color).wrap();
        row().key("note").w_full().px(PAD).py(8.0).child(line)
    };
    let body = col().w_full().px(8.0);
    let body = match list {
        _ if !connected => None,
        Some(AutomationList { error: Some(error), .. }) => Some(note(error.clone(), c.error)),
        Some(list) if list.loaded && list.tasks.is_empty() => {
            Some(note(t(app, "No automations on this machine.", &[]), c.text_faint))
        }
        Some(list) if list.loaded => {
            let zone = list.zone.as_deref();
            let tasks = list.tasks.iter().enumerate();
            Some(body.children(tasks.map(|(index, task)| {
                motion::list_item(line(app, environment, task, zone, columns, now), index)
            })))
        }
        _ => Some(note(t(app, "Loading automations…", &[]), c.text_faint)),
    };
    col().key(format!("machine-{environment}")).w_full().gap(2.0).child(head).children(body)
}

fn line(
    app: &App,
    environment: &EnvironmentId,
    task: &Arc<Automation>,
    zone: Option<&str>,
    columns: bool,
    now: i64,
) -> El {
    let c = &app.colors;
    let blocked = !can_operate(app, environment)
        || app
            .get::<Automations>()
            .list(environment)
            .is_some_and(|list| list.busy.contains(&task.id));
    let title = &task.title;
    let small = |line: String, color| text(line).font(font::SMALL).color(color);
    let (at, id) = (environment.clone(), task.id.clone());
    let toggle = Toggle::new(
        format!("automation-on-{environment}-{id}"),
        t(app, "Enable {title}", &[("title", title.into())]),
        task.enabled,
    )
    .hide_label()
    .disabled(blocked)
    .on_change(move |app, on, tx| set_enabled(app, tx, &at, &id, on))
    .switch(app);

    let webhook = task.schedule.is_webhook();
    let live = task.enabled && task.blocked_by_policy.is_none();
    let status = match (&task.blocked_by_policy, task.next_run()) {
        (Some(why), _) => why.clone(),
        _ if !task.enabled => t(app, "Paused", &[]),
        _ if webhook => t(app, "Listening", &[]),
        (None, Some(at)) => {
            let when = relative_run(&tr(app), Some(at), now);
            t(app, "Next run {when}", &[("when", when.into())])
        }
        (None, None) => t(app, "Not scheduled", &[]),
    };
    let status = small(status.clone(), if live { c.text_muted } else { c.text_faint })
        .help_when_truncated(status);
    let dot = || small("·".into(), c.text_faint);
    let mut facts = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(small(task.schedule_label(app, zone), c.text_muted).truncate().shrink());
    if let Some(thread) =
        task.thread_id.as_ref().filter(|_| task.thread_mode() != ThreadMode::NewThread)
    {
        let thread = ThreadRef { environment: environment.clone(), thread: thread.clone() };
        facts = facts.child(dot()).child(thread_link(app, thread));
    }
    if let Some(why) = &task.last_run_error {
        let why_line = small(why.clone(), c.error).truncate().shrink();
        facts = facts.child(dot()).child(why_line.help(why.clone()));
    }
    let status = if columns {
        Some(row().w(160.0).child(status.truncate().shrink()))
    } else {
        facts = facts.child(dot()).child(status.truncate().shrink());
        None
    };
    let name = text(title).font(font::ROW_MEDIUM).color(if live { c.text } else { c.text_muted });
    let prompt = text(first_line(&task.prompt))
        .font(font::SMALL)
        .color(c.text_faint)
        .truncate()
        .help_when_truncated(task.prompt.clone());
    let about = col()
        .grow(1.0)
        .w(0.0)
        .gap(2.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(name.truncate().max_w(360.0).shrink())
                .child(row().grow(1.0).flex_basis(0.0).min_w(0.0).child(prompt.shrink())),
        )
        .child(facts);
    let key = format!("automation-{environment}-{}", task.id);
    let mark = if webhook { Icon::Webhook } else { Icon::Repeat };
    let line = row()
        .key(key.clone())
        .w_full()
        .h(52.0)
        .px(12.0)
        .gap(12.0)
        .items_center()
        .radius(8.0)
        .child(icon(mark, 16.0).color(if live { c.text_muted } else { c.text_faint }))
        .child(about)
        .children(status)
        .child(last_run(app, task))
        .child(actions(app, environment, task, blocked))
        .child(toggle);
    if blocked {
        return line;
    }
    let (at, id) = (environment.clone(), task.id.clone());
    let line = line
        .hover_fill(c.hover())
        .role("button")
        .label(title.clone())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| editor::edit(app, tx, &at, &id));
    context_menu(app, &format!("{key}-at"), line, |menu| choices(app, environment, task, menu))
}

fn first_line(prompt: &str) -> String {
    prompt.split_whitespace().take(60).collect::<Vec<_>>().join(" ")
}

fn thread_link(app: &App, thread: ThreadRef) -> El {
    let known = app.get::<Store>().thread(&thread);
    let title =
        known.map(|thread| thread.title.trim().to_owned()).filter(|title| !title.is_empty());
    let title = title.unwrap_or_else(|| t(app, "Open thread", &[]));
    row()
        .key("thread")
        .max_w(192.0)
        .shrink()
        .hover_group()
        .role("link")
        .label(title.clone())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 1.0, app.colors.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.emit(tx, Navigate(Route::Thread(thread.clone())));
        })
        .child(text(title).font(font::SMALL).color(app.colors.link).truncate())
}

/// How the last run went, in a column of its own.
pub fn last_run(app: &App, task: &Automation) -> El {
    const CONTEXT: &str = "scheduled task run status";
    let c = &app.colors;
    let run = task.last_run();
    let said = |mark, label, color: Color| (Some((mark, color)), label);
    let (mark, label) = match run {
        LastRun::Never => (None, t(app, "Never run", &[])),
        LastRun::Queued => said(Icon::Clock, t_in(app, CONTEXT, "Queued", &[]), c.text_muted),
        LastRun::Running => said(Icon::CircleDot, t_in(app, CONTEXT, "Running", &[]), c.link),
        LastRun::Succeeded => said(Icon::CircleCheck, t(app, "Succeeded", &[]), c.success),
        LastRun::Failed => said(Icon::CircleX, t_in(app, CONTEXT, "Failed", &[]), c.error),
    };
    let color = if run == LastRun::Failed { c.error } else { c.text_muted };
    let shown = row()
        .key(format!("run-{run:?}"))
        .gap(6.0)
        .items_center()
        .children(mark.map(|(mark, color)| icon(mark, 14.0).color(color)))
        .child(text(label).font(font::SMALL).color(if mark.is_none() {
            c.text_faint
        } else {
            color
        }));
    row().w(96.0).child(shown.transition(motion::pop()))
}

fn actions(app: &App, environment: &EnvironmentId, task: &Automation, blocked: bool) -> El {
    let label = t(app, "Actions for {title}", &[("title", (&task.title).into())]);
    let key = format!("automation-menu-{environment}-{}", task.id);
    let trigger = Button::icon(Icon::Ellipsis, label)
        .key(format!("{key}-trigger"))
        .disabled(blocked)
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .build(app);
    if blocked {
        return trigger;
    }
    menu(app, &key, trigger, |menu| choices(app, environment, task, menu))
}

fn choices(app: &App, environment: &EnvironmentId, task: &Automation, menu: Menu) -> Menu {
    let target = || (environment.clone(), task.id.clone());
    let (at, id) = target();
    let edit = MenuItem::new(t(app, "Edit", &[]))
        .icon(Icon::Pencil)
        .on_select(move |app, tx| editor::edit(app, tx, &at, &id));
    let (at, id) = target();
    let second = if task.schedule.is_webhook() {
        MenuItem::new(t(app, "Deliveries", &[]))
            .icon(Icon::Inbox)
            .on_select(move |app, tx| open_deliveries(app, tx, &at, &id))
    } else {
        MenuItem::new(t(app, "Run now", &[]))
            .icon(Icon::Play)
            .on_select(move |app, tx| run_now(app, tx, &at, &id))
    };
    let (at, id) = target();
    let remove = MenuItem::new(t_in(app, "verb, delete the scheduled task", "Delete", &[]))
        .icon(Icon::Trash2)
        .danger()
        .on_select(move |app, tx| delete(app, tx, &at, &id));
    menu.item(edit).item(second).separator().item(remove)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn task(title: &str, at: i64, enabled: bool) -> Arc<Automation> {
        let task = json!({
            "id": title, "title": title, "prompt": "Go", "enabled": enabled,
            "schedule": { "type": "interval", "everyMs": 3_600_000 },
            "projectId": "p", "workspaceStrategy": { "type": "root" },
            "modelSelection": { "instanceId": "codex", "model": "gpt" },
            "runtimeMode": "full-access", "interactionMode": "default",
            "nextRunAt": t3_store::Timestamp(at).to_iso(),
        });
        Arc::new(serde_json::from_value(task).unwrap())
    }

    #[test]
    fn close_runs_share_a_stop_and_far_or_paused_ones_have_none() {
        let tasks = [
            task("later", 9 * HOUR, true),
            task("soon", HOUR, true),
            task("with soon", 3 * HOUR, true),
            task("paused", 5 * HOUR, false),
            task("tomorrow", 25 * HOUR, true),
            task("past", -HOUR, true),
        ];
        let stops = stops(&tasks.iter().collect::<Vec<_>>(), 0, 1_000.0);
        let titles: Vec<_> = stops.iter().map(|stop| stop.titles.join("+")).collect();
        assert_eq!(titles, ["soon+with soon", "later"]);
    }
}
