//! Carries out what the person asks of the pet: talking to it, replying, and everything in its
//! menu. Port of the actions in `DesktopPetsPublisher.tsx`.

use std::rc::Rc;
use std::time::Duration;

use rune::Tx;
use serde_json::{Map, json};
use t3_core::{App, Route, RpcError, intent};
use t3_prefs::{client, t, ui_state};
use t3_settings_system::voice::{self as mic, Phase};
use t3_store::{Answers, NewMessage, Timestamp, answer_questions, send_message};

use crate::bots::{self, Entry};
use crate::publisher::{self, Publisher};
use crate::snapshot::{Action, Asked, Voice};
use crate::wire::{Bot, Notice};

const OWNER: &str = "desktop-pet";
pub const PLACE: &str = "t3code:desktop-pet:place:v1";

#[derive(Default)]
pub struct Talk {
    pub asked: Option<Asked>,
    /// What the person last said out loud.
    pub transcript: Option<String>,
    error: Option<String>,
    sending: bool,
    /// The words of the recording under way, and the bot they are for.
    heard: String,
    to: String,
}

pub fn voice(app: &App) -> Voice {
    match mic::phase(app, OWNER) {
        Phase::Preparing | Phase::Recording => Voice::Listening,
        Phase::Transcribing | Phase::PostProcessing => Voice::Transcribing,
        Phase::Idle | Phase::Error if app.get::<Talk>().sending => Voice::Sending,
        Phase::Idle | Phase::Error => Voice::Idle,
    }
}

pub fn error(app: &App) -> Option<String> {
    let own = app.get::<Talk>().error.clone();
    own.or_else(|| mic::error(app, OWNER).map(str::to_owned))
}

/// A question the bot waits on that takes the person's own words.
pub fn question(bot: &Bot) -> Option<&Notice> {
    let notice = &bot.asking.as_ref()?.notice;
    let answerable = notice.request_id.is_some() && notice.question_id.is_some();
    let asks = notice.tag == "needs_you" && notice.request == "question";
    (asks && answerable && notice.free_text).then_some(notice)
}

fn find(app: &App, key: &str) -> Option<Entry> {
    bots::entries(app).into_iter().find(|entry| entry.key() == key)
}

pub fn act(app: &mut App, tx: &mut Tx, action: Action) {
    match action {
        Action::Hide => hide(app, tx),
        Action::Quit => tx.request_quit(),
        Action::Switch(key) => {
            if mic::busy(app, OWNER) {
                mic::cancel(app);
            }
            client::update(app, tx, |settings| settings.desktop_pet_key = Some(key));
        }
        Action::Scale(scale) => {
            let scale = f64::from(scale).clamp(0.25, 4.0);
            client::update(app, tx, |settings| settings.desktop_pet_scale = scale);
        }
        Action::Open(key) => {
            if let Some(entry) = find(app, &key) {
                app.emit(tx, intent::Navigate(Route::Thread(entry.thread())));
                tx.focus_window("main");
            }
        }
        Action::Reply { to, text } => {
            clear(app);
            send(app, tx, &to, text);
        }
        Action::AnswerCard { of, card, approve } => {
            clear(app);
            answer_card(app, &of, &card, approve);
        }
        Action::DismissCall(id) => app.get_mut::<Publisher>().dismissed_call = Some(id),
        Action::BriefSeen => publisher::brief_seen(app),
        Action::Talk => listen(app, tx),
        Action::StopTalking => stop(app, tx),
        Action::CancelTalking => {
            if mic::busy(app, OWNER) {
                mic::cancel(app);
            }
        }
        Action::Moved(place) => ui_state::set(app, PLACE, &place),
    }
    publisher::refresh(app, tx);
}

/// A bot that watches the screen for a hidden pet would have nobody to tell.
fn hide(app: &mut App, tx: &mut Tx) {
    let shown = publisher::master(app, &bots::entries(app));
    if let Some(entry) = shown.filter(|entry| entry.bot.screen_watch.is_some()) {
        let payload = json!({ "botId": entry.bot.id, "on": false });
        app.call(&entry.environment, "bots.setScreenWatch", payload, |_, _, _| {});
    }
    client::update(app, tx, |settings| settings.desktop_pets_enabled = false);
}

fn clear(app: &mut App) {
    app.get_mut::<Talk>().error = None;
    if mic::error(app, OWNER).is_some() {
        mic::cancel(app);
    }
}

fn fail(app: &mut App, message: String) {
    app.get_mut::<Talk>().error = Some(message);
}

