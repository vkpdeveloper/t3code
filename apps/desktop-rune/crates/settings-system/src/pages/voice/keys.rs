//! The key a server uses with a speech service: added, replaced or removed, for dictation and for
//! reading aloud. A service is chosen only once its key is there.

use std::rc::Rc;

use rune::{El, Tx, col, text};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::client::{self, ReadAloudProvider};
use t3_prefs::{server, t, t_in};
use t3_ui::{Button, ButtonSize, Dialog, font};

use super::destination::DEFAULT_ROUTER_MODEL;
use super::models::quiet;
use super::sign_in::{self, SignIn};
use super::{VoicePage, read_aloud, state};
use crate::http::{self, Body, SHORT, provider_name};
use crate::pages::secret::{Secret, SecretField};
use crate::voice::cloud_label;
use crate::voice::consent::{self, Destination};

const FIELD: &str = "voice-key-field";
const DIALOG: &str = "voice-key";

#[derive(Clone, Copy, PartialEq)]
pub enum Purpose {
    Dictation,
    ReadAloud,
}

enum Saved {
    Checking,
    Failed,
    /// `None` from a server that does not know the service.
    Known(Option<bool>),
}

pub struct KeyDialog {
    /// Answers meant for an earlier dialog are dropped.
    pub turn: u64,
    pub environment: EnvironmentId,
    pub sign_in: SignIn,
    pub busy: bool,
    purpose: Purpose,
    provider: &'static str,
    /// Whether this device uses the service already.
    active: bool,
    saved: Saved,
    secret: Secret,
    removing: bool,
    failed: bool,
}

impl KeyDialog {
    fn routed(&self) -> bool {
        self.provider == "openrouter"
    }

    fn name(&self) -> &'static str {
        match self.purpose {
            Purpose::Dictation => cloud_label(self.provider),
            Purpose::ReadAloud => read_aloud::label(self.provider),
        }
    }

    /// Dictation can keep OpenRouter's key and still go on, so its form is always there.
    fn always_edits(&self) -> bool {
        self.routed() && self.purpose == Purpose::Dictation
    }

    fn edits(&self) -> bool {
        match self.saved {
            Saved::Known(Some(saved)) => self.always_edits() || self.active || !saved,
            _ => false,
        }
    }

    /// A new key that looks like one.
    fn credential(&self) -> Option<Value> {
        let entered = self.secret.entered()?;
        entered.as_str().is_none_or(is_key).then_some(entered)
    }

    fn can_submit(&self) -> bool {
        let keeps = self.always_edits() && !self.active && self.secret.untouched();
        self.credential().is_some() || (keeps && matches!(self.saved, Saved::Known(Some(true))))
    }
}

/// Printable, without spaces, and not an address or a reference.
fn is_key(typed: &str) -> bool {
    let scheme = typed.split_once("://").is_some_and(|(scheme, _)| {
        let mut letters = scheme.chars();
        letters.next().is_some_and(|first| first.is_ascii_alphabetic())
            && letters.all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    });
    !typed.is_empty()
        && typed.len() <= 4_096
        && !scheme
        && typed.bytes().all(|b| b.is_ascii_graphic())
}

pub fn open(
    app: &mut App,
    tx: &mut Tx,
    purpose: Purpose,
    environment: EnvironmentId,
    provider: &'static str,
) {
    let active = match purpose {
        Purpose::Dictation => consent::choice(app)
            .flatten()
            .is_some_and(|to| to.provider() == Some(provider) && *to.environment() == *environment),
        Purpose::ReadAloud => {
            let now = &client::settings(app).read_aloud;
            now.provider.as_str() == provider
                && now.environment_id.as_deref() == Some(&*environment)
        }
    };
    let keys = &server::settings(app, &environment).cloud_speech_credentials;
    let stored = match provider {
        "openai" => &keys.openai,
        "xai" => &keys.xai,
        "openrouter" => &keys.openrouter,
        _ => &keys.elevenlabs,
    };
    let secret = Secret::new(stored);
    let turn = state(app).key.as_ref().map_or(0, |dialog| dialog.turn) + 1;
    state(app).key = Some(KeyDialog {
        turn,
        environment,
        sign_in: SignIn::default(),
        busy: false,
        purpose,
        provider,
        active,
        saved: Saved::Checking,
        secret,
        removing: false,
        failed: false,
    });
    look(app);
    t3_ui::open(app, tx, DIALOG);
    // The field shows only once the server has said which keys it holds.
    tx.focus_when_shown(FIELD, true);
}

fn current(app: &mut App, turn: u64) -> Option<&mut KeyDialog> {
    state(app).key.as_mut().filter(|dialog| dialog.turn == turn)
}

