//! Drawing pets from their sheets. A motion is four frames on a grid eight columns wide, two
//! motions to a row. Pets hold a still frame and play through once when something happens.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use rune::image::Image;
use rune::{El, ImageCache, PixelsWrap, Tx, el};
use serde_json::json;
use t3_core::App;
use t3_prefs::t;
use t3_store::Id;
use t3_timeline_user::{Picture, Source};

use crate::data::{BotRef, bots, state};
use crate::model::PetLibrary;

pub const BUILT_IN: [(&str, &str); 8] = [
    ("cat", "Cat"),
    ("dog", "Dog"),
    ("guinea-pig", "Guinea pig"),
    ("rabbit", "Rabbit"),
    ("hamster", "Hamster"),
    ("mouse", "Mouse"),
    ("parrot", "Parrot"),
    ("goldfish", "Goldfish"),
];

/// Every pet's own motions, in the order of its sheet.
pub const STATES: [&str; 13] = [
    "idle",
    "sleeping",
    "greeting",
    "thinking",
    "working",
    "searching",
    "talking",
    "happy",
    "needs-you",
    "oops",
    "calling",
    "answering",
    "walking",
];

/// How many motions a pet can be taught.
pub const MOST_LEARNED: usize = 6;

/// Frames of one play through, there and back.
const PLAY: [u8; 7] = [0, 1, 2, 3, 2, 1, 0];
const FRAME: Duration = Duration::from_millis(140);

/// A built-in pet's sheet, as a PNG.
pub fn sheet(pet: &str) -> Option<&'static [u8]> {
    macro_rules! png {
        ($name:literal) => {
            include_bytes!(concat!("../../../../web/public/bots/pets/", $name, ".png"))
        };
    }
    Some(match pet {
        "cat" => png!("cat"),
        "dog" => png!("dog"),
        "guinea-pig" => png!("guinea-pig"),
        "rabbit" => png!("rabbit"),
        "hamster" => png!("hamster"),
        "mouse" => png!("mouse"),
        "parrot" => png!("parrot"),
        "goldfish" => png!("goldfish"),
        _ => return None,
    })
}

/// Decoded sheets, by pet and whether it is the small one.
#[derive(Default)]
pub struct Sheets {
    cache: RefCell<Option<ImageCache>>,
    images: RefCell<HashMap<(&'static str, bool), Image>>,
}

/// The motion a bot's pet plays through now.
#[derive(Default)]
pub struct Motion {
    playing: Option<(BotRef, Id, usize)>,
    /// Tells a new play from the one it cut short.
    turn: u64,
}

/// Plays a motion once.
pub fn play(app: &mut App, tx: &mut Tx, at: &BotRef, motion: impl Into<Id>) {
    let playing = &mut state(app).motion;
    playing.turn += 1;
    playing.playing = Some((at.clone(), motion.into(), 0));
    let turn = playing.turn;
    next_frame(app, turn);
    tx.instant();
}

fn next_frame(app: &App, turn: u64) {
    t3_ui::after(app, FRAME, move |app, tx| {
        let motion = &mut state(app).motion;
        if motion.turn != turn {
            return;
        }
        if let Some((_, _, frame)) = &mut motion.playing {
            *frame += 1;
            if *frame < PLAY.len() {
                next_frame(app, turn);
            } else {
                motion.playing = None;
            }
        }
        tx.instant();
    });
}

/// A bot's pet doing what the bot does.
pub fn of_bot(app: &App, at: &BotRef, pet: &str, resting: &str, size: f32) -> El {
    let playing = bots(app).motion.playing.as_ref().filter(|(bot, ..)| bot == at);
    match playing {
        Some((_, motion, frame)) => frame_of(app, &at.environment, pet, motion, PLAY[*frame], size),
        None => frame_of(app, &at.environment, pet, resting, 0, size),
    }
}

/// A pet at rest in one of its motions.
pub fn avatar(app: &App, environment: &str, pet: &str, motion: &str, size: f32) -> El {
    frame_of(app, environment, pet, motion, 0, size)
}

fn frame_of(app: &App, environment: &str, pet: &str, motion: &str, frame: u8, size: f32) -> El {
    let empty = el().w(size).h(size);
    let library = bots(app).machines.get(environment).map(|it| &it.pets);
    let Some(drawn) = find(library, pet, motion) else { return empty };
    let sheet = match drawn.own {
        Some(version) => {
            // The server ignores the version; it only sets this drawing apart from the last.
            let resource = json!({ "_tag": "bot-pet-sheet", "petId": pet, "version": version });
            let source = Source::resource(&environment.into(), &resource);
            match t3_timeline_user::image(app, &source, Some(sheet_side(size))) {
                Picture::Ready(image) => Some(image),
                _ => None,
            }
        }
        None => built_in(app, pet, size),
    };
    let Some(sheet) = sheet else { return empty };
    let fit = fit(pet);
    let cell = fit.scale * CELL * size;
    let column = (drawn.index % 2 * 4 + usize::from(frame)) as f32;
    let row = (drawn.index / 2) as f32;
    let rows = drawn.count.div_ceil(2) as f32;
    let pixels = [-column * cell, -row * cell, 8.0 * cell, rows * cell];
    let picture = el().w(cell).h(cell).absolute(fit.left * size, fit.top * size).pixels_wrap(
        sheet.pixels(),
        pixels,
        PixelsWrap::Extend,
    );
    empty.child(picture)
}

struct Drawn<'a> {
    /// The bot's server has the sheet, under this name.
    own: Option<&'a str>,
    index: usize,
    count: usize,
}

