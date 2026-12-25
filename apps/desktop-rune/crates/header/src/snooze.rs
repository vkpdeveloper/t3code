//! When a snoozed thread comes back: the choices in the menu and the dialog for any other time.

use rune::{El, LocalTime, TextEdit, Tx, col, row};
use rune_kit::{
    DatePicker, DatePickerState, DateValue, Placement, TimeField, TimeFieldState, TimeValue,
};
use t3_core::{App, ThreadRef};
use t3_prefs::server::{self, SnoozeDay, SnoozePreset};
use t3_prefs::{now_ms, t, t_in, tr};
use t3_store::Timestamp;
use t3_ui::{
    Button, ButtonKind, Dialog, FieldSize, Icon, Popover, Segmented, Select, input, labelled,
};

use crate::{Header, thread_menu};

const DIALOG: &str = "header-snooze";
const CALENDAR: &str = "header-snooze-date";
const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60;
/// 9999-12-31T23:59:59Z, which the server and every client read as "until woken by hand".
const INDEFINITE: Timestamp = Timestamp(253_402_300_799_000);

/// A time of day here, `ahead` days after the day of `now`. None where the clocks skip it.
fn local_time(now: i64, ahead: i64, hour: u32, minute: u32) -> Option<i64> {
    let from = LocalTime::at(now);
    let midnight = (now + i64::from(from.offset) * 1000).div_euclid(DAY * MINUTE) * DAY * MINUTE;
    let wall = midnight + (ahead * DAY + i64::from(hour * 60 + minute)) * MINUTE;
    let fits = |offset: i32| {
        let at = wall - i64::from(offset) * 1000;
        let shown = LocalTime::at(at);
        (shown.hour == hour && shown.minute == minute).then_some(at)
    };
    let guess = LocalTime::at(wall - i64::from(from.offset) * 1000).offset;
    fits(guess).or_else(|| fits(from.offset))
}

fn weekday(now: i64) -> i64 {
    // 1 January 1970 was a Thursday. Sunday is 0.
    let local = now + i64::from(LocalTime::at(now).offset) * 1000;
    (local.div_euclid(DAY * MINUTE) + 4).rem_euclid(7)
}

fn days_ahead(day: SnoozeDay, today: i64) -> i64 {
    let wanted = match day {
        SnoozeDay::Today => return 0,
        SnoozeDay::Tomorrow => return 1,
        SnoozeDay::Sunday => 0,
        SnoozeDay::Monday => 1,
        SnoozeDay::Tuesday => 2,
        SnoozeDay::Wednesday => 3,
        SnoozeDay::Thursday => 4,
        SnoozeDay::Friday => 5,
        SnoozeDay::Saturday => 6,
    };
    match (wanted - today).rem_euclid(7) {
        0 => 7,
        ahead => ahead,
    }
}

fn wake(preset: &SnoozePreset, now: i64) -> Option<i64> {
    let at = match preset {
        SnoozePreset::After { minutes } => now + i64::from(*minutes) * MINUTE,
        SnoozePreset::At { day, time } => {
            let (hour, minute) = time.split_once(':')?;
            let ahead = days_ahead(*day, weekday(now));
            local_time(now, ahead, hour.parse().ok()?, minute.parse().ok()?)?
        }
    };
    (at > now).then_some(at)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub label: String,
    pub when: String,
    /// A length of time counts from the press, not from when the menu opened.
    after: Option<i64>,
    until: Timestamp,
}

impl Choice {
    /// None once a set time has gone by while the menu stood open.
    pub fn until(&self) -> Option<Timestamp> {
        let now = now_ms();
        match self.after {
            Some(length) => Some(Timestamp(now + length)),
            None => (self.until.0 > now).then_some(self.until),
        }
    }
}

/// The menu's choices, soonest first and one for each minute.
pub fn choices(app: &App, environment: &str) -> Vec<Choice> {
    let now = now_ms();
    let presets = &server::settings(app, environment).snooze_presets;
    let mut choices: Vec<Choice> = presets
        .iter()
        .filter_map(|preset| {
            let at = wake(preset, now)?;
            let after = match preset {
                SnoozePreset::After { minutes } => Some(i64::from(*minutes) * MINUTE),
                SnoozePreset::At { .. } => None,
            };
            let (label, names_day) = label(app, preset, now);
            let tr = tr(app);
            let when = if names_day { tr.time(at) } else { tr.upcoming(at, now) };
            Some(Choice { label, when, after, until: Timestamp(at) })
        })
        .collect();
    choices.sort_by_key(|choice| choice.until.0 / MINUTE);
    choices.dedup_by_key(|choice| choice.until.0 / MINUTE);
    choices.push(Choice {
        label: t_in(app, "snooze until woken by hand", "Indefinitely", &[]),
        when: String::new(),
        after: None,
        until: INDEFINITE,
    });
    choices
}

