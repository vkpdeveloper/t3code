//! Teaching a pet a motion of its own, and taking one back.

use rune::{El, TextEdit, Tx, col, row, text};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::{Arg, t};
use t3_store::Id;
use t3_ui::{Button, ButtonKind, ButtonSize, Dialog, close, font, labelled, motion as moves};

use super::{fields, held, held_mut};
use crate::data::{BotRef, bot, bots, load_pets};
use crate::model::PetJob;
use crate::{pet_jobs, pets};

const DIALOG: &str = "bot-teach";
const MOTION: usize = 80;

/// Motions to suggest, for each kind of animal.
const STARTERS: [(&str, &[&str]); 8] = [
    ("cat", &["stretching", "grooming", "eating", "zoomies"]),
    ("dog", &["tail wag", "yawning", "fetching", "rolling over"]),
    ("rabbit", &["binky", "nose twitch", "flopping"]),
    ("guinea-pig", &["popcorning", "munching hay"]),
    ("hamster", &["stuffing cheeks", "yawning"]),
    ("mouse", &["nibbling", "whisker clean"]),
    ("parrot", &["head bob", "preening", "wing stretch"]),
    ("goldfish", &["bubble blowing", "loop the loop"]),
];

#[derive(Default)]
pub struct Teaching {
    environment: Option<EnvironmentId>,
    pet: Id,
    motion: TextEdit,
    busy: bool,
    error: Option<String>,
    /// The drawing asked for here.
    job: Option<Id>,
    /// The learned motion the pet shows.
    shown: Option<Id>,
}

fn teaching(app: &mut App) -> &mut Teaching {
    &mut held_mut(app).teach
}

pub fn open(app: &mut App, tx: &mut Tx, at: &BotRef) {
    let Some(pet) = bot(app, at).map(|bot| bot.pet.clone()) else { return };
    *teaching(app) =
        Teaching { environment: Some(at.environment.clone()), pet, ..Teaching::default() };
    t3_ui::open(app, tx, DIALOG);
    tx.focus_when_shown("motion", false);
}

/// Sends one request about the pet. What it says when refused shows in the dialog.
fn ask(
    app: &mut App,
    tx: &mut Tx,
    method: &str,
    mut payload: Value,
    then: fn(&mut App, &mut Tx, Value),
) {
    let state = teaching(app);
    let Some(environment) = state.environment.clone() else { return };
    payload["petId"] = json!(state.pet);
    (state.busy, state.error) = (true, None);
    tx.animated();
    app.call(&environment, method, payload, move |app, tx, answer| {
        teaching(app).busy = false;
        match answer {
            Ok(answer) => then(app, tx, answer),
            Err(error) => {
                let why = pet_jobs::refusal(app, &error);
                teaching(app).error = Some(why);
            }
        }
        tx.animated();
    });
}

fn submit(app: &mut App, tx: &mut Tx) {
    let motion = held(app).teach.motion.text.trim().to_owned();
    if motion.is_empty() || held(app).teach.busy {
        return;
    }
    ask(app, tx, "botPets.learnMotion", json!({ "motion": motion }), |app, _, mut job| {
        let state = teaching(app);
        state.motion = TextEdit::default();
        state.job = serde_json::from_value(job["id"].take()).ok();
    });
}

fn reload(app: &mut App, _: &mut Tx, _: Value) {
    if let Some(environment) = &held(app).teach.environment {
        load_pets(app, environment);
    }
}

pub fn draw(app: &App) {
    let state = &held(app).teach;
    let Some(environment) = &state.environment else { return };
    let title = t(app, "Teach a motion", &[]);
    Dialog::new(DIALOG, title).width(448.0).build(app, |dialog| {
        let pet = &*state.pet;
        let jobs = bots(app).machines.get(environment).map_or(&[][..], |it| &it.jobs);
        let about = |job: &&PetJob| &*job.pet_id == pet;
        // A motion the bot asked for in chat shows here too.
        let own = jobs.iter().find(|job| Some(&job.id) == state.job.as_ref());
        let pending = || jobs.iter().filter(about).find(|job| !job.is_new_pet() && job.is_active());
        let job = own.or_else(pending);
        let whole = jobs.iter().filter(about).find(|job| job.is_new_pet() && job.is_active());
        let learned = pets::learned(app, environment, pet);
        let full = learned.len() >= pets::MOST_LEARNED;
        let drawing = job.is_some_and(PetJob::is_active);

        let mut dialog = dialog.child(shown(app, state, environment, job)).child(field(
            app,
            state,
            state.busy || drawing || full,
        ));
        let starters = starters(app, environment, pet, &learned);
        if !full && !starters.is_empty() {
            let starters = starters.into_iter().map(|motion| {
                Button::new(motion)
                    .key(motion)
                    .kind(ButtonKind::Secondary)
                    .size(ButtonSize::Compact)
                    .pill()
                    .disabled(state.busy || drawing)
                    .on_press(move |app: &mut App, tx: &mut Tx| {
                        teaching(app).motion = TextEdit::new(motion);
                        tx.instant();
                    })
                    .build(app)
            });
            dialog = dialog.child(row().w_full().gap(6.0).flex_wrap().children(starters));
        }
        if let Some(whole) = whole {
            dialog = dialog.child(pet_jobs::item(app, environment, whole));
        } else if let Some(missing) = missing(app, state, environment) {
            dialog = dialog.child(missing);
        }
        if full {
            let words = pet_jobs::reason(app, "learned-state-limit");
            let words = text(words).font(font::ROW).color(app.colors.text_muted).wrap();
            dialog = dialog.child(words);
        }
        if let Some(job) = job {
            dialog = dialog.child(pet_jobs::item(app, environment, job));
        }
        if let Some(why) = &state.error {
            let words = text(why.clone()).font(font::ROW).color(app.colors.error).wrap();
            dialog = dialog.child(words.role("alert"));
        }
        if !learned.is_empty() {
            let rows = learned.iter().map(|motion| learned_row(app, state, motion));
            dialog = dialog.child(col().w_full().gap(2.0).children(rows));
        }
        if !pets::is_built_in(pet) {
            let delete = Button::new(t(app, "Delete pet", &[]))
                .key("delete-pet")
                .kind(ButtonKind::GhostDanger)
                .disabled(state.busy || drawing)
                .on_press(|app: &mut App, tx: &mut Tx| {
                    ask(app, tx, "botPets.delete", json!({}), |app, tx, answer| {
                        reload(app, tx, answer);
                        close(app, tx, DIALOG);
                    });
                });
            dialog = dialog.footer_lead(delete.build(app));
        }
        let empty = state.motion.text.trim().is_empty();
        let teach = Button::new(t(app, "Teach", &[]))
            .key("teach")
            .primary()
            .disabled(state.busy || drawing || full || empty)
            .on_press(submit);
        dialog.cancel(t(app, "Close", &[])).action(teach)
    });
}

