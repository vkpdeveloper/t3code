//! One recording from the first press to the words in the draft.

use std::sync::mpsc::channel;

use serde_json::{Value, json};
use t3_core::Route;
use t3_prefs::now_ms;
use t3_ui::{Toast, toast};

use super::*;
use crate::http::{Body, Endpoint, Failure, LONG};

/// Starts recording, or retries a transcription that failed. The first ever press picks the
/// server on this computer, or opens Voice settings when there is none.
pub fn start(app: &mut App, tx: &mut Tx, target: Target) {
    let voice = app.get::<Voice>();
    if voice.session.as_ref().is_some_and(Session::busy) {
        return;
    }
    if voice.setup.downloading() {
        return setup::open(app, tx);
    }
    let raw = target.attach.is_some() && consent::raw_audio(app) == Some(true);
    let destination = if raw {
        None
    } else {
        match consent::choice(app) {
            Some(Some(destination)) => Some(destination),
            Some(None) => return,
            None => {
                let Some(local) = consent::local_default(app) else {
                    return app.emit(tx, intent::Navigate(Route::Settings("voice")));
                };
                consent::choose(app, Some(local.clone()));
                Some(local)
            }
        }
    };
    if retry(app, &target, destination.as_ref()) {
        return;
    }
    if target.attach.is_some() && consent::raw_audio(app).is_none() {
        consent::set_raw_audio(app, false);
        let title =
            t(app, "This model accepts audio. You can turn on raw audio in Voice settings.", &[]);
        let open = t(app, "Voice settings", &[]);
        let note = Toast::info(title).duration(Duration::from_secs(8));
        toast(
            app,
            tx,
            note.action(open, |app, tx| {
                app.emit(tx, intent::Navigate(Route::Settings("voice")));
            }),
        );
    }
    let Some(captured) = (target.read_draft)(app) else {
        return;
    };
    let cue = (target.cleanup && consent::cleanup(app) && can_clean_up(app, &target))
        .then(|| client::settings(app).speech_correction_word.trim().to_owned())
        .filter(|cue| !cue.is_empty());
    let project_words = match &target.project {
        Some(project) => {
            server::project_settings(app, &target.environment, project).speech_project_custom_words
        }
        None => server::settings(app, &target.environment).speech_project_custom_words.clone(),
    };
    let name = target.project_name.as_deref().unwrap_or_default();
    let options = speech::Options::new(client::settings(app), &project_words, name, cue);
    let voice = app.get_mut::<Voice>();
    voice.next += 1;
    voice.levels.clear();
    let id = voice.next;
    voice.session = Some(Session {
        id,
        target,
        destination: destination.clone(),
        phase: Phase::Preparing,
        error: String::new(),
        options,
        captured,
        recording: None,
        live: None,
        upload: true,
        preview: Preview::default(),
        samples: Vec::new(),
        transcript: String::new(),
        started_at: None,
        submit: None,
    });
    match destination {
        None => open_microphone(app, id),
        Some(Destination::Cloud { provider, model, environment_id }) => {
            if provider == "openrouter" && model.is_none() {
                return fail(app, id, "Choose an OpenRouter model in Settings → Voice.");
            }
            if !app.environments.contains_key(environment_id.as_str()) {
                return fail(app, id, "Voice input is not available");
            }
            open_microphone(app, id);
        }
        Some(Destination::Environment { environment_id }) => {
            // A status seen before lets the microphone open at once; it is checked again anyway.
            let ready = app
                .get::<Voice>()
                .status
                .get(environment_id.as_str())
                .is_some_and(|status| status.supported && !status.missing_model());
            if ready {
                open_microphone(app, id);
            }
            check_status(app, id, environment_id);
        }
    }
}

fn retry(app: &mut App, target: &Target, to: Option<&Destination>) -> bool {
    let Some(session) = &mut app.get_mut::<Voice>().session else {
        return false;
    };
    let same = session.target.owner == target.owner && session.destination.as_ref() == to;
    if !same || to.is_none() || session.phase != Phase::Error || session.samples.is_empty() {
        return false;
    }
    session.target = target.clone();
    if let Some(draft) = (target.read_draft)(app) {
        let session = app.get_mut::<Voice>().session.as_mut().expect("checked above");
        session.captured = draft;
        let id = session.id;
        transcribe(app, id);
    }
    true
}

