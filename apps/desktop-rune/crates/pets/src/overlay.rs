//! The pet's window: a clear one over the whole display that takes clicks only where something of
//! the pet is drawn, and never the keyboard, so nothing the person does with the pet takes them
//! out of the app they are in.

use std::hash::{BuildHasher, Hasher, RandomState};

use rune::{
    AppHandle, Availability, Display, DisplayEvent, DisplayTarget, Drag, OverlayHandle,
    OverlayInput, OverlayOptions, OverlayPlacement, OverlaySpec, OverlaySupport, Phase, Tween, Tx,
    WakeKey,
};
use rune_kit::Kit;
use t3_core::App;
use t3_core::theme::Colors;
use t3_prefs::{Translator, ui_state};

use crate::layout::Area;
use crate::mind::{Mind, Timer};
use crate::reply;
use crate::snapshot::{Action, Place, Snapshot};
use crate::{talk, view};

const NAME: &str = "desktop-pet";
const WAKE: WakeKey = WakeKey::new(1);
const HOLD_TO_TALK: f64 = 0.4;
const DOUBLE_CLICK: f64 = 0.25;
const DRAG_THRESHOLD: f32 = 4.0;

pub struct Pet {
    pub mind: Mind,
    pub words: Translator,
    pub kit: Kit,
    pub colors: Colors,
    /// The reply field where it was last drawn, for the window that takes its typing.
    pub field: [f32; 4],
    /// Whether this desktop can give a small window the keyboard.
    pub can_type: bool,
    pub confetti: Option<Vec<Piece>>,
    app: AppHandle<App>,
    window: Option<OverlayHandle<Pet>>,
    reply: Option<OverlayHandle<reply::Reply>>,
    display: Option<Display>,
    place: Option<Place>,
    /// Where in the pet the pointer took hold, from the middle of its feet.
    grab: Option<[f32; 2]>,
}

/// One bit of confetti on its way out.
pub struct Piece {
    pub track: Tween<[f32; 2]>,
    pub fade: Tween<f32>,
}

/// The app's hold on the window.
pub struct Handle(OverlayHandle<Pet>);

/// GNOME on Wayland gives no app a window above the others. Its X11 side does, without a keyboard.
fn needs_xwayland() -> bool {
    let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    cfg!(target_os = "linux") && set("WAYLAND_DISPLAY") && desktop.contains("GNOME")
}

fn random() -> f64 {
    (RandomState::new().build_hasher().finish() >> 11) as f64 / (1_u64 << 53) as f64
}

/// Opens the window with the pet in it, hidden until it is placed.
pub fn open(app: &App, shown: Snapshot, words: Translator, colors: Colors) -> Option<Handle> {
    let app_handle = app.handle.clone()?;
    let place: Option<Place> = ui_state::get(app, talk::PLACE);
    let kit = app.kit.clone();
    let updates = app_handle.clone();
    let window = app_handle.overlay(move || {
        let display = pick(&rune::displays(), place.as_ref());
        let (area, screen) = display.as_ref().map_or((Area::default(), 0.0), measure);
        let target = display.as_ref().map_or(DisplayTarget::Primary, target);
        let xwayland = needs_xwayland();
        let mut pet = Pet {
            mind: Mind::new(shown, area, screen, random),
            words,
            kit,
            colors,
            field: [0.0; 4],
            can_type: !xwayland,
            confetti: None,
            app: updates,
            window: None,
            reply: None,
            display,
            place,
            grab: None,
        };
        pet.stand();
        let options = OverlayOptions {
            placement: Some(OverlayPlacement::FullScreen),
            display: target,
            input: OverlayInput::Regions,
            xwayland_input: xwayland,
            ..OverlayOptions::default()
        };
        let spec = OverlaySpec::new(NAME, (screen, area.bottom), view::view)
            .options(options)
            .poll(poll)
            .on_displays(|pet, _: &DisplayEvent, displays, tx| pet.displays_changed(displays, tx))
            .on_availability(|pet, _: Availability, _| pet.stay_out_of_the_way());
        (spec, pet)
    });
    let own = window.clone();
    window.update(move |pet, tx| {
        pet.window = Some(own);
        pet.turn(tx, |mind, now| {
            let shown = mind.shown.clone();
            mind.show(shown, now);
        });
    });
    window.show();
    Some(Handle(window))
}

