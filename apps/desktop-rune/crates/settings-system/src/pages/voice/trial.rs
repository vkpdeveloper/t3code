//! Hearing what the model in use makes of a sentence, before trusting it with a message.

use std::rc::Rc;

use rune::{El, Span, Tx, row, text};
use t3_core::{App, EnvironmentId};
use t3_prefs::t;
use t3_settings_general::scope;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font};

use super::models::quiet;
use super::{VoicePage, state};
use crate::voice::{self, Draft, Phase, Target};

const OWNER: &str = "settings-voice-test";

#[derive(Default)]
pub struct Trial {
    open: bool,
    transcript: Option<String>,
}

fn target(app: &App, server: &EnvironmentId) -> Target {
    let project = scope::project(app);
    let name = project.is_some().then(|| scope::scope(app).label);
    Target {
        owner: OWNER.into(),
        environment: scope::environment(app).unwrap_or_else(|| server.clone()),
        project: project.map(|id| id.to_string()),
        project_name: name,
        read_draft: Rc::new(|app: &App| {
            let text = app.get::<VoicePage>().trial.transcript.clone().unwrap_or_default();
            let end = text.len();
            Some(Draft { text, selection: end..end })
        }),
        commit_draft: Rc::new(|app: &mut App, _: &mut Tx, text, _| {
            state(app).trial.transcript = Some(text);
        }),
        attach: None,
        cleanup: false,
    }
}

pub fn leave(app: &mut App) {
    if voice::busy(app, OWNER) {
        voice::cancel(app);
    }
    state(app).trial = Trial::default();
}

/// Starts and stops the test, beside the model in use.
pub fn button(app: &App, server: &EnvironmentId) -> Vec<El> {
    let phase = voice::phase(app, OWNER);
    let small = |button: Button| button.key("voice-model-test").size(ButtonSize::Sm);
    match phase {
        Phase::Idle | Phase::Error if !voice::available(app, OWNER) => {
            vec![quiet(app, t(app, "Waiting for the environment to connect", &[]))]
        }
        Phase::Idle | Phase::Error => {
            let on = server.clone();
            let start = Button::new(t(app, "Test model", &[])).lead(Icon::Mic);
            vec![
                small(start)
                    .on_press(move |app, tx| {
                        state(app).trial.open = true;
                        let target = target(app, &on);
                        voice::start(app, tx, target);
                    })
                    .build(app),
            ]
        }
        Phase::Recording => {
            let stop = Button::icon(Icon::Square, t(app, "Stop voice input", &[]));
            vec![voice::meter(app, 12), small(stop).on_press(|app, _| voice::stop(app)).build(app)]
        }
        Phase::Preparing | Phase::Transcribing | Phase::PostProcessing => {
            let words = match phase {
                Phase::Preparing => "Starting…",
                _ => "Transcribing…",
            };
            vec![quiet(app, t(app, words, &[]))]
        }
    }
}

/// What was heard, while the test is open.
pub fn transcript(app: &App) -> Option<El> {
    let trial = &app.get::<VoicePage>().trial;
    if !trial.open {
        return None;
    }
    let c = &app.colors;
    let heard = if let Some(why) = voice::error(app, OWNER) {
        text(why).font(font::SMALL).color(c.error).wrap().role("alert")
    } else if let Some(preview) = voice::preview(app, OWNER) {
        let words = format!("{}{}", preview.committed, preview.tentative);
        let unsure = Span::new(preview.committed.len(), words.len()).color(c.text_muted);
        text(words).font(font::BODY).color(c.text).spans(vec![unsure]).wrap().role("status")
    } else if let Some(words) = &trial.transcript {
        let none = words.is_empty().then(|| t(app, "No speech recognized. Try again.", &[]));
        text(none.as_ref().unwrap_or(words)).font(font::BODY).color(c.text).wrap().role("status")
    } else {
        let hint = "Say a sentence. Cleanup is skipped, so you see exactly what the model heard.";
        quiet(app, t(app, hint, &[]))
    };
    let close = Button::icon(Icon::X, t(app, "Close model test", &[]))
        .key("voice-model-test-close")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .on_press(|app, _| leave(app));
    let heard = row().grow(1.0).w(0.0).child(heard);
    Some(row().w_full().gap(8.0).items_start().child(heard).child(close.build(app)))
}
