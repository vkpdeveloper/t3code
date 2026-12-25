//! Scheduled tasks that write to this thread.

use rune::{Color, El, ScrollFade, ScrollSpec, Side, Tx, col, el, row, text};
use serde_json::{Value, json};
use t3_core::{App, Route, ThreadRef, intent};
use t3_prefs::{now_ms, parse_time, t, t_in, tr};
use t3_ui::{Button, Icon, Toast, Toggle, font, motion, status_dot, toast};

use crate::feed::{Schedule, Task};
use crate::row::{action, lines, mark, section};
use crate::state::{begin, finish, is_busy, state};

pub(crate) fn section_of(app: &App, thread: &ThreadRef) -> Option<El> {
    let live = &state(app).live;
    let is_here = |task: &&Task| task.thread_id.as_deref() == Some(&*thread.thread);
    let tasks: Vec<_> = live.tasks.iter().filter(is_here).collect();
    if tasks.is_empty() && live.tasks_error.is_none() {
        return None;
    }
    let manage = settings_button(
        "automations-manage",
        Icon::Settings2,
        t(app, "Manage scheduled tasks", &[]),
    )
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

fn settings_button(key: impl Into<String>, glyph: Icon, label: String) -> Button {
    action(key, glyph, label).on_press(|app, tx| {
        app.emit(tx, intent::Navigate(Route::Settings("scheduled-tasks")));
    })
}

/// How the last run went, counting one that waits or goes on after an older one ended well.
fn status(task: &Task) -> &str {
    match task.last_run_status.as_str() {
        "succeeded" if task.last_run_queued == Some(true) => "queued",
        "succeeded" if task.last_run_in_progress == Some(true) => "running",
        status => status,
    }
}

fn line(app: &App, thread: &ThreadRef, task: &Task) -> El {
    let c = &app.colors;
    let color = match status(task) {
        "running" => c.accent,
        "queued" => c.attention,
        "succeeded" => c.success,
        "failed" => c.error,
        _ => c.text_faint,
    };
    let busy_with = "automation";
    let is_waiting = is_busy(app, busy_with);
    let schedule = schedule_line(app, task, now_ms());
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
    let edit = settings_button(
        format!("automation-{}-edit", task.id),
        Icon::Pencil,
        t3_prefs::t!(app, "Edit {title}", title = title()),
    )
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
    let run = (task.schedule.kind != "webhook").then(|| {
        action(
            format!("automation-{}-run", task.id),
            Icon::Play,
            t3_prefs::t!(app, "Run {title} now", title = title()),
        )
        .tooltip(t(app, "Run now", &[]))
        .disabled(is_waiting || status(task) == "running")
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

fn schedule_line(app: &App, task: &Task, now: i64) -> String {
    let next = task.next_run_at.as_deref().and_then(parse_time).filter(|at| *at > now);
    let after = if let Some(why) = &task.blocked_by_policy {
        Some(why.clone())
    } else if !task.enabled {
        Some(t_in(app, "automation state", "paused", &[]))
    } else {
        next.map(|at| t3_prefs::t!(app, "next {time}", time = tr(app).upcoming(at, now)))
    };
    std::iter::once(schedule(app, &task.schedule)).chain(after).collect::<Vec<_>>().join(" · ")
}

fn schedule(app: &App, schedule: &Schedule) -> String {
    let format = tr(app);
    match schedule.kind.as_str() {
        "webhook" => t(app, "On webhook", &[]),
        "once" => {
            let at = schedule.run_at.as_deref().and_then(parse_time);
            let time = at.map(|at| format.date_time(at)).unwrap_or_default();
            t3_prefs::t!(app, "Once, {time}", time = time)
        }
        "interval" => {
            let parts = interval(schedule.every_ms.unwrap_or_default());
            if let [(1, unit)] = parts[..] {
                return t(app, unit.every, &[]);
            }
            let parts = parts.iter().map(|(count, unit)| match count {
                1 => t(app, unit.one, &[]),
                _ => t(app, unit.many, &[("count", t3_prefs::Arg::Int(*count))]),
            });
            t3_prefs::t!(app, "Every {interval}", interval = parts.collect::<Vec<_>>().join(" "))
        }
        _ => {
            let time = format.time_of_day(schedule.time_of_day.as_deref().unwrap_or_default());
            match days(schedule.weekdays.as_deref().unwrap_or_default()) {
                Days::Every => t3_prefs::t!(app, "Daily at {time}", time = time),
                Days::Weekdays => t3_prefs::t!(app, "Weekdays at {time}", time = time),
                Days::Some(days) => {
                    let names = days.into_iter().map(|day| t(app, WEEK[usize::from(day)], &[]));
                    let names = names.collect::<Vec<_>>().join(", ");
                    t3_prefs::t!(app, "{days} at {time}", days = names, time = time)
                }
            }
        }
    }
}

const WEEK: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

#[derive(Debug, PartialEq)]
enum Days {
    Every,
    Weekdays,
    Some(Vec<u8>),
}

fn days(chosen: &[u8]) -> Days {
    let days: Vec<u8> = (0..7).filter(|day| chosen.contains(day)).collect();
    match days[..] {
        [] | [0, 1, 2, 3, 4, 5, 6] => Days::Every,
        [1, 2, 3, 4, 5] => Days::Weekdays,
        _ => Days::Some(days),
    }
}

#[derive(Debug, PartialEq)]
struct Unit {
    ms: i64,
    every: &'static str,
    one: &'static str,
    many: &'static str,
}

const fn unit(ms: i64, every: &'static str, one: &'static str, many: &'static str) -> Unit {
    Unit { ms, every, one, many }
}

static UNITS: [Unit; 6] = [
    unit(604_800_000, "Every week", "1 week", "{count} weeks"),
    unit(86_400_000, "Every day", "1 day", "{count} days"),
    unit(3_600_000, "Every hour", "1 hour", "{count} hours"),
    unit(60_000, "Every minute", "1 minute", "{count} minutes"),
    unit(1000, "Every second", "1 second", "{count} seconds"),
    unit(1, "Every millisecond", "1 millisecond", "{count} milliseconds"),
];

fn interval(every: i64) -> Vec<(i64, &'static Unit)> {
    let mut left = every.max(0);
    let mut parts = Vec::new();
    for unit in &UNITS {
        if left >= unit.ms {
            parts.push((left / unit.ms, unit));
            left %= unit.ms;
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intervals_name_every_unit_they_need() {
        let read = |ms| interval(ms).iter().map(|(n, it)| (*n, it.one)).collect::<Vec<_>>();
        assert_eq!(read(3_600_000), [(1, "1 hour")]);
        assert_eq!(read(9_000_000), [(2, "1 hour"), (30, "1 minute")]);
    }

    #[test]
    fn a_whole_week_and_a_working_week_have_their_own_words() {
        assert_eq!(days(&[]), Days::Every);
        assert_eq!(days(&[5, 4, 3, 2, 1, 1]), Days::Weekdays);
        assert_eq!(days(&[2, 1]), Days::Some(vec![1, 2]));
    }
}