/// Where a motion is drawn, or the nearest one the pet has.
fn find<'a>(library: Option<&'a PetLibrary>, pet: &str, motion: &str) -> Option<Drawn<'a>> {
    let place = |states: &[Id], motion: &str| states.iter().position(|it| &**it == motion);
    let near = match motion {
        "calling" => "searching",
        "answering" => "greeting",
        "walking" => "idle",
        _ => "idle",
    };
    if let Some(own) = library.and_then(|it| it.custom.iter().find(|own| &*own.id == pet)) {
        let index = place(&own.states, motion).or_else(|| place(&own.states, near)).unwrap_or(0);
        return Some(Drawn { own: Some(&own.sheet), index, count: own.states.len().max(1) });
    }
    sheet(pet)?;
    if let Some(index) = STATES.iter().position(|it| *it == motion) {
        return Some(Drawn { own: None, index, count: STATES.len() });
    }
    let learned = library.and_then(|it| it.overlays.iter().find(|it| &*it.pet_id == pet));
    if let Some(learned) = learned
        && let Some(index) = place(&learned.states, motion)
    {
        return Some(Drawn { own: Some(&learned.sheet), index, count: learned.states.len() });
    }
    Some(Drawn { own: None, index: 0, count: STATES.len() })
}

/// The longest side to decode a sheet at. Two sizes, so lists of small pets stay light.
fn sheet_side(size: f32) -> f32 {
    if size <= 48.0 { 320.0 } else { 768.0 }
}

fn built_in(app: &App, pet: &str, size: f32) -> Option<Image> {
    let sheets = app.get::<Sheets>();
    let name = BUILT_IN.iter().find(|(id, _)| *id == pet)?.0;
    let slot = (name, size <= 48.0);
    if let Some(image) = sheets.images.borrow().get(&slot) {
        return image.is_ready().then(|| image.clone());
    }
    let handle = app.handle.clone()?;
    let mut cache = sheets.cache.borrow_mut();
    let cache = cache.get_or_insert_with(|| {
        ImageCache::new(Arc::new(move || handle.update(|_: &mut App, tx: &mut Tx| tx.instant())))
    });
    let image = cache.load_scaled(sheet(name)?, sheet_side(size), 2.0);
    sheets.images.borrow_mut().insert(slot, image.clone());
    image.is_ready().then_some(image)
}

const CELL: f32 = 192.0;

struct Fit {
    scale: f32,
    left: f32,
    top: f32,
}

