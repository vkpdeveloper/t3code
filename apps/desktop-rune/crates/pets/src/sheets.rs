//! Pet sprites: rows of four frames per state, two states to a row, drawn one frame at a time out
//! of the whole sheet. From `packages/contracts/src/botPets.ts`.

use std::collections::HashMap;
use std::sync::Arc;

use rune::{El, Pixels, PixelsWrap, el};
use serde_json::json;
use t3_core::{App, EnvironmentId};

use crate::presence::Learned;
use crate::{bots, publisher};

/// Seconds each frame shows while a pet moves.
pub const FRAME: f64 = 0.14;
const COLUMNS: usize = 8;
const FRAMES: usize = 4;
const CELL: u32 = 192;

const STATES: [&str; 13] = [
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

struct Species {
    id: &'static str,
    sheet: &'static [u8],
    /// The resting body: left, top, right, bottom and opaque area, in pixels of a cell.
    rest: [f32; 5],
    /// The bounds of every frame.
    reach: [f32; 4],
    /// Drawn centred instead of standing.
    floats: bool,
    /// Its `working` frames are a true cycle, such as a wheel.
    working_loops: bool,
}

macro_rules! sheet {
    ($name:literal) => {
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../web/public/bots/pets/",
            $name,
            ".png"
        ))
    };
}

macro_rules! species {
    ($($id:literal $rest:expr, $reach:expr, $floats:literal, $loops:literal;)*) => {
        [$(Species {
            id: $id, sheet: sheet!($id), rest: $rest, reach: $reach, floats: $floats,
            working_loops: $loops,
        }),*]
    };
}

static SPECIES: [Species; 8] = species![
    "cat" [40., 16., 153., 182., 11147.], [19., 10., 172., 182.], false, false;
    "dog" [33., 14., 159., 182., 12859.], [10., 11., 182., 182.], false, false;
    "guinea-pig" [12., 46., 180., 182., 15907.], [12., 31., 180., 182.], false, false;
    "rabbit" [27., 33., 164., 182., 13909.], [15., 23., 177., 182.], false, false;
    "hamster" [28., 26., 164., 182., 14013.], [23., 20., 170., 182.], false, true;
    "mouse" [21., 39., 171., 182., 10788.], [10., 25., 182., 182.], false, false;
    "parrot" [33., 24., 159., 182., 10554.], [24., 17., 168., 182.], false, false;
    "goldfish" [12., 15., 179., 182., 16378.], [10., 13., 182., 182.], true, true;
];

fn species(pet: &str) -> Option<&'static Species> {
    SPECIES.iter().find(|species| species.id == pet)
}

/// A built-in pet's sheet, as a PNG.
pub fn sheet_png(pet: &str) -> Option<&'static [u8]> {
    species(pet).map(|species| species.sheet)
}

/// A built-in pet at rest: the side of the square picture and its RGBA pixels.
pub fn portrait(pet: &str) -> Option<(u32, Vec<u8>)> {
    let image = rune::image::png_rgba8(sheet_png(pet)?).ok()?;
    let across = image.width() as usize * 4;
    let side = CELL as usize;
    let rows = image.into_raw();
    // Its first motion is resting, and the first frame of that is the still one.
    let pixels = rows.chunks_exact(across).take(side).flat_map(|row| &row[..side * 4]);
    Some((CELL, pixels.copied().collect()))
}

/// A cell's size and top left in a pet's square, as shares of its side.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fit {
    cell: f32,
    left: f32,
    top: f32,
}

impl Fit {
    /// One scale per pet, so states never resize it, and resting bodies match across pets.
    fn of(species: &Species) -> Self {
        const BASELINE: f32 = 0.94;
        let [left, top, right, bottom, area] = species.rest;
        let rest = (((right - left) * (bottom - top)).sqrt() * area.sqrt()).sqrt();
        let [left, top, right, bottom] = species.reach;
        let height = if species.floats { 1.0 } else { BASELINE };
        let scale = (0.64 / rest).min(1.0 / (right - left)).min(height / (bottom - top));
        Self {
            cell: scale * CELL as f32,
            left: 0.5 - scale * (left + right) / 2.0,
            top: match species.floats {
                true => 0.5 - scale * (top + bottom) / 2.0,
                false => BASELINE - scale * bottom,
            },
        }
    }
}

#[derive(Clone)]
struct Sheet {
    pixels: Pixels,
    rows: usize,
    states: Arc<[String]>,
}

/// Everything needed to draw one pet. Cheap to clone; equal when it draws the same.
#[derive(Clone)]
pub struct Art {
    /// Changes with the pet and with what it learns.
    id: String,
    species: Option<&'static Species>,
    fit: Fit,
    base: Sheet,
    learned: Option<Sheet>,
    pub motions: Learned,
}

