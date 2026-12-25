//! Running times, redrawn once a second while one is on screen.

use std::time::Duration;

use t3_core::App;
use t3_prefs::{now_ms, t, t_in};
use t3_store::Timestamp;

use crate::state::Cards;

/// Time spent on work: up to `ended`, or until now with a redraw each second.
pub(crate) fn elapsed(
    app: &App,
    started: Option<Timestamp>,
    ended: Option<Timestamp>,
    active: bool,
    compact: bool,
) -> Option<String> {
    let started = started?.0;
    let end = match ended.filter(|_| !active) {
        Some(ended) => ended.0,
        None if active => {
            let now = now_ms();
            redraw_at(app, now + 1000 - (now - started).rem_euclid(1000));
            now
        }
        None => return None,
    };
    let seconds = ((end - started) / 1000).max(0);
    Some(if compact { short(app, seconds) } else { long(app, seconds) })
}

/// `5s`, `1m 05s`, `1h 02m`.
fn long(app: &App, seconds: i64) -> String {
    let (hours, minutes, rest) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match (hours, minutes) {
        (0, 0) => t(app, "{seconds}s", &[("seconds", rest.into())]),
        (0, _) => {
            let rest = format!("{rest:02}");
            t(
                app,
                "{minutes}m {seconds}s",
                &[("minutes", minutes.into()), ("seconds", rest.into())],
            )
        }
        _ => {
            let minutes = format!("{minutes:02}");
            t(app, "{hours}h {minutes}m", &[("hours", hours.into()), ("minutes", minutes.into())])
        }
    }
}

/// `5s`, `4m`, `1h 02m`, `12h`, for narrow places.
fn short(app: &App, seconds: i64) -> String {
    match seconds / 60 {
        1..60 => {
            t_in(app, "elapsed time, minutes", "{minutes}m", &[("minutes", (seconds / 60).into())])
        }
        600.. => {
            t_in(app, "elapsed time, hours", "{hours}h", &[("hours", (seconds / 3600).into())])
        }
        _ => long(app, seconds),
    }
}

/// Draws the window again at a time, unless an earlier redraw is already due.
pub(crate) fn redraw_at(app: &App, at: i64) {
    let (now, due) = (now_ms(), &app.get::<Cards>().redraw_at);
    if (now..=at).contains(&due.get()) {
        return;
    }
    due.set(at);
    let delay = Duration::from_millis((at - now).max(16) as u64);
    t3_ui::after(app, delay, move |app, tx| {
        let due = &app.get::<Cards>().redraw_at;
        if due.get() == at {
            due.set(0);
        }
        tx.instant();
    });
}