fn look(app: &mut App) {
    let Some(dialog) = &mut state(app).key else { return };
    dialog.saved = Saved::Checking;
    let (turn, provider, server) = (dialog.turn, dialog.provider, dialog.environment.clone());
    let path = "/api/voice/cloud/keys";
    http::call(app, &server, "GET", path, Body::Empty, SHORT, move |app, tx, result| {
        let Some(dialog) = current(app, turn) else { return };
        dialog.saved = match result {
            Ok(answer) => Saved::Known(answer[provider].as_bool()),
            Err(_) => Saved::Failed,
        };
        tx.animated();
    });
}

fn close(app: &mut App, tx: &mut Tx) {
    t3_ui::close(app, tx, DIALOG);
    if state(app).key.as_ref().is_some_and(|dialog| dialog.purpose == Purpose::ReadAloud) {
        read_aloud::refresh(app);
    }
}

/// Makes this the service the device uses.
fn enable(app: &mut App, tx: &mut Tx) {
    let Some(dialog) = &state(app).key else { return };
    let (environment, provider) = (dialog.environment.to_string(), dialog.provider);
    match dialog.purpose {
        Purpose::Dictation => {
            let model = dialog.routed().then(|| DEFAULT_ROUTER_MODEL.to_owned());
            let provider = provider.to_owned();
            let to = Destination::Cloud { environment_id: environment, provider, model };
            consent::choose(app, Some(to));
        }
        Purpose::ReadAloud => {
            let provider = match provider {
                "xai" => ReadAloudProvider::Xai,
                "openrouter" => ReadAloudProvider::OpenRouter,
                _ => ReadAloudProvider::ElevenLabs,
            };
            read_aloud::choose(app, tx, provider, Some(environment));
        }
    }
}

pub fn signed_in(app: &mut App, tx: &mut Tx) {
    if state(app).key.as_ref().is_some_and(|dialog| !dialog.active) {
        enable(app, tx);
    }
    close(app, tx);
}

fn save(app: &mut App, key: Option<Value>) {
    let Some(dialog) = &mut state(app).key else { return };
    if dialog.busy {
        return;
    }
    dialog.busy = true;
    dialog.failed = false;
    let (turn, server) = (dialog.turn, dialog.environment.clone());
    let enables = key.is_some() && !dialog.active;
    let path = format!("/api/voice/cloud/{}/key", dialog.provider);
    let body = Body::Json(json!({"key": key}));
    http::call(app, &server, "POST", path, body, SHORT, move |app, tx, result| {
        let Some(dialog) = current(app, turn) else { return };
        dialog.busy = false;
        if result.is_err() {
            dialog.failed = true;
            return tx.animated();
        }
        if enables {
            enable(app, tx);
        }
        close(app, tx);
    });
}

fn submit(app: &mut App, tx: &mut Tx) {
    let Some(dialog) = state(app).key.as_ref().filter(|it| it.can_submit() && !it.busy) else {
        return;
    };
    if let Some(key) = dialog.credential() {
        return save(app, Some(key));
    }
    enable(app, tx);
    close(app, tx);
}

/// Declares the dialog, so call it on every frame of the page.
pub fn view(app: &App) {
    let Some(dialog) = &app.get::<VoicePage>().key else { return };
    let connected = app.environments.get(&dialog.environment);
    let place = connected.map(|found| found.label.clone()).unwrap_or_default();
    let (name, company) = (dialog.name(), provider_name(dialog.provider));
    let named = [
        ("name", name.into()),
        ("company", company.into()),
        ("provider", company.into()),
        ("environment", place.as_str().into()),
    ];
    let say = |words: &str| t(app, words, &named);
    let title = match dialog.purpose {
        _ if dialog.removing => "Remove the {company} key?",
        _ if dialog.active => "Manage {company} key",
        Purpose::Dictation => "Use {name} for dictation?",
        Purpose::ReadAloud => "Read replies aloud with {name}?",
    };
    let about = match dialog.purpose {
        Purpose::Dictation if dialog.removing => {
            "Everyone using {name} for dictation on {environment} will lose access."
        }
        Purpose::ReadAloud if dialog.removing => {
            "Everyone using {company} for dictation or read aloud on {environment} will lose access."
        }
        Purpose::Dictation if dialog.active && !dialog.routed() => {
            "Anyone with dictation access to {environment} can use this API key."
        }
        Purpose::Dictation if dialog.routed() => {
            "After you stop, {environment} sends the recording to OpenRouter. OpenRouter chooses who runs your model. T3 requests zero data retention; your OpenRouter account may allow safety retention."
        }
        Purpose::Dictation => {
            "After you stop, {environment} sends your recording and vocabulary hints, including project names, to {provider}."
        }
        Purpose::ReadAloud => {
            "Replies you play are sent to {company} through {environment}, which bills its API key. The key is shared with dictation."
        }
    };
    let saved = matches!(dialog.saved, Saved::Known(Some(true)));
    let ready = connected.is_some();
    Dialog::new(DIALOG, say(title)).description(say(about)).locked(dialog.busy).build(app, |it| {
        let mut it = it;
        if !dialog.removing {
            it = it.child(body(app, dialog, ready, &say));
        }
        if dialog.failed {
            let why = say("Couldn’t save this change. Check your connection and try again.");
            let why = text(why).font(font::SMALL).color(app.colors.error).wrap().role("alert");
            it = it.child(why);
        }
        let removable = dialog.active || dialog.always_edits();
        if ready && saved && removable && !dialog.removing {
            let remove = Button::new(say("Remove key…"))
                .key("voice-key-remove")
                .ghost()
                .disabled(dialog.busy)
                .on_press(|app, tx| {
                    if let Some(dialog) = &mut state(app).key {
                        dialog.removing = true;
                    }
                    tx.animated();
                });
            it = it.footer_lead(remove.build(app));
        }
        it = it.cancel(say("Cancel"));
        let action = if !ready {
            None
        } else if dialog.removing {
            let button = Button::new(say("Remove key")).danger().disabled(dialog.busy);
            Some(button.on_press(|app, _| save(app, None)))
        } else if dialog.edits() {
            let label = match (dialog.active, dialog.always_edits()) {
                (true, true) => t_in(app, "verb", "Save", &[]),
                (true, false) => say("Save key"),
                (false, _) => say("Save and enable"),
            };
            let button = Button::new(label).primary();
            Some(button.disabled(dialog.busy || !dialog.can_submit()).on_press(submit))
        } else if saved && !dialog.active {
            Some(Button::new(say("Use {name}")).primary().on_press(|app, tx| {
                enable(app, tx);
                close(app, tx);
            }))
        } else {
            None
        };
        if let Some(action) = action {
            it = it.action(action.key("voice-key-save"));
        }
        it
    });
}

