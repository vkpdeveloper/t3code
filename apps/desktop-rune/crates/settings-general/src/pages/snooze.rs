//! The editor for the choices every snooze menu offers.
//!
//! Rows are kept apart from the saved list so a row never moves while it is being changed: they
//! sort by when they wake once the keyboard focus leaves the list.

use std::borrow::Cow;

use rune::{El, Tx, col, el, row, text};
use rune_i18n::NameWidth;
use rune_kit::{TimeField, TimeFieldState, TimeValue};
use t3_core::App;
use t3_core::intent::ModalChanged;
use t3_prefs::server::{ServerSettings, ServerSettingsChanged, SnoozeDay, SnoozePreset};
use t3_prefs::{now_ms, t, t_in, tr};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, Select, font};

use crate::rows::{Scoped, field, number};
use crate::scope::ScopeChanged;
use crate::{frame, wake};

const ID: &str = "snooze-options";
const LIST: &str = "snooze-options-list";
const MAX_MINUTES: u32 = 30 * 24 * 60;
const MAX_ROWS: usize = 8;
const DAYS: [(&str, SnoozeDay); 9] = [
    ("today", SnoozeDay::Today),
    ("tomorrow", SnoozeDay::Tomorrow),
    ("monday", SnoozeDay::Monday),
    ("tuesday", SnoozeDay::Tuesday),
    ("wednesday", SnoozeDay::Wednesday),
    ("thursday", SnoozeDay::Thursday),
    ("friday", SnoozeDay::Friday),
    ("saturday", SnoozeDay::Saturday),
    ("sunday", SnoozeDay::Sunday),
];
const UNITS: [(&str, u32); 3] = [("minutes", 1), ("hours", 60), ("days", 24 * 60)];

#[derive(Clone, Default)]
pub struct Rows {
    rows: Vec<Row>,
    next: u32,
}

#[derive(Clone)]
struct Row {
    key: u32,
    preset: SnoozePreset,
    /// Minutes in the chosen unit. It stays while the amount divides by it, so 59 to 60 minutes
    /// does not jump to hours.
    unit: u32,
    /// What the other kind of choice held last, for switching back.
    minutes: u32,
    time: TimeFieldState,
}

impl Row {
    fn new(key: u32, preset: SnoozePreset) -> Self {
        let (minutes, time) = match &preset {
            SnoozePreset::After { minutes } => (*minutes, "09:00"),
            SnoozePreset::At { time, .. } => (60, &**time),
        };
        let time = time
            .split_once(':')
            .and_then(|(hour, minute)| TimeValue::hm(hour.parse().ok()?, minute.parse().ok()?));
        Self { key, unit: largest_unit(minutes), minutes, time: TimeFieldState::new(time), preset }
    }

    fn unit(&self, minutes: u32) -> u32 {
        if minutes.is_multiple_of(self.unit) { self.unit } else { largest_unit(minutes) }
    }
}

fn largest_unit(minutes: u32) -> u32 {
    UNITS.iter().rev().find(|(_, unit)| minutes.is_multiple_of(*unit)).map_or(1, |(_, unit)| *unit)
}

impl Rows {
    fn new(saved: &[SnoozePreset], now: i64) -> Self {
        let rows = (0..).zip(saved).map(|(key, preset)| Row::new(key, preset.clone())).collect();
        let mut rows = Self { rows, next: saved.len() as u32 };
        rows.sort(now);
        rows
    }

    /// Soonest first, with the ones that cannot come any more at the end.
    fn sort(&mut self, now: i64) {
        self.rows.sort_by_key(|row| wake::at(&row.preset, now).unwrap_or(i64::MAX));
    }

    fn presets(&self) -> Vec<SnoozePreset> {
        self.rows.iter().map(|row| row.preset.clone()).collect()
    }
}

/// Order is only how the list is shown.
pub fn same(left: &[SnoozePreset], right: &[SnoozePreset]) -> bool {
    let sorted = |presets: &[SnoozePreset]| {
        let mut ids: Vec<String> = presets.iter().map(|preset| format!("{preset:?}")).collect();
        ids.sort_unstable();
        ids
    };
    sorted(left) == sorted(right)
}

