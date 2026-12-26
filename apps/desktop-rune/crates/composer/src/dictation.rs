//! Speaking instead of typing: the microphone in the footer, what it has to say above the box,
//! and a small pill at the top of the window while the recorded draft is off screen.

use std::rc::Rc;
use std::time::{Duration, Instant};

use rune::{Cx, El, Tx, col, el, row, text};
use t3_core::{App, Route, Slot, ThreadRef, intent, motion};
use t3_model_picker::choice;
use t3_prefs::{keys, server, t, t_in};
use t3_settings_system::voice::{self, Draft, Phase, Target};
use t3_store::Store;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, after, font, icon};

use crate::{Composer, current, input};

const SHORTCUT: &str = "composer.dictation";
/// How the voice code words a recording with nothing in it.
const NOTHING: &str = "No speech was detected.";

#[derive(Default)]
pub(crate) struct Dictation {
    /// The draft the last recording belongs to.
    thread: Option<ThreadRef>,
    /// When the shortcut that began it went down.
    pressed: Option<Instant>,
}

pub(crate) fn register(app: &mut App) {
    app.fill(Slot::Overlay("dictation"), elsewhere);
    app.command(SHORTCUT, |app, tx| {
        if tx.key_repeat() {
            return;
        }
        let Some(thread) = crate::focused(app, tx) else { return };
        let of = owner(&thread);
        if voice::busy(app, &of) {
            return voice::stop(app);
        }
        start(app, tx, &thread);
        if voice::busy(app, &of) {
            app.get_mut::<Composer>().dictation.pressed = Some(Instant::now());
        }
    });
}

/// The shortcut was let go: ends a recording that was held, not one that was tapped.
pub(crate) fn released(app: &mut App) {
    let Some(pressed) = app.get_mut::<Composer>().dictation.pressed.take() else { return };
    if voice::stops_on_release(app, pressed.elapsed()) {
        voice::stop(app);
    }
}

pub(crate) fn owner(thread: &ThreadRef) -> String {
    format!("{}/{}", thread.environment, thread.thread)
}

pub(crate) fn is_busy(app: &App, thread: &ThreadRef) -> bool {
    voice::busy(app, &owner(thread))
}

/// The microphone is still opening, so there is nothing to send yet.
pub(crate) fn is_preparing(app: &App, thread: &ThreadRef) -> bool {
    voice::phase(app, &owner(thread)) == Phase::Preparing
}

/// The words on their way are sent as they arrive, so the text stays as it is until then.
pub(crate) fn is_sending(app: &App, thread: &ThreadRef) -> bool {
    voice::submit_pending(app, &owner(thread))
}

/// Escape discards a recording, or puts away why one failed.
pub(crate) fn cancel(app: &mut App, tx: &mut Tx, thread: &ThreadRef) -> bool {
    let is_on = voice::phase(app, &owner(thread)) != Phase::Idle;
    if is_on {
        voice::cancel(app);
        tx.animated();
    }
    is_on
}

fn start(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    if is_off(app, thread) || !voice::available(app, &owner(thread)) {
        return;
    }
    app.get_mut::<Composer>().draft_mut(thread);
    app.get_mut::<Composer>().dictation.thread = Some(thread.clone());
    let target = target(app, thread);
    voice::start(app, tx, target);
    // Escape and Enter go to the field, which ends the recording or sends it.
    crate::focus(app, tx, thread);
    tx.animated();
}

fn is_off(app: &App, thread: &ThreadRef) -> bool {
    !app.environments.contains_key(&thread.environment)
        || t3_requests::waiting(app, thread)
        || t3_queue::is_saving_edit(app, thread)
}

fn takes_audio(app: &App, thread: &ThreadRef) -> bool {
    let model = choice(app, thread).model;
    let provider = server::provider(app, &thread.environment, &model.instance_id);
    let mut models = provider.into_iter().flat_map(|it| &it.models);
    models.any(|it| {
        *it.slug == *model.model && it.rest.get("supportsAudioInput").is_some_and(|it| it == true)
    })
}