fn body(app: &App, dialog: &KeyDialog, ready: bool, say: &dyn Fn(&str) -> String) -> El {
    let plain = |words: &str| quiet(app, say(words));
    if !ready {
        return plain(match dialog.purpose {
            Purpose::Dictation => "Connect to {environment} with dictation access to continue.",
            Purpose::ReadAloud => "Connect to {environment} to continue.",
        });
    }
    match dialog.saved {
        Saved::Failed => Button::new(say("Retry loading API key"))
            .key("voice-key-retry")
            .size(ButtonSize::Sm)
            .on_press(|app, _| look(app))
            .build(app),
        Saved::Known(None) if dialog.always_edits() => {
            plain("Update {environment} to use OpenRouter dictation.")
        }
        Saved::Checking | Saved::Known(None) => plain("Checking for an API key…").role("status"),
        Saved::Known(Some(_)) if dialog.edits() => form(app, dialog, say),
        Saved::Known(Some(_)) => plain(match dialog.purpose {
            Purpose::Dictation => {
                "This choice applies only to this device. Choose Off to stop sharing."
            }
            Purpose::ReadAloud => {
                "Uses the API key saved on {environment}. This choice applies only to this device."
            }
        }),
    }
}

fn form(app: &App, dialog: &KeyDialog, say: &dyn Fn(&str) -> String) -> El {
    let field = SecretField {
        environment: &dialog.environment,
        key: FIELD,
        label: say("{company} API key"),
        clear: None,
        placeholder: say("Enter API key"),
        secret: &dialog.secret,
        disabled: dialog.busy,
        changed: Rc::new(|app: &mut App, _: &mut Tx| {
            if let Some(dialog) = &mut state(app).key {
                dialog.failed = false;
            }
        }),
        submit: Some(submit),
    };
    let field = field.build(app, |app: &mut App| Some(&mut state(app).key.as_mut()?.secret));
    let wrong = dialog.secret.is_valid()
        && dialog.secret.entered().is_some()
        && dialog.credential().is_none();
    let note = if wrong {
        let why = say("Enter an API key, not a URL or secret reference.");
        Some(text(why).font(font::SMALL).color(app.colors.error).wrap())
    } else {
        let words = match dialog.purpose {
            Purpose::Dictation if dialog.routed() => {
                matches!(dialog.saved, Saved::Known(Some(true)))
                    .then_some("Leave blank to keep the saved key.")
            }
            Purpose::Dictation => {
                dialog.active.then_some("Updating the key keeps dictation enabled.")
            }
            Purpose::ReadAloud => dialog.active.then_some("Updating the key keeps read aloud on."),
        };
        words.map(|words| quiet(app, say(words)))
    };
    // With sign-in offered, its last line names the field instead.
    let (ways, name) = if dialog.routed() {
        (Some(sign_in::view(app, dialog)), None)
    } else {
        let name = text(say("API key")).font(font::BODY_MEDIUM).color(app.colors.text);
        (None, Some(name))
    };
    col().w_full().gap(8.0).children(ways).children(name).child(field).children(note)
}

#[cfg(test)]
mod tests {
    use super::is_key;

    #[test]
    fn a_key_is_neither_an_address_nor_a_reference() {
        assert!(is_key("sk-or-v1-0a1b2c"));
        for wrong in ["", "two words", "https://openrouter.ai", "op://vault/item/key", "clé"] {
            assert!(!is_key(wrong), "{wrong}");
        }
    }
}
