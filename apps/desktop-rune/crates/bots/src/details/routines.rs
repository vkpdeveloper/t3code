//! The morning brief and the routines that write in this bot's chat, each with its switch.

use rune::{El, Tx, col, row, text};
use rune_kit::TimeField;
use serde_json::{Map, Value, json};
use t3_core::App;
use t3_prefs::{Arg, t, t_in, tr};
use t3_store::Id;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Confirm, Icon, MenuItem, confirm, font, menu, motion, switch,
};

use super::{details, details_mut, opens, row_actions, row_button, section, set_saving, small};
use crate::data::{BotRef, ask, bots, change};
use crate::model::{Bot, Task};
use crate::{clock, copy, dialogs, events};

const BRIEF: &str = "morning-brief";
const FIRST_BRIEF: &str = "08:00";

/// What an upsert takes back, besides the fields it is always given.
const RESTORED: [&str; 7] = [
    "threadMode",
    "sendMode",
    "workspaceStrategy",
    "modelSelection",
    "runtimeMode",
    "interactionMode",
    "gateScript",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Last {
    Never,
    Queued,
    Running,
    Succeeded,
    Failed,
}

fn last(task: &Task) -> Last {
    match &*task.last_run_status {
        "succeeded" if task.last_run_queued == Some(true) => Last::Queued,
        "succeeded" if task.last_run_in_progress == Some(true) => Last::Running,
        "succeeded" => Last::Succeeded,
        "running" => Last::Running,
        "failed" => Last::Failed,
        _ => Last::Never,
    }
}

/// The routines of a chat, the next to run first.
fn of_thread<'a>(tasks: &'a [Task], thread: &str) -> Vec<&'a Task> {
    let mut routines: Vec<_> =
        tasks.iter().filter(|task| task.thread_id.as_deref() == Some(thread)).collect();
    routines.sort_by_key(|task| {
        let waits = task.enabled && task.blocked_by_policy.as_ref().is_none_or(Value::is_null);
        let next = task.next_run_at.filter(|_| waits).map(|at| at.0);
        (next.is_none(), next, task.created_at.0)
    });
    routines
}

pub fn view(app: &App, at: &BotRef, bot: &Bot) -> El {
    let machine = bots(app).machines.get(&at.environment);
    let tasks = machine.and_then(|it| it.tasks.as_deref());
    let routines = tasks.map(|tasks| of_thread(tasks, &bot.thread_id));
    let waiting = routines.is_none().then(|| small(app, t(app, "Loading", &[])).role("status"));
    let rows = routines.into_iter().flatten();
    let rows =
        rows.enumerate().map(|(index, task)| motion::list_item(row_of(app, at, task), index));
    let to = at.clone();
    let add = Button::new(t(app, "Add a routine", &[]))
        .key("add")
        .kind(ButtonKind::GhostMuted)
        .lead(Icon::Plus)
        .size(ButtonSize::Xs)
        .on_press(move |app: &mut App, tx: &mut Tx| dialogs::routine::open(app, tx, &to));
    section(app, "routines", t(app, "Routines", &[]), None).child(
        col()
            .w_full()
            .child(col().w_full().child(brief(app, at, bot)).children(rows).children(waiting))
            .child(row().child(add.build(app))),
    )
}

fn save_brief(app: &mut App, tx: &mut Tx, at: &BotRef, time: Option<String>) {
    let zone = clock::zone_at(app, &at.environment);
    let brief = time.map(|time| json!({ "time": time, "timeZone": zone }));
    set_saving(app, tx, BRIEF, true);
    let failed = "Could not save the morning brief";
    change(app, at, "bots.update", json!({ "morningBrief": brief }), failed, |app, tx, _| {
        set_saving(app, tx, BRIEF, false);
    });
}