impl Handle {
    pub fn show(&self, shown: Snapshot, words: Translator) {
        self.0.update(move |pet, tx| {
            pet.words = words;
            pet.turn(tx, |mind, now| mind.show(shown, now));
        });
    }

    pub fn close(&self) {
        self.0.update(|pet, _| pet.close_reply());
        self.0.close();
    }
}

/// The display the pet was left on, or the main one.
fn pick(displays: &[Display], place: Option<&Place>) -> Option<Display> {
    let left_on = place.and_then(|place| place.display.as_ref());
    let same = displays.iter().find(|it| left_on.is_some() && it.name.as_ref() == left_on);
    same.or_else(|| displays.iter().find(|it| it.primary)).or(displays.first()).cloned()
}

fn target(display: &Display) -> DisplayTarget {
    display.id.clone().map_or(DisplayTarget::Primary, DisplayTarget::Id)
}

/// The room on a display, in points from its top left, and its whole width.
fn measure(display: &Display) -> (Area, f32) {
    let ((x, y), (width, height)) = display.work_area();
    let scale = display.scale as f32;
    let left = (x - display.position.0) as f32 / scale;
    let top = (y - display.position.1) as f32 / scale;
    let (right, bottom) = (left + width as f32 / scale, top + height as f32 / scale);
    (Area { left, top, right, bottom }, display.size.0 as f32 / scale)
}

fn poll(pet: &mut Pet, clock: f64, tx: &mut Tx) -> bool {
    let changed = pet.mind.tick(clock);
    if changed {
        pet.follow(tx);
    }
    changed
}

impl Pet {
    /// Makes a change and brings everything that depends on it along.
    pub fn turn(&mut self, tx: &mut Tx, change: impl FnOnce(&mut Mind, f64)) {
        let now = tx.clock();
        change(&mut self.mind, now);
        self.mind.settle(now);
        self.follow(tx);
    }

    fn follow(&mut self, tx: &mut Tx) {
        let actions = self.mind.take_actions();
        if !actions.is_empty() {
            self.app.update(move |app, tx| {
                for action in actions {
                    talk::act(app, tx, action);
                }
            });
        }
        match self.mind.due() {
            Some(due) => tx.wake_at_key(WAKE, due),
            None => tx.cancel_wake(WAKE),
        }
        match self.mind.celebrates() {
            true if self.confetti.is_none() => {
                self.confetti = Some(view::confetti(self.mind.size()));
            }
            true => {}
            false => self.confetti = None,
        }
        if !self.mind.typing {
            self.close_reply();
        }
    }

    /// Puts the pet where the person left it on this display, or in its corner.
    fn stand(&mut self) {
        let on = self.display.as_ref().and_then(|display| display.name.as_ref());
        let place = self.place.as_ref().filter(|place| place.display.as_ref() == on);
        let size = self.mind.size();
        let at = place.map(|place| [place.x, place.y]);
        self.mind.place(at.unwrap_or_else(|| self.mind.area.default_anchor(size)));
    }

    fn move_to(&mut self, display: Display) {
        (self.mind.area, self.mind.screen) = measure(&display);
        if let Some(window) = &self.window {
            window.set_display(target(&display));
        }
        self.display = Some(display);
    }

    fn displays_changed(&mut self, displays: &[Display], tx: &mut Tx) {
        let Some(display) = pick(displays, self.place.as_ref()) else { return };
        self.move_to(display);
        self.stand();
        self.turn(tx, |mind, _| mind.menu = None);
    }

    /// A desktop that cannot let clicks through would have this window cover everything.
    fn stay_out_of_the_way(&mut self) {
        let Some(window) = &self.window else { return };
        if window.capabilities().click_through == OverlaySupport::Unsupported {
            window.hide();
        }
    }

