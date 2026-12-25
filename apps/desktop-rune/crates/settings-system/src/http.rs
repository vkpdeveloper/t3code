//! The server's HTTP routes, called off the UI thread.

use std::time::Duration;

use rune::Tx;
use serde_json::Value;
use t3_core::App;

pub const SHORT: Duration = Duration::from_secs(30);
/// Downloads and local transcription can take this long.
pub const LONG: Duration = Duration::from_secs(30 * 60);

/// Where one server is, cheap to hand to a thread.
#[derive(Clone)]
pub struct Endpoint {
    base: String,
    signer: t3_cloud::Signer,
}

pub enum Body {
    Empty,
    Json(Value),
    Bytes(Vec<u8>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Failure {
    pub message: String,
    pub tag: String,
    pub reason: String,
    pub detail: Option<String>,
}

impl Failure {
    fn new(message: impl Into<String>) -> Self {
        Self { message: message.into(), ..Self::default() }
    }

    fn from_reply(status: u16, body: &Value) -> Self {
        let field = |name: &str| body[name].as_str().unwrap_or_default().to_owned();
        let (tag, reason) = (field("_tag"), field("reason"));
        let provider = field("provider");
        let detail = Some(field("detail")).filter(|detail| !detail.trim().is_empty());
        let message = match tag.as_str() {
            "CloudSpeechError" => transcription_failure(&provider, &reason),
            "SpeechSynthesisError" => synthesis_failure(&provider, &reason),
            "OpenRouterSignInError" => match reason.as_str() {
                "expired" => "This OpenRouter sign-in expired. Sign in again.".into(),
                "rejected" => "OpenRouter didn’t accept this sign-in. Sign in again.".into(),
                _ => "Couldn’t reach OpenRouter. Try again.".into(),
            },
            _ => detail
                .clone()
                .or_else(|| Some(field("message")).filter(|message| !message.is_empty()))
                .unwrap_or_else(|| format!("The server answered with an error ({status}).")),
        };
        Self { message, tag, reason, detail }
    }
}

pub fn provider_name(provider: &str) -> &'static str {
    match provider {
        "openai" => "OpenAI",
        "xai" => "xAI",
        "openrouter" => "OpenRouter",
        "elevenlabs" => "ElevenLabs",
        _ => "Local model",
    }
}

fn transcription_failure(provider: &str, reason: &str) -> String {
    let name = provider_name(provider);
    match reason {
        "missing-key" => format!("Add your {name} API key in Settings → Voice."),
        "key-changed" => {
            format!("The {name} key changed before your recording was sent. Try again.")
        }
        "unreadable-key" => format!(
            "Couldn’t read the {name} API key. Unlock the vault on the selected environment or update the key in Settings → Voice. No audio was sent to {name}."
        ),
        "rejected-key" => format!(
            "{name} rejected this API key. Check its permissions and billing in Settings → Voice."
        ),
        "rate-limit" => {
            format!("{name} reached a usage limit. Check the account's quota or try again later.")
        }
        "model-unavailable" => format!(
            "The chosen model isn’t available on {name}. Choose another model in Settings → Voice."
        ),
        _ => format!("{name} couldn’t transcribe this recording. Try again later."),
    }
}

fn synthesis_failure(provider: &str, reason: &str) -> String {
    let name = if provider == "xai" { "Grok TTS" } else { provider_name(provider) };
    match reason {
        "missing-key" => format!("Add your {name} API key in Settings → Voice."),
        "unreadable-key" => format!(
            "Unlock the API key vault on the selected environment. No text was sent to {name}."
        ),
        "key-changed" => format!("The {name} API key changed. Start reading again."),
        "rejected-key" => {
            format!("{name} rejected the API key. Check its permissions and billing.")
        }
        "rate-limit" => format!("{name} reached a usage limit. Try again later."),
        "model-unavailable" => {
            format!("Choose an available {name} speech model in Settings → Voice.")
        }
        "missing-model" => "Download a local speech model in Settings → Voice.".into(),
        _ => format!("{name} could not generate speech. Try again later."),
    }
}

impl Endpoint {
    pub fn of(app: &App, environment: &str) -> Option<Self> {
        let base = app.environments.get(environment)?.http_base.trim_end_matches('/').to_owned();
        Some(Self { base, signer: t3_cloud::signer(app, environment)? })
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    fn send(
        &self,
        method: &str,
        path: &str,
        body: Body,
        timeout: Duration,
    ) -> Result<(u16, ureq::Body), Failure> {
        // Audio and credentials never follow a redirect to another host.
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(true)
            .build()
            .into();
        let url = format!("{}{path}", self.base);
        let sent = if method == "GET" {
            self.signer.sign(agent.get(url)).call()
        } else {
            let request = self.signer.sign(agent.post(url));
            match body {
                Body::Empty => request.send_empty(),
                Body::Json(value) => request.send_json(value),
                Body::Bytes(bytes) => {
                    request.header("content-type", "application/octet-stream").send(&bytes[..])
                }
            }
        };
        let reply =
            sent.map_err(|why| Failure::new(format!("Could not reach the server: {why}")))?;
        Ok((reply.status().as_u16(), reply.into_body()))
    }

    /// Blocks, so call it on a thread.
    pub fn json(
        &self,
        method: &str,
        path: &str,
        body: Body,
        timeout: Duration,
    ) -> Result<Value, Failure> {
        let (status, mut body) = self.send(method, path, body, timeout)?;
        let text = body.read_to_string().map_err(|why| Failure::new(why.to_string()))?;
        let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if (200..300).contains(&status) {
            Ok(value)
        } else {
            Err(Failure::from_reply(status, &value))
        }
    }

    /// The whole reply as bytes. Blocks, so call it on a thread.
    pub fn bytes(&self, path: &str, timeout: Duration) -> Result<Vec<u8>, Failure> {
        let (status, mut body) = self.send("GET", path, Body::Empty, timeout)?;
        if !(200..300).contains(&status) {
            return Err(Failure::new("Could not play the generated speech."));
        }
        let limit = 256 * 1024 * 1024;
        body.with_config().limit(limit).read_to_vec().map_err(|why| Failure::new(why.to_string()))
    }
}

/// Calls a route and answers on the UI thread. Does nothing for an unknown server.
pub fn call(
    app: &App,
    environment: &str,
    method: &'static str,
    path: impl Into<String>,
    body: Body,
    timeout: Duration,
    reply: impl FnOnce(&mut App, &mut Tx, Result<Value, Failure>) + Send + 'static,
) {
    let (Some(endpoint), Some(handle)) = (Endpoint::of(app, environment), app.handle.clone())
    else {
        return;
    };
    let path = path.into();
    std::thread::spawn(move || {
        let result = endpoint.json(method, &path, body, timeout);
        handle.update(move |app: &mut App, tx: &mut Tx| reply(app, tx, result));
    });
}

pub fn encode(value: &str) -> String {
    let keep = |b: u8| b.is_ascii_alphanumeric() || b"-_.~".contains(&b);
    let escape = |b| if keep(b) { char::from(b).to_string() } else { format!("%{b:02X}") };
    value.bytes().map(escape).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn typed_failures_read_as_the_app_words_them() {
        let key = json!({"_tag": "CloudSpeechError", "provider": "xai", "reason": "missing-key"});
        assert_eq!(
            Failure::from_reply(422, &key).message,
            "Add your xAI API key in Settings → Voice."
        );
        let detail = json!({"_tag": "EnvironmentInternalError", "detail": "disk full"});
        assert_eq!(Failure::from_reply(500, &detail).message, "disk full");
        assert_eq!(
            Failure::from_reply(502, &Value::Null).message,
            "The server answered with an error (502)."
        );
    }
}
