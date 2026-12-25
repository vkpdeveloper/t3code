//! The snooze choices in menus, and the dialog for a time of one's own.

use rune::{El, LocalTime, TextEdit, Tx, col, row};
use rune_kit::{
    DateField, DateFieldState, DateValue, HourCycle, TimeField, TimeFieldState, TimeValue,
};
use t3_core::intent::Navigate;
use t3_core::{App, Route, ThreadRef};
use t3_prefs::client::{self, TimestampFormat};
use t3_prefs::{t, t_in, tr};
use t3_store::Timestamp;
use t3_ui::{
    Button, ButtonSize, Dialog, FieldSize, Icon, Menu, MenuItem, Segmented, Select, close, input,
    labelled, open,
};

use crate::actions;
use crate::snooze_times::{Custom, choices as times, local_offset};
use crate::state::{Rows, rows};

const DIALOG: &str = "sidebar-custom-snooze";
const HOUR: i64 = 60;
const UNITS: [(&str, &str, i64); 3] =
    [("minutes", "Minutes", 1), ("hours", "Hours", HOUR), ("days", "Days", 24 * HOUR)];

/// What the custom snooze dialog holds. It outlives the dialog so that can fade out as it was.
pub struct CustomSnooze {
    threads: Vec<ThreadRef>,
    for_duration: bool,
    date: DateFieldState,
    time: TimeFieldState,
    amount: TextEdit,
    unit: usize,
    failed: bool,
}

/// Adds the server's snooze choices and "Custom…" for these threads.
pub fn choices(app: &App, menu: Menu, threads: Vec<ThreadRef>) -> Menu {
    let Some(first) = threads.first() else { return menu };
    let choices = times(app, &first.environment, Timestamp::now());
    let menu = choices.into_iter().fold(menu, |menu, choice| {
        let threads = threads.clone();
        let item = MenuItem::new(choice.label.clone());
        let item = if choice.when.is_empty() { item } else { item.detail(choice.when.clone()) };
        menu.item(item.on_select(move |app, tx| {
            actions::snooze(app, tx, &threads, choice.until_from(Timestamp::now()));
        }))
    });
    let custom = MenuItem::new(t(app, "Custom…", &[]));
    menu.separator().item(custom.on_select(move |app, tx| ask(app, tx, threads.clone())))
}

/// The menu under a row's snooze button.
pub fn button_menu(app: &App, menu: Menu, threads: &[ThreadRef]) -> Menu {
    let [thread] = threads else { return menu };
    let woke = crate::status::facts(app, thread).is_some_and(|facts| facts.woke);
    let target = thread.clone();
    let dismiss = woke.then(|| {
        MenuItem::new(t(app, "Dismiss Woke notification", &[])).on_select(move |app, tx| {
            let failed = actions::or_toast("Could not dismiss notification");
            t3_store::visit(app, tx, &target, false, None, failed);
        })
    });
    choices(app, menu.maybe(dismiss).separator(), threads.to_vec())
}

/// Opens the dialog that picks any time or duration.
pub fn ask(app: &mut App, tx: &mut Tx, threads: Vec<ThreadRef>) {
    let soon = LocalTime::at(Timestamp::now().0 + HOUR * 60_000);
    let date = DateValue::new(soon.year, soon.month as u8, soon.day as u8);
    app.get_mut::<Rows>().custom_snooze = Some(CustomSnooze {
        threads,
        for_duration: false,
        date: DateFieldState::new(date),
        time: TimeFieldState::new(TimeValue::hm(soon.hour as u8, soon.minute as u8)),
        amount: TextEdit::new("2"),
        unit: 1,
        failed: false,
    });
    open(app, tx, DIALOG);
}

impl CustomSnooze {
    fn until(&self) -> Option<Timestamp> {
        let now = Timestamp::now();
        let custom = if self.for_duration {
            Custom::Duration { amount: &self.amount.text, unit: UNITS[self.unit].2 }
        } else {
            let (date, time) = (self.date.value()?, self.time.value()?);
            let minute = i64::from(time.hour()) * HOUR + i64::from(time.minute());
            Custom::Date { year: date.year(), month: date.month(), day: date.day(), minute }
        };
        custom.until(now, &local_offset)
    }
}

/// The open dialog's state. Handlers run only while it is there.
fn state(app: &mut App) -> &mut CustomSnooze {
    app.get_mut::<Rows>().custom_snooze.as_mut().expect("the snooze dialog is open")
}

fn submit(app: &mut App, tx: &mut Tx) {
    let state = state(app);
    let until = state.until();
    state.failed = until.is_none();
    if until.is_some() {
        let threads = state.threads.clone();
        actions::snooze(app, tx, &threads, until);
        close(app, tx, DIALOG);
    }
}

