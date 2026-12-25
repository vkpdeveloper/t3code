//! Searching a terminal's screen and history.

use std::time::Duration;

use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Direction, Point};
use alacritty_terminal::term::search::{RegexIter, RegexSearch};
use rune::{TextEdit, Tx};
use t3_core::App;
use t3_ui::after;

use crate::session::{self, Key};
use crate::state::Terminals;

/// While output streams in, matches catch up this often.
const REFRESH: Duration = Duration::from_millis(250);

pub struct Find {
    pub key: Key,
    pub matches: Vec<(Point, Point)>,
    pub current: usize,
    /// How long the history was, since lines are counted back from the screen.
    history: usize,
    waiting: bool,
}

pub fn open(app: &mut App, tx: &mut Tx, key: &Key) {
    let selected = session::get(app, key)
        .and_then(|session| session.shared.engine.lock().selected_text())
        .filter(|text| !text.contains('\n'));
    let terminals = app.get_mut::<Terminals>();
    if let Some(text) = selected {
        terminals.query = TextEdit::new(text);
    }
    terminals.query.anchor = 0;
    terminals.query.focus = terminals.query.text.len();
    terminals.find = Some(Find {
        key: key.clone(),
        matches: Vec::new(),
        current: 0,
        history: 0,
        waiting: false,
    });
    search(app, false);
    tx.focus_when_shown(FIELD, false);
}

pub const FIELD: &str = "terminal-find-field";

pub fn close(app: &mut App, tx: &mut Tx) {
    if let Some(find) = app.get_mut::<Terminals>().find.take() {
        tx.focus(find.key.element(), false);
    }
}

/// Finds every match again. `keep` stays on the current one instead of the newest.
pub fn search(app: &mut App, keep: bool) {
    let Terminals { find: Some(find), query, .. } = app.get::<Terminals>() else { return };
    let Some(session) = session::get(app, &find.key) else { return };
    let text = query.text.to_string();
    let engine = session.shared.engine.lock();
    let term = &engine.term;
    let history = term.history_size();
    let mut matches = Vec::new();
    let pattern = format!("(?i){}", fancy_regex::escape(&text));
    if !text.is_empty()
        && let Ok(mut regex) = RegexSearch::new(&pattern)
    {
        let start = Point::new(term.topmost_line(), Column(0));
        let end = Point::new(term.bottommost_line(), term.last_column());
        let found = RegexIter::new(start, end, Direction::Right, term, &mut regex);
        matches.extend(found.map(|found| (*found.start(), *found.end())));
    }
    drop(engine);
    let find = app.get_mut::<Terminals>().find.as_mut().expect("checked above");
    let last = matches.len().saturating_sub(1);
    find.current = match find.matches.get(find.current).filter(|_| keep) {
        Some(&(mut at, _)) => {
            at.line -= history as i32 - find.history as i32;
            matches.partition_point(|(start, _)| *start < at).min(last)
        }
        None => last,
    };
    find.matches = matches;
    find.history = history;
    if !keep {
        show(app);
    }
}

pub fn step(app: &mut App, back: bool) {
    let Some(find) = &mut app.get_mut::<Terminals>().find else { return };
    let count = find.matches.len();
    if count > 0 {
        find.current = (find.current + if back { count - 1 } else { 1 }) % count;
        show(app);
    }
}

/// Scrolls the current match into view, in the middle when it was not.
fn show(app: &App) {
    let Some(find) = &app.get::<Terminals>().find else { return };
    let (Some(session), Some((at, _))) =
        (session::get(app, &find.key), find.matches.get(find.current))
    else {
        return;
    };
    let mut engine = session.shared.engine.lock();
    let offset = engine.offset() as i32;
    let rows = engine.term.screen_lines() as i32;
    let row = at.line.0 + offset;
    if !(0..rows).contains(&row) {
        let target = (rows / 2 - at.line.0).max(0);
        engine.scroll(Scroll::Delta(target - offset));
    }
}

/// The matches in the buffer as it is now.
pub fn marks(find: &Find, history: usize) -> impl Iterator<Item = (Point, Point)> + '_ {
    let moved = history as i32 - find.history as i32;
    let shift = move |point: Point| Point::new(point.line - moved, point.column);
    find.matches.iter().map(move |(start, end)| (shift(*start), shift(*end)))
}

pub fn refresh_soon(app: &mut App, key: &Key) {
    let Terminals { find: Some(find), query, .. } = app.get_mut::<Terminals>() else { return };
    if find.waiting || find.key != *key || query.text.is_empty() {
        return;
    }
    find.waiting = true;
    after(app, REFRESH, |app, _| {
        if let Some(find) = &mut app.get_mut::<Terminals>().find {
            find.waiting = false;
            search(app, true);
        }
    });
}