/// The words for a choice, and whether they already say which day it is.
fn label(app: &App, preset: &SnoozePreset, now: i64) -> (String, bool) {
    let count = |unit: i64, minutes: i64| [("count", (minutes / unit).into())];
    match preset {
        SnoozePreset::After { minutes } => {
            let minutes = i64::from(*minutes);
            let label = if minutes % DAY == 0 {
                let days = "{count, plural, one {In {count} day} other {In {count} days}}";
                t(app, days, &count(DAY, minutes))
            } else if minutes % 60 == 0 {
                let hours = "{count, plural, one {In {count} hour} other {In {count} hours}}";
                t(app, hours, &count(60, minutes))
            } else {
                let few = "{count, plural, one {In {count} minute} other {In {count} minutes}}";
                t(app, few, &count(1, minutes))
            };
            (label, false)
        }
        SnoozePreset::At { day, time } => {
            let ahead = days_ahead(*day, weekday(now));
            let words = match (ahead, day) {
                (0, _) => match time.get(..2).and_then(|hour| hour.parse().ok()) {
                    Some(0..12) => "This morning",
                    Some(12..17) => "This afternoon",
                    _ => "This evening",
                },
                (1, _) => "Tomorrow",
                (_, SnoozeDay::Monday) => return (t(app, "Next week", &[]), false),
                (7, SnoozeDay::Tuesday) => "Next Tuesday",
                (7, SnoozeDay::Wednesday) => "Next Wednesday",
                (7, SnoozeDay::Thursday) => "Next Thursday",
                (7, SnoozeDay::Friday) => "Next Friday",
                (7, SnoozeDay::Saturday) => "Next Saturday",
                (7, _) => "Next Sunday",
                (_, SnoozeDay::Tuesday) => "Tuesday",
                (_, SnoozeDay::Wednesday) => "Wednesday",
                (_, SnoozeDay::Thursday) => "Thursday",
                (_, SnoozeDay::Friday) => "Friday",
                (_, SnoozeDay::Saturday) => "Saturday",
                (..) => "Sunday",
            };
            (t(app, words, &[]), true)
        }
    }
}

/// The "Custom…" dialog.
pub struct Custom {
    thread: ThreadRef,
    by_length: bool,
    amount: TextEdit,
    unit: String,
    error: Option<&'static str>,
}

pub fn open_custom(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let soon = LocalTime::at(now_ms() + 60 * MINUTE);
    let header = app.get_mut::<Header>();
    header.snooze_date = DatePickerState::new(day(&soon));
    header.snooze_time = TimeFieldState::new(TimeValue::hm(soon.hour as u8, soon.minute as u8));
    header.snooze = Some(Custom {
        thread: thread.clone(),
        by_length: false,
        amount: TextEdit::new("2"),
        unit: "hours".into(),
        error: None,
    });
    t3_ui::open(app, tx, DIALOG);
}

fn custom(app: &mut App) -> Option<&mut Custom> {
    app.get_mut::<Header>().snooze.as_mut()
}

fn day(at: &LocalTime) -> Option<DateValue> {
    DateValue::new(at.year, at.month as u8, at.day as u8)
}

fn chosen(header: &Header, now: i64) -> Result<Timestamp, &'static str> {
    let state = header.snooze.as_ref().filter(|state| state.by_length);
    let (at, error) = match state {
        Some(state) => {
            let length = length(&state.amount.text, &state.unit);
            (length.map(|length| now + length), "Enter a positive duration.")
        }
        None => {
            let picked = header.snooze_date.selected().zip(header.snooze_time.value());
            let at = picked.and_then(|(date, time)| {
                let ahead = day(&LocalTime::at(now))?.days_until(date);
                local_time(now, ahead, time.hour().into(), time.minute().into())
            });
            (at, "Choose a valid date and time in the future.")
        }
    };
    at.filter(|at| *at > now).map(Timestamp).ok_or(error)
}

fn length(amount: &str, unit: &str) -> Option<i64> {
    let amount: f64 = amount.trim().replace(',', ".").parse().ok()?;
    let unit = match unit {
        "minutes" => 1,
        "hours" => 60,
        _ => DAY,
    };
    (amount.is_finite() && amount > 0.0).then_some((amount * (unit * MINUTE) as f64) as i64)
}

fn submit(app: &mut App, tx: &mut Tx) {
    let chosen = chosen(app.get(), now_ms());
    let Some(state) = custom(app) else { return };
    match chosen {
        Ok(until) => {
            let thread = state.thread.clone();
            t3_ui::close(app, tx, DIALOG);
            thread_menu::snooze(app, tx, &thread, until);
        }
        Err(error) => state.error = Some(error),
    }
}

