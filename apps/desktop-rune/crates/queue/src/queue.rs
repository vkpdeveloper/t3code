//! What is open, busy or being moved in each thread's queue, and the actions on it.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use rune::{LiveRegion, Tx};
use t3_core::{App, Route, RpcError, ThreadRef, motion};
use t3_prefs::t;
use t3_store::{Id, Store};
use t3_ui::{Toast, toast};

use crate::drag;
use crate::edit::{self, Edit};
use crate::thumbs;
use crate::workflow::{Workflow, workflow};

/// More than this many cards fold into fewer.
pub const VISIBLE_ROWS: usize = 3;
/// A press that moves less is not a drag.
const SLOP: f32 = 4.0;

#[derive(Default)]
pub struct Queue {
    pub threads: HashMap<ThreadRef, Strip>,
    pub drag: Option<Dragging>,
}

#[derive(Default)]
pub struct Strip {
    pub expanded: bool,
    /// The run a command is on its way for. The other cards wait for it.
    pub busy: Option<Id>,
    pub edit: Option<Edit>,
    /// Messages from agents and automations that were opened.
    pub unfolded: HashSet<Id>,
    order: Option<Order>,
    /// The messages last shown, to animate only when they change.
    shown: Vec<Id>,
}

/// A new order shown while the server learns it.
struct Order {
    runs: Vec<Id>,
    /// The server took it, so what it says next is the truth.
    settled: bool,
}

pub struct Dragging {
    pub thread: ThreadRef,
    pub heights: Rc<[f32]>,
    pub from: usize,
    pub to: usize,
    pub dy: f32,
    pub is_moving: bool,
}

pub fn strip<'a>(app: &'a App, thread: &ThreadRef) -> Option<&'a Strip> {
    app.get::<Queue>().threads.get(thread)
}

pub fn strip_mut<'a>(app: &'a mut App, thread: &ThreadRef) -> &'a mut Strip {
    app.get_mut::<Queue>().threads.entry(thread.clone()).or_default()
}

pub fn flow(app: &App, thread: &ThreadRef) -> Workflow {
    let order = strip(app, thread).and_then(|strip| strip.order.as_ref());
    workflow(app, thread, order.map(|order| &*order.runs))
}

/// How many cards show, and whether the rest are folded away.
pub fn visible(count: usize, expanded: bool) -> usize {
    if expanded || count <= VISIBLE_ROWS { count } else { VISIBLE_ROWS - 1 }
}

/// Follows what the server says about a thread.
pub fn refresh(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let known = app.get::<Queue>().threads.contains_key(thread);
    let store = app.get::<Store>();
    let is_empty = store.detail(thread).is_none_or(|detail| detail.queued_runs().is_empty())
        && store.sending(thread).next().is_none();
    if is_empty && !known {
        return;
    }
    let server = workflow(app, thread, None);
    let runs: Vec<Id> = server.runs().map(|(_, run)| run.clone()).collect();
    let is_loaded = store.detail(thread).is_some_and(|detail| detail.is_loaded());
    let strip = strip_mut(app, thread);
    if strip.order.as_ref().is_some_and(|order| order.settled || order.runs == runs) {
        strip.order = None;
    }
    if is_loaded && strip.busy.as_ref().is_some_and(|busy| !runs.contains(busy)) {
        strip.busy = None;
    }
    let flow = flow(app, thread);
    let now: Vec<Id> = flow.items.iter().map(|item| item.message.clone()).collect();
    let strip = strip_mut(app, thread);
    if strip.shown != now {
        strip.unfolded.retain(|message| now.contains(message));
        if now.len() <= VISIBLE_ROWS {
            strip.expanded = false;
        }
        let count = now.len();
        let count_changed = strip.shown.len() != count;
        strip.shown = now;
        if count_changed && matches!(&app.route, Route::Thread(open) if open == thread) {
            tx.announce(
                t!(
                    app,
                    "{count, plural, one {{count} queued} other {{count} queued}}",
                    count = count
                ),
                LiveRegion::Polite,
            );
        }
        // The cards under a held one no longer match what was measured.
        app.get_mut::<Queue>().drag.take_if(|drag| drag.thread == *thread);
        tx.animated();
        tx.motion(motion::LAYOUT);
    }
    for item in &flow.items {
        thumbs::want(app, &thread.environment, &item.attachments);
    }
    if is_loaded {
        edit::keep_if_sent(app, tx, thread, &runs);
    }
    if is_loaded && flow.items.is_empty() && !crate::is_editing(app, thread) {
        app.get_mut::<Queue>().threads.remove(thread);
    }
}

pub fn set_expanded(app: &mut App, tx: &mut Tx, thread: &ThreadRef, expanded: bool) {
    strip_mut(app, thread).expanded = expanded;
    tx.animated();
    tx.motion(motion::LAYOUT);
}

