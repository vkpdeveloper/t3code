//! Mouse reports for programs that ask for them.

use alacritty_terminal::term::TermMode;
use rune::{Mods, PointerButton};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Press,
    Release,
    Move,
}

pub const WHEEL_UP: u32 = 64;
pub const WHEEL_DOWN: u32 = 65;
/// Pointer motion with nothing held.
pub const NO_BUTTON: u32 = 3;

pub fn button_code(button: PointerButton) -> Option<u32> {
    Some(match button {
        PointerButton::Primary => 0,
        PointerButton::Middle => 1,
        PointerButton::Secondary => 2,
        PointerButton::Back => 128,
        PointerButton::Forward => 129,
        _ => return None,
    })
}

/// `col` and `row` count from zero. The flag says the report holds raw bytes, not text.
pub fn report(
    button: u32,
    action: Action,
    (col, row): (usize, usize),
    mods: Mods,
    mode: TermMode,
) -> Option<(String, bool)> {
    let held = 4 * u32::from(mods.shift) + 8 * u32::from(mods.alt) + 16 * u32::from(mods.ctrl);
    let motion = if action == Action::Move { 32 } else { 0 };
    if mode.contains(TermMode::SGR_MOUSE) {
        let end = if action == Action::Release { 'm' } else { 'M' };
        let code = button + held + motion;
        return Some((format!("\x1b[<{code};{};{}{end}", col + 1, row + 1), false));
    }
    // The old encoding does not say which button was released.
    let button = if action == Action::Release { NO_BUTTON } else { button };
    let utf8 = mode.contains(TermMode::UTF8_MOUSE);
    let limit = if utf8 { 2015 } else { 223 };
    let place = |at: usize| (at < limit).then(|| char::from_u32(at as u32 + 33)).flatten();
    let code = char::from_u32(32 + button + held + motion)?;
    let text = format!("\x1b[M{code}{}{}", place(col)?, place(row)?);
    let bytes = !utf8 && !text.is_ascii();
    Some((text, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports() {
        let sgr = TermMode::SGR_MOUSE;
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        let text = |button, action, mods, mode| report(button, action, (4, 9), mods, mode);
        assert_eq!(text(0, Action::Press, Mods::NONE, sgr), Some(("\x1b[<0;5;10M".into(), false)));
        assert_eq!(text(2, Action::Release, ctrl, sgr), Some(("\x1b[<18;5;10m".into(), false)));
        let old = TermMode::NONE;
        assert_eq!(text(0, Action::Press, Mods::NONE, old), Some(("\x1b[M %*".into(), false)));
        assert_eq!(text(2, Action::Release, Mods::NONE, old), Some(("\x1b[M#%*".into(), false)));
        assert_eq!(report(0, Action::Press, (300, 0), Mods::NONE, old), None);
        assert_eq!(report(0, Action::Press, (120, 0), Mods::NONE, old).map(|r| r.1), Some(true));
    }
}