impl PartialEq for Art {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

/// How a pet gets about on its own. A custom pet hops, which suits any sitting pose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gait {
    Walk,
    Hop,
    Flutter,
    Swim,
}

impl Gait {
    /// Points per second.
    pub fn speed(self) -> f32 {
        match self {
            Self::Walk => 60.0,
            Self::Hop => 70.0,
            Self::Flutter => 160.0,
            Self::Swim => 24.0,
        }
    }
}

impl Art {
    /// A bundled pet without its drawings.
    #[cfg(test)]
    pub fn blank(id: &str) -> Self {
        let species = species(id).expect("is bundled");
        let states = STATES.map(str::to_owned).into();
        let base = Sheet { pixels: Pixels::from_rgba(1, 1, vec![0; 4]), rows: 7, states };
        let fit = Fit::of(species);
        let (species, motions) = (Some(species), Learned::default());
        Self { id: id.into(), species, fit, base, learned: None, motions }
    }

    pub fn has(&self, state: &str) -> bool {
        [Some(&self.base), self.learned.as_ref()]
            .into_iter()
            .flatten()
            .any(|sheet| sheet.states.iter().any(|known| known == state))
    }

    pub fn gait(&self) -> Gait {
        match self.species.map(|species| species.id) {
            Some("cat" | "dog") => Gait::Walk,
            Some("parrot") => Gait::Flutter,
            Some("goldfish") => Gait::Swim,
            _ => Gait::Hop,
        }
    }

    /// The state of a pet on the move: its walk cycle, or the pose that comes closest.
    pub fn moving(&self) -> &'static str {
        match self.gait() {
            _ if self.has("walking") => "walking",
            Gait::Walk | Gait::Flutter => "happy",
            Gait::Hop => "idle",
            Gait::Swim => "working",
        }
    }

    fn loops(&self, state: &str) -> bool {
        self.species.is_some_and(|it| state == "walking" || state == "working" && it.working_loops)
    }

    /// Which drawing shows at a step. Most motions end away from where they start, so they play
    /// forward and back.
    pub fn frame(&self, state: &str, step: usize) -> usize {
        if self.loops(state) { step % FRAMES } else { [0, 1, 2, 3, 2, 1][step % 6] }
    }

    fn cell(&self, state: &str) -> (&Sheet, usize) {
        let find = |state: &str| {
            [Some(&self.base), self.learned.as_ref()].into_iter().flatten().find_map(|sheet| {
                Some((sheet, sheet.states.iter().position(|known| known == state)?))
            })
        };
        let near = match state {
            "calling" => "searching",
            "answering" => "greeting",
            _ => "idle",
        };
        find(state).or_else(|| find(near)).or_else(|| find("idle")).unwrap_or((&self.base, 0))
    }

    /// One frame in a square of `size` points. The sheets face left.
    pub fn draw(&self, state: &str, step: usize, size: f32, faces_right: bool) -> El {
        let (sheet, index) = self.cell(state);
        let cell = (size * self.fit.cell).round();
        let column = (index % 2 * FRAMES + self.frame(state, step)) as f32;
        let row = (index / 2) as f32;
        let whole = [-column * cell, -row * cell, COLUMNS as f32 * cell, sheet.rows as f32 * cell];
        let drawing = el()
            .absolute((self.fit.left * size).round(), (self.fit.top * size).round())
            .size(cell, cell)
            .clip_rounded(0.0)
            .pixels_wrap(&sheet.pixels, whole, PixelsWrap::Extend);
        let square = el().size(size, size).a11y_hidden();
        square.child(if faces_right { drawing.scale_xy(-1.0, 1.0) } else { drawing })
    }
}

enum Loading {
    Asked,
    Ready(Pixels),
    Failed,
}

/// Decoded sheets, only of pets in use.
#[derive(Default)]
pub struct Sheets(HashMap<String, Loading>);

fn decode(bytes: &[u8]) -> Option<Pixels> {
    let image = rune::image::png_rgba8(bytes).ok()?;
    let (width, height) = (image.width(), image.height());
    // Anything else is not a sheet and would draw nonsense.
    let fits = width == COLUMNS as u32 * CELL && height > 0 && height % CELL == 0;
    fits.then(|| Pixels::from_rgba(width, height, image.into_raw()))
}

fn load(app: &mut App, id: String, read: impl FnOnce() -> Option<Pixels> + Send + 'static) {
    let Some(handle) = app.handle.clone() else { return };
    std::thread::spawn(move || {
        let pixels = read();
        handle.update(move |app: &mut App, tx| {
            app.get_mut::<Sheets>().0.insert(id, pixels.map_or(Loading::Failed, Loading::Ready));
            publisher::refresh(app, tx);
        });
    });
}