/// The pet in the motion the pointer is on, or in the one it just learned.
fn shown(app: &App, state: &Teaching, environment: &EnvironmentId, job: Option<&PetJob>) -> El {
    let done = job.filter(|job| &*job.status == "ready").and_then(|job| job.state_id.as_ref());
    let motion = state.shown.as_ref().or(done).map_or("idle", |it| it);
    let name = pets::label(app, environment, &state.pet);
    row()
        .w_full()
        .gap(12.0)
        .items_center()
        .child(pets::avatar(app, environment, &state.pet, motion, 40.0))
        .child(text(name).font(font::ROW_MEDIUM).color(app.colors.text).truncate())
}

fn field(app: &App, state: &Teaching, disabled: bool) -> El {
    let label = t(app, "Motion or feeling", &[]);
    let field = t3_ui::input(&state.motion, label.clone(), t3_ui::FieldSize::Md)
        .placeholder(t(app, "Stretching, zoomies, begging", &[]))
        .disabled(disabled)
        .on_edit(|app: &mut App| &mut teaching(app).motion)
        .on_change(|app: &mut App, _: &mut Tx| {
            fields::keep_within(&mut teaching(app).motion, MOTION);
        })
        .on_submit(submit)
        .build(&app.kit)
        .key("motion");
    labelled(app, label, field, None)
}

fn starters(app: &App, environment: &str, pet: &str, learned: &[Id]) -> Vec<&'static str> {
    let species = pets::species(app, environment, pet);
    let known = STARTERS.iter().find(|(id, _)| *id == species).map_or(&[][..], |(_, it)| *it);
    let is_new = |motion: &&&str| !learned.iter().any(|it| **it == *motion.replace(' ', "-"));
    known.iter().filter(is_new).copied().collect()
}

/// The built-in motions a user's own pet does not have yet, and the way to draw them.
fn missing(app: &App, state: &Teaching, environment: &str) -> Option<El> {
    let own = &bots(app).machines.get(environment)?.pets.custom;
    let missing = own.iter().find(|it| it.id == state.pet)?.missing.len();
    if missing == 0 {
        return None;
    }
    let count = [("count", Arg::from(missing as i64))];
    let words = text(t(app, "{count} motions not drawn yet", &count));
    let words = words.font(font::ROW).color(app.colors.text_muted).grow(1.0).shrink();
    let draw = Button::new(t(app, "Draw them", &[]))
        .key("draw-missing")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Xs)
        .disabled(state.busy)
        .on_press(|app: &mut App, tx: &mut Tx| {
            ask(app, tx, "botPets.drawMissing", json!({}), |_, _, _| {});
        });
    Some(row().w_full().gap(8.0).items_center().child(words).child(draw.build(app)))
}

fn learned_row(app: &App, state: &Teaching, motion: &Id) -> El {
    let c = &app.colors;
    let (over, gone) = (motion.clone(), motion.clone());
    let remove = Button::new(t(app, "Remove", &[]))
        .key("remove")
        .kind(ButtonKind::GhostDanger)
        .size(ButtonSize::Xs)
        .disabled(state.busy)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            ask(app, tx, "botPets.forgetMotion", json!({ "stateId": gone }), reload);
        });
    row()
        .key(format!("learned-{motion}"))
        .w_full()
        .h(32.0)
        .hover_group()
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(8.0)
        .hover_fill(c.hover())
        .on_hover_change(move |app: &mut App, enters, tx: &mut Tx| {
            let shown = &mut teaching(app).shown;
            if enters {
                *shown = Some(over.clone());
            } else if shown.as_ref() == Some(&over) {
                *shown = None;
            }
            tx.instant();
        })
        .child(
            text(pets::motion_label(motion))
                .font(font::ROW)
                .color(c.text)
                .truncate()
                .grow(1.0)
                .shrink(),
        )
        .child(moves::reveal_on_hover(remove.build(app), format!("learned-{motion}")))
}
