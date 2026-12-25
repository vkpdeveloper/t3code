//! When a task runs: at a time, once, every so often, or when a webhook is called.

use rune::{El, Tx, col, row, text};
use rune_kit::{DateTimeField, DateTimeFieldState, TimeField};
use t3_core::App;
use t3_prefs::{now_ms, t_in, tr};
use t3_ui::{Button, ButtonKind, ButtonSize, FieldSize, Segmented, Select, font, input};

use super::editor::{change, form as form_mut, on_the_clock, save};
use super::fields::{HEIGHT, is_narrow};
use super::form::{Form, Offers, When};
use super::logic::{SHORTEST_INTERVAL, Schedule, Task, iso, next_hour, weekday, zone};
use super::{Scheduled, feed, state, webhook_denial, webhook_fields};
use crate::common::{Load, muted, t};

pub fn view(
    app: &App,
    form: &Form,
    live: Option<&Task>,
    offers: Offers,
    calendar: &mut Vec<El>,
) -> El {
    let c = &app.colors;
    let denial = webhook_denial(app, &form.environment);
    let mut kinds = vec![(When::Fixed, "At a time")];
    if offers.once || form.when == When::Once {
        kinds.push((When::Once, "Once"));
    }
    kinds.push((When::Interval, "Every interval"));
    if denial.is_none() || form.when == When::Webhook {
        kinds.push((When::Webhook, "On webhook"));
    }
    let labels: Vec<_> = kinds.iter().map(|(_, label)| t(app, label, &[])).collect();
    let chosen = kinds.iter().position(|(when, _)| *when == form.when).unwrap_or(0);
    let pick = move |app: &mut App, index: usize, tx: &mut Tx| {
        if let Some((when, _)) = kinds.get(index) {
            pick_when(app, tx, *when);
        }
    };
    let kind = if is_narrow() {
        // Four labels do not fit beside each other here.
        let select = Select::new("task-schedule-select", t(app, "Schedule type", &[]))
            .current(chosen.to_string())
            .fill_width();
        let numbered = labels.iter().enumerate();
        numbered
            .fold(select, |select, (index, label)| select.option(index.to_string(), label))
            .on_change(move |app, index, tx| pick(app, index.parse().unwrap_or(0), tx))
            .build(app)
    } else {
        Segmented::new("task-schedule", &labels, chosen).on_change(pick).build(app)
    };
    let title = text(t(app, "Schedule", &[])).font(font::BODY_MEDIUM).color(c.text);
    let head = row().w_full().gap(8.0).items_center().justify_between().flex_wrap();
    let short = form.task.as_ref().is_some_and(|task| {
        matches!(task.schedule, Schedule::Interval { every_ms } if every_ms < SHORTEST_INTERVAL)
    });
    let short = short.then(|| {
        let line = "This task uses a legacy interval below one minute. Saving updates it to at \
                    least one minute.";
        muted(app, t(app, line, &[]))
    });
    let hidden = form.when == When::Webhook && denial.is_some() && form.enabled;
    let denial = denial.map(|denial| {
        if form.when != When::Webhook {
            return muted(app, denial);
        }
        let line = "{webhookDenial} Switch this task to a time or an interval, or turn it off, to \
                    save it.";
        muted(app, t(app, line, &[("webhookDenial", &denial)]))
    });
    let details = (!hidden).then(|| match form.when {
        When::Fixed => fixed(app, form),
        When::Once => once(app, calendar),
        When::Interval => interval(app, form),
        When::Webhook => webhook_fields::view(app, form, live),
    });
    col()
        .w_full()
        .gap(12.0)
        .children(short.map(|short| short.key("task-short-interval")))
        .child(head.key("task-schedule-head").child(title).child(kind))
        .children(denial.map(|denial| denial.key("task-webhook-denial")))
        .children(details)
}

fn pick_when(app: &mut App, tx: &mut Tx, when: When) {
    if when == When::Once && app.get::<Scheduled>().run_on.is_empty() {
        let at = next_hour(now_ms());
        state(app).run_on = DateTimeFieldState::new(on_the_clock(at));
        change(app, tx, |form| form.saved_run_at = Some(iso(at)));
    }
    change(app, tx, |form| form.set_when(when));
}