pub fn register(app: &mut App) {
    app.insert(Rows::default());
    app.on::<ModalChanged>(|app, _, _| adopt(app));
    app.on::<ScopeChanged>(|app, _, _| adopt(app));
    app.on::<ServerSettingsChanged>(|app, _, _| adopt(app));
}

fn saved(app: &App) -> Vec<SnoozePreset> {
    Scoped::new(app).shown(app, field!(snooze_presets)).value
}

fn current(app: &App) -> Cow<'_, Rows> {
    let rows = app.get::<Rows>();
    let saved = saved(app);
    if same(&rows.presets(), &saved) {
        Cow::Borrowed(rows)
    } else {
        Cow::Owned(Rows::new(&saved, now_ms()))
    }
}

fn adopt(app: &mut App) {
    if let Cow::Owned(rows) = current(app) {
        *app.get_mut::<Rows>() = rows;
    }
}

fn edit(app: &mut App, tx: &mut Tx, change: impl FnOnce(&mut Rows)) {
    adopt(app);
    let rows = app.get_mut::<Rows>();
    change(rows);
    let presets = rows.presets();
    Scoped::new(app).set(app, tx, field!(snooze_presets), presets);
    tx.animated();
}

fn edit_row(app: &mut App, tx: &mut Tx, key: u32, change: impl FnOnce(&mut Row)) {
    edit(app, tx, |rows| {
        if let Some(row) = rows.rows.iter_mut().find(|row| row.key == key) {
            change(row);
        }
    });
}

pub fn view(app: &App, scoped: &Scoped) -> El {
    let about = "Choices in every snooze menu, listed soonest first. Weekdays mean the next one after today.";
    let shown = scoped.shown(app, field!(snooze_presets));
    let changed = shown.mixed || !same(&shown.value, &ServerSettings::default().snooze_presets);
    let mut setting = scoped
        .row_if(app, ID, "snoozePresets", field!(snooze_presets), changed)
        .description(t(app, about, &[]));
    if scoped.locked(app, "snoozePresets").is_none() {
        setting = setting.below(list(app));
    }
    setting.build(app)
}

fn list(app: &App) -> El {
    let c = &app.colors;
    let now = now_ms();
    let rows = current(app);
    let quiet = |words: String| text(words).font(font::SMALL).color(c.text_muted);
    let mut seen: Vec<(&SnoozePreset, i64)> = Vec::new();
    let mut menu = Vec::new();
    let mut list = col().key(LIST).w_full().gap(6.0).on_focus_within_change(
        |app: &mut App, within, tx: &mut Tx| {
            // Focus in a select's popup is outside the frame and still belongs to its row.
            if !within && tx.focus_within(frame::FRAME) {
                adopt(app);
                app.get_mut::<Rows>().sort(now_ms());
                tx.animated();
            }
        },
    );
    for (index, row_) in rows.rows.iter().enumerate() {
        let preview = match wake::at(&row_.preset, now) {
            None => quiet(t(app, "Passed for today", &[])),
            Some(_) if seen.iter().any(|(preset, _)| **preset == row_.preset) => {
                quiet(t(app, "Duplicate of an option above", &[]))
            }
            Some(at) if seen.iter().any(|(_, other)| other / 60_000 == at / 60_000) => {
                quiet(t(app, "Same time as an option above", &[]))
            }
            Some(at) => {
                seen.push((&row_.preset, at));
                let (label, when) = wake::words(app, &row_.preset, at, now);
                menu.push((at, label.clone(), when.clone()));
                let label = text(label).font(font::SMALL).color(c.text);
                row().gap(8.0).shrink().child(label).child(quiet(when))
            }
        };
        list = list.child(fields(app, row_, index + 1, preview));
    }
    menu.sort_by_key(|(at, ..)| *at);
    let words = menu.iter().map(|(_, label, when)| {
        let repeated = menu.iter().filter(|(_, other, _)| other == label).count() > 1;
        if repeated { format!("{label} {when}") } else { label.clone() }
    });
    let words = words.collect::<Vec<_>>().join(" · ");
    let summary = if menu.is_empty() {
        t(app, "Menus offer only Custom…", &[])
    } else {
        t(app, "Menu now: {options}", &[("options", words.into())])
    };
    let full = rows.rows.len() >= MAX_ROWS;
    let add = Button::new(t(app, "Add option", &[]))
        .key("snooze-add")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Compact)
        .lead(Icon::Plus)
        .disabled(full)
        .on_press(|app, tx| {
            edit(app, tx, |rows| {
                let next = candidate(&rows.presets());
                rows.rows.push(Row::new(rows.next, next));
                rows.next += 1;
            });
        })
        .build(app);
    let limit =
        full.then(|| quiet(t(app, "Up to {max} options", &[("max", (MAX_ROWS as i64).into())])));
    let foot = row().gap(8.0).items_center().child(add).children(limit);
    list.child(quiet(summary).wrap()).child(foot)
}