fn brief(app: &App, at: &BotRef, bot: &Bot) -> El {
    let c = &app.colors;
    let name = t(app, "Morning brief", &[]);
    let field = details(app).brief.as_ref().map(|(_, field)| {
        let to = at.clone();
        let field = TimeField::new(field)
            .key("brief-time")
            .label(t(app, "Morning brief time", &[]))
            .width(Some(76.0))
            .height(28.0)
            .text_style(font::ROW)
            .leading_icon(false)
            .on_edit(|app: &mut App| {
                let brief = &mut details_mut(app).brief;
                &mut brief.get_or_insert_with(|| (String::new(), clock::field(""))).1
            })
            .build(&app.kit);
        row().key("brief-field").child(field).on_focus_within_change(
            move |app: &mut App, within, tx: &mut Tx| {
                let changed = details(app).brief.as_ref().and_then(|(saved, field)| {
                    clock::read(field).filter(|time| !within && time != saved)
                });
                if changed.is_some() {
                    save_brief(app, tx, &to, changed);
                }
            },
        )
    });
    let to = at.clone();
    let on = bot.morning_brief.is_some();
    let toggle = switch(app, BRIEF, &name, on, move |app, on, tx| {
        if !details(app).saving.contains(BRIEF) {
            save_brief(app, tx, &to, on.then(|| FIRST_BRIEF.to_owned()));
        }
    });
    row()
        .key(BRIEF)
        .w_full()
        .min_h(36.0)
        .px(8.0)
        .gap(10.0)
        .items_center()
        .child(text(name.clone()).font(font::ROW).color(c.text).truncate().grow(1.0).shrink())
        .children(field)
        .child(toggle)
}

fn row_of(app: &App, at: &BotRef, task: &Task) -> El {
    let c = &app.colors;
    let busy = details(app).saving.contains(&*task.id);
    let time =
        task.last_run_at.map(|at| tr(app).day_time(at.0, t3_prefs::now_ms())).unwrap_or_default();
    let ran =
        |words: &str| t_in(app, "a routine's last run", words, &[("time", Arg::from(&*time))]);
    let last = last(task);
    let result = match last {
        Last::Never => None,
        Last::Queued => Some(t_in(app, "scheduled task run status", "Queued", &[])),
        Last::Running => Some(t_in(app, "bot run outcome", "Running", &[])),
        Last::Succeeded => Some(ran("Done {time}")),
        Last::Failed => Some(ran("Failed {time}")),
    };
    let when = copy::schedule(app, &task.schedule);
    let detail = [Some(when.clone()), result.clone()];
    let detail = detail.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let titled = |words: &str| t(app, words, &[("title", Arg::from(&*task.title))]);

    let (to, id) = (at.clone(), task.id.clone());
    let toggle = switch(app, "on", &titled("Enable {title}"), task.enabled, move |app, on, tx| {
        if !details(app).saving.contains(&*id) {
            let payload = json!({ "id": id, "enabled": on });
            call(app, tx, &to, &id, "setEnabled", payload, "Could not save it", |_, _, _| {});
        }
    });
    let edit = {
        let (environment, id) = (at.environment.clone(), task.id.clone());
        move |app: &mut App, tx: &mut Tx| t3_workflows::edit(app, tx, &environment, &id)
    };
    let more =
        row_button("more", Icon::Ellipsis, titled("Actions for {title}"), ButtonKind::GhostMuted)
            .disabled(busy)
            .build(app);
    let key = format!("routine-more-{}", task.id);
    let more =
        menu(app, &key, more, |menu| {
            let (to, id) = (at.clone(), task.id.clone());
            let run = MenuItem::new(t(app, "Run now", &[])).icon(Icon::Play).on_select(
                move |app: &mut App, tx: &mut Tx| {
                    let payload = json!({ "id": id });
                    call(app, tx, &to, &id, "runNow", payload, "Could not run it", |_, _, _| {});
                },
            );
            let menu = if task.schedule["type"] == "webhook" { menu } else { menu.item(run) };
            let (to, removed) = (at.clone(), task.clone());
            menu.item(MenuItem::new(t(app, "Edit", &[])).icon(Icon::Pencil).on_select(edit.clone()))
                .item(MenuItem::new(t(app, "Delete", &[])).icon(Icon::Trash2).danger().on_select(
                    move |app: &mut App, tx: &mut Tx| ask_delete(app, tx, &to, &removed),
                ))
        });
    let tint = if last == Last::Failed { c.error } else { c.text_muted };
    let tip = task.last_run_error.clone().unwrap_or_else(|| detail.clone());
    row()
        .key(format!("routine-{}", task.id))
        .w_full()
        .hover_group()
        .min_h(44.0)
        .px(8.0)
        .gap(6.0)
        .items_center()
        .radius(8.0)
        .hover_fill(c.hover())
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(row().child(opens(app, task.title.clone(), font::ROW, c.text, edit)))
                .child(
                    row()
                        .w_full()
                        .help(tip)
                        .child(small(app, when).truncate().shrink())
                        .children(result.is_some().then(|| small(app, " · ".into())))
                        .children(result.map(|it| small(app, it).color(tint).truncate().shrink())),
                ),
        )
        .child(row_actions(&format!("routine-{}", task.id), vec![more]))
        .child(toggle)
}

