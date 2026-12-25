//! The prompt the provider thinks comes next, offered in an empty box: Tab or Right writes it and
//! Escape puts it away.

use std::collections::HashSet;
use std::time::Duration;

use rune::{El, Key, KeyEvent, Transition, Tx, row, text};
use serde_json::json;
use t3_core::{App, Route, StreamEvent, Subscription, ThreadRef, intent};
use t3_prefs::{server, t};
use t3_store::{Id, Run, ShellChanged, Status, Store};
use t3_ui::{after, keycaps};

use crate::{Composer, current, dictation, input, send, stop};

const RETRY: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(crate) struct Suggestion {
    /// The open thread being followed.
    of: Option<ThreadRef>,
    stream: Option<Subscription>,
    /// Tells this stream's events from those an older one still had on the way.
    turn: u64,
    /// The run it follows, and the prompt.
    found: Option<(Id, String)>,
    /// Put away until a later run brings another.
    dismissed: HashSet<(ThreadRef, Id)>,
}

pub(crate) fn register(app: &mut App) {
    app.on::<intent::Navigate>(|app, _, _| follow(app));
    app.on::<ShellChanged>(|app, _, _| follow(app));
    app.on::<server::ServerSettingsChanged>(|app, _, _| follow(app));
    app.on::<intent::Disconnected>(|app, _, gone| {
        let suggestion = state(app);
        if suggestion.of.as_ref().is_some_and(|of| of.environment == gone.0) {
            stop_following(suggestion);
        }
    });
}

fn state(app: &mut App) -> &mut Suggestion {
    &mut app.get_mut::<Composer>().suggestion
}

fn stop_following(suggestion: &mut Suggestion) {
    suggestion.turn += 1;
    (suggestion.of, suggestion.stream, suggestion.found) = (None, None, None);
}

/// Follows the open thread. Without a run there is nothing to suggest yet.
fn follow(app: &mut App) {
    let wanted = current(app).filter(|thread| {
        matches!(app.route, Route::Thread(_))
            && app.environments.contains_key(&thread.environment)
            && server::settings(app, &thread.environment).prompt_suggestions_enabled
            && app.get::<Store>().thread(thread).is_some_and(|it| it.latest_run_id.is_some())
    });
    if state(app).of == wanted {
        return;
    }
    stop_following(state(app));
    let Some(thread) = wanted else { return };
    let turn = state(app).turn;
    let payload = json!({ "threadId": thread.thread });
    let method = "orchestration.subscribePromptSuggestion";
    let stream = app.subscribe(&thread.environment, method, payload, move |app, tx, event| {
        if state(app).turn != turn {
            return;
        }
        match event {
            StreamEvent::Values(values) => {
                let Some(last) = values.last() else { return };
                let found = last["runId"].as_str().zip(last["text"].as_str());
                state(app).found = found.map(|(run, words)| (run.into(), words.to_owned()));
                tx.animated();
            }
            StreamEvent::End(_) => {
                after(app, RETRY, move |app, _| {
                    if state(app).turn == turn {
                        stop_following(state(app));
                        follow(app);
                    }
                });
            }
        }
    });
    let suggestion = state(app);
    (suggestion.of, suggestion.stream) = (Some(thread), stream);
}

/// Whether `run` is the last one that ran and it finished. A steer leaves a cancelled run that
/// never started as the latest, and going back leaves rolled back ones; both are passed over once
/// the thread's own list, which can lag the shell, has them.
fn is_last_finished(runs: &[Run], latest: &str, run: &str) -> bool {
    let passed_over = |run: &Run| {
        run.status == Status::RolledBack
            || run.status == Status::Cancelled && run.started_at.is_none()
    };
    let Some(latest) = runs.iter().find(|it| &*it.id == latest) else { return false };
    let last = if passed_over(latest) {
        let ran = runs.iter().filter(|it| !passed_over(it) && it.status != Status::Queued);
        ran.max_by_key(|it| (it.started_at.map(|at| at.0), it.ordinal))
    } else {
        Some(latest)
    };
    last.is_some_and(|last| &*last.id == run && last.status == Status::Completed)
}

