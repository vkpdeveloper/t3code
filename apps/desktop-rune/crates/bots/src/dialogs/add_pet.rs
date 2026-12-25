//! A pet drawn from a photo of the user's own animal. The pet can be used at once; its motions are
//! drawn in the background.

use std::collections::HashMap;
use std::path::PathBuf;

use rune::{El, TextEdit, Tx, el, row, text};
use serde_json::json;
use t3_core::{App, EnvironmentId};
use t3_prefs::{Arg, t, t_in};
use t3_store::Id;
use t3_timeline_user::{Media, Source, thumbnail};
use t3_ui::{
    Button, ButtonKind, Dialog, FieldSize, Select, SelectOption, choose_files, close, font,
    labelled,
};

use super::machines::{not_ready, ready};
use super::{create, fields, held, held_mut, settings};
use crate::{copy, data, files, pet_jobs};

const DIALOG: &str = "bot-add-pet";
const NAME: usize = 40;

const SPECIES: [(&str, &str); 8] = [
    ("cat", "Cat"),
    ("dog", "Dog"),
    ("guinea-pig", "Guinea pig"),
    ("rabbit", "Rabbit"),
    ("hamster", "Hamster"),
    ("mouse", "Mouse"),
    ("parrot", "Parrot"),
    ("goldfish", "Goldfish"),
];

/// Which bot takes the pet once it is there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum For {
    #[default]
    Create,
    Settings,
}

#[derive(Default)]
pub struct Adding {
    adds_for: For,
    /// The bot's machine.
    home: Option<EnvironmentId>,
    /// The machine that draws and keeps the pet.
    machine: Option<EnvironmentId>,
    photo: Option<PathBuf>,
    name: TextEdit,
    species: Option<String>,
    busy: bool,
    error: Option<String>,
    /// Why a machine cannot draw. One that has not said is not here.
    cannot: HashMap<EnvironmentId, &'static str>,
}

fn adding(app: &mut App) -> &mut Adding {
    &mut held_mut(app).add_pet
}

pub fn open(app: &mut App, tx: &mut Tx, home: &EnvironmentId, adds_for: For) {
    *adding(app) = Adding {
        adds_for,
        home: Some(home.clone()),
        machine: Some(home.clone()),
        ..Adding::default()
    };
    for id in ready(app) {
        let at = id.clone();
        app.call(&id, "botPets.drawingAvailability", json!({}), move |app, tx, answer| {
            let why = match answer.ok().as_ref().and_then(|it| it.as_str()) {
                Some("no-codex") => "Needs Codex",
                Some("signed-out") => "Codex is signed out",
                Some("image-generation-off") => "Image generation is off in Codex",
                _ => return,
            };
            adding(app).cannot.insert(at, why);
            tx.animated();
        });
    }
    t3_ui::open(app, tx, DIALOG);
}

fn choose_photo(app: &mut App, tx: &mut Tx) {
    let photos = [("Photos", &["png", "jpg", "jpeg", "webp", "gif"][..])];
    choose_files(tx, &t(app, "Choose a photo", &[]), &photos, |app, paths, tx| {
        let Some(path) = paths.into_iter().next() else { return };
        let why = files::refuse(&path).map(|why| t(app, why, &[]));
        let state = adding(app);
        if why.is_none() {
            state.photo = Some(path);
        }
        state.error = why;
        tx.animated();
    });
}

