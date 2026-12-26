//! Where the person is in the conversation: following the end, coming back to a thread, jumping
//! to an item, and more history above.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use rune::{ScrollAnchor, Tx};
use t3_core::{App, ChatPane, Route, ThreadRef};
use t3_prefs::client;
use t3_store::Store;

use crate::derive::Key;
use crate::state::{Goal, Laid, Place, Timeline, laid, row_key, rows_key, viewport_key};

/// Space above a message that a jump puts at the top.
const JUMP_GAP: f32 = 24.0;
/// A little longer than a row takes to rise.
const ARRIVAL: Duration = Duration::from_millis(600);
const MARKED: Duration = Duration::from_millis(1600);

pub fn go_to(app: &mut App, tx: &mut Tx, route: &Route) {
    let pane = ChatPane::Main;
    let next = match route {
        Route::Thread(thread) => Some(thread.clone()),
        _ => None,
    };
    let timeline = pane.get_mut::<Timeline>(app);
    if timeline.open == next {
        return;
    }
    let previous = timeline.open.take();
    if let Some(side) = ChatPane::Side.thread(app).cloned() {
        crate::close_side(app, &side);
    }
    if let Some(thread) = previous {
        remember(app, tx, &thread);
        t3_store::close_thread(app, &thread);
    }
    t3_timeline_cards::follow_setup(app, next.as_ref());
    let Some(thread) = next else {
        pane.get_mut::<Timeline>(app).forget_rows();
        return;
    };
    open(app, tx, ChatPane::Main, thread);
}

pub fn open(app: &mut App, tx: &mut Tx, pane: ChatPane, thread: ThreadRef) {
    t3_store::open_thread(app, &thread);
    // A launch from Home has already sent its first message before navigation.
    let sending = app.get::<Store>().sending(&thread).any(|message| !message.queued);
    let timeline = pane.get_mut::<Timeline>(app);
    timeline.forget_rows();
    timeline.goal = (!sending).then_some(Goal::Return);
    timeline.open = Some(thread);
    refresh(app, tx, pane);
}

/// Reads the place off the list on screen, which is still that of `thread`.
fn remember(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let pane = ChatPane::Main;
    let timeline = pane.get_mut::<Timeline>(app);
    // A thread left before it could go back to its place keeps the place it had.
    if timeline.goal.take().is_some() || timeline.last().is_none() {
        return;
    }
    if !timeline.far {
        timeline.memory(thread).place = Some(Place::End);
        return;
    }
    let thread = thread.clone();
    tx.read_anchor(rows_key(pane), move |app: &mut App, anchor, _| {
        if let Some((key, offset)) = anchor {
            let place = Place::Row { key, offset };
            pane.get_mut::<Timeline>(app).memory(&thread).place = Some(place);
        }
    });
}

/// Takes in what changed in the open thread.
pub fn refresh(app: &mut App, tx: &mut Tx, pane: ChatPane) {
    let Some(thread) = pane.get::<Timeline>(app).open.as_ref().cloned() else { return };
    let before = pane.get::<Timeline>(app).last();
    let Some(after) = laid(app, &thread) else { return };
    if let Some(before) = before
        && !Rc::ptr_eq(&before, &after)
    {
        arrive(app, tx, pane, &before, &after);
    }
    seek(app, tx, &thread, &after);
    if pane.get::<Timeline>(app).near_top {
        // A short page can leave the top in sight, which the list does not report again.
        t3_ui::after(app, Duration::from_millis(80), move |app, _| load_older_if_near(app, pane));
    }
}

fn arrive(app: &mut App, tx: &mut Tx, pane: ChatPane, before: &Laid, after: &Laid) {
    let known: HashSet<&Key> = before.rows.iter().map(|row| &row.key).collect();
    // History goes in front of the first known row, and has nothing to announce.
    let first = after.rows.iter().position(|row| known.contains(&row.key));
    let from = match first {
        Some(first) => first,
        None if before.rows.is_empty() => 0,
        None => return,
    };
    let new = after.rows[from..].iter().filter(|row| !known.contains(&row.key));
    let arrived: Vec<Key> = new.map(|row| row.key.clone()).collect();
    if arrived.is_empty() {
        return;
    }
    tx.grow_visible_tail(rows_key(pane));
    rise(app, tx, pane, arrived);
}

/// Lets rows move into place, once.
fn rise(app: &mut App, tx: &mut Tx, pane: ChatPane, rows: impl IntoIterator<Item = Key>) {
    let timeline = pane.get_mut::<Timeline>(app);
    timeline.arrived.extend(rows);
    timeline.arrivals += 1;
    let arrivals = timeline.arrivals;
    let thread = timeline.open.clone();
    tx.animated();
    t3_ui::after(app, ARRIVAL, move |app, _| {
        let timeline = pane.get_mut::<Timeline>(app);
        if timeline.open == thread && timeline.arrivals == arrivals {
            timeline.arrived.clear();
        }
    });
}