fn candidate(used: &[SnoozePreset]) -> SnoozePreset {
    let more = [
        SnoozePreset::After { minutes: 30 },
        SnoozePreset::At { day: SnoozeDay::Saturday, time: "09:00".into() },
        SnoozePreset::After { minutes: 24 * 60 },
    ];
    let mut offered = ServerSettings::default().snooze_presets.into_iter().chain(more);
    let free = offered.find(|preset| !used.contains(preset));
    free.unwrap_or(SnoozePreset::After { minutes: 60 })
}

fn fields(app: &App, state: &Row, number: usize, preview: El) -> El {
    let key = state.key;
    let position = [("number", (number as i64).into())];
    let wanted = match &state.preset {
        SnoozePreset::After { .. } => "after",
        SnoozePreset::At { day, .. } => {
            DAYS.iter().find(|(_, each)| each == day).map_or("today", |(id, _)| id)
        }
    };
    let names = tr(app).formats().weekday_names(NameWidth::Wide);
    let label = |id: &str, at: usize| match id {
        "today" => t(app, "Today", &[]),
        "tomorrow" => t(app, "Tomorrow", &[]),
        // The names start on Sunday, the choices on Monday after two others.
        _ => capitalized(&names[(at - 1) % 7]),
    };
    let when = Select::new(format!("snooze-when-{key}"), t(app, "When", &[]))
        .width(128.0)
        .option("after", t_in(app, "snooze for a duration, as in: In 2 hours", "In", &[]))
        .current(wanted)
        .on_change(move |app, when, tx| set_when(app, tx, key, when));
    let when =
        DAYS.iter().enumerate().fold(when, |when, (at, (id, _))| when.option(*id, label(id, at)));
    let rest = match &state.preset {
        SnoozePreset::After { minutes } => length(app, state, *minutes),
        SnoozePreset::At { .. } => time(app, state),
    };
    let remove = Button::icon(Icon::X, t(app, "Remove snooze option {number}", &position))
        .key(format!("snooze-remove-{key}"))
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .on_press(move |app, tx| edit(app, tx, |rows| rows.rows.retain(|row| row.key != key)))
        .build(app);
    row()
        .key(format!("snooze-option-{key}"))
        .role("group")
        .label(t(app, "Snooze option {number}", &position))
        .w_full()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .child(when.build(app))
        .children(rest)
        .child(el().grow(1.0))
        .child(row().gap(4.0).shrink().items_center().child(preview).child(remove))
}

