//! A new routine for a bot's chat. The automations editor changes it from then on.

use std::collections::BTreeSet;

use rune::{El, TextEdit, Tx, row, text};
use rune_kit::{TimeField, TimeFieldState};
use serde_json::{Value, json};
use t3_core::App;
use t3_prefs::{t, t_in};
use t3_ui::{Button, ButtonKind, ButtonSize, Dialog, FieldSize, close, font, input, labelled};

use super::fields::{area, choices, line};
use super::{held, held_mut};
use crate::data::{BotRef, ask, bot};
use crate::{clock, copy};

const DIALOG: &str = "bot-routine";
const TITLE: usize = 200;
const PROMPT: usize = 20_000;
const EVERY: &str = "interval";
const AT: &str = "fixed_time";

pub struct Adding {
    of: Option<BotRef>,
    title: TextEdit,
    prompt: TextEdit,
    mode: &'static str,
    time: TimeFieldState,
    /// 0 is Sunday.
    days: BTreeSet<u8>,
    minutes: TextEdit,
    saving: bool,
}

impl Default for Adding {
    fn default() -> Self {
        Self {
            of: None,
            title: TextEdit::default(),
            prompt: TextEdit::default(),
            mode: AT,
            time: clock::field("09:00"),
            days: (1..=5).collect(),
            minutes: TextEdit::new("15"),
            saving: false,
        }
    }
}

impl Adding {
    fn schedule(&self) -> Option<Value> {
        if self.mode == EVERY {
            let minutes: u32 = self.minutes.text.trim().parse().ok().filter(|it| *it > 0)?;
            return Some(json!({ "type": EVERY, "everyMs": u64::from(minutes) * 60_000 }));
        }
        let mut schedule = json!({ "type": AT, "timeOfDay": clock::read(&self.time)? });
        // No day and every day both mean daily.
        if (1..7).contains(&self.days.len()) {
            schedule["weekdays"] = json!(self.days);
        }
        Some(schedule)
    }

    fn is_whole(&self) -> bool {
        let written = |edit: &TextEdit| !edit.text.trim().is_empty();
        written(&self.title) && written(&self.prompt) && self.schedule().is_some()
    }
}

fn adding(app: &mut App) -> &mut Adding {
    &mut held_mut(app).routine
}

pub fn open(app: &mut App, tx: &mut Tx, at: &BotRef) {
    *adding(app) = Adding { of: Some(at.clone()), ..Adding::default() };
    t3_ui::open(app, tx, DIALOG);
    tx.focus_when_shown("routine-title", false);
}

pub fn draw(app: &App) {
    let state = &held(app).routine;
    let title = t(app, "Add a routine", &[]);
    Dialog::new(DIALOG, title).locked(state.saving).build(app, |dialog| {
        let name = t(app, "Title", &[]);
        let prompt = t(app, "Prompt", &[]);
        let name_field = line(
            app,
            "routine-title",
            name.clone(),
            &state.title,
            TITLE,
            |app| &mut adding(app).title,
            String::new(),
        );
        let prompt_field =
            area(app, "routine-prompt", prompt.clone(), &state.prompt, PROMPT, |app| {
                &mut adding(app).prompt
            });
        let modes = [(AT, t(app, "Fixed time", &[])), (EVERY, t(app, "Interval", &[]))];
        let label = t(app, "Schedule", &[]);
        let modes = choices(
            app,
            "routine-mode",
            label.clone(),
            &modes,
            Some(state.mode),
            |app, _, mode| {
                adding(app).mode = mode;
            },
        );
        let when = if state.mode == AT { at_time(app, state) } else { every(app, state) };
        let schedule = rune::col().w_full().gap(10.0).child(modes).child(when);
        let save = Button::new(t(app, "Add", &[]))
            .key("add")
            .primary()
            .size(ButtonSize::Sm)
            .disabled(state.saving || !state.is_whole())
            .on_press(save);
        dialog
            .child(labelled(app, name, name_field, None))
            .child(labelled(app, prompt, prompt_field, None))
            .child(labelled(app, label, schedule, None))
            .cancel(t(app, "Cancel", &[]))
            .action(save)
    });
}

fn caption(app: &App, words: String) -> El {
    text(words).font(font::ROW).color(app.colors.text_muted)
}

fn at_time(app: &App, state: &Adding) -> El {
    let field = TimeField::new(&state.time)
        .key("routine-time")
        .label(t(app, "Run at", &[]))
        .width(Some(112.0))
        .on_edit(|app: &mut App| &mut adding(app).time)
        .build(&app.kit);
    let days = [1, 2, 3, 4, 5, 6, 0].map(|day| {
        let name = copy::day(app, usize::from(day));
        let short: String = name.chars().take(2).collect();
        Button::new(short)
            .key(format!("day-{day}"))
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Sm)
            .tooltip(name)
            .pressed(state.days.contains(&day))
            .on_press(move |app: &mut App, tx: &mut Tx| {
                let days = &mut adding(app).days;
                if !days.remove(&day) {
                    days.insert(day);
                }
                tx.animated();
            })
            .build(app)
    });
    let days = row().gap(4.0).children(days);
    row().w_full().gap(12.0).flex_wrap().items_center().child(field).child(days)
}

fn every(app: &App, state: &Adding) -> El {
    let minutes = t(app, "minutes", &[]);
    let field = input(&state.minutes, minutes.clone(), FieldSize::Md)
        .on_edit(|app: &mut App| &mut adding(app).minutes)
        .on_change(|app: &mut App, _: &mut Tx| {
            let minutes = &mut adding(app).minutes;
            if minutes.text.contains(|c: char| !c.is_ascii_digit()) {
                *minutes = TextEdit::new(minutes.text.replace(|c: char| !c.is_ascii_digit(), ""));
            }
        })
        .build(&app.kit)
        .key("routine-minutes");
    row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(caption(app, t_in(app, "before a number of minutes", "Every", &[])))
        .child(row().w(80.0).child(field))
        .child(caption(app, minutes))
}

fn save(app: &mut App, tx: &mut Tx) {
    let state = &held(app).routine;
    let Some(at) = state.of.clone() else { return };
    let (Some(schedule), Some(bot)) = (state.schedule(), bot(app, &at)) else { return };
    let payload = json!({
        "title": state.title.text.trim(),
        "prompt": state.prompt.text.trim(),
        "enabled": true,
        "schedule": schedule,
        "projectId": bot.project_id,
        "threadId": bot.thread_id,
        "workspaceStrategy": { "type": "root" },
        "modelSelection": bot.routine_model_selection.as_ref().unwrap_or(&bot.model_selection),
        "runtimeMode": "full-access",
        "interactionMode": "default",
        "creationSource": "web",
    });
    adding(app).saving = true;
    tx.animated();
    let failed = "Could not save it";
    ask(app, &at.environment, "scheduledTasks.upsert", payload, failed, |app, tx, answer| {
        adding(app).saving = false;
        if answer.is_some() {
            close(app, tx, DIALOG);
        }
    });
}
