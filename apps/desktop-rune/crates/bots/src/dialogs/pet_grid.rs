//! Every pet a bot can have on its machine, and the way to add one from a photo.

use rune::{El, Tx, col, row, text};
use t3_core::{App, EnvironmentId};
use t3_prefs::{Arg, t, t_in};
use t3_store::Id;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font};

use super::add_pet::{self, For};
use super::{held, held_mut};
use crate::data::bots;
use crate::model::CustomPet;
use crate::pets;

const COLUMNS: usize = 4;

pub fn view(
    app: &App,
    environment: &EnvironmentId,
    chosen: &str,
    adds_for: For,
    pick: impl Fn(&mut App, &mut Tx, &Id) + Clone + 'static,
) -> El {
    let custom = bots(app).machines.get(environment).map_or(&[][..], |it| &it.pets.custom);
    let mut tiles: Vec<_> = pets::BUILT_IN
        .iter()
        .map(|(pet, _)| tile(app, environment, (*pet).into(), None, chosen, pick.clone()))
        .chain(custom.iter().map(|pet| {
            tile(
                app,
                environment,
                pet.id.clone(),
                drawn(app, environment, pet),
                chosen,
                pick.clone(),
            )
        }))
        .collect();
    let mut rows = Vec::new();
    while !tiles.is_empty() {
        let rest = tiles.split_off(tiles.len().min(COLUMNS));
        let gaps = COLUMNS - tiles.len();
        let gaps = (0..gaps).map(|_| col().grow(1.0).flex_basis(0.0));
        rows.push(row().w_full().gap(8.0).children(tiles).children(gaps));
        tiles = rest;
    }
    let at = environment.clone();
    let add = Button::new(t(app, "Add your own pet", &[]))
        .key("add-pet")
        .lead(Icon::Plus)
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .on_press(move |app: &mut App, tx: &mut Tx| add_pet::open(app, tx, &at, adds_for));
    let grid = col().w_full().gap(8.0).role("radiogroup").label(t(app, "Pet", &[])).children(rows);
    col().w_full().gap(8.0).child(grid).child(row().child(add.build(app)))
}

/// How far the drawing of a user's own pet is, while it is not whole.
fn drawn(app: &App, environment: &str, pet: &CustomPet) -> Option<String> {
    let total = pets::STATES.len();
    let jobs = bots(app).machines.get(environment).map_or(&[][..], |it| &it.jobs);
    let job = jobs.iter().find(|job| job.is_new_pet() && job.pet_id == pet.id && job.is_active());
    let total_arg = ("total", Arg::from(total as i64));
    if let Some(job) = job {
        if &*job.status == "queued" {
            return Some(t_in(app, "a pet waiting to be drawn", "Waiting", &[]));
        }
        let before = total - job.states.as_ref().map_or(total, |it| it.len().min(total));
        let current = before + (job.progress.done + 1).min(job.progress.total) as usize;
        let current = ("current", Arg::from(current as i64));
        return Some(t(app, "Drawing {current} of {total}", &[current, total_arg]));
    }
    let missing = pet.missing.len();
    let drawn = ("drawn", Arg::from(total.saturating_sub(missing) as i64));
    (missing > 0).then(|| t(app, "{drawn} of {total} drawn", &[drawn, total_arg]))
}

fn tile(
    app: &App,
    environment: &EnvironmentId,
    pet: Id,
    drawing: Option<String>,
    chosen: &str,
    pick: impl Fn(&mut App, &mut Tx, &Id) + 'static,
) -> El {
    let c = &app.colors;
    let on = &*pet == chosen;
    let greets = on || held(app).greeting.as_ref() == Some(&pet);
    let motion = if greets { "greeting" } else { "idle" };
    let name = pets::label(app, environment, &pet);
    let (over, picked) = (pet.clone(), pet.clone());
    col()
        .key(format!("pet-{pet}"))
        .grow(1.0)
        .flex_basis(0.0)
        .min_w(0.0)
        .px(6.0)
        .py(8.0)
        .gap(4.0)
        .items_center()
        .radius(8.0)
        .border(1.0, if on { c.accent } else { c.hairline })
        .fill(if on { c.row_selected } else { c.canvas.alpha(0.0) })
        .hover_fill(if on { c.row_selected } else { c.row_hover })
        .role("radio")
        .label(name.clone())
        .checked(on)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_hover_change(move |app: &mut App, enters, tx: &mut Tx| {
            let greeting = &mut held_mut(app).greeting;
            if enters {
                *greeting = Some(over.clone());
            } else if greeting.as_ref() == Some(&over) {
                *greeting = None;
            }
            tx.instant();
        })
        .on_press(move |app: &mut App, tx: &mut Tx| {
            pick(app, tx, &picked);
            tx.animated();
        })
        .child(pets::avatar(app, environment, &pet, motion, 40.0))
        .child(
            text(name)
                .font(font::SMALL)
                .color(if on { c.text } else { c.text_muted })
                .truncate()
                .shrink(),
        )
        .children(drawing.map(|it| text(it).font(font::MICRO).color(c.text_faint).truncate()))
}
