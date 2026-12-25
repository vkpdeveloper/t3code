//! Calls to a server's sign-in routes, which are plain HTTP rather than socket methods.

use std::time::Duration;

use rune::Tx;
use serde_json::Value;
use t3_core::App;
use t3_prefs::{t, tr};

const TIMEOUT: Duration = Duration::from_secs(12);

/// Posts to `path` off the UI thread. A failure arrives as a sentence for the user.
pub fn post(
    app: &App,
    environment: &str,
    path: &'static str,
    body: Value,
    reply: impl FnOnce(&mut App, &mut Tx, Result<Value, String>) + Send + 'static,
) {
    request(app, environment, path, Some(body), reply);
}

pub fn get(
    app: &App,
    environment: &str,
    path: &'static str,
    reply: impl FnOnce(&mut App, &mut Tx, Result<Value, String>) + Send + 'static,
) {
    request(app, environment, path, None, reply);
}

fn request(
    app: &App,
    environment: &str,
    path: &'static str,
    body: Option<Value>,
    reply: impl FnOnce(&mut App, &mut Tx, Result<Value, String>) + Send + 'static,
) {
    let Some(handle) = app.handle.clone() else { return };
    let target = app.environments.get(environment).map(|env| format!("{}{path}", env.http_base));
    let target = target.zip(t3_cloud::signer(app, environment));
    let tr = tr(app);
    std::thread::spawn(move || {
        let result = match target {
            Some((url, signer)) => send(&url, &signer, body).map_err(|failure| match failure {
                Failure::Refused => {
                    tr.t("This connection does not have permission to manage access.", &[])
                }
                Failure::Other(Some(reason)) => reason,
                Failure::Other(None) => tr.t("The environment request failed.", &[]),
            }),
            None => Err(tr.t("The environment request failed.", &[])),
        };
        handle.update(move |app: &mut App, tx: &mut Tx| reply(app, tx, result));
    });
}

enum Failure {
    Refused,
    Other(Option<String>),
}

fn send(url: &str, signer: &t3_cloud::Signer, body: Option<Value>) -> Result<Value, Failure> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .build()
        .into();
    let sent = match body {
        Some(body) => signer.sign(agent.post(url)).send_json(body),
        None => signer.sign(agent.get(url)).call(),
    };
    let mut response = sent.map_err(|error| Failure::Other(Some(error.to_string())))?;
    let status = response.status();
    let reply = response.body_mut().read_json::<Value>();
    match status.as_u16() {
        200..300 => reply.map_err(|error| Failure::Other(Some(error.to_string()))),
        401 | 403 => Err(Failure::Refused),
        _ => {
            let reason =
                reply.ok().and_then(|body| Some(body.get("message")?.as_str()?.to_owned()));
            Err(Failure::Other(reason))
        }
    }
}

/// An error toast with the server's reason under it.
pub fn failed(app: &mut App, tx: &mut Tx, title: &str, reason: &str) {
    let title = t(app, title, &[]);
    t3_ui::toast(app, tx, t3_ui::Toast::error(title).description(reason));
}