/// Opens or closes a fold, holding `row` where it is.
pub fn toggle(app: &mut App, tx: &mut Tx, pane: ChatPane, fold: &Key, row: &Key) {
    let Some(thread) = pane.get::<Timeline>(app).open.as_ref().cloned() else { return };
    let before = laid(app, &thread);
    pane.get_mut::<Timeline>(app).toggle(&thread, fold);
    let (Some(before), Some(after)) = (before, laid(app, &thread)) else { return };
    if after.rows.len() > before.rows.len() {
        tx.release_stick_bottom(viewport_key(&thread));
    }
    tx.keep_on_screen(row_key(pane, row));
    let known: HashSet<&Key> = before.rows.iter().map(|row| &row.key).collect();
    let new = after.rows.iter().filter(|row| !known.contains(&row.key));
    let new: Vec<Key> = new.map(|row| row.key.clone()).collect();
    rise(app, tx, pane, new);
}

pub fn load_older_if_near(app: &mut App, pane: ChatPane) {
    let Some(thread) = pane.get::<Timeline>(app).open.as_ref().cloned() else { return };
    let detail = app.get::<Store>().detail(&thread);
    // After a failure the person asks again.
    let waits = detail.is_some_and(|it| it.has_older() && it.older_error().is_none());
    if waits && pane.get::<Timeline>(app).near_top {
        t3_store::load_older(app, &thread);
    }
}

pub fn jump_to_end(app: &mut App, tx: &mut Tx, pane: ChatPane) {
    let timeline = pane.get_mut::<Timeline>(app);
    if let Some(thread) = &timeline.open {
        timeline.goal = None;
        tx.scroll_to_bottom(viewport_key(thread));
    }
}

pub fn reveal(app: &mut App, tx: &mut Tx, thread: &ThreadRef, item: &Arc<str>) {
    let Some(pane) = crate::showing(app, thread) else { return };
    pane.get_mut::<Timeline>(app).goal = Some(Goal::Item(Arc::clone(item)));
    if let Some(laid) = laid(app, thread) {
        seek(app, tx, thread, &laid);
    }
}

/// Goes where the timeline was asked to go, if the thread has it by now.
fn seek(app: &mut App, tx: &mut Tx, thread: &ThreadRef, laid: &Laid) {
    let pane = ChatPane::of(app, thread);
    if app.get::<Store>().detail(thread).is_none_or(|detail| !detail.is_loaded()) {
        return;
    }
    match pane.get_mut::<Timeline>(app).goal.take() {
        Some(Goal::Return) => go_back(app, tx, thread, laid),
        Some(Goal::Item(item)) => seek_item(app, tx, thread, item),
        None => {}
    }
}

fn go_back(app: &mut App, tx: &mut Tx, thread: &ThreadRef, laid: &Laid) {
    let pane = ChatPane::of(app, thread);
    let viewport = viewport_key(thread);
    match pane.get_mut::<Timeline>(app).memory(thread).place.clone() {
        Some(Place::End) => {}
        Some(Place::Row { key, offset }) => {
            let known = key.strip_prefix("row:").is_some_and(|key| laid.find(key).is_some());
            if known {
                tx.release_stick_bottom(viewport);
                tx.scroll_to_anchor(ScrollAnchor::from_viewport_offset(key, offset.into()));
            }
        }
        None => {
            let last = laid
                .turns
                .last()
                .filter(|_| client::settings(app).open_threads_at_last_user_message);
            if let Some(turn) = last {
                tx.release_stick_bottom(viewport);
                tx.scroll_key_to(row_key(pane, &laid.rows[turn.row].key), JUMP_GAP);
            }
        }
    }
}

fn seek_item(app: &mut App, tx: &mut Tx, thread: &ThreadRef, item: Arc<str>) {
    let pane = ChatPane::of(app, thread);
    let detail = app.get::<Store>().detail(thread);
    // A message may be named by its own id.
    let found = detail.and_then(|detail| {
        detail.item(&item).or_else(|| {
            detail.items().rev().find(|it| match &it.body {
                t3_store::ItemBody::UserMessage(message) => message.message_id == item,
                t3_store::ItemBody::AssistantMessage(message) => message.message_id == item,
                _ => false,
            })
        })
    });
    let Some((id, run)) = found.map(|found| (found.id.clone(), found.run_id.clone())) else {
        if detail.is_some_and(|detail| detail.has_older() && detail.older_error().is_none()) {
            pane.get_mut::<Timeline>(app).goal = Some(Goal::Item(item));
            t3_store::load_older(app, thread);
        }
        return;
    };
    let mut tried: HashSet<Key> = HashSet::new();
    let row = loop {
        let Some(laid) = laid(app, thread) else { return };
        if let Some(row) = laid.rows.iter().find(|row| row.shows(&id)) {
            break Some(row.key.clone());
        }
        // It is folded away: open what its run has closed, one fold at a time.
        let of_run = || laid.rows.iter().filter(|row| row.run == run);
        let next = of_run().filter_map(|row| row.closed_toggle()).find(|it| !tried.contains(*it));
        let Some(fold) = next.cloned() else {
            // The settings leave it out, so its turn is the closest there is.
            break of_run().next().map(|row| row.key.clone());
        };
        pane.get_mut::<Timeline>(app).toggle(thread, &fold);
        tried.insert(fold);
    };
    if let Some(row) = row {
        land_on(app, tx, thread, row, &id);
    }
}

