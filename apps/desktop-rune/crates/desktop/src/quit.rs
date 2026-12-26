//! The quit shortcut. It asks for a hold or a second press, so a slip of the finger next to
//! Mod+W does not stop a day's work.

use std::time::{Duration, Instant};

use rune::{Cx, El, KeyEvent, Mods, QuitKeyEvent, QuitKeyResponse, Tx, row, text};
use t3_core::{App, Slot, motion};
use t3_prefs::client::{self, ConfirmQuit};
use t3_prefs::t;
use t3_ui::font;

const HOLD: Duration = Duration::from_millis(1200);
const DOUBLE: Duration = Duration::from_millis(500);
/// A held key repeats well inside this. Quiet for longer, it was let go in another window.
const QUIET: Duration = Duration::from_millis(600);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    Holding(Instant),
    /// Held long enough. The app goes on release, so the key does not repeat into the next window.
    Held(Instant),
    /// Waits for the second press.
    Asking(Instant),
    /// Let go too early: the hint stays long enough to be read.
    Lingering(Instant),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    None,
    Wait(Duration),
    Conceal,
    Quit,
}

#[derive(Default)]
struct QuitKey {
    phase: Phase,
    pressed_at: Option<Instant>,
}

impl QuitKey {
    fn press(&mut self, mode: ConfirmQuit, repeat: bool, now: Instant) -> Step {
        if repeat {
            if let Phase::Held(quiet) = &mut self.phase {
                *quiet = now;
            }
            return Step::None;
        }
        let double = self.pressed_at.is_some_and(|at| now - at <= DOUBLE);
        self.pressed_at = Some(now);
        if double || mode == ConfirmQuit::Direct {
            return Step::Quit;
        }
        if mode == ConfirmQuit::Hold {
            self.phase = Phase::Holding(now);
            Step::Wait(HOLD)
        } else {
            self.phase = Phase::Asking(now);
            Step::Wait(DOUBLE)
        }
    }

    fn release(&mut self, now: Instant) -> Step {
        match self.phase {
            Phase::Held(_) => Step::Quit,
            Phase::Holding(since) if now - since >= HOLD => Step::Quit,
            Phase::Holding(_) => {
                self.phase = Phase::Lingering(now);
                Step::Wait(HOLD)
            }
            _ => Step::None,
        }
    }

    /// Another key, or another window. Past the hold there is no going back: the window is hidden.
    fn cancel(&mut self) -> Step {
        if matches!(self.phase, Phase::Held(_)) {
            return Step::Quit;
        }
        *self = Self::default();
        Step::None
    }

    fn tick(&mut self, now: Instant) -> Step {
        let left = |since: Instant, length: Duration| length.checked_sub(now - since);
        let running = |left: Option<Duration>| left.filter(|left| !left.is_zero());
        match self.phase {
            Phase::Idle => Step::None,
            Phase::Holding(since) => match running(left(since, HOLD)) {
                Some(left) => Step::Wait(left),
                None => {
                    self.phase = Phase::Held(now);
                    Step::Conceal
                }
            },
            Phase::Held(quiet) => running(left(quiet, QUIET)).map_or(Step::Quit, Step::Wait),
            Phase::Asking(since) | Phase::Lingering(since) => {
                let length = if matches!(self.phase, Phase::Asking(_)) { DOUBLE } else { HOLD };
                match running(left(since, length)) {
                    Some(left) => Step::Wait(left),
                    None => {
                        self.phase = Phase::Idle;
                        Step::None
                    }
                }
            }
        }
    }
}

pub(crate) fn register(app: &mut App) {
    app.insert(QuitKey::default());
    app.fill(Slot::Overlay("quit-hint"), hint);
}

fn take(app: &mut App, tx: &mut Tx, step: Step) {
    let wait = match step {
        Step::None => return,
        Step::Quit => {
            *app.get_mut::<QuitKey>() = QuitKey::default();
            return tx.request_quit();
        }
        Step::Conceal => {
            tx.set_window_opacity(0.0);
            QUIET
        }
        Step::Wait(wait) => wait,
    };
    let Some(handle) = app.handle.clone() else { return };
    // Without a thread to wait on, the hint would stay and a hold never finish.
    let waiting = rune::task::spawn_after("quit-key", wait, move || {
        handle.update(|app: &mut App, tx: &mut Tx| {
            let step = app.get_mut::<QuitKey>().tick(Instant::now());
            take(app, tx, step);
            tx.animated();
        });
    });
    if waiting.is_err() {
        tx.request_quit();
    }
}

fn press(app: &mut App, tx: &mut Tx, repeat: bool) {
    let mode = client::settings(app).confirm_quit;
    let step = app.get_mut::<QuitKey>().press(mode, repeat, Instant::now());
    take(app, tx, step);
    tx.animated();
}

