//! The mouse in a terminal: selecting, scrolling, opening links, and reporting to programs that
//! ask for it. Shift keeps the mouse from the program.

use std::time::Duration;

use alacritty_terminal::grid::Scroll;
use alacritty_terminal::index::Side;
use alacritty_terminal::selection::SelectionType;
use alacritty_terminal::term::TermMode;
use rune::{Drag, Mods, Phase, PointerButton, PointerEvent, Tx, WheelEvent};
use t3_core::App;

use crate::mouse::{self, Action, NO_BUTTON, WHEEL_DOWN, WHEEL_UP};
use crate::session::{self, Key};
use crate::{actions, hover, state, writer};

/// Holding a selection past the edge scrolls this often.
const EDGE_SCROLL: Duration = Duration::from_millis(30);
/// Rows a flick may send to a program as key presses or reports at once.
const MAX_WHEEL_ROWS: i32 = 40;
/// `Drag::data` while a press is selecting.
const SELECTING: f32 = 1.0;

fn report(app: &mut App, key: &Key, button: u32, action: Action, cell: (usize, usize), mods: Mods) {
    let Some(session) = session::get_mut(app, key) else { return };
    let moved = session.pane.reported != Some(cell);
    session.pane.reported = Some(cell);
    if action == Action::Move && !moved {
        return;
    }
    let mode = session.shared.engine.lock().mode();
    if let Some((data, binary)) = mouse::report(button, action, cell, mods, mode) {
        writer::write(app, key, &data, binary);
    }
}

pub fn drag(app: &mut App, tx: &mut Tx, key: &Key, drag: &mut Drag) {
    let Some(session) = session::get(app, key) else { return };
    let (size, mode) = {
        let engine = session.shared.engine.lock();
        (engine.size(), engine.mode())
    };
    let (cell, right) = session.pane.cell_at(drag.x, drag.y, size);
    match drag.phase {
        Phase::Down => press(app, tx, key, drag, mode, cell, right),
        Phase::Move => {
            if let Some(button) = session.pane.held {
                if mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) {
                    report(app, key, button, Action::Move, cell, tx.mods());
                }
            } else if drag.data == SELECTING {
                extend(app, tx, key, drag.y, cell, right);
            }
        }
        Phase::Up => release(app, tx, key, drag, cell),
    }
}

fn press(
    app: &mut App,
    tx: &mut Tx,
    key: &Key,
    drag: &mut Drag,
    mode: TermMode,
    cell: (usize, usize),
    right: bool,
) {
    let (button, mods) = (tx.button(), tx.mods());
    let place = state::place_of(app, key);
    if state::layout(app, &place).active.as_deref() != Some(&*key.id) {
        state::change(app, &place, |layout| layout.activate(&key.id));
    }
    tx.focus(key.element(), false);
    if button == PointerButton::Primary && mods.cmd {
        hover::update(app, key, Some(cell));
    }
    let Some(session) = session::get_mut(app, key) else { return };
    let pane = &mut session.pane;
    pane.rang = false;
    if button == PointerButton::Primary && mods.cmd && pane.link.is_some() {
        pane.pressed = pane.link.as_ref().map(|(_, target)| target.clone());
        return;
    }
    if mode.intersects(TermMode::MOUSE_MODE) && !mods.shift {
        if let Some(code) = mouse::button_code(button) {
            pane.held = Some(code);
            report(app, key, code, Action::Press, cell, mods);
        }
        return;
    }
    match button {
        PointerButton::Primary => {}
        PointerButton::Middle => {
            let key = key.clone();
            tx.read_primary_selection(move |app: &mut App, text, _: &mut Tx| {
                actions::paste_text(app, &key, text.as_deref().unwrap_or_default());
            });
            return;
        }
        _ => return,
    }
    let kind = match (drag.clicks.saturating_sub(1)) % 3 {
        1 => SelectionType::Semantic,
        2 => SelectionType::Lines,
        _ if mods.alt => SelectionType::Block,
        _ => SelectionType::Simple,
    };
    let side = if right { Side::Right } else { Side::Left };
    let mut engine = session.shared.engine.lock();
    let point = engine.point(cell.0, cell.1);
    if mods.shift && drag.clicks == 1 && engine.has_selection() {
        engine.select_to(point, side);
    } else {
        engine.select(kind, point, side);
    }
    drag.data = SELECTING;
}