pub fn draw(app: &App) {
    let state = &held(app).add_pet;
    let Some(machine) = &state.machine else { return };
    let title = t(app, "Add your own pet", &[]);
    Dialog::new(DIALOG, title).width(448.0).locked(state.busy).build(app, |dialog| {
        let c = &app.colors;
        let name = t(app, "Name", &[]);
        let name_field = fields::line(
            app,
            "pet-name",
            name.clone(),
            &state.name,
            NAME,
            |app| &mut adding(app).name,
            String::new(),
        );
        let species_label = t(app, "Species", &[]);
        let species = Select::new("pet-species", species_label.clone())
            .size(FieldSize::Md)
            .fill_width()
            .disabled(state.busy)
            .current(state.species.as_deref().unwrap_or(SPECIES[0].0))
            .on_change(|app, id, tx| {
                adding(app).species = Some(id.to_owned());
                tx.animated();
            });
        let species = SPECIES
            .iter()
            .fold(species, |select, (id, name)| select.option(*id, t(app, name, &[])))
            .option("other", t_in(app, "species of pet", "Other", &[]));
        let cannot = state.cannot.get(machine);
        let note = if let Some(why) = cannot {
            Some(text(t(app, why, &[])).color(c.error))
        } else if Some(machine) != state.home.as_ref() {
            let label = copy::machine_name(app, machine).unwrap_or_default();
            let words = "Only bots on {machine} can use this pet.";
            let words = t(app, words, &[("machine", Arg::from(label))]);
            Some(text(words).color(c.text_muted))
        } else {
            None
        };
        let error = state.error.as_ref().map(|why| text(why.clone()).color(c.error).role("alert"));
        let make = Button::new(t(app, "Make my pet", &[]))
            .key("make")
            .primary()
            .disabled(
                state.busy
                    || cannot.is_some()
                    || state.photo.is_none()
                    || state.name.text.trim().is_empty(),
            )
            .on_press(make);
        let dialog = dialog
            .child(photo(app, state))
            .child(labelled(app, name, name_field, None))
            .child(labelled(app, species_label, species.build(app), None))
            .child(drawn_on(app, state, machine));
        let notes = not_ready(app)
            .into_iter()
            .chain(note.into_iter().chain(error).map(|words| words.font(font::ROW).wrap()));
        notes.fold(dialog, Dialog::child).cancel(t(app, "Cancel", &[])).action(make)
    });
}

fn photo(app: &App, state: &Adding) -> El {
    let shown = match &state.photo {
        Some(path) => {
            let source = Source::File(path.as_path().into());
            let media = Media::image("pet-photo", source, t(app, "Photo of your pet", &[]));
            thumbnail(app, &media, [64.0, 64.0], 8.0)
        }
        None => el().w(64.0).h(64.0).radius(8.0).fill(app.colors.hover()),
    };
    let words = if state.photo.is_some() { "Choose another photo" } else { "Choose a photo" };
    let choose = Button::new(t(app, words, &[]))
        .key("photo")
        .kind(ButtonKind::Outline)
        .disabled(state.busy)
        .on_press(choose_photo);
    row().w_full().gap(12.0).items_center().child(shown).child(choose.build(app))
}

fn drawn_on(app: &App, state: &Adding, machine: &EnvironmentId) -> El {
    let label = t(app, "Drawn on", &[]);
    let options = ready(app).into_iter().map(|id| {
        let option = SelectOption::new(&*id, copy::machine_name(app, &id).unwrap_or_default());
        match state.cannot.get(&id) {
            Some(why) => option.detail(t(app, why, &[])).disabled(true),
            None => option,
        }
    });
    let select = Select::new("pet-machine", label.clone())
        .size(FieldSize::Md)
        .fill_width()
        .disabled(state.busy)
        .current(&**machine)
        .items(options)
        .on_change(|app, id, tx| {
            adding(app).machine = Some(id.into());
            tx.animated();
        });
    labelled(app, label, select.build(app), None)
}

fn fail(app: &mut App, tx: &mut Tx, why: String) {
    let state = adding(app);
    (state.busy, state.error) = (false, Some(why));
    tx.animated();
}

fn make(app: &mut App, tx: &mut Tx) {
    let state = adding(app);
    let (Some(machine), Some(photo)) = (state.machine.clone(), state.photo.clone()) else { return };
    let name = state.name.text.trim().to_owned();
    let species = state.species.clone().unwrap_or_else(|| SPECIES[0].0.to_owned());
    (state.busy, state.error) = (true, None);
    tx.animated();
    let at = machine.clone();
    files::photo(app, &machine, &photo, move |app, tx, sent| {
        let Some(photo) = sent else {
            let why = t(app, files::FAILED, &[]);
            return fail(app, tx, why);
        };
        let payload = json!({ "photoAttachmentId": photo, "name": name, "species": species });
        let to = at.clone();
        app.call(&at, "botPets.create", payload, move |app, tx, answer| match answer {
            Ok(mut job) => {
                adding(app).busy = false;
                data::load_pets(app, &to);
                close(app, tx, DIALOG);
                let pet: Option<Id> = serde_json::from_value(job["petId"].take()).ok();
                let state = &held(app).add_pet;
                // A pet drawn on another machine stays there, out of this bot's reach.
                if let Some(pet) = pet.filter(|_| state.home.as_ref() == Some(&to)) {
                    match state.adds_for {
                        For::Create => create::choose_pet(app, &pet),
                        For::Settings => settings::choose_pet(app, tx, &pet),
                    }
                }
            }
            Err(error) => {
                let why = pet_jobs::refusal(app, &error);
                fail(app, tx, why);
            }
        });
    });
}