/// Animals fill their squares differently, so each is scaled to look as large as the others and
/// stands on the same floor. Numbers from `botPetFit.ts`.
fn fit(pet: &str) -> Fit {
    // Resting box and drawn area, then how far any frame reaches.
    let (rest, area, reach): ([f32; 4], f32, [f32; 4]) = match pet {
        "cat" => ([40., 16., 153., 182.], 11147., [19., 10., 172., 182.]),
        "dog" => ([33., 14., 159., 182.], 12859., [10., 11., 182., 182.]),
        "guinea-pig" => ([12., 46., 180., 182.], 15907., [12., 31., 180., 182.]),
        "rabbit" => ([27., 33., 164., 182.], 13909., [15., 23., 177., 182.]),
        "hamster" => ([28., 26., 164., 182.], 14013., [23., 20., 170., 182.]),
        "mouse" => ([21., 39., 171., 182.], 10788., [10., 25., 182., 182.]),
        "parrot" => ([33., 24., 159., 182.], 10554., [24., 17., 168., 182.]),
        "goldfish" => ([12., 15., 179., 182.], 16378., [10., 13., 182., 182.]),
        _ => return Fit { scale: 1.0 / CELL, left: 0.0, top: 0.0 },
    };
    let floats = pet == "goldfish";
    let bounds = (rest[2] - rest[0]) * (rest[3] - rest[1]);
    let looks = (bounds.sqrt() * area.sqrt()).sqrt();
    let room = if floats { 1.0 } else { 0.94 };
    let scale = (0.64 / looks).min(1.0 / (reach[2] - reach[0])).min(room / (reach[3] - reach[1]));
    Fit {
        scale,
        left: 0.5 - scale * (reach[0] + reach[2]) / 2.0,
        top: if floats {
            0.5 - scale * (reach[1] + reach[3]) / 2.0
        } else {
            0.94 - scale * reach[3]
        },
    }
}

pub fn is_built_in(pet: &str) -> bool {
    BUILT_IN.iter().any(|(id, _)| *id == pet)
}

pub fn label(app: &App, environment: &str, pet: &str) -> String {
    let own = bots(app).machines.get(environment).map(|it| &it.pets.custom);
    if let Some(own) = own.and_then(|own| own.iter().find(|it| &*it.id == pet)) {
        return own.label.clone();
    }
    BUILT_IN.iter().find(|(id, _)| *id == pet).map_or(String::new(), |(_, name)| t(app, name, &[]))
}

pub fn species<'a>(app: &'a App, environment: &str, pet: &'a str) -> &'a str {
    let own = bots(app).machines.get(environment).map(|it| &it.pets.custom);
    own.and_then(|own| own.iter().find(|it| &*it.id == pet)).map_or(pet, |it| &it.species)
}

/// Motions taught to a pet, beyond the ones all pets have.
pub fn learned(app: &App, environment: &str, pet: &str) -> Vec<Id> {
    let Some(library) = bots(app).machines.get(environment).map(|it| &it.pets) else {
        return Vec::new();
    };
    let own = library.custom.iter().find(|it| &*it.id == pet).map(|it| &it.states);
    let taught = library.overlays.iter().find(|it| &*it.pet_id == pet).map(|it| &it.states);
    let states = own.or(taught).into_iter().flatten();
    states.filter(|it| !STATES.contains(&&***it)).cloned().collect()
}

pub fn motion_label(motion: &str) -> String {
    motion.replace('-', " ")
}

/// What a pet plays when it is fed or petted: a taught motion that fits, else its happy one.
pub fn care_motion(app: &App, at: &BotRef, pet: &str, feeding: bool) -> Id {
    let words: &[&str] = match feeding {
        true => &["eat", "munch", "chew", "nibbl", "snack", "food", "feed", "treat"],
        false => &["purr", "wag", "happy", "zoom", "pounce", "chase"],
    };
    let taught = learned(app, &at.environment, pet);
    let fits = taught.into_iter().find(|it| words.iter().any(|word| it.contains(word)));
    fits.unwrap_or_else(|| "happy".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CustomPet, PetOverlay};

    #[test]
    fn a_motion_is_found_on_the_sheet_that_has_it() {
        let library = PetLibrary {
            custom: vec![CustomPet {
                id: "rex".into(),
                states: vec!["idle".into(), "greeting".into()],
                ..CustomPet::default()
            }],
            overlays: vec![PetOverlay {
                pet_id: "cat".into(),
                states: vec!["yawning".into()],
                ..PetOverlay::default()
            }],
        };
        let place = |pet, motion| {
            let drawn = find(Some(&library), pet, motion).unwrap();
            (drawn.own.is_some(), drawn.index, drawn.count)
        };
        assert_eq!(place("cat", "sleeping"), (false, 1, 13));
        assert_eq!(place("cat", "yawning"), (true, 0, 1));
        assert_eq!(place("cat", "juggling"), (false, 0, 13));
        assert_eq!(place("rex", "answering"), (true, 1, 2));
        assert!(find(None, "gone", "idle").is_none());
    }
}