pub fn dialog(app: &App) {
    let Some(state) = &app.get::<Header>().snooze else { return };
    let say = |text: &str| t(app, text, &[]);
    Dialog::new(DIALOG, say("Custom snooze")).width(448.0).build(app, |dialog| {
        let kinds = [say("Date and time"), say("Duration")];
        let kind = Segmented::new("snooze-kind", &kinds, usize::from(state.by_length))
            .fill_width()
            .on_change(|app, index, _| {
                if let Some(state) = custom(app) {
                    state.by_length = index == 1;
                    state.error = None;
                }
            })
            .build(app);
        let fields = if state.by_length { by_length(app, state) } else { by_date(app) };
        let error = state.error.map(say);
        dialog
            .child(kind)
            .child(labelled_row(app, fields, error))
            .footer_lead(
                Button::new(say("Edit snooze options"))
                    .key("snooze-options")
                    .kind(ButtonKind::GhostMuted)
                    .lead(Icon::Settings2)
                    .on_press(|app, tx| {
                        t3_ui::close(app, tx, DIALOG);
                        app.emit(
                            tx,
                            t3_core::intent::Navigate(t3_core::Route::Settings("threads")),
                        );
                    })
                    .build(app),
            )
            .cancel(say("Cancel"))
            .action(Button::new(say("Snooze")).key("snooze-save").primary().on_press(submit))
    });
}

fn labelled_row(app: &App, fields: [El; 2], error: Option<String>) -> El {
    let halves = fields.map(|field| col().grow(1.0).w(0.0).child(field));
    let note = error.map(|error| {
        rune::text(error)
            .key("snooze-error")
            .font(t3_ui::font::SMALL)
            .color(app.colors.error)
            .wrap()
    });
    col()
        .w_full()
        .gap(8.0)
        .child(row().w_full().gap(12.0).items_start().children(halves))
        .children(note)
}

fn by_length(app: &App, state: &Custom) -> [El; 2] {
    let say = |text: &str| t(app, text, &[]);
    let amount = input(&state.amount, say("Snooze for"), FieldSize::Md)
        .on_edit_opt(|app: &mut App| custom(app).map(|state| &mut state.amount))
        .on_submit(submit)
        .build(&app.kit);
    let unit = Select::new("snooze-unit", t_in(app, "unit of time", "Unit", &[]))
        .option("minutes", say("Minutes"))
        .option("hours", say("Hours"))
        .option("days", say("Days"))
        .current(state.unit.clone())
        .fill_width()
        .on_change(|app, unit, _| {
            if let Some(state) = custom(app) {
                state.unit = unit.into();
                state.error = None;
            }
        })
        .build(app);
    [
        labelled(app, say("Snooze for"), amount, None),
        labelled(app, t_in(app, "unit of time", "Unit", &[]), unit, None),
    ]
}

fn by_date(app: &App) -> [El; 2] {
    let header = app.get::<Header>();
    let now = now_ms();
    let today = day(&LocalTime::at(now));
    let shown = header
        .snooze_date
        .selected()
        .zip(today)
        .map(|(date, today)| tr(app).date(now + today.days_until(date) * DAY * MINUTE));
    let trigger = Button::new(shown.unwrap_or_default())
        .kind(ButtonKind::Outline)
        .fill_width()
        .lead(Icon::Calendar)
        .build(app);
    let date = Popover::new(CALENDAR)
        .label(t(app, "Choose snooze date", &[]))
        .placement(Placement::BottomStart)
        .padding(8.0)
        .build(app, trigger, || {
            let mut picker = DatePicker::new(&header.snooze_date).key("snooze-calendar");
            if let Some(today) = today {
                picker = picker.today(today).min(today);
            }
            picker
                .locale(tr(app).code())
                .on_edit(|app: &mut App| &mut app.get_mut::<Header>().snooze_date)
                .on_select_tx(|app: &mut App, _, tx: &mut Tx| {
                    clear_error(app);
                    t3_ui::close(app, tx, CALENDAR);
                })
                .build(&app.kit)
        });
    let label = t_in(app, "time of day", "Time", &[]);
    let time = TimeField::new(&header.snooze_time)
        .key("snooze-time")
        .label(label.clone())
        .locale(tr(app).code())
        .width(None)
        .height(32.0)
        .on_edit(|app: &mut App| &mut app.get_mut::<Header>().snooze_time)
        .on_change(|app: &mut App, _| clear_error(app))
        .build(&app.kit);
    [
        labelled(app, t_in(app, "calendar date", "Date", &[]), date, None),
        labelled(app, label, time, None),
    ]
}

fn clear_error(app: &mut App) {
    if let Some(state) = custom(app) {
        state.error = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_weekday_is_never_today() {
        assert_eq!(days_ahead(SnoozeDay::Monday, 1), 7);
        assert_eq!(days_ahead(SnoozeDay::Monday, 0), 1);
        assert_eq!(days_ahead(SnoozeDay::Friday, 6), 6);
    }

    #[test]
    fn a_set_time_is_on_the_clock_here() {
        let now = 1_766_650_000_000;
        let at = local_time(now, 1, 9, 5).unwrap();
        let shown = LocalTime::at(at);
        assert_eq!((shown.hour, shown.minute), (9, 5));
        assert!(at > now && at - now < 2 * DAY * MINUTE);
    }

    #[test]
    fn a_length_may_have_a_decimal_comma() {
        assert_eq!(length("1,5", "hours"), Some(90 * MINUTE));
        assert_eq!(length("-1", "hours"), None);
    }
}
