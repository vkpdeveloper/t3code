//! Scheduled tasks that write to this thread.

use rune::{Color, El, ScrollFade, ScrollSpec, Side, Tx, col, el, row, text};
use serde_json::{Value, json};
use t3_core::{App, Route, ThreadRef, intent};
use t3_prefs::{now_ms, t, t_in, tr};
use t3_ui::{Icon, Toast, Toggle, font, motion, status_dot, toast};
use t3_workflows::{Automation, Automations, LastRun};

use crate::row::{action, lines, mark, section};
use crate::state::{begin, finish, is_busy, state};

pub(crate) fn section_of(app: &App, thread: &ThreadRef) -> Option<El> {
    let live = &state(app).live;
    let list = app.try_get::<Automations>()?.list(&thread.environment);
    let tasks: Vec<_> = list
        .into_iter()
        .flat_map(|list| &list.tasks)
        .filter(|task| task.thread_id.as_deref() == Some(&*thread.thread))
        .collect();
    if tasks.is_empty() && live.tasks_error.is_none() {
        return None;
    }
    let manage =
        action("automations-manage", Icon::Settings2, t(app, "Manage scheduled tasks", &[]))
            .on_press(|app, tx| app.emit(tx, intent::Navigate(Route::Settings("scheduled-tasks"))))
            .tooltip(t(app, "Manage scheduled tasks", &[]))
            .build(app);
    let list = col()
        .key("thread-details-automations")
        .w_full()
        .max_h(216.0)
        .scroll(ScrollSpec::default())
        .scroll_fade(ScrollFade::strength(16.0))
        .children(tasks.into_iter().map(|task| line(app, thread, task)));
    let error = live.tasks_error.as_ref().map(|error| {
        let words = t3_prefs::t!(app, "Could not load automations: {error}", error = error.clone());
        let words = text(words).font(font::TINY).color(app.colors.error).wrap();
        row().w_full().px(10.0).py(6.0).child(words)
    });
    let body = std::iter::once(list).chain(error).collect();
    Some(section(app, &t(app, "Automations", &[]), vec![manage], body))
}

fn line(app: &App, thread: &ThreadRef, task: &Automation) -> El {
    let c = &app.colors;
    let color = match task.last_run() {
        LastRun::Running => c.accent,
        LastRun::Queued => c.attention,
        LastRun::Succeeded => c.success,
        LastRun::Failed => c.error,
        LastRun::Never => c.text_faint,
    };
    let busy_with = "automation";
    let is_waiting = is_busy(app, busy_with);
    let schedule = schedule_line(app, thread, task, now_ms());
    let words = col()
        .min_w(0.0)
        .shrink()
        .grow(1.0)
        .gap(2.0)
        .help(lines([Some(task.title.clone()), Some(schedule.clone())]))
        .help_side(Side::Left)
        .child(text(task.title.clone()).font(font::ROW_MEDIUM).color(c.text_prose).truncate())
        .child(text(schedule).font(font::TINY).color(c.text_muted).truncate());

    let title = || task.title.clone();
    let environment = thread.environment.clone();
    let id = task.id.clone();
    let edit = action(
        format!("automation-{}-edit", task.id),
        Icon::Pencil,
        t3_prefs::t!(app, "Edit {title}", title = title()),
    )
    .on_press(move |app, tx| t3_workflows::edit(app, tx, &environment, &id))
    .tooltip(t(app, "Edit automation", &[]))
    .build(app);
    let request = |method: &'static str, payload: Value, failed: &'static str| {
        let environment = thread.environment.clone();
        move |app: &mut App, tx: &mut Tx| {
            if !begin(app, tx, busy_with) {
                return;
            }
            app.call(&environment, method, payload.clone(), move |app, tx, done| {
                finish(app, tx, busy_with);
                if let Err(error) = done {
                    let title = t(app, failed, &[]);
                    toast(app, tx, Toast::error(title).description(error.to_string()));
                }
            });
        }
    };
    // A webhook task only runs on a request to its address.
    let run = (!task.schedule.is_webhook()).then(|| {
        action(
            format!("automation-{}-run", task.id),
            Icon::Play,
            t3_prefs::t!(app, "Run {title} now", title = title()),
        )
        .tooltip(t(app, "Run now", &[]))
        .disabled(is_waiting || task.last_run() == LastRun::Running)
        .on_press(request(
            "scheduledTasks.runNow",
            json!({ "id": task.id }),
            "Could not run automation",
        ))
        .build(app)
    });
    let label = if task.enabled {
        t3_prefs::t!(app, "Pause {title}", title = title())
    } else {
        t3_prefs::t!(app, "Resume {title}", title = title())
    };
    let set = request(
        "scheduledTasks.setEnabled",
        json!({ "id": task.id, "enabled": !task.enabled }),
        "Could not update automation",
    );
    let switch = Toggle::new(format!("automation-{}-on", task.id), label, task.enabled)
        .hide_label()
        .disabled(is_waiting)
        .on_change(move |app, _, tx| set(app, tx))
        .switch(app);
    let key = format!("automation-{}", task.id);
    let tools = row().px(4.0).items_center().fill(c.overlay).child(edit).children(run);
    row()
        .key(key.clone())
        .hover_group()
        .w_full()
        .px(10.0)
        .py(6.0)
        .gap(6.0)
        .items_center()
        .child(clock(app, color))
        .child(words.pl(4.0).child(motion::reveal_on_hover(tools, key).pin(
            None,
            Some(0.0),
            Some(0.0),
            Some(0.0),
        )))
        .child(switch)
}

fn clock(app: &App, color: Color) -> El {
    el().size(16.0, 16.0)
        .child(mark(app, Icon::CalendarClock))
        .child(el().absolute(12.0, -3.0).child(status_dot(color, 6.0)))
}

fn schedule_line(app: &App, thread: &ThreadRef, task: &Automation, now: i64) -> String {
    let next = task.next_run().filter(|at| *at > now);
    let after = if let Some(why) = &task.blocked_by_policy {
        Some(why.clone())
    } else if !task.enabled {
        Some(t_in(app, "automation state", "paused", &[]))
    } else {
        next.map(|at| t3_prefs::t!(app, "next {time}", time = tr(app).upcoming(at, now)))
    };
    let zone =
        app.get::<Automations>().list(&thread.environment).and_then(|list| list.zone.as_deref());
    std::iter::once(task.schedule_label(app, zone)).chain(after).collect::<Vec<_>>().join(" · ")
}
