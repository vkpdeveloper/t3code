//! Handing a thread to a bot, with what it follows it up toward, and changing that later.

use rune::{El, TextEdit, Tx, col, el, row, text};
use serde_json::json;
use t3_core::{App, ThreadRef};
use t3_prefs::{t, t_in};
use t3_ui::{Button, ButtonSize, Dialog, close, font, labelled};

use super::fields::keep_within;
use super::{create, held, held_mut};
use crate::data::{self, BotRef, bot, thread_of};
use crate::model::Bot;
use crate::{pets, rules};

const DIALOG: &str = "bot-watch";
const GOAL: usize = 2000;

#[derive(Default)]
pub struct Watching {
    thread: Option<ThreadRef>,
    /// The bot whose goal is edited. None hands the thread to one.
    editing: Option<BotRef>,
    picked: Option<BotRef>,
    goal: TextEdit,
    saving: bool,
}

fn watching(app: &mut App) -> &mut Watching {
    &mut held_mut(app).watch
}

/// Opens it for a thread. With `editing`, that bot's goal is changed.
pub fn open(app: &mut App, tx: &mut Tx, thread: &ThreadRef, editing: Option<&BotRef>) {
    let goal = editing.and_then(|at| rules::session_of(at, bot(app, at)?, thread)?.goal.clone());
    *watching(app) = Watching {
        thread: Some(thread.clone()),
        editing: editing.cloned(),
        picked: None,
        goal: TextEdit::new(goal.unwrap_or_default()),
        saving: false,
    };
    t3_ui::open(app, tx, DIALOG);
    tx.focus_when_shown("watch-goal", false);
}

/// Bots that could watch the thread, which is every one but its own.
fn able<'a>(app: &'a App, thread: &ThreadRef) -> Vec<(BotRef, &'a Bot)> {
    data::all(app).filter(|(at, bot)| thread_of(at, bot) != *thread).collect()
}

/// The bot that was picked, or the first that does not watch the thread yet.
fn chosen(app: &App) -> Option<BotRef> {
    let state = &held(app).watch;
    let chosen = state.editing.as_ref().or(state.picked.as_ref());
    if let Some(at) = chosen.filter(|at| bot(app, at).is_some()) {
        return Some(at.clone());
    }
    let thread = state.thread.as_ref()?;
    let able = able(app, thread);
    let watches =
        |at: &BotRef, bot| rules::session_of(at, bot, thread).is_some_and(|it| it.watching);
    let free = able.iter().find(|(at, bot)| !watches(at, bot));
    free.or(able.first()).map(|(at, _)| at.clone())
}

pub fn draw(app: &App) {
    let state = &held(app).watch;
    let edits = state.editing.is_some();
    let title = t(app, if edits { "Edit goal" } else { "Watch with a bot" }, &[]);
    Dialog::new(DIALOG, title).width(448.0).locked(state.saving).build(app, |dialog| {
        let chosen = chosen(app);
        let save = if edits {
            t_in(app, "verb, saves a goal", "Save", &[])
        } else {
            t_in(app, "verb, hands the thread to a bot", "Watch", &[])
        };
        let save = Button::new(save)
            .key("save")
            .primary()
            .size(ButtonSize::Sm)
            .disabled(state.saving || chosen.is_none())
            .on_press(save_goal);
        let dialog = match (&chosen, &state.thread) {
            (Some(chosen), Some(thread)) => {
                let dialog = if edits { dialog } else { dialog.child(bots(app, thread, chosen)) };
                dialog.child(goal(app, state))
            }
            _ => dialog.child(none(app)),
        };
        dialog.cancel(t(app, "Cancel", &[])).action(save)
    });
}

fn none(app: &App) -> El {
    let make =
        Button::new(t(app, "Make a bot", &[])).key("make").primary().size(ButtonSize::Sm).on_press(
            |app: &mut App, tx: &mut Tx| {
                close(app, tx, DIALOG);
                create::open(app, tx);
            },
        );
    let words = text(t(app, "No bots yet.", &[])).font(font::ROW).color(app.colors.text_muted);
    col().w_full().gap(12.0).child(words).child(row().child(make.build(app)))
}

fn goal(app: &App, state: &Watching) -> El {
    let label = t(app, "Goal", &[]);
    let field = t3_ui::text_area(&state.goal, label.clone(), 3, 8)
        .placeholder(t(app, "Until when? (optional)", &[]))
        .on_edit(|app: &mut App| &mut watching(app).goal)
        .on_change(|app: &mut App, _: &mut Tx| keep_within(&mut watching(app).goal, GOAL))
        .build(&app.kit)
        .key("watch-goal");
    labelled(app, label, field, None)
}

fn bots(app: &App, thread: &ThreadRef, chosen: &BotRef) -> El {
    let c = &app.colors;
    let rows = able(app, thread).into_iter().map(|(at, bot)| {
        let on = at == *chosen;
        let paused = bot.paused.then(|| {
            let words = t_in(app, "status of a bot", "Paused", &[]);
            text(words).font(font::SMALL).color(c.text_muted)
        });
        let dot = el().w(6.0).h(6.0).radius(3.0).fill(if on { c.text } else { c.text.alpha(0.0) });
        let ring = row().size(14.0, 14.0).center().radius(7.0).child(dot);
        let ring = ring.border(1.5, if on { c.text } else { c.text_faint });
        let pet = pets::avatar(app, &at.environment, &bot.pet, "idle", 24.0);
        let name = text(bot.name.clone()).font(font::ROW_MEDIUM).color(c.text).truncate();
        row()
            .key(at.key())
            .w_full()
            .h(42.0)
            .px(12.0)
            .gap(12.0)
            .items_center()
            .radius(8.0)
            .border(1.0, if on { c.row_selected_border } else { c.hairline })
            .fill(if on { c.row_selected } else { c.canvas.alpha(0.0) })
            .hover_fill(if on { c.row_selected } else { c.row_hover })
            .role("radio")
            .label(bot.name.clone())
            .checked(on)
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, -1.5, c.focus)
            .on_press(move |app: &mut App, tx: &mut Tx| {
                watching(app).picked = Some(at.clone());
                tx.animated();
            })
            .child(ring)
            .child(pet)
            .child(name.grow(1.0).shrink())
            .children(paused)
    });
    col().w_full().gap(8.0).role("radiogroup").label(t(app, "Bot", &[])).children(rows)
}

fn save_goal(app: &mut App, tx: &mut Tx) {
    let Some(at) = chosen(app) else { return };
    let state = &held(app).watch;
    let Some(thread) = state.thread.clone() else { return };
    let goal = state.goal.text.trim();
    let mut payload = json!({
        "threadId": thread.thread,
        "watching": true,
        "goal": (!goal.is_empty()).then_some(goal),
    });
    if at.environment != thread.environment {
        payload["environmentId"] = json!(thread.environment);
    }
    let edits = state.editing.is_some();
    let failed = if edits { "Could not save the goal" } else { "Could not start watching" };
    watching(app).saving = true;
    tx.animated();
    data::change(app, &at, "bots.watchThread", payload, failed, |app, tx, done| {
        watching(app).saving = false;
        if done {
            close(app, tx, DIALOG);
        }
        tx.animated();
    });
}