fn target(app: &App, thread: &ThreadRef) -> Target {
    let store = app.get::<Store>();
    let project = match store.thread(thread) {
        Some(row) => Some(row.project_id.clone()),
        None => t3_branch::draft(app, thread).map(|draft| draft.project.clone()),
    };
    let name = project.as_ref().and_then(|id| store.project(&thread.environment, id));
    let [read, write, attach] = std::array::from_fn(|_| thread.clone());
    Target {
        owner: owner(thread),
        environment: thread.environment.clone(),
        project: project.as_ref().map(|id| id.to_string()),
        project_name: name.map(|project| project.title.clone()),
        read_draft: Rc::new(move |app: &App| {
            let edit = &app.get::<Composer>().drafts.get(&read)?.edit;
            let (start, end) = edit.range();
            Some(Draft { text: edit.text.to_string(), selection: start..end })
        }),
        commit_draft: Rc::new(move |app: &mut App, tx: &mut Tx, text, selection| {
            let before = app.get_mut::<Composer>().draft_mut(&write).edit.text.to_string();
            // Only what was said is put in, so links and formatting around it stay.
            let (range, said) = difference(&before, &text);
            input::replace(app, tx, &write, range, &text[said]);
            let edit = &mut app.get_mut::<Composer>().draft_mut(&write).edit;
            if selection.end <= edit.text.len() {
                edit.set_selection(selection.start, selection.end);
            }
        }),
        attach: takes_audio(app, thread).then_some(Rc::new(move |app, tx, wav| {
            t3_attachments::attach_recording(app, tx, &attach, wav);
        })),
        cleanup: true,
    }
}

/// The part of `before` that changed, and what `after` has there.
fn difference(before: &str, after: &str) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
    let same = |(a, b): &(char, char)| a == b;
    let start: usize =
        before.chars().zip(after.chars()).take_while(same).map(|(c, _)| c.len_utf8()).sum();
    let (old, new) = (&before[start..], &after[start..]);
    let end: usize =
        old.chars().rev().zip(new.chars().rev()).take_while(same).map(|(c, _)| c.len_utf8()).sum();
    (start..before.len() - end, start..after.len() - end)
}

fn status(app: &App, phase: Phase) -> String {
    let words = match phase {
        Phase::Preparing => "Starting…",
        Phase::Transcribing => "Transcribing…",
        Phase::PostProcessing => "Cleaning up…",
        Phase::Idle | Phase::Recording | Phase::Error => return String::new(),
    };
    t(app, words, &[])
}

/// The microphone, which becomes Stop while it records. None where voice input is not offered.
pub(crate) fn button(app: &App, thread: &ThreadRef) -> Option<El> {
    let of = owner(thread);
    let phase = voice::phase(app, &of);
    let elsewhere = app.get::<Composer>().dictation.thread.as_ref();
    let elsewhere = elsewhere.is_some_and(|it| it != thread && is_busy(app, it));
    let available = voice::available(app, &of);
    if !available && !elsewhere && phase == Phase::Idle {
        return None;
    }
    let is_idle = matches!(phase, Phase::Idle | Phase::Error);
    let is_recording = phase == Phase::Recording;
    let download = voice::setup_progress(app).filter(|_| is_idle);
    let label = match phase {
        _ if download.is_some() => {
            let percent = (download.unwrap_or_default() * 100.0).round() as i64;
            t(app, "Downloading model {percent}%", &[("percent", percent.into())])
        }
        Phase::Error if voice::retries(app, &of) => t(app, "Retry transcription", &[]),
        Phase::Idle | Phase::Error => t(app, "Start voice input", &[]),
        Phase::Recording => t(app, "Stop voice input", &[]),
        phase => status(app, phase),
    };
    let tip = match phase {
        Phase::Recording => format!("{label}\n{}", t(app, "Esc discards the recording", &[])),
        _ => label.clone(),
    };
    let glyph = if is_recording { Icon::Square } else { Icon::Mic };
    let pressed = thread.clone();
    let mut button = Button::icon(glyph, label)
        .key("dictation")
        .kind(if is_recording { ButtonKind::GhostDanger } else { ButtonKind::GhostMuted })
        .size(ButtonSize::Sm)
        .disabled(!is_recording && (!is_idle || !available || is_off(app, thread)))
        .tooltip(tip)
        .on_press(move |app, tx| match voice::phase(app, &owner(&pressed)) {
            Phase::Recording => voice::stop(app),
            _ => start(app, tx, &pressed),
        });
    if let Some(keys) = keys::label(app, SHORTCUT).filter(|_| is_idle || is_recording) {
        button = button.shortcut(keys);
    }
    Some(button.build(app))
}