/// Calls a routine's method, with its row held until the answer.
#[allow(clippy::too_many_arguments)]
fn call(
    app: &mut App,
    tx: &mut Tx,
    at: &BotRef,
    id: &Id,
    method: &str,
    payload: Value,
    failed: &'static str,
    then: impl FnOnce(&mut App, &mut Tx, bool) + Send + 'static,
) {
    set_saving(app, tx, id, true);
    let id = id.clone();
    let method = format!("scheduledTasks.{method}");
    ask(app, &at.environment, &method, payload, failed, move |app, tx, answer| {
        set_saving(app, tx, &id, false);
        then(app, tx, answer.is_some());
    });
}

fn ask_delete(app: &mut App, tx: &mut Tx, at: &BotRef, task: &Task) {
    let (to, removed) = (at.clone(), task.clone());
    let remove = move |app: &mut App, tx: &mut Tx| {
        let payload = json!({ "id": removed.id });
        let failed = "Could not delete the routine";
        let (at, task) = (to.clone(), removed.clone());
        call(app, tx, &to, &removed.id, "delete", payload, failed, move |app, tx, done| {
            if done && task.schedule["type"] != "webhook" {
                offer_back(app, tx, at, &task);
            }
        });
    };
    // Its address cannot be brought back, so this one asks first.
    if task.schedule["type"] == "webhook" {
        let title = [("title", Arg::from(&*task.title))];
        let question = Confirm::new(t(app, "Delete the routine \"{title}\"?", &title))
            .action(t(app, "Delete", &[]))
            .danger()
            .on_confirm(remove);
        confirm(app, tx, question);
    } else {
        remove(app, tx);
    }
}

fn offer_back(app: &mut App, tx: &mut Tx, at: BotRef, task: &Task) {
    let mut fields = Map::new();
    for (key, value) in [
        ("id", json!(task.id)),
        ("title", json!(task.title)),
        ("prompt", json!(task.prompt)),
        ("enabled", json!(task.enabled)),
        ("schedule", task.schedule.clone()),
        ("projectId", json!(task.project_id)),
        ("threadId", json!(task.thread_id)),
    ] {
        fields.insert(key.into(), value);
    }
    for key in RESTORED {
        if let Some(value) = task.rest.get(key) {
            fields.insert(key.into(), value.clone());
        }
    }
    let title = t(app, "Routine deleted", &[]);
    let key = format!("routine-deleted-{}", task.id);
    events::undoable(app, tx, &key, title, move |app, _| {
        let payload = Value::Object(fields.clone());
        let failed = "Could not bring the routine back";
        ask(app, &at.environment, "scheduledTasks.upsert", payload, failed, |_, _, _| {});
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_runs_next_comes_first_and_what_is_off_last() {
        let task = |id: &str, enabled: bool, next: Option<&str>| {
            let task = json!({
                "id": id, "threadId": "chat", "enabled": enabled, "nextRunAt": next,
                "createdAt": "2026-01-01T00:00:00.000Z",
            });
            serde_json::from_value::<Task>(task).unwrap()
        };
        let tasks = [
            task("off", false, Some("2026-01-01T08:00:00.000Z")),
            task("late", true, Some("2026-01-03T08:00:00.000Z")),
            task("soon", true, Some("2026-01-02T08:00:00.000Z")),
        ];
        let ids: Vec<_> = of_thread(&tasks, "chat").iter().map(|task| &*task.id).collect();
        assert_eq!(ids, ["soon", "late", "off"]);
    }
}