    pub fn drag(&mut self, drag: &Drag, tx: &mut Tx) {
        let [x, y] = drag.window;
        match drag.phase {
            Phase::Down => {
                self.turn(tx, |mind, now| {
                    mind.halt(now);
                    mind.start(Timer::Hold, now + HOLD_TO_TALK);
                });
                let [feet_x, feet_y] = self.mind.anchor;
                self.grab = Some([x - feet_x, y - feet_y]);
            }
            Phase::Move => {
                let Some([grab_x, grab_y]) = self.grab else { return };
                let far = drag.dx.hypot(drag.dy) >= DRAG_THRESHOLD;
                if self.mind.holding || !(far || self.mind.dragging) {
                    return;
                }
                self.turn(tx, |mind, _| {
                    mind.stop(Timer::Hold);
                    mind.dragging = true;
                    mind.place([x - grab_x, y - grab_y]);
                });
            }
            Phase::Up => {
                let Some(grab) = self.grab.take() else { return };
                let waited = self.mind.stop(Timer::Hold);
                if std::mem::take(&mut self.mind.holding) {
                    let action =
                        if drag.cancelled() { Action::CancelTalking } else { Action::StopTalking };
                    self.turn(tx, |mind, _| mind.act(action));
                } else if self.mind.dragging {
                    self.drop_at(drag, grab, tx);
                } else if waited && !drag.cancelled() {
                    self.turn(tx, |mind, now| match drag.clicks {
                        ..=1 => mind.start(Timer::Click, now + DOUBLE_CLICK),
                        _ => {
                            mind.stop(Timer::Click);
                            let key = mind.shown.key.clone();
                            mind.act(Action::Open(key));
                        }
                    });
                }
            }
        }
    }

    /// Leaves the pet on the display it was dropped on.
    fn drop_at(&mut self, drag: &Drag, [grab_x, grab_y]: [f32; 2], tx: &mut Tx) {
        let on = |display: &Display, (x, y): (i32, i32)| {
            let (left, top) = display.position;
            let (width, height) = (display.size.0 as i32, display.size.1 as i32);
            (left..left + width).contains(&x) && (top..top + height).contains(&y)
        };
        let here = self.display.as_ref().and_then(|display| display.id.as_ref());
        let other = drag.screen.filter(|_| !drag.cancelled()).and_then(|at| {
            let display = rune::displays().into_iter().find(|display| on(display, at))?;
            (display.id.as_ref() != here).then_some((display, at))
        });
        if let Some((display, (x, y))) = other {
            let scale = display.scale as f32;
            let left = (x - display.position.0) as f32 / scale;
            let top = (y - display.position.1) as f32 / scale;
            self.move_to(display);
            self.mind.place([left - grab_x, top - grab_y]);
        }
        let [x, y] = self.mind.anchor;
        let display = self.display.as_ref().and_then(|display| display.name.clone());
        let place = Place { display, x, y };
        self.place = Some(place.clone());
        self.turn(tx, |mind, _| {
            mind.dragging = false;
            mind.act(Action::Moved(place));
        });
    }

    /// Opens the window that takes the reply's typing, exactly over the field.
    pub fn write(&mut self, tx: &mut Tx) {
        let Some(window) = self.window.clone().filter(|_| self.can_type) else { return };
        self.turn(tx, |mind, _| mind.typing = true);
        let place = |name: &'static str, args: &str| self.words.t(name, &[("name", args.into())]);
        let field = reply::Field {
            rect: self.field,
            display: self.display.as_ref().map_or(DisplayTarget::Primary, target),
            draft: self.mind.draft.clone(),
            placeholder: place("Message {name}", &self.mind.shown.name),
            kit: self.kit.clone(),
            colors: self.colors,
        };
        self.close_reply();
        self.reply = Some(reply::open(&self.app, window, field));
    }

    fn close_reply(&mut self) {
        if let Some(reply) = self.reply.take() {
            reply.close();
        }
    }
}