fn land_on(app: &mut App, tx: &mut Tx, thread: &ThreadRef, row: Key, item: &str) {
    let pane = ChatPane::of(app, thread);
    let viewport = viewport_key(thread);
    tx.release_stick_bottom(&viewport);
    // Find stands on one match, which its own mark points out.
    if t3_thread_find::marks(app, thread, item).is_some_and(|marks| marks.active.is_some()) {
        let active = t3_thread_find::ACTIVE;
        tx.scroll_center_highlight_unless_visible_in(viewport, row_key(pane, &row), active);
        return;
    }
    let tall = laid(app, thread)
        .and_then(|laid| laid.find(&row).map(|row| crate::rows::estimate(app, thread, row, None)))
        .is_some_and(|height| height > 400.0);
    if tall {
        tx.scroll_key_to(row_key(pane, &row), JUMP_GAP);
    } else {
        tx.scroll_center_unless_visible_in(viewport, row_key(pane, &row));
    }
    let timeline = pane.get_mut::<Timeline>(app);
    timeline.marked = Some(row);
    timeline.marks += 1;
    let marks = timeline.marks;
    let thread = thread.clone();
    t3_ui::after(app, MARKED, move |app, tx| {
        let timeline = pane.get_mut::<Timeline>(app);
        if timeline.open.as_ref() == Some(&thread) && timeline.marks == marks {
            timeline.marked = None;
            tx.animated();
        }
    });
}

#[derive(Clone, Copy, PartialEq)]
pub enum Step {
    Previous,
    Next,
}

/// The turn a step goes to, as a place in [`Laid::turns`]. `whole` holds the rows wholly on screen
/// and `visible` those in sight, counted as the list counts them.
fn step_target(
    mut turns: impl DoubleEndedIterator<Item = usize> + ExactSizeIterator,
    visible: &std::ops::Range<usize>,
    whole: &std::ops::Range<usize>,
    step: Step,
) -> Option<usize> {
    let at = if whole.is_empty() { visible.end } else { whole.start };
    match step {
        Step::Previous => turns.rposition(|row| row < at),
        // A tall message on screen in part stands where the person reads, so the next is after it.
        Step::Next => {
            let after = if whole.is_empty() { visible.start } else { whole.start };
            turns.position(|row| row > after)
        }
    }
}

/// The turn before or after the one at the top of the screen.
pub fn neighbour(app: &App, pane: ChatPane, laid: &Laid, step: Step) -> Option<usize> {
    let timeline = pane.get::<Timeline>(app);
    if step == Step::Next && !timeline.far {
        return None;
    }
    let turns = laid.turns.iter().map(|turn| turn.row + laid.offset());
    step_target(turns, &timeline.visible, &timeline.whole, step)
}

pub fn step(app: &mut App, tx: &mut Tx, pane: ChatPane, step: Step) {
    let Some(thread) = pane.get::<Timeline>(app).open.as_ref().cloned() else { return };
    let Some(laid) = laid(app, &thread) else { return };
    match neighbour(app, pane, &laid, step) {
        Some(turn) => jump_to_turn(app, tx, pane, turn),
        None if step == Step::Next => jump_to_end(app, tx, pane),
        None => {}
    }
}

pub fn jump_to_turn(app: &mut App, tx: &mut Tx, pane: ChatPane, turn: usize) {
    let Some(thread) = pane.get::<Timeline>(app).open.as_ref().cloned() else { return };
    let Some(laid) = laid(app, &thread) else { return };
    if let Some(turn) = laid.turns.get(turn) {
        tx.release_stick_bottom(viewport_key(&thread));
        tx.scroll_key_to(row_key(pane, &laid.rows[turn.row].key), JUMP_GAP);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_go_to_the_messages_around_the_top_of_the_screen() {
        let turns = [1, 5, 9];
        let to = |visible, whole, step| step_target(turns.into_iter(), &visible, &whole, step);
        // Standing on the second message.
        assert_eq!(to(4..8, 5..7, Step::Previous), Some(0));
        assert_eq!(to(4..8, 5..7, Step::Next), Some(2));
        // Inside a long answer to it.
        assert_eq!(to(6..7, 0..0, Step::Previous), Some(1));
        assert_eq!(to(6..7, 0..0, Step::Next), Some(2));
        // Past either end.
        assert_eq!(to(0..3, 0..2, Step::Previous), None);
        assert_eq!(to(9..11, 9..11, Step::Next), None);
    }
}