fn pill(app: &App, key: &str, is_error: bool) -> El {
    let c = &app.colors;
    let edge = if is_error { c.error.alpha(0.3) } else { c.composer_border };
    row()
        .key(key.to_owned())
        .h(32.0)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .radius(16.0)
        .fill(c.composer)
        .border(1.0, edge)
        .transition(motion::rise())
}

fn note(app: &App, words: String) -> El {
    text(words).font(font::ROW).color(app.colors.text_muted).truncate().shrink().role("status")
}

/// Above the box: the sound level, then what became of the recording.
pub(crate) fn notice(app: &App, thread: &ThreadRef) -> Option<El> {
    let of = owner(thread);
    let phase = voice::phase(app, &of);
    let said = match phase {
        Phase::Idle | Phase::Preparing => return None,
        Phase::Recording | Phase::Transcribing => level(app, phase),
        Phase::PostProcessing => {
            let skip = t_in(app, "verb, skips cleaning up the transcript", "Skip", &[]);
            let skip = Button::new(skip)
                .key("dictation-skip")
                .kind(ButtonKind::Ghost)
                .size(ButtonSize::Sm)
                .on_press(voice::skip_cleanup);
            pill(app, "dictation-cleanup", false)
                .pr(4.0)
                .child(note(app, status(app, phase)))
                .child(skip.build(app))
        }
        Phase::Error => failure(app, thread, &of),
    };
    Some(row().key("dictation-notice").w_full().justify_center().child(said))
}

fn level(app: &App, phase: Phase) -> El {
    // After Stop the bars hold their last shape until the words take their place.
    let dim = if phase == Phase::Recording { 1.0 } else { 0.5 };
    let bars = el().opacity(dim).child(voice::meter(app, 46));
    pill(app, "dictation-level", false).child(bars)
}

fn failure(app: &App, thread: &ThreadRef, of: &str) -> El {
    let c = &app.colors;
    let why = voice::error(app, of).unwrap_or_default().to_owned();
    if why == t(app, NOTHING, &[]) {
        // Silence is no failure, so its note leaves by itself.
        let of = of.to_owned();
        let said = note(app, t(app, "No speech heard", &[]));
        return pill(app, "dictation-nothing", false).child(said).on_mount(
            move |app: &mut App, _: &mut Tx| {
                let of = of.clone();
                after(app, Duration::from_millis(2_500), move |app, tx| {
                    if voice::error(app, &of) == Some(&*t(app, NOTHING, &[])) {
                        voice::cancel(app);
                        tx.animated();
                    }
                });
            },
        );
    }
    let dismiss = t(app, "Dismiss voice input error", &[]);
    let tip = t(app, "Dismiss ({shortcut})", &[("shortcut", "Esc".into())]);
    let dismiss = Button::icon(Icon::X, dismiss)
        .key("dictation-dismiss")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .tooltip(tip)
        .on_press(|app, tx| {
            voice::cancel(app);
            tx.animated();
        });
    let again = if voice::retries(app, of) {
        t_in(app, "verb, retries transcription", "Retry", &[])
    } else {
        t(app, "Record again", &[])
    };
    let thread = thread.clone();
    let again = Button::new(again)
        .key("dictation-again")
        .kind(ButtonKind::Ghost)
        .size(ButtonSize::Sm)
        .on_press(move |app, tx| start(app, tx, &thread));
    let words = if why.is_empty() { t(app, "Voice input failed", &[]) } else { why };
    pill(app, "dictation-error", true)
        .px(4.0)
        .min_h(32.0)
        .max_w(520.0)
        .child(dismiss.build(app))
        .child(icon(Icon::CircleAlert, 14.0).color(c.error))
        .child(text(words).font(font::ROW).color(c.error).truncate().shrink().role("alert"))
        .child(again.build(app))
}