fn listen(app: &mut App, tx: &mut Tx) {
    let Some(entry) = publisher::master(app, &bots::entries(app)) else { return };
    clear(app);
    let talk = app.get_mut::<Talk>();
    talk.transcript = None;
    talk.heard.clear();
    talk.to = entry.key();
    let project = app.get::<t3_store::Store>().thread(&entry.thread());
    let project = project.map(|thread| thread.project_id.to_string());
    if mic::available(app, OWNER) {
        mic::start(
            app,
            tx,
            mic::Target {
                owner: OWNER.into(),
                environment: entry.environment.clone(),
                project,
                project_name: None,
                read_draft: Rc::new(|app| {
                    let text = app.get::<Talk>().heard.clone();
                    Some(mic::Draft { selection: text.len()..text.len(), text })
                }),
                commit_draft: Rc::new(|app, _, text, _| app.get_mut::<Talk>().heard = text),
                attach: None,
                cleanup: false,
            },
        );
    }
    if mic::phase(app, OWNER) == Phase::Idle {
        let message = t(app, "Set up voice input in Settings first.", &[]);
        fail(app, message);
        app.emit(tx, intent::Navigate(Route::Settings("voice")));
        tx.focus_window("main");
        return;
    }
    follow_recording(app, voice(app));
}

/// Voice input says nothing when it moves on, so look until the recording is over.
fn follow_recording(app: &App, before: Voice) {
    t3_ui::after(app, Duration::from_millis(150), move |app, tx| {
        tx.live_only();
        let now = voice(app);
        let busy = mic::busy(app, OWNER);
        if now != before || !busy {
            publisher::refresh(app, tx);
        }
        if busy {
            follow_recording(app, now);
        }
    });
}

fn stop(app: &mut App, tx: &mut Tx) {
    match mic::phase(app, OWNER) {
        Phase::Preparing => {
            mic::cancel(app);
            missed(app);
        }
        Phase::Recording => mic::submit_after(app, tx, OWNER, |app, tx| {
            let talk = app.get_mut::<Talk>();
            let (to, text) = (talk.to.clone(), talk.heard.trim().to_owned());
            if text.is_empty() {
                missed(app);
            } else {
                talk.transcript = Some(text.clone());
                send(app, tx, &to, text);
            }
            publisher::refresh(app, tx);
        }),
        _ => {}
    }
}

fn missed(app: &mut App) {
    let message = t(app, "I didn't catch that. Hold me and try again.", &[]);
    fail(app, message);
}

/// Sends the person's words: as the answer when the bot waits on one, else as a message.
fn send(app: &mut App, tx: &mut Tx, to: &str, text: String) {
    let Some(entry) = find(app, to) else {
        let message = t(app, "Could not send your message.", &[]);
        return fail(app, message);
    };
    let after = publisher::newest_line(app, to);
    let talk = app.get_mut::<Talk>();
    talk.asked = Some(Asked { key: to.to_owned(), after, at: Timestamp(tx.unix_ms()) });
    talk.sending = true;
    let done = |app: &mut App, tx: &mut Tx, result: Result<(), RpcError>| {
        app.get_mut::<Talk>().sending = false;
        if result.is_err() {
            let message = t(app, "Could not send your message.", &[]);
            fail(app, message);
        }
        publisher::refresh(app, tx);
    };
    let ask =
        question(&entry.bot).and_then(|it| Some((it.request_id.clone()?, it.question_id.clone()?)));
    let thread = entry.thread();
    if let Some((request, question)) = ask {
        let answers = Map::from_iter([(question.to_string(), text.into())]);
        let answers = Answers { answers, ..Answers::default() };
        answer_questions(app, tx, &thread, &request, answers, done);
    } else {
        let context = json!({ "version": 1, "records": [], "source": "desktop-pet" });
        let message = NewMessage { context: Some(context), ..NewMessage::text(text) };
        send_message(app, tx, &thread, message, done);
    }
}

fn answer_card(app: &mut App, of: &str, card: &str, approve: bool) {
    let Some(entry) = find(app, of) else { return };
    let payload = json!({ "botId": entry.bot.id, "cardId": card, "approve": approve });
    app.call(&entry.environment, "bots.answerOk", payload, move |app, tx, result| {
        if let Err(why) = result {
            let fallback = if approve { "Could not do it" } else { "Could not answer" };
            let message = Some(why.to_string()).filter(|message| !message.is_empty());
            let message = message.unwrap_or_else(|| t(app, fallback, &[]));
            fail(app, message);
        }
        publisher::refresh(app, tx);
    });
}