/// Whether times read with AM and PM, as they do in the list.
fn twelve_hours(app: &App) -> bool {
    !tr(app).time_of_day("13:00").contains("13")
}

fn fixed(app: &App, form: &Form) -> El {
    /// From Monday, with the day as it is on the wire.
    const DAYS: [(u8, &str, &str); 7] = [
        (1, "Mo", "two-letter Monday"),
        (2, "Tu", "two-letter Tuesday"),
        (3, "We", "two-letter Wednesday"),
        (4, "Th", "two-letter Thursday"),
        (5, "Fr", "two-letter Friday"),
        (6, "Sa", "two-letter Saturday"),
        (0, "Su", "two-letter Sunday"),
    ];
    let c = &app.colors;
    let label = t(app, "Run at", &[]);
    let time = TimeField::new(&app.get::<Scheduled>().time)
        .key("task-time")
        .label(label.clone())
        .height(HEIGHT)
        .hour_12(twelve_hours(app))
        .width(Some(132.0))
        .on_edit(|app: &mut App| &mut app.get_mut::<Scheduled>().time);
    let zone_name = feed(app, &form.environment).and_then(Load::ready);
    let zone_name = zone_name.and_then(|tasks| tasks.time_zone.as_deref()).map(zone);
    let zone_name = zone_name.map(|zone| muted(app, zone));
    let on = "between the run time and the weekday buttons, as in Run at 9:00 on Mon Wed";
    let at = row()
        .gap(8.0)
        .items_center()
        .child(text(label).font(font::BODY).color(c.text))
        .child(time.build(&app.kit))
        .children(zone_name)
        .child(muted(app, t_in(app, on, "on", &[])));
    let day = |(day, short, context): (u8, &str, &str)| {
        let on = form.weekdays[usize::from(day)];
        Button::new(t_in(app, context, short, &[]))
            .key(format!("task-day-{day}"))
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Xs)
            .pressed(on)
            .tooltip(weekday(app, day))
            .on_press(move |app, tx| change(app, tx, |form| form.toggle_day(day.into())))
            .build(app)
    };
    let days = row()
        .gap(4.0)
        .role("group")
        .label(t(app, "Days to run", &[]))
        .children(DAYS.into_iter().map(day));
    row().key("task-fixed").w_full().gap(12.0).items_center().flex_wrap().child(at).child(days)
}

fn once(app: &App, calendar: &mut Vec<El>) -> El {
    let label = t_in(app, "a date and time", "Run on", &[]);
    let run_on = DateTimeField::new(&app.get::<Scheduled>().run_on)
        .key("task-run-on")
        .label(label.clone())
        .height(HEIGHT)
        .hour_12(twelve_hours(app))
        .width(Some(240.0))
        .on_edit(|app: &mut App| &mut app.get_mut::<Scheduled>().run_on);
    row()
        .key("task-once")
        .gap(8.0)
        .items_center()
        .child(text(label).font(font::BODY).color(app.colors.text))
        .child(run_on.build_with_picker(&app.kit, calendar))
}

fn interval(app: &App, form: &Form) -> El {
    let label = t(app, "Run every", &[]);
    let minutes = input(&form.minutes, label.clone(), FieldSize::Md)
        .on_edit_opt(|app: &mut App| form_mut(app).map(|form| &mut form.minutes))
        .on_submit(save)
        .build(&app.kit)
        .key("task-minutes");
    let one = form.minutes.text.trim().parse::<f64>() == Ok(1.0);
    let unit = "{count, plural, one {minute} other {minutes}}";
    let unit = t3_prefs::t(app, unit, &[("count", if one { 1 } else { 2 }.into())]);
    row()
        .key("task-interval")
        .gap(8.0)
        .items_center()
        .child(text(label).font(font::BODY).color(app.colors.text))
        .child(row().w(96.0).child(minutes))
        .child(muted(app, unit))
}