fn capitalized(name: &str) -> String {
    let mut letters = name.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

fn set_when(app: &mut App, tx: &mut Tx, key: u32, when: &str) {
    let day = DAYS.iter().find(|(id, _)| *id == when).map(|(_, day)| *day);
    edit_row(app, tx, key, |row| {
        if let SnoozePreset::After { minutes } = row.preset {
            row.minutes = minutes;
        }
        row.preset = match (day, &row.preset) {
            (None, _) => SnoozePreset::After { minutes: row.minutes },
            (Some(day), SnoozePreset::At { time, .. }) => {
                SnoozePreset::At { day, time: time.clone() }
            }
            (Some(day), SnoozePreset::After { .. }) => {
                SnoozePreset::At { day, time: clock(&row.time).unwrap_or("09:00".into()) }
            }
        };
    });
}

fn clock(state: &TimeFieldState) -> Option<String> {
    state.value().map(|time| format!("{:02}:{:02}", time.hour(), time.minute()))
}

fn length(app: &App, state: &Row, minutes: u32) -> Vec<El> {
    let key = state.key;
    let unit = state.unit(minutes);
    let amount = minutes / unit;
    let field = number(
        app,
        format!("snooze-amount-{key}"),
        &t(app, "Amount", &[]),
        Some(amount),
        1..=MAX_MINUTES / unit,
        72.0,
        move |app, amount, tx| {
            edit_row(app, tx, key, |row| {
                row.unit = unit;
                row.preset = SnoozePreset::After { minutes: amount * unit };
            });
        },
    );
    let count = [("count", i64::from(amount).into())];
    let units = Select::new(format!("snooze-unit-{key}"), t_in(app, "unit of time", "Unit", &[]))
        .width(112.0)
        .option("minutes", t(app, "{count, plural, one {minute} other {minutes}}", &count))
        .option("hours", t(app, "{count, plural, one {hour} other {hours}}", &count))
        .option(
            "days",
            t_in(
                app,
                "after In, as in: In 2 days",
                "{count, plural, one {day} other {days}}",
                &count,
            ),
        )
        .current(UNITS.iter().find(|(_, each)| *each == unit).map_or("minutes", |(id, _)| id))
        .on_change(move |app, id, tx| {
            let unit = UNITS.iter().find(|(each, _)| *each == id).map_or(1, |(_, unit)| *unit);
            edit_row(app, tx, key, |row| {
                row.unit = unit;
                row.preset = SnoozePreset::After { minutes: (amount * unit).min(MAX_MINUTES) };
            });
        });
    vec![field, units.build(app)]
}

fn time(app: &App, state: &Row) -> Vec<El> {
    let key = state.key;
    let at = t_in(app, "before a time of day, as in: Monday at 09:00", "at", &[]);
    let field = TimeField::new(&state.time)
        .key(format!("snooze-time-{key}"))
        .label(t_in(app, "time of day", "Time", &[]))
        .locale(tr(app).code())
        .width(Some(128.0))
        .height(28.0)
        .allow_empty(false)
        .on_edit(move |app: &mut App| {
            adopt(app);
            let rows = &mut app.get_mut::<Rows>().rows;
            let at = rows.iter().position(|row| row.key == key).unwrap_or_default();
            &mut rows[at].time
        })
        .on_change(move |app: &mut App, _| {
            let Some(handle) = app.handle.clone() else { return };
            handle.update(move |app: &mut App, tx: &mut Tx| {
                edit_row(app, tx, key, |row| {
                    if let (SnoozePreset::At { time, .. }, Some(typed)) =
                        (&mut row.preset, clock(&row.time))
                    {
                        *time = typed;
                    }
                });
            });
        })
        .build(&app.kit);
    vec![text(at).font(font::SMALL).color(app.colors.text_muted), field]
}

#[cfg(test)]
mod tests {
    use rune::LocalTime;

    use super::*;

    fn at(day: SnoozeDay, time: &str) -> SnoozePreset {
        SnoozePreset::At { day, time: time.into() }
    }

    #[test]
    fn rows_come_soonest_first_and_keep_their_keys() {
        let now = now_ms();
        let hour = LocalTime::at(now).hour;
        let passed = at(SnoozeDay::Today, &format!("{hour:02}:00"));
        let saved = [
            passed.clone(),
            SnoozePreset::After { minutes: 9 },
            SnoozePreset::After { minutes: 5 },
        ];
        let rows = Rows::new(&saved, now);
        assert_eq!(rows.rows.iter().map(|row| row.key).collect::<Vec<_>>(), [2, 1, 0]);
        assert!(same(&rows.presets(), &saved));
    }

    #[test]
    fn a_new_option_is_one_the_list_does_not_have() {
        let defaults = ServerSettings::default().snooze_presets;
        assert_eq!(candidate(&defaults), SnoozePreset::After { minutes: 30 });
        assert_eq!(candidate(&defaults[1..]), defaults[0]);
    }

    #[test]
    fn the_unit_stays_while_it_divides() {
        let mut row = Row::new(0, SnoozePreset::After { minutes: 59 });
        assert_eq!(row.unit(60), 1);
        row.unit = 60;
        assert_eq!((row.unit(120), row.unit(90)), (60, 1));
    }
}
