//! Stopping the agent.

use std::time::{Duration, Instant};

use rune::Tx;
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_store::{DetailChanged, ShellChanged, Store};
use t3_ui::{Toast, after, toast};

use crate::Composer;

/// A provider that takes longer than this may be asked again.
const PATIENCE: Duration = Duration::from_secs(10);
/// A second click meant for Stop must not press the button that takes its place.
const GUARD: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    Asked(Instant),
    /// Nothing happened for a while, so Stop can be pressed again.
    Overdue,
    Done,
}

pub(crate) fn register(app: &mut App) {
    app.on::<ShellChanged>(|app, tx, _| settle(app, tx));
    app.on::<DetailChanged>(|app, tx, _| settle(app, tx));
}

pub(crate) fn can_stop(app: &App, thread: &ThreadRef) -> bool {
    app.get::<Store>().thread(thread).is_some_and(|thread| thread.is_working())
}

pub(crate) fn stop(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let asked = app.get::<Composer>().stops.get(thread);
    if !can_stop(app, thread) || matches!(asked, Some(Stop::Asked(_))) {
        return;
    }
    let now = Instant::now();
    app.get_mut::<Composer>().stops.insert(thread.clone(), Stop::Asked(now));
    tx.animated();
    let place = thread.clone();
    t3_store::interrupt(app, tx, thread, None, move |app, tx, result| {
        if let Err(error) = result {
            app.get_mut::<Composer>().stops.remove(&place);
            let title = t(app, "Failed to interrupt the current turn.", &[]);
            toast(app, tx, Toast::error(title).description(error.to_string()));
        }
    });
    let place = thread.clone();
    after(app, PATIENCE, move |app, tx| {
        if let Some(stop) = app.get_mut::<Composer>().stops.get_mut(&place)
            && *stop == Stop::Asked(now)
        {
            *stop = Stop::Overdue;
            tx.animated();
        }
    });
}

/// Ends the wait of threads that have stopped.
fn settle(app: &mut App, tx: &mut Tx) {
    let waiting = app.get::<Composer>().stops.iter().filter(|(_, stop)| **stop != Stop::Done);
    let stopped = waiting.filter(|(thread, _)| !can_stop(app, thread));
    let stopped: Vec<ThreadRef> = stopped.map(|(thread, _)| thread.clone()).collect();
    for thread in stopped {
        app.get_mut::<Composer>().stops.insert(thread.clone(), Stop::Done);
        tx.animated();
        after(app, GUARD, move |app, _| {
            app.get_mut::<Composer>().stops.remove(&thread);
        });
    }
}