/// What to show in place of the usual placeholder.
pub(crate) fn offered<'a>(app: &'a App, thread: &ThreadRef) -> Option<&'a str> {
    let composer = app.get::<Composer>();
    let suggestion = &composer.suggestion;
    let (run, words) =
        suggestion.found.as_ref().filter(|_| suggestion.of.as_ref() == Some(thread))?;
    let draft = composer.drafts.get(thread);
    let store = app.get::<Store>();
    let idle = draft.is_none_or(|draft| draft.edit.text.is_empty() && !draft.fresh)
        && !suggestion.dismissed.contains(&(thread.clone(), run.clone()))
        && t3_attachments::count(app, thread) == 0
        && !stop::can_stop(app, thread)
        && store.sending(thread).next().is_none()
        && !dictation::is_busy(app, thread)
        && !t3_queue::is_editing(app, thread)
        && !t3_requests::waiting(app, thread)
        && send::blocked(app, thread).is_none();
    let latest = store.thread(thread)?.latest_run_id.as_deref()?;
    (idle && is_last_finished(&store.detail(thread)?.runs, latest, run)).then_some(words)
}

fn accept(app: &mut App, tx: &mut Tx, thread: &ThreadRef) -> bool {
    let words = offered(app, thread).map(str::to_owned);
    if let Some(words) = &words {
        input::replace(app, tx, thread, 0..0, words);
    }
    words.is_some()
}

pub(crate) fn key(app: &mut App, tx: &mut Tx, thread: &ThreadRef, event: &KeyEvent) -> bool {
    let mods = event.mods;
    if mods.cmd || mods.ctrl || mods.alt || mods.shift || mods.logo {
        return false;
    }
    match event.key {
        Key::Tab | Key::Right => accept(app, tx, thread),
        Key::Escape if offered(app, thread).is_some() => {
            let suggestion = state(app);
            if let Some((run, _)) = &suggestion.found {
                suggestion.dismissed.insert((thread.clone(), run.clone()));
            }
            tx.animated();
            true
        }
        _ => false,
    }
}

/// The suggestion where the placeholder stands, with the key that takes it. It lies over the
/// field, which gets every press that is not on the key.
pub(crate) fn view(app: &App, thread: &ThreadRef, style: rune::TextStyle) -> Option<El> {
    let words = offered(app, thread)?;
    let of = thread.clone();
    let tab = row()
        .key("take")
        .h(style.line_px())
        .items_center()
        .role("button")
        .label(t(app, "Use suggested prompt", &[]))
        .cursor(rune::Cursor::Pointer)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            accept(app, tx, &of);
            crate::focus(app, tx, &of);
        })
        .child(keycaps(app, "Tab"));
    let line = row()
        .key("suggestion")
        .absolute(0.0, 0.0)
        .w_full()
        .gap(8.0)
        .items_start()
        .transition(Transition::opacity())
        .child(text(words).font(style).color(app.colors.text_faint).wrap().max_lines(2).shrink())
        .child(tab);
    Some(line)
}

#[cfg(test)]
mod tests {
    use super::is_last_finished;
    use serde_json::json;
    use t3_store::Run;

    fn runs(states: &[(&str, bool)]) -> Vec<Run> {
        let run = |(at, (status, started)): (usize, &(&str, bool))| {
            let started = started.then(|| format!("2026-01-01T00:00:0{at}.000Z"));
            serde_json::from_value(json!({
                "id": format!("r{at}"), "ordinal": at, "status": status, "startedAt": started,
            }))
            .expect("a run")
        };
        states.iter().enumerate().map(run).collect()
    }

    #[test]
    fn a_suggestion_belongs_to_the_last_run_that_ran() {
        let done = runs(&[("completed", true)]);
        assert!(is_last_finished(&done, "r0", "r0"));
        // The thread's own list has not caught up with a newer run.
        assert!(!is_last_finished(&done, "r1", "r0"));
        assert!(!is_last_finished(&runs(&[("completed", true), ("failed", true)]), "r1", "r0"));
        assert!(!is_last_finished(&runs(&[("completed", true), ("cancelled", true)]), "r1", "r0"));
        for passed_over in [("cancelled", false), ("rolled_back", true)] {
            assert!(is_last_finished(&runs(&[("completed", true), passed_over]), "r1", "r0"));
        }
    }
}