pub fn dialog(app: &App) {
    let Some(state) = &rows(app).custom_snooze else { return };
    // The calendar belongs over the dialog, so it joins the window's popups after it.
    let mut calendar = Vec::new();
    let title = t(app, "Custom snooze", &[]);
    Dialog::new(DIALOG, title).width(448.0).build(app, |dialog| {
        let kinds = [t(app, "Date and time", &[]), t(app, "Duration", &[])];
        let kind = Segmented::new("snooze-kind", &kinds, usize::from(state.for_duration))
            .fill_width()
            .on_change(|app, index, _| {
                let state = self::state(app);
                (state.for_duration, state.failed) = (index == 1, false);
            });
        let fields = if state.for_duration {
            duration_fields(app, state)
        } else {
            date_fields(app, state, &mut calendar)
        };
        let edit = Button::new(t(app, "Edit snooze options", &[]))
            .lead(Icon::Settings2)
            .ghost()
            .size(ButtonSize::Sm)
            .on_press(|app, tx| {
                close(app, tx, DIALOG);
                app.emit(tx, Navigate(Route::Settings("threads")));
            });
        dialog
            .description(t(app, "Choose when snoozed threads return to your inbox.", &[]))
            .child(kind.build(app))
            .child(fields)
            .footer_lead(edit.build(app))
            .cancel(t(app, "Cancel", &[]))
            .action(
                Button::new(t_in(app, "verb", "Snooze", &[]))
                    .key("snooze-submit")
                    .primary()
                    .on_press(submit),
            )
    });
    app.popups(|layer| layer.append(&mut calendar));
}

fn pair(app: &App, first: El, second: El, error: Option<&str>) -> El {
    let c = &app.colors;
    let line = row().w_full().gap(12.0).children(
        [first, second].map(|field| col().grow(1.0).flex_basis(0.0).min_w(0.0).child(field)),
    );
    let error = error.map(|error| {
        let words = rune::text(t(app, error, &[])).font(t3_ui::font::SMALL).color(c.error);
        words.wrap().role("alert")
    });
    col().w_full().gap(8.0).child(line).children(error)
}

fn date_fields(app: &App, state: &CustomSnooze, calendar: &mut Vec<El>) -> El {
    let today = LocalTime::at(Timestamp::now().0);
    let locale = tr(app).code();
    let (date_label, time_label) = (t(app, "Date", &[]), t(app, "Time", &[]));
    let mut date = DateField::new(&state.date)
        .label(date_label.clone())
        .locale(locale)
        .width(None)
        .invalid(state.failed)
        .on_edit(|app: &mut App| &mut self::state(app).date)
        .on_change(|app: &mut App, _| self::state(app).failed = false);
    if let Some(today) = DateValue::new(today.year, today.month as u8, today.day as u8) {
        date = date.min(today);
    }
    let cycle = match client::settings(app).timestamp_format {
        TimestampFormat::Locale => rune::system_hour_cycle(),
        TimestampFormat::TwelveHour => HourCycle::H12,
        _ => HourCycle::H24,
    };
    let time = TimeField::new(&state.time)
        .label(time_label.clone())
        .hour_cycle(cycle)
        .width(None)
        .invalid(state.failed)
        .on_edit(|app: &mut App| &mut self::state(app).time)
        .on_change(|app: &mut App, _| self::state(app).failed = false);
    let date = labelled(app, date_label, date.build(&app.kit, calendar), None);
    let time = labelled(app, time_label, time.build(&app.kit), None);
    let error = state.failed.then_some("Choose a valid date and time in the future.");
    pair(app, date, time, error)
}

fn duration_fields(app: &App, state: &CustomSnooze) -> El {
    let (for_label, unit_label) = (t(app, "Snooze for", &[]), t(app, "Unit", &[]));
    let amount = input(&state.amount, for_label.clone(), FieldSize::Md)
        .invalid(state.failed)
        .on_edit(|app: &mut App| {
            let state = self::state(app);
            state.failed = false;
            &mut state.amount
        })
        .on_submit(submit)
        .build(&app.kit)
        .key("snooze-amount");
    let mut unit = Select::new("snooze-unit", unit_label.clone())
        .current(UNITS[state.unit].0)
        .fill_width()
        .on_change(|app, id, _| {
            let state = self::state(app);
            state.unit = UNITS.iter().position(|(unit, ..)| *unit == id).unwrap_or(state.unit);
            state.failed = false;
        });
    for (id, label, _) in UNITS {
        unit = unit.option(id, t(app, label, &[]));
    }
    let error = state.failed.then_some("Enter a positive duration.");
    pair(
        app,
        labelled(app, for_label, amount, None),
        labelled(app, unit_label, unit.build(app), None),
        error,
    )
}