pub fn send_now(app: &mut App, tx: &mut Tx, thread: &ThreadRef, run: &Id) {
    let flow = flow(app, thread);
    let can_send = flow.find(run).is_some_and(|item| flow.can_send(item));
    if !can_send || !claim(app, thread, run) {
        return;
    }
    let done = release(thread, run, report_send);
    match &flow.active_run {
        Some(active) => t3_store::steer_queued(app, tx, thread, run, active, done),
        None => t3_store::start_queued(app, tx, thread, run, done),
    }
}

pub fn steer_next(app: &mut App, tx: &mut Tx, thread: &ThreadRef) -> bool {
    let flow = flow(app, thread);
    if let Some((_, run)) = flow.runs().next()
        && !tx.key_repeat()
        && strip(app, thread).is_none_or(|strip| strip.edit.is_none())
    {
        let run = run.clone();
        send_now(app, tx, thread, &run);
    }
    !flow.items.is_empty()
}

pub fn report_send(app: &mut App, tx: &mut Tx, result: Result<(), RpcError>) {
    if let Err(error) = result {
        crate::fail(app, tx, "Could not send queued message", &error);
    }
}

pub fn remove(app: &mut App, tx: &mut Tx, thread: &ThreadRef, run: &Id) {
    if !claim(app, thread, run) {
        return;
    }
    let done = release(thread, run, |app, tx, result| {
        if let Err(error) = result {
            crate::fail(app, tx, "An error occurred.", &error);
        }
    });
    t3_store::cancel_queued(app, tx, thread, run, done);
}

/// Marks a run as busy. False while another one is.
fn claim(app: &mut App, thread: &ThreadRef, run: &Id) -> bool {
    let strip = strip_mut(app, thread);
    let is_free = strip.busy.is_none();
    if is_free {
        strip.busy = Some(run.clone());
    }
    is_free
}

/// Frees the queue when a command ends, then calls `then`.
fn release(
    thread: &ThreadRef,
    run: &Id,
    then: impl FnOnce(&mut App, &mut Tx, Result<(), RpcError>) + 'static,
) -> impl FnOnce(&mut App, &mut Tx, Result<(), RpcError>) + 'static {
    let (thread, run) = (thread.clone(), run.clone());
    move |app, tx, result| {
        if let Some(strip) = app.get_mut::<Queue>().threads.get_mut(&thread) {
            strip.busy.take_if(|busy| *busy == run);
        }
        then(app, tx, result);
    }
}

/// Puts the run at `from` in the place `to`.
pub fn move_to(app: &mut App, tx: &mut Tx, thread: &ThreadRef, from: usize, to: usize) {
    let mut runs: Vec<Id> = flow(app, thread).runs().map(|(_, run)| run.clone()).collect();
    if from == to || from.max(to) >= runs.len() {
        return;
    }
    let run = runs.remove(from);
    let before = runs.get(to).cloned();
    runs.insert(to, run.clone());
    let strip = strip_mut(app, thread);
    let count = runs.len();
    strip.order = Some(Order { runs: runs.clone(), settled: false });
    // A card moved into the folded part would vanish.
    strip.expanded |= to >= visible(count, strip.expanded);
    tx.animated();
    tx.motion(motion::LAYOUT);
    let position =
        t!(app, "Queued message {position} of {total}, not sent", position = to + 1, total = count);
    tx.announce(position, LiveRegion::Polite);

    let place = thread.clone();
    t3_store::reorder_queued(app, tx, thread, &run, before.as_deref(), move |app, tx, result| {
        // A newer move may have replaced this one.
        let strip = strip_mut(app, &place);
        let own = strip.order.as_mut().filter(|order| order.runs == runs);
        match (own, result) {
            (Some(order), Ok(())) => order.settled = true,
            (own, Err(error)) => {
                if own.is_some() {
                    strip.order = None;
                    tx.animated();
                    tx.motion(motion::LAYOUT);
                }
                let title = error.to_string();
                toast(app, tx, Toast::error(title));
            }
            (None, Ok(())) => {}
        }
    });
}

pub fn drag(
    app: &mut App,
    drag: &mut rune::Drag,
    tx: &mut Tx,
    thread: &ThreadRef,
    from: usize,
    heights: &Rc<[f32]>,
) {
    match drag.phase {
        rune::Phase::Down => {
            app.get_mut::<Queue>().drag = Some(Dragging {
                thread: thread.clone(),
                heights: heights.clone(),
                from,
                to: from,
                dy: 0.0,
                is_moving: false,
            });
        }
        rune::Phase::Move => {
            let Some(held) = &mut app.get_mut::<Queue>().drag else { return };
            if !held.is_moving && drag.dy.abs() < SLOP {
                return;
            }
            held.is_moving = true;
            held.dy = drag.dy;
            held.to = drag::target(&held.heights, held.from, held.dy);
            tx.animated();
        }
        rune::Phase::Up => {
            let Some(held) = app.get_mut::<Queue>().drag.take() else { return };
            if held.is_moving {
                tx.animated();
                tx.motion(motion::LAYOUT);
                if !drag.cancelled && !drag.escaped {
                    move_to(app, tx, thread, held.from, held.to);
                }
            }
        }
    }
}