fn check_status(app: &mut App, id: u64, environment: String) {
    if !app.environments.contains_key(environment.as_str()) {
        return fail(app, id, "Voice input is not available");
    }
    let to = environment.clone();
    http::call(
        app,
        &to,
        "GET",
        "/api/voice/status",
        Body::Empty,
        http::SHORT,
        move |app, tx, r| {
            let status = r.and_then(|value| {
                serde_json::from_value::<speech::SpeechStatus>(value)
                    .map_err(|why| Failure { message: why.to_string(), ..Failure::default() })
            });
            if let Ok(status) = &status {
                app.get_mut::<Voice>().status.insert(environment.as_str().into(), status.clone());
            }
            if !current(app, id).is_some_and(Session::busy) {
                return;
            }
            match status {
                Err(why) => {
                    // A recording already under way finds out for itself when it is sent.
                    if current_mut(app, id).is_some_and(|session| session.recording.is_none()) {
                        end(app);
                        let title = t(app, "Could not start voice input", &[]);
                        toast(app, tx, Toast::error(title).description(why.message));
                    }
                }
                Ok(status) if !status.supported => {
                    end(app);
                    let title = t(app, "Voice input is not available", &[]);
                    toast(app, tx, Toast::error(title).description(status.reason));
                }
                Ok(status) if status.missing_model() => {
                    let target = current(app, id).map(|session| session.target.clone());
                    end(app);
                    setup::begin(app, tx, environment.as_str().into(), &status, target);
                }
                Ok(_) => {
                    if current_mut(app, id).is_some_and(|session| session.recording.is_none()) {
                        open_microphone(app, id);
                    }
                }
            }
        },
    );
}

fn current(app: &App, id: u64) -> Option<&Session> {
    app.get::<Voice>().session.as_ref().filter(|session| session.id == id)
}

fn current_mut(app: &mut App, id: u64) -> Option<&mut Session> {
    app.get_mut::<Voice>().session.as_mut().filter(|session| session.id == id)
}

fn open_microphone(app: &mut App, id: u64) {
    let Some(handle) = app.handle.clone() else {
        return;
    };
    let Some(session) = current(app, id) else {
        return;
    };
    let mut live_sound = None;
    let mut live = None;
    if let Some(Destination::Environment { environment_id }) = &session.destination
        && let Some(status) = app.get::<Voice>().status.get(environment_id.as_str())
        && let Some(endpoint) = Endpoint::of(app, environment_id)
    {
        let streams = if status.supports_streaming {
            client::settings(app).speech_streaming
        } else {
            status.supports_buffered_streaming
        };
        if streams {
            let (sound, heard) = channel();
            let handle = handle.clone();
            let options = session.options.clone();
            let half = status.supports_stream_pcm16;
            live = Some(stream::open(endpoint, options, half, heard, move |event| {
                handle.update(move |app: &mut App, tx: &mut Tx| streamed(app, tx, id, event));
            }));
            live_sound = Some(sound);
        }
    }
    let order = microphone::order(client::settings(app));
    let recording = microphone::record(order, live_sound, move |event| {
        handle.update(move |app: &mut App, tx: &mut Tx| recorded(app, tx, id, event));
    });
    if let Some(session) = current_mut(app, id) {
        session.upload = live.is_none();
        session.live = live;
        session.recording = Some(recording);
    }
}

fn recorded(app: &mut App, tx: &mut Tx, id: u64, event: microphone::Event) {
    let Some(session) = current_mut(app, id) else {
        return;
    };
    match event {
        microphone::Event::Started => {
            if session.phase == Phase::Preparing {
                session.phase = Phase::Recording;
                session.started_at = Some(now_ms() as i64);
            }
        }
        microphone::Event::Level(level) => {
            let levels = &mut app.get_mut::<Voice>().levels;
            if levels.len() == LEVELS {
                levels.pop_front();
            }
            levels.push_back(level);
        }
        microphone::Event::Failed(why) => return fail(app, id, &why),
        microphone::Event::Finished(samples) => {
            session.samples = samples;
            if session.samples.is_empty() {
                return fail(app, id, "No speech was detected.");
            }
            if session.raw() {
                return attach(app, tx, id);
            }
            if session.upload {
                transcribe(app, id);
            }
        }
    }
}

fn streamed(app: &mut App, tx: &mut Tx, id: u64, event: stream::Event) {
    let Some(session) = current_mut(app, id) else {
        return;
    };
    match event {
        stream::Event::Text(preview) => session.preview = preview,
        stream::Event::Done(Ok(transcript)) => {
            session.live = None;
            return finish(app, tx, id, transcript);
        }
        stream::Event::Done(Err(_)) => {
            // The whole recording is still here, so it is sent the slower way.
            session.live = None;
            session.upload = true;
            if session.phase == Phase::Transcribing && !session.samples.is_empty() {
                transcribe(app, id);
            }
        }
    }
}