/// The sheet once it is decoded. Asks for it the first time. `Err` when there is none to wait for.
fn sheet(app: &mut App, id: &str, ask: impl FnOnce(&mut App)) -> Result<Option<Pixels>, ()> {
    match app.get::<Sheets>().0.get(id) {
        Some(Loading::Ready(pixels)) => Ok(Some(pixels.clone())),
        Some(Loading::Asked) => Ok(None),
        Some(Loading::Failed) => Err(()),
        None => {
            app.get_mut::<Sheets>().0.insert(id.to_owned(), Loading::Asked);
            ask(app);
            Ok(None)
        }
    }
}

fn bundled(app: &mut App, species: &'static Species) -> Result<Option<Pixels>, ()> {
    sheet(app, species.id, |app| load(app, species.id.to_owned(), || decode(species.sheet)))
}

/// A sheet its server keeps: a custom pet's, or a built-in pet's learned motions.
fn remote(
    app: &mut App,
    home: &EnvironmentId,
    pet: &str,
    version: &str,
) -> Result<Option<Pixels>, ()> {
    let id = format!("{home}:{pet}:{version}");
    let key = id.clone();
    sheet(app, &id, |app| {
        let Some(environment) = app.environments.get(home) else { return };
        let base = environment.http_base.trim_end_matches('/').to_owned();
        let authorization = format!("Bearer {}", environment.access_token);
        let resource = json!({ "resource": { "_tag": "bot-pet-sheet", "petId": pet } });
        app.call(home, "assets.createUrl", resource, move |app, _, result| {
            let path = result.ok().and_then(|it| Some(it["relativeUrl"].as_str()?.to_owned()));
            load(app, key, move || {
                let get = ureq::get(format!("{base}{}", path?));
                let mut reply = get.header("Authorization", authorization).call().ok()?;
                let bytes = reply.body_mut().with_config().limit(64 << 20).read_to_vec().ok()?;
                decode(&bytes)
            });
        });
    })
}

/// How to draw a pet, once its sheets are here. A pet that cannot be drawn shows as the cat.
pub fn art(app: &mut App, home: &EnvironmentId, pet: &str) -> Option<Art> {
    let pets = bots::home(app, home).map(|home| &home.pets);
    let custom = pets.and_then(|pets| pets.custom.iter().find(|custom| custom.id == pet)).cloned();
    if let Some(custom) = custom {
        match remote(app, home, pet, &custom.updated_at) {
            Ok(None) => return None,
            Ok(Some(pixels)) => {
                let states = custom.states.iter();
                let learned = states.filter(|state| !STATES.contains(&state.as_str())).cloned();
                return Some(Art {
                    id: format!("{home}:{pet}:{}", custom.updated_at),
                    species: None,
                    fit: Fit { cell: 1.0, left: 0.0, top: 0.0 },
                    motions: Learned { states: learned.collect(), moods: custom.moods },
                    base: Sheet {
                        pixels,
                        rows: custom.states.len().div_ceil(2),
                        states: custom.states.into(),
                    },
                    learned: None,
                });
            }
            Err(()) => {}
        }
    }
    let species = species(pet).unwrap_or(&SPECIES[0]);
    let pixels = bundled(app, species).ok()??;
    let base = Sheet {
        pixels,
        rows: STATES.len().div_ceil(2),
        states: STATES.iter().map(|&state| state.to_owned()).collect(),
    };
    let mut art = Art {
        id: species.id.to_owned(),
        species: Some(species),
        fit: Fit::of(species),
        base,
        learned: None,
        motions: Learned::default(),
    };
    let pets = bots::home(app, home).map(|home| &home.pets);
    let learned = pets.and_then(|pets| pets.overlays.iter().find(|it| it.pet_id == species.id));
    let Some(learned) = learned.cloned() else { return Some(art) };
    // The pet shows without what it learned until that arrives.
    if let Ok(Some(pixels)) = remote(app, home, species.id, &learned.updated_at) {
        art.id = format!("{home}:{}:{}", species.id, learned.updated_at);
        art.motions = Learned { states: learned.states.clone(), moods: learned.moods };
        let rows = learned.states.len().div_ceil(2);
        art.learned = Some(Sheet { pixels, rows, states: learned.states.into() });
    }
    Some(art)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pet_fits_its_square_and_stands_on_one_line() {
        for species in &SPECIES {
            let fit = Fit::of(species);
            let scale = fit.cell / CELL as f32;
            let [left, top, right, bottom] = species.reach;
            assert!(fit.left + left * scale >= -0.001 && fit.left + right * scale <= 1.001);
            assert!(fit.top + top * scale >= -0.001, "{}", species.id);
            if !species.floats {
                assert!((fit.top + bottom * scale - 0.94).abs() < 0.001);
            }
        }
    }

    #[test]
    fn bundled_sheets_hold_every_state() {
        let cat = rune::image::png_rgba8(SPECIES[0].sheet).unwrap();
        assert_eq!(cat.height(), STATES.len().div_ceil(2) as u32 * CELL);
        assert!(decode(b"not a picture").is_none());
    }
}