fn release(app: &mut App, tx: &mut Tx) {
    let step = app.get_mut::<QuitKey>().release(Instant::now());
    take(app, tx, step);
}

pub(crate) fn cancel(app: &mut App, tx: &mut Tx) {
    let step = app.get_mut::<QuitKey>().cancel();
    take(app, tx, step);
    tx.animated();
}

/// Runs before the app's shortcuts. macOS hands its quit key to [`on_quit_key`] instead.
pub(crate) fn on_key(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    if matches!(event.key, rune::Key::Modifier { .. }) {
        return false;
    }
    let quits = event.is_command('q') && !event.mods.shift && !event.mods.alt;
    if quits && !cfg!(target_os = "macos") {
        press(app, tx, tx.key_repeat());
        return true;
    }
    if !tx.key_repeat() && app.get::<QuitKey>().phase != Phase::Idle {
        cancel(app, tx);
    }
    false
}

pub(crate) fn on_key_up(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    let is_q = match &event.key {
        rune::Key::Command(key) => key.eq_ignore_ascii_case(&'q'),
        rune::Key::Text(text) => text.eq_ignore_ascii_case("q"),
        _ => false,
    };
    if is_q {
        release(app, tx);
    }
    false
}

/// Letting go of Ctrl first counts as letting go.
pub(crate) fn on_modifiers(app: &mut App, mods: Mods, tx: &mut Tx) {
    if !mods.cmd {
        release(app, tx);
    }
}

pub(crate) fn on_quit_key(app: &mut App, event: QuitKeyEvent, tx: &mut Tx) -> QuitKeyResponse {
    match event {
        QuitKeyEvent::Pressed => press(app, tx, tx.key_repeat()),
        QuitKeyEvent::Released => release(app, tx),
        QuitKeyEvent::Cancelled => cancel(app, tx),
    }
    QuitKeyResponse::Consume
}

fn hint(app: &App, _: &mut Cx<App>) -> El {
    let place = row().absolute_frac(0.0, 0.22).w_full().justify_center().inert();
    let message = match app.get::<QuitKey>().phase {
        Phase::Idle | Phase::Held(_) => return place,
        Phase::Asking(_) => "Press {shortcut} again to quit",
        Phase::Holding(_) | Phase::Lingering(_) => "Hold {shortcut} or press twice to quit",
    };
    let shortcut = if cfg!(target_os = "macos") { "\u{2318}Q" } else { "Ctrl+Q" };
    let c = &app.colors;
    let pill = row()
        .key("quit-hint")
        .role("status")
        .px(24.0)
        .py(12.0)
        .radius(999.0)
        .fill(c.text_strong)
        .child(
            text(t(app, message, &[("shortcut", shortcut.into())]))
                .font(font::TITLE)
                .color(c.canvas),
        )
        .transition(motion::popup(0.5, 0.5));
    place.child(pill)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODES: [ConfirmQuit; 2] = [ConfirmQuit::Hold, ConfirmQuit::DoubleClick];

    fn after(start: Instant, millis: u64) -> Instant {
        start + Duration::from_millis(millis)
    }

    #[test]
    fn a_hold_quits_on_release() {
        let (mut key, start) = (QuitKey::default(), Instant::now());
        assert_eq!(key.press(ConfirmQuit::Hold, false, start), Step::Wait(HOLD));
        assert_eq!(key.tick(after(start, 1200)), Step::Conceal);
        key.press(ConfirmQuit::Hold, true, after(start, 1700));
        assert_eq!(key.tick(after(start, 1800)), Step::Wait(Duration::from_millis(500)));
        assert_eq!(key.release(after(start, 1900)), Step::Quit);
    }

    #[test]
    fn a_short_press_only_asks() {
        for mode in MODES {
            let (mut key, start) = (QuitKey::default(), Instant::now());
            key.press(mode, false, start);
            assert_ne!(key.release(after(start, 80)), Step::Quit);
            assert_ne!(key.press(mode, false, after(start, 900)), Step::Quit);
        }
    }

    #[test]
    fn two_quick_presses_quit_unless_another_key_came_between() {
        for mode in MODES {
            let (mut key, start) = (QuitKey::default(), Instant::now());
            key.press(mode, false, start);
            key.release(after(start, 60));
            assert_eq!(key.press(mode, false, after(start, 300)), Step::Quit);

            let mut key = QuitKey::default();
            key.press(mode, false, start);
            key.cancel();
            assert_ne!(key.press(mode, false, after(start, 300)), Step::Quit);
        }
    }

    #[test]
    fn the_hint_goes_away() {
        let (mut key, start) = (QuitKey::default(), Instant::now());
        key.press(ConfirmQuit::Hold, false, start);
        key.release(after(start, 100));
        key.tick(after(start, 1200));
        assert_ne!(key.phase, Phase::Idle);
        key.tick(after(start, 1300));
        assert_eq!(key.phase, Phase::Idle);
    }
}