/// Closes the microphone, then transcribes and inserts what was said.
pub fn stop(app: &mut App) {
    let Some(session) = &mut app.get_mut::<Voice>().session else {
        return;
    };
    match session.phase {
        Phase::Recording => {
            session.phase = Phase::Transcribing;
            if let Some(recording) = session.recording.take() {
                recording.finish();
            }
        }
        // Released before the microphone opened: there is nothing to transcribe.
        Phase::Preparing => return end(app),
        _ => {}
    }
}

/// Discards the recording and leaves the draft as it is. Also clears an error.
pub fn cancel(app: &mut App) {
    end(app);
}

pub(super) fn end(app: &mut App) {
    let voice = app.get_mut::<Voice>();
    voice.session = None;
    voice.levels.clear();
}

/// Runs `submit` once the words are in the draft, ending the recording first. Runs it now when
/// nothing is being recorded, and never if the transcription fails.
pub fn submit_after(
    app: &mut App,
    tx: &mut Tx,
    owner: &str,
    submit: impl Fn(&mut App, &mut Tx) + 'static,
) {
    if !busy(app, owner) {
        return submit(app, tx);
    }
    let session = app.get_mut::<Voice>().session.as_mut().expect("busy");
    if session.phase == Phase::Preparing {
        return;
    }
    session.submit = Some(Rc::new(submit));
    if session.phase == Phase::Recording {
        stop(app);
    }
}

/// Whether [`submit_after`] is waiting, so the draft should not be edited.
pub fn submit_pending(app: &App, owner: &str) -> bool {
    session(app, owner).is_some_and(|session| session.busy() && session.submit.is_some())
}

/// Inserts the transcript as it was heard instead of waiting for the clean-up.
pub fn skip_cleanup(app: &mut App, tx: &mut Tx) {
    let Some(session) = &app.get::<Voice>().session else {
        return;
    };
    if session.phase == Phase::PostProcessing {
        let (id, transcript) = (session.id, session.transcript.clone());
        insert(app, tx, id, &transcript);
    }
}

pub(crate) fn destination_changed(app: &mut App) {
    let busy = app.get::<Voice>().session.as_ref();
    let abandoned = busy.is_some_and(|session| {
        !session.raw() && consent::choice(app).flatten() != session.destination
    });
    if abandoned {
        end(app);
    }
    app.get_mut::<Voice>().setup = setup::Setup::default();
}

/// What the Voice page last heard, so a recording can start without asking again.
pub(crate) fn remember_status(app: &mut App, environment: &str, status: speech::SpeechStatus) {
    app.get_mut::<Voice>().status.insert(environment.into(), status);
}

fn fail(app: &mut App, id: u64, why: &str) {
    let message = t(app, why, &[]);
    if let Some(session) = current_mut(app, id) {
        session.phase = Phase::Error;
        session.error = message;
        session.recording = None;
        session.live = None;
        session.submit = None;
        app.get_mut::<Voice>().levels.clear();
    }
}

fn transcribe(app: &mut App, id: u64) {
    let Some(session) = current_mut(app, id) else {
        return;
    };
    session.phase = Phase::Transcribing;
    let Some(destination) = session.destination.clone() else {
        return;
    };
    let environment = destination.environment().to_owned();
    let half = server::capability(app, &environment, "voicePcm16");
    let session = current(app, id).expect("checked above");
    let body = Body::Bytes(speech::upload(&session.samples, &session.options, half));
    let (path, timeout) = match &destination {
        Destination::Environment { .. } => ("/api/voice/transcribe".to_owned(), LONG),
        Destination::Cloud { provider, model, .. } => {
            let model = model.as_ref().map(|model| format!("?model={}", http::encode(model)));
            let model = model.unwrap_or_default();
            let path = format!("/api/voice/cloud/{provider}/transcribe{model}");
            (path, Duration::from_secs(130))
        }
    };
    http::call(
        app,
        &environment,
        "POST",
        path,
        body,
        timeout,
        move |app, tx, result| match result {
            Ok(value) => {
                let text = value["text"].as_str().unwrap_or_default().to_owned();
                finish(app, tx, id, text);
            }
            Err(why) if why.message.is_empty() => {
                fail(app, id, "Could not transcribe this recording.");
            }
            Err(why) => fail(app, id, &why.message),
        },
    );
}

fn can_clean_up(app: &App, target: &Target) -> bool {
    let has = |name| server::capability(app, &target.environment, name);
    has("voiceTranscription") || has("cloudVoiceTranscription")
}