fn extend(app: &mut App, tx: &mut Tx, key: &Key, y: f32, cell: (usize, usize), right: bool) {
    let Some(session) = session::get(app, key) else { return };
    let outside = session.pane.rows_outside(y);
    let mut engine = session.shared.engine.lock();
    if outside != 0 {
        if tx.drag_repeat() {
            engine.scroll(Scroll::Delta(-outside.clamp(-6, 6)));
        }
        tx.drag_repeat_after(EDGE_SCROLL);
    }
    let point = engine.point(cell.0, cell.1);
    engine.select_to(point, if right { Side::Right } else { Side::Left });
}

fn release(app: &mut App, tx: &mut Tx, key: &Key, drag: &Drag, cell: (usize, usize)) {
    let Some(session) = session::get_mut(app, key) else { return };
    let pane = &mut session.pane;
    if let Some(target) = pane.pressed.take() {
        let still = pane.link.as_ref().is_some_and(|(_, now)| *now == target);
        let travelled = drag.dx.hypot(drag.dy);
        if !drag.cancelled() && still && travelled < 5.0 {
            hover::open(app, tx, key, target);
        }
        return;
    }
    if let Some(button) = pane.held.take() {
        return report(app, key, button, Action::Release, cell, tx.mods());
    }
    if drag.data != SELECTING {
        return;
    }
    let mut engine = session.shared.engine.lock();
    if engine.has_selection() {
        drop(engine);
        let key = key.clone();
        tx.offer_primary_selection(move |app: &App| {
            let text = session::get(app, &key).and_then(|s| s.shared.engine.lock().selected_text());
            text.unwrap_or_default()
        });
    } else {
        engine.term.selection = None;
    }
}

pub fn moved(app: &mut App, tx: &mut Tx, key: &Key, event: PointerEvent) {
    let Some(session) = session::get(app, key).filter(|_| !event.pressing) else { return };
    let (size, mode) = {
        let engine = session.shared.engine.lock();
        (engine.size(), engine.mode())
    };
    let (cell, _) = session.pane.cell_at(event.x, event.y, size);
    if session.pane.over != Some(cell) || session.pane.link.is_none() {
        hover::update(app, key, Some(cell));
    }
    if mode.contains(TermMode::MOUSE_MOTION) && !tx.mods().shift {
        report(app, key, NO_BUTTON, Action::Move, cell, tx.mods());
    }
}

/// Whole rows to scroll now, up being positive. The rest is kept for the next event.
fn rows(kept: &mut f32, points: f32, row: f32) -> i32 {
    // Turning around should not first undo what was left over.
    if *kept * points < 0.0 {
        *kept = 0.0;
    }
    *kept += points / row.max(1.0);
    let whole = kept.trunc();
    *kept -= whole;
    whole as i32
}

pub fn wheel(app: &mut App, key: &Key, event: &WheelEvent) -> bool {
    let Some(session) = session::get_mut(app, key) else { return false };
    let points = event.unrouted_dy.unwrap_or(event.dy);
    if points == 0.0 {
        return false;
    }
    let row = session.pane.cell[1];
    let rows = rows(&mut session.pane.wheel, points, row);
    let mut engine = session.shared.engine.lock();
    let (size, mode) = (engine.size(), engine.mode());
    let program = mode.intersects(TermMode::MOUSE_MODE) && !event.mods.shift;
    let keys = mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL);
    if !program && !keys {
        engine.scroll(Scroll::Delta(rows));
        drop(engine);
        if rows != 0 {
            let over = session.pane.over;
            hover::update(app, key, over);
        }
        return true;
    }
    drop(engine);
    let count = rows.clamp(-MAX_WHEEL_ROWS, MAX_WHEEL_ROWS).unsigned_abs() as usize;
    let data = if program {
        let (cell, _) = session.pane.cell_at(event.x, event.y, size);
        let button = if rows > 0 { WHEEL_UP } else { WHEEL_DOWN };
        mouse::report(button, Action::Press, cell, event.mods, mode)
    } else {
        let end = if rows > 0 { 'A' } else { 'B' };
        let start = if mode.contains(TermMode::APP_CURSOR) { 'O' } else { '[' };
        Some((format!("\x1b{start}{end}"), false))
    };
    if let Some((data, binary)) = data.filter(|_| count > 0) {
        writer::write(app, key, &data.repeat(count), binary);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::rows;

    #[test]
    fn small_scrolls_add_up_and_turning_around_starts_over() {
        let mut kept = 0.0;
        assert_eq!([rows(&mut kept, 9.0, 20.0), rows(&mut kept, 9.0, 20.0)], [0, 0]);
        assert_eq!(rows(&mut kept, 9.0, 20.0), 1);
        assert_eq!(rows(&mut kept, -20.0, 20.0), -1);
    }
}