/// While the draft being recorded is off screen, its recording can still be ended or found.
fn elsewhere(app: &App, _: &mut Cx<App>) -> El {
    let place = col().pin(Some(0.0), Some(12.0), Some(0.0), None).items_center();
    let Some(thread) = &app.get::<Composer>().dictation.thread else { return place };
    let of = owner(thread);
    let phase = voice::phase(app, &of);
    if phase == Phase::Idle
        || current(app).as_ref() == Some(thread)
        || t3_core::ChatPane::Side.thread(app) == Some(thread)
    {
        return place;
    }
    let title = app.get::<Store>().thread(thread).map(|it| it.title.clone());
    let title = title.unwrap_or_else(|| t(app, "Untitled thread", &[]));
    let to = thread.clone();
    let open = move |app: &mut App, tx: &mut Tx| {
        let is_new = app.get::<Store>().thread(&to).is_none();
        let route = if is_new { Route::Home } else { Route::Thread(to.clone()) };
        app.emit(tx, intent::Navigate(route));
    };
    let open = if phase == Phase::Recording {
        row()
            .key("dictation-open")
            .h(24.0)
            .px(8.0)
            .items_center()
            .radius(12.0)
            .role("button")
            .label(title.clone())
            .help(title)
            .focusable(true)
            .press_on_return()
            .hover_fill(app.colors.hover())
            .focus_ring(1.5, -1.5, app.colors.focus)
            .on_press(open)
            .child(voice::meter(app, 28))
    } else {
        Button::new(title)
            .key("dictation-open")
            .kind(ButtonKind::Ghost)
            .size(ButtonSize::Sm)
            .on_press(open)
            .build(app)
    };
    let end = if phase == Phase::Recording {
        Button::icon(Icon::Square, t(app, "Stop voice input", &[]))
            .on_press(|app, _| voice::stop(app))
    } else {
        Button::icon(Icon::X, t(app, "Dismiss voice input error", &[])).on_press(|app, tx| {
            voice::cancel(app);
            tx.animated();
        })
    };
    let end = end.key("dictation-end").kind(ButtonKind::GhostMuted).size(ButtonSize::Sm);
    let said = match phase {
        Phase::Recording => None,
        Phase::Error => Some(note(app, t(app, "Voice input failed", &[]))),
        phase => Some(note(app, status(app, phase))),
    };
    let has_end = matches!(phase, Phase::Recording | Phase::Error);
    let pill = pill(app, "dictation-elsewhere", phase == Phase::Error)
        .px(4.0)
        .max_w(420.0)
        .child(open)
        .children(said)
        .children(has_end.then(|| end.build(app)))
        .child(el().w(2.0));
    place.child(pill)
}

#[cfg(test)]
mod tests {
    use super::difference;

    #[test]
    fn only_the_words_that_were_said_are_put_in() {
        assert_eq!(difference("fix é now", "fix é it now"), (7..7, 7..10));
        assert_eq!(difference("aa", "aaa"), (2..2, 2..3));
        assert_eq!(difference("old", "new"), (0..3, 0..3));
        assert_eq!(difference("", "hello"), (0..0, 0..5));
    }
}
