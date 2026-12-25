//! Signing in with OpenRouter, which makes a key for the server. OpenRouter goes back to the
//! server when it can. Otherwise it shows a code to paste here.

use rune::{El, TextEdit, Tx, col, el, row, text};
use serde_json::{Value, json};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Brand, Button, ButtonSize, FieldSize, font, input, labelled, open_link};

use super::keys::{self, KeyDialog};
use super::models::quiet;
use super::state;
use crate::http::{self, Body, Endpoint, SHORT};

#[derive(Default)]
pub struct SignIn {
    stage: Stage,
    code: TextEdit,
    error: Option<String>,
    checking: bool,
}

#[derive(Clone, Default, PartialEq)]
enum Stage {
    #[default]
    Idle,
    Starting,
    /// The browser finishes it. Holds what names this sign-in.
    Waiting(String),
    Code(String),
}

const START: &str = "/api/voice/cloud/openrouter/sign-in";
const STATUS: &str = "/api/voice/cloud/openrouter/sign-in/status";
const CODE: &str = "/api/voice/cloud/openrouter/sign-in/code";

/// Where OpenRouter may return to. It accepts only secure addresses and `localhost`.
fn callback(base: &str) -> Option<String> {
    let (scheme, rest) = base.split_once("://")?;
    let host = rest.split(['/', ':']).next()?;
    (scheme == "https" || host == "localhost")
        .then(|| format!("{base}/api/voice/cloud/openrouter/callback"))
}

/// The open dialog's sign-in, if it is still the one an answer is for.
fn current(app: &mut App, turn: u64) -> Option<&mut SignIn> {
    Some(&mut state(app).key.as_mut().filter(|dialog| dialog.turn == turn)?.sign_in)
}

fn start(app: &mut App, _: &mut Tx) {
    let Some(dialog) = &mut state(app).key else { return };
    let (turn, server) = (dialog.turn, dialog.environment.clone());
    dialog.sign_in = SignIn { stage: Stage::Starting, ..SignIn::default() };
    let back = Endpoint::of(app, &server).and_then(|to| callback(to.base()));
    let body = Body::Json(json!({"callbackUrl": back}));
    http::call(app, &server, "POST", START, body, SHORT, move |app, tx, result| {
        let Some(sign_in) = current(app, turn) else { return };
        let started = result.ok().and_then(|answer| {
            let text = |key: &str| Some(answer[key].as_str()?.to_owned());
            Some((text("authorizationUrl")?, text("state")?, answer["pasteCode"] == true))
        });
        let Some((url, name, pastes)) = started else {
            sign_in.stage = Stage::Idle;
            let why = "Couldn’t start signing in with OpenRouter. Try again.";
            sign_in.error = Some(why.into());
            return;
        };
        sign_in.stage = if pastes { Stage::Code(name) } else { Stage::Waiting(name) };
        open_link(app, tx, &url);
    });
}

/// Coming back to the window is when the browser may have finished. Asks about this sign-in, not
/// whether a key exists, so replacing a saved key works too.
pub fn check(app: &mut App, _: &mut Tx) {
    let Some(dialog) = &mut state(app).key else { return };
    let Stage::Waiting(name) = dialog.sign_in.stage.clone() else { return };
    if std::mem::replace(&mut dialog.sign_in.checking, true) {
        return;
    }
    let (turn, server) = (dialog.turn, dialog.environment.clone());
    let body = Body::Json(json!({"state": name}));
    http::call(app, &server, "POST", STATUS, body, SHORT, move |app, tx, result| {
        let Some(sign_in) = current(app, turn) else { return };
        sign_in.checking = false;
        let Ok(answer) = result else { return };
        let why = match answer["status"].as_str() {
            Some("signed-in") => return keys::signed_in(app, tx),
            Some("pending") => return,
            Some("rejected") => "OpenRouter didn’t accept this sign-in. Sign in again.",
            Some("unavailable") => "Couldn’t reach OpenRouter. Try again.",
            _ => "This OpenRouter sign-in expired. Sign in again.",
        };
        sign_in.error = Some(why.into());
        sign_in.stage = Stage::Idle;
    });
}

fn finish(app: &mut App, _: &mut Tx) {
    let Some(dialog) = &mut state(app).key else { return };
    let code = dialog.sign_in.code.text.trim().to_owned();
    let Stage::Code(name) = &dialog.sign_in.stage else { return };
    if code.is_empty() {
        return;
    }
    let body: Value = json!({"state": name, "code": code});
    dialog.sign_in.error = None;
    let (turn, server) = (dialog.turn, dialog.environment.clone());
    http::call(app, &server, "POST", CODE, Body::Json(body), SHORT, move |app, tx, result| {
        let Some(sign_in) = current(app, turn) else { return };
        match result {
            Ok(_) => keys::signed_in(app, tx),
            Err(why) if !why.message.is_empty() => sign_in.error = Some(why.message),
            Err(_) => {
                let why = "OpenRouter didn’t accept this code. Sign in again.";
                sign_in.error = Some(why.into());
            }
        }
    });
}

pub fn view(app: &App, dialog: &KeyDialog) -> El {
    let c = &app.colors;
    let SignIn { stage, code, error, .. } = &dialog.sign_in;
    let error = error
        .as_ref()
        .map(|why| text(t(app, why, &[])).font(font::SMALL).color(c.error).wrap().role("alert"));
    let ways = if let Stage::Code(_) = stage {
        let label = t(app, "Code from OpenRouter", &[]);
        let field = input(code, label.clone(), FieldSize::Md)
            .autofocus()
            .disabled(dialog.busy)
            .on_edit_opt(|app: &mut App| Some(&mut state(app).key.as_mut()?.sign_in.code))
            .on_submit(finish)
            .build(&app.kit);
        let send = Button::new(t(app, "Finish", &[]))
            .key("openrouter-finish")
            .disabled(dialog.busy || code.text.trim().is_empty())
            .on_press(finish);
        let line = row()
            .w_full()
            .gap(8.0)
            .items_center()
            .child(el().grow(1.0).w(0.0).child(field))
            .child(send.build(app));
        labelled(app, label, line, None)
    } else {
        let waiting = matches!(stage, Stage::Waiting(_));
        let label = if waiting { "Sign in again" } else { "Sign in with OpenRouter" };
        let button = Button::new(t(app, label, &[]))
            .key("openrouter-sign-in")
            .lead_el(t3_ui::brand(app, Brand::OpenRouter, 14.0))
            .size(ButtonSize::Md)
            .disabled(dialog.busy || *stage == Stage::Starting)
            .on_press(start);
        let hint = "Finish signing in on OpenRouter, then come back here.";
        let hint = waiting.then(|| quiet(app, t(app, hint, &[])).role("status").shrink());
        row().w_full().gap(12.0).items_center().child(button.build(app)).children(hint)
    };
    let or = quiet(app, t(app, "or paste an API key", &[]));
    col().w_full().gap(8.0).child(ways).children(error).child(or)
}

#[cfg(test)]
mod tests {
    use super::callback;

    #[test]
    fn openrouter_returns_only_where_it_may() {
        assert!(callback("http://127.0.0.1:3000").is_none());
        assert!(callback("http://localhost.example:3000").is_none());
        for base in ["http://localhost:3000", "https://box.example"] {
            assert!(callback(base).is_some_and(|to| to.starts_with(base)));
        }
    }
}