fn finish(app: &mut App, tx: &mut Tx, id: u64, transcript: String) {
    let Some(session) = current_mut(app, id) else {
        return;
    };
    if transcript.trim().is_empty() {
        session.samples.clear();
        return fail(app, id, "No speech was detected.");
    }
    session.transcript.clone_from(&transcript);
    let target = session.target.clone();
    if !target.cleanup || !consent::cleanup(app) {
        return insert(app, tx, id, &transcript);
    }
    if !can_clean_up(app, &target) {
        let why = "The draft's environment is unavailable for transcript cleanup.";
        cleanup_failed(app, tx, t(app, why, &[]));
        return insert(app, tx, id, &transcript);
    }
    let Some(draft) = (target.read_draft)(app) else {
        return fail(app, id, "This draft is no longer available.");
    };
    let session = current_mut(app, id).expect("checked above");
    session.phase = Phase::PostProcessing;
    let options = &session.options;
    let mut cleanup = json!({ "speechCustomWords": options.speech_custom_words });
    if let Some(cue) = &options.speech_correction_word {
        cleanup["speechCorrectionWord"] = cue.as_str().into();
    }
    cleanup["speechPostProcessingPrompt"] =
        json!(client::settings(app).speech_post_processing_prompt);
    let body = json!({
        "transcript": transcript,
        "draft": nearby(&draft),
        "options": cleanup,
    });
    let path = "/api/voice/post-process";
    let timeout = Duration::from_secs(130);
    let environment = target.environment;
    http::call(app, &environment, "POST", path, Body::Json(body), timeout, move |app, tx, r| {
        let waiting = current(app, id).is_some_and(|s| s.phase == Phase::PostProcessing);
        if !waiting {
            return;
        }
        let cleaned = match r {
            Ok(value) => value["text"].as_str().map(str::to_owned),
            Err(why) => {
                cleanup_failed(app, tx, why.detail.unwrap_or_default());
                None
            }
        };
        insert(app, tx, id, &cleaned.unwrap_or(transcript));
    });
}

fn cleanup_failed(app: &mut App, tx: &mut Tx, detail: String) {
    let added = t(app, "The original transcript was added.", &[]);
    let description = format!("{detail} {added}").trim().to_owned();
    let title = t(app, "Transcript cleanup failed", &[]);
    toast(app, tx, Toast::warning(title).description(description));
}

/// The text around the caret, which is all the clean-up needs. Offsets are UTF-16, as the server
/// counts them.
fn nearby(draft: &Draft) -> Value {
    const MOST: usize = 1_024;
    let units = |text: &str| text.encode_utf16().count();
    let (before, rest) = draft.text.split_at(draft.selection.start);
    let (selected, after) = rest.split_at(draft.selection.len());
    let skip = before.chars().count().saturating_sub(MOST);
    let before: String = before.chars().skip(skip).collect();
    let selected: String = selected.chars().take(MOST).collect();
    let after: String = after.chars().take(MOST).collect();
    let start = units(&before);
    let end = start + units(&selected);
    json!({
        "text": format!("{before}{selected}{after}"),
        "selection": { "start": start, "end": end },
    })
}

fn insert(app: &mut App, tx: &mut Tx, id: u64, transcript: &str) {
    let Some(session) = current(app, id) else {
        return;
    };
    let target = session.target.clone();
    let Some(draft) = (target.read_draft)(app) else {
        return fail(app, id, "This draft is no longer available.");
    };
    let session = current(app, id).expect("checked above");
    let language = if session.options.speech_translate_to_english {
        "en"
    } else {
        &session.options.speech_language
    };
    let Some(after) = insert::commit(&session.captured, &draft, transcript, language) else {
        return fail(app, id, "No speech was detected.");
    };
    let submit = session.submit.clone();
    end(app);
    (target.commit_draft)(app, tx, after.text, after.selection);
    if let Some(submit) = submit {
        submit(app, tx);
    }
}

fn attach(app: &mut App, tx: &mut Tx, id: u64) {
    let Some(session) = current(app, id) else {
        return;
    };
    let file = speech::wav(&session.samples);
    let (attach, submit) = (session.target.attach.clone(), session.submit.clone());
    end(app);
    if let Some(attach) = attach {
        attach(app, tx, file);
    }
    if let Some(submit) = submit {
        submit(app, tx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_sees_only_the_text_around_the_caret() {
        let text = format!("{}é😀middle{}", "a".repeat(2_000), "b".repeat(2_000));
        let start = 2_000 + "é😀".len();
        let near = nearby(&Draft { text, selection: start..start + 6 });
        assert_eq!(near["selection"], json!({ "start": 1_025, "end": 1_031 }));
        assert_eq!(near["text"].as_str().unwrap().chars().count(), 1_024 + 6 + 1_024);
    }
}
