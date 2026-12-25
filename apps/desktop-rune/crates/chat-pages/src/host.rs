//! The app's side of the conversation with a tool app: JSON-RPC as the MCP Apps extension has it
//! (`packages/client-runtime/src/mcpApps/host.ts`). It decides nothing about approval and calls
//! nothing itself; [`Out`] says what to do.

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Map, Value, json};

const PROTOCOL: &str = "2026-01-26";
const LONGEST_MESSAGE: usize = 256 * 1024;
const MOST_PENDING: usize = 16;

const BAD_PARAMS: i64 = -32602;
const FAILED: i64 = -32000;

/// What an app asks for. Every one of them gets an answer through [`Host::answer`].
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    CallTool {
        name: String,
        arguments: Value,
    },
    ReadResource(String),
    OpenLink(String),
    SendMessage(String),
    /// Replaces what the app tells the agent on its next turn.
    UpdateContext(Map<String, Value>),
    Fullscreen(bool),
    Download(Vec<File>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub name: String,
    pub from: From,
}

#[derive(Clone, Debug, PartialEq)]
pub enum From {
    Bytes(Vec<u8>),
    /// A resource of the app's server, to be read first.
    Uri(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    /// A message for the app.
    Send(Value),
    Ask(Value, Ask),
    Height(f32),
    /// The app would like to be closed.
    Close,
    /// The app is done with what [`Host::wind_down`] let it finish.
    WoundDown,
    /// The app is ready for what it is about.
    Ready,
}

pub struct Setup<'a> {
    pub version: &'a str,
    /// What the app declared about its sandbox, to be told back.
    pub sandbox: &'a Value,
    /// Theme, size and the rest of what the app should know about where it is.
    pub context: &'a Map<String, Value>,
}

#[derive(Default)]
pub struct Host {
    ready: bool,
    /// The input went out, and whether the result did.
    sent_input: bool,
    sent_result: bool,
    pending: usize,
    /// The surroundings the app knows about.
    told: Option<Map<String, Value>>,
    /// The display modes the app says it can do. None when it said nothing.
    modes: Option<Vec<String>>,
    winding_down: bool,
}

const WIND_DOWN: &str = "t3-host-0";

impl Host {
    pub fn is_ready(&self) -> bool {
        self.ready
    }

    /// Whether the app has all of the tool call it belongs to.
    pub fn has_result(&self) -> bool {
        self.sent_result
    }

    /// One message from the app.
    pub fn receive(&mut self, json: &str, setup: &Setup) -> Vec<Out> {
        let Ok(message) = serde_json::from_str::<Value>(json) else { return Vec::new() };
        if message["jsonrpc"] != "2.0" {
            return Vec::new();
        }
        let id = message.get("id").filter(|id| id.is_string() || id.is_number()).cloned();
        let method = message["method"].as_str();
        if json.len() > LONGEST_MESSAGE {
            let request = id.filter(|_| method.is_some());
            let refused = request.map(|id| failure(&id, -32600, "Message too large."));
            return refused.into_iter().collect();
        }
        let params = message["params"].as_object().cloned().unwrap_or_default();
        match (method, id) {
            (Some(method), Some(id)) => vec![self.request(id, method, &params, setup)],
            (Some(method), None) => self.notification(method, &params, setup),
            (None, Some(id)) if self.winding_down && id == WIND_DOWN => {
                self.winding_down = false;
                vec![Out::WoundDown]
            }
            _ => Vec::new(),
        }
    }

    fn request(
        &mut self,
        id: Value,
        method: &str,
        params: &Map<String, Value>,
        setup: &Setup,
    ) -> Out {
        let text = |name: &str| {
            let text = params.get(name).and_then(Value::as_str);
            text.filter(|text| !text.trim().is_empty()).map(str::to_owned)
        };
        let bad = |words: &str| failure(&id, BAD_PARAMS, words);
        let ask = match method {
            "ui/initialize" => return self.initialize(&id, params, setup),
            "ping" => return success(&id, json!({})),
            "tools/call" => {
                let arguments = params.get("arguments").filter(|value| !value.is_null()).cloned();
                let arguments = arguments.unwrap_or_else(|| json!({}));
                let Some(name) = text("name").filter(|_| arguments.is_object()) else {
                    return bad("tools/call needs a tool name and object arguments.");
                };
                Ask::CallTool { name, arguments }
            }
            "resources/read" => match text("uri") {
                Some(uri) => Ask::ReadResource(uri),
                None => return bad("resources/read needs a uri."),
            },
            "ui/open-link" => match text("url").filter(|url| crate::links::is_web(url)) {
                Some(url) => Ask::OpenLink(url),
                None => return bad("Only http(s) links can be opened."),
            },
            "ui/message" => {
                let is_user = params.get("role").is_some_and(|role| role == "user");
                match words(params.get("content")).filter(|_| is_user) {
                    None => return bad("Only text messages from the user role are supported."),
                    Some(words) if words.is_empty() => {
                        return bad("ui/message needs non-empty text.");
                    }
                    Some(words) => Ask::SendMessage(words),
                }
            }
            "ui/request-display-mode" => {
                let now = &setup.context["displayMode"];
                let wanted = params.get("mode").and_then(Value::as_str).unwrap_or_default();
                let declared = |modes: &Vec<String>| modes.iter().any(|mode| mode == wanted);
                let can = ["inline", "fullscreen"].contains(&wanted)
                    && self.modes.as_ref().is_none_or(declared);
                // The app hears which mode applies, whether or not that is the one it wanted.
                if !can || now == wanted {
                    return success(&id, json!({ "mode": now }));
                }
                Ask::Fullscreen(wanted == "fullscreen")
            }
            "ui/update-model-context" => {
                let content = params.get("content");
                let structured = params.get("structuredContent");
                if content.is_some_and(|it| !it.is_array())
                    || structured.is_some_and(|it| !it.is_object())
                {
                    return bad(
                        "Model context needs content blocks or an object of structured content.",
                    );
                }
                let mut context = Map::new();
                for (name, value) in [("content", content), ("structuredContent", structured)] {
                    context.extend(value.map(|value| (name.to_owned(), value.clone())));
                }
                Ask::UpdateContext(context)
            }
            "ui/download-file" => match files(params.get("contents")) {
                Some(files) => Ask::Download(files),
                None => {
                    return bad("ui/download-file needs embedded resources or resource links.");
                }
            },
            _ => return failure(&id, -32601, &format!("Method not found: {method}")),
        };
        if self.pending >= MOST_PENDING {
            return failure(&id, FAILED, "Too many requests in flight.");
        }
        self.pending += 1;
        Out::Ask(id, ask)
    }

    fn initialize(&mut self, id: &Value, params: &Map<String, Value>, setup: &Setup) -> Out {
        let declared = params.get("appCapabilities").map(|it| &it["availableDisplayModes"]);
        self.modes = declared
            .and_then(Value::as_array)
            .map(|modes| modes.iter().filter_map(Value::as_str).map(str::to_owned).collect());
        self.told = Some(setup.context.clone());
        success(
            id,
            json!({
                "protocolVersion": PROTOCOL,
                "hostInfo": { "name": "t3-code", "version": setup.version },
                "hostCapabilities": {
                    "openLinks": {},
                    "serverTools": {},
                    "serverResources": {},
                    "logging": {},
                    "message": { "text": {} },
                    "updateModelContext": { "text": {}, "structuredContent": {} },
                    "downloadFile": {},
                    "sandbox": setup.sandbox,
                },
                "hostContext": setup.context,
            }),
        )
    }

    fn notification(
        &mut self,
        method: &str,
        params: &Map<String, Value>,
        setup: &Setup,
    ) -> Vec<Out> {
        match method {
            "ui/notifications/initialized" if !self.ready => {
                self.ready = true;
                let changed = self.context_changed(setup.context).map(Out::Send);
                std::iter::once(Out::Ready).chain(changed).collect()
            }
            "ui/notifications/size-changed" => {
                let height = params.get("height").and_then(Value::as_f64);
                height.map(|height| Out::Height(height as f32)).into_iter().collect()
            }
            "ui/notifications/request-teardown" => vec![Out::Close],
            _ => Vec::new(),
        }
    }

    /// The answer to an [`Ask`], as a message for the app.
    pub fn answer(&mut self, id: &Value, answer: Result<Value, String>) -> Value {
        self.pending = self.pending.saturating_sub(1);
        match answer {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(error) => {
                let words = if error.trim().is_empty() { "Request failed." } else { &error };
                json!({ "jsonrpc": "2.0", "id": id, "error": { "code": FAILED, "message": words } })
            }
        }
    }

    /// What to send about the call the app belongs to. An app that is not [ready](Out::Ready)
    /// gets it once it is, and nothing is sent twice.
    pub fn tool_call(&mut self, input: &Value, result: Option<&Value>) -> Vec<Value> {
        let mut messages = Vec::new();
        if !self.ready {
            return messages;
        }
        if !self.sent_input {
            self.sent_input = true;
            let input = if input.is_object() { input.clone() } else { json!({}) };
            messages.push(notify("ui/notifications/tool-input", json!({ "arguments": input })));
        }
        if let Some(result) = result.filter(|_| !self.sent_result) {
            self.sent_result = true;
            messages.push(notify("ui/notifications/tool-result", tool_result(result)));
        }
        messages
    }

    /// Tells the app what is different about its surroundings. The first ones come with the
    /// answer to `ui/initialize`.
    pub fn context_changed(&mut self, now: &Map<String, Value>) -> Option<Value> {
        let told = self.told.as_mut().filter(|_| self.ready)?;
        let new = now.iter().filter(|(name, value)| told.get(*name) != Some(value));
        let changes: Map<_, _> = new.map(|(name, value)| (name.clone(), value.clone())).collect();
        told.clone_from(now);
        (!changes.is_empty())
            .then(|| notify("ui/notifications/host-context-changed", changes.into()))
    }

    /// Lets the app finish before it closes. None when it has nothing to finish. The app answers
    /// with [`Out::WoundDown`], or not at all.
    pub fn wind_down(&mut self) -> Option<Value> {
        if !self.ready || self.winding_down {
            return None;
        }
        self.winding_down = true;
        Some(json!({
            "jsonrpc": "2.0", "id": WIND_DOWN, "method": "ui/resource-teardown", "params": {},
        }))
    }
}

fn notify(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "method": method, "params": params })
}

fn success(id: &Value, result: Value) -> Out {
    Out::Send(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn failure(id: &Value, code: i64, message: &str) -> Out {
    Out::Send(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }))
}

/// The text of a message, from one block or many. None when any of it is something else.
fn words(content: Option<&Value>) -> Option<String> {
    let blocks = match content? {
        Value::Array(blocks) => blocks.as_slice(),
        block => std::slice::from_ref(block),
    };
    let text = |block: &Value| {
        block["text"].as_str().filter(|_| block["type"] == "text").map(str::to_owned)
    };
    let texts = blocks.iter().map(text).collect::<Option<Vec<_>>>().filter(|it| !it.is_empty())?;
    Some(texts.join("\n").trim().to_owned())
}

/// A tool's result in the form the apps' own library accepts. It throws a whole message away over
/// one field it does not know, such as an image whose bytes were not kept.
pub fn tool_result(result: &Value) -> Value {
    let is_known = |block: &&Value| {
        let has = |names: &[&str]| names.iter().all(|name| block[*name].is_string());
        match block["type"].as_str() {
            Some("text") => has(&["text"]),
            Some("image" | "audio") => has(&["data", "mimeType"]),
            Some("resource_link") => has(&["uri", "name"]),
            Some("resource") => {
                let resource = &block["resource"];
                let has = |name: &str| resource[name].is_string();
                has("uri") && (has("text") || has("blob"))
            }
            _ => false,
        }
    };
    let blocks = result["content"].as_array().into_iter().flatten().filter(is_known);
    let mut kept = Map::from_iter([("content".to_owned(), blocks.cloned().collect())]);
    for name in ["structuredContent", "_meta"] {
        let value = result.get(name).filter(|value| value.is_object());
        kept.extend(value.map(|value| (name.to_owned(), value.clone())));
    }
    if result["isError"] == true {
        kept.insert("isError".to_owned(), true.into());
    }
    kept.into()
}

/// The bytes of a resource a server or an app gave.
pub fn resource_bytes(resource: &Value) -> Option<Vec<u8>> {
    match (resource["text"].as_str(), resource["blob"].as_str()) {
        (Some(text), _) => Some(text.as_bytes().to_vec()),
        (None, Some(blob)) => BASE64_STANDARD.decode(blob).ok(),
        _ => None,
    }
}

fn files(contents: Option<&Value>) -> Option<Vec<File>> {
    let entries = contents?.as_array().filter(|entries| !entries.is_empty())?;
    let file = |entry: &Value| {
        let (named, from) = match entry["type"].as_str()? {
            "resource" => {
                let resource = &entry["resource"];
                (resource, From::Bytes(resource_bytes(resource)?))
            }
            "resource_link" => (entry, From::Uri(entry["uri"].as_str()?.to_owned())),
            _ => return None,
        };
        Some(File { name: file_name(&named["uri"], &named["name"]), from })
    };
    entries.iter().map(file).collect()
}

/// A name that stays in the folder it is saved to.
fn file_name(uri: &Value, name: &Value) -> String {
    let last = |uri: &str| {
        let path = uri.split(['?', '#']).next().unwrap_or_default();
        path.rsplit('/').find(|part| !part.is_empty()).map(str::to_owned)
    };
    let given = name.as_str().filter(|name| !name.trim().is_empty()).map(str::to_owned);
    let raw = given.or_else(|| uri.as_str().and_then(last)).unwrap_or_default();
    let safe = |c: char| if c.is_control() || "\\/:*?\"<>|".contains(c) { '-' } else { c };
    let name: String = raw.chars().take(200).map(safe).collect();
    // A leading dot would hide the file.
    let name = name.trim().trim_start_matches('.');
    if name.is_empty() { "download".to_owned() } else { name.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Talk {
        host: Host,
        context: Map<String, Value>,
    }

    impl Talk {
        fn new() -> Self {
            let context = json!({ "theme": "dark", "displayMode": "inline" });
            Self { host: Host::default(), context: context.as_object().unwrap().clone() }
        }

        fn say(&mut self, message: Value) -> Vec<Out> {
            let sandbox = json!({});
            let setup = Setup { version: "1", sandbox: &sandbox, context: &self.context };
            self.host.receive(&message.to_string(), &setup)
        }

        fn ask(&mut self, method: &str, params: Value) -> Out {
            let message = json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params });
            self.say(message).remove(0)
        }

        fn start(&mut self) {
            self.ask("ui/initialize", json!({}));
            let ready = json!({ "jsonrpc": "2.0", "method": "ui/notifications/initialized" });
            assert_eq!(self.say(ready), [Out::Ready]);
        }
    }

    fn code(out: &Out) -> i64 {
        let Out::Send(message) = out else { panic!("{out:?} is no refusal") };
        message["error"]["code"].as_i64().unwrap_or_default()
    }

    #[test]
    fn the_tool_call_waits_for_the_app_and_goes_out_once() {
        let mut talk = Talk::new();
        let (input, result) = (
            json!({ "city": "Oslo" }),
            json!({ "content": [
            { "type": "text", "text": "3 stops" }, { "type": "image" }, { "type": "poem" }
        ], "_meta": null }),
        );
        assert!(talk.host.tool_call(&input, Some(&result)).is_empty());
        talk.start();
        let sent = talk.host.tool_call(&input, None);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["params"]["arguments"]["city"], "Oslo");
        let sent = talk.host.tool_call(&input, Some(&result));
        assert_eq!(sent.len(), 1);
        let only_known = json!({ "content": [{ "type": "text", "text": "3 stops" }] });
        assert_eq!(sent[0]["params"], only_known);
        assert!(talk.host.tool_call(&input, Some(&result)).is_empty());
    }

    #[test]
    fn only_changes_are_told_and_only_after_the_app_is_ready() {
        let mut talk = Talk::new();
        let mut light = talk.context.clone();
        light.insert("theme".into(), "light".into());
        assert_eq!(talk.host.context_changed(&light), None);
        talk.start();
        let told = talk.host.context_changed(&light).unwrap();
        assert_eq!(told["params"], json!({ "theme": "light" }));
        assert_eq!(talk.host.context_changed(&light), None);
    }

    #[test]
    fn requests_that_make_no_sense_are_refused() {
        let mut talk = Talk::new();
        let refused = [
            ("tools/call", json!({ "name": " " })),
            ("tools/call", json!({ "name": "a", "arguments": [1] })),
            ("ui/open-link", json!({ "url": "javascript:alert(1)" })),
            ("ui/open-link", json!({ "url": "file:///etc/passwd" })),
            (
                "ui/message",
                json!({ "role": "assistant", "content": [{ "type": "text", "text": "a" }] }),
            ),
            ("ui/message", json!({ "role": "user", "content": [{ "type": "image" }] })),
            ("ui/update-model-context", json!({ "content": "a" })),
            ("ui/download-file", json!({ "contents": [] })),
        ];
        for (method, params) in refused {
            assert_eq!(code(&talk.ask(method, params)), BAD_PARAMS, "{method}");
        }
        assert_eq!(code(&talk.ask("tools/list", json!({}))), -32601);
        let long = "a".repeat(LONGEST_MESSAGE);
        assert_eq!(code(&talk.ask("ui/open-link", json!({ "url": long }))), -32600);
        assert!(talk.say(json!({ "id": 1, "method": "tools/call" })).is_empty());
    }

    #[test]
    fn sixteen_requests_wait_at_most() {
        let mut talk = Talk::new();
        let read = json!({ "uri": "ui://a" });
        for _ in 0..MOST_PENDING {
            assert!(matches!(talk.ask("resources/read", read.clone()), Out::Ask(..)));
        }
        assert_eq!(code(&talk.ask("resources/read", read.clone())), FAILED);
        talk.host.answer(&json!(7), Err(String::new()));
        assert!(matches!(talk.ask("resources/read", read), Out::Ask(..)));
    }

    #[test]
    fn full_screen_is_asked_for_only_when_the_app_can() {
        let mut talk = Talk::new();
        let full = json!({ "mode": "fullscreen" });
        assert_eq!(
            talk.ask("ui/request-display-mode", full.clone()),
            Out::Ask(json!(7), Ask::Fullscreen(true))
        );
        let modes = json!({ "appCapabilities": { "availableDisplayModes": ["inline"] } });
        talk.ask("ui/initialize", modes);
        let kept = success(&json!(7), json!({ "mode": "inline" }));
        assert_eq!(talk.ask("ui/request-display-mode", full), kept);
        assert_eq!(talk.ask("ui/request-display-mode", json!({ "mode": "pip" })), kept);
    }

    #[test]
    fn a_saved_file_cannot_choose_its_folder() {
        let named = |name: &str| file_name(&Value::Null, &json!(name));
        assert_eq!(named("../../.ssh/config"), "-..-.ssh-config");
        assert_eq!(named(".zshrc"), "zshrc");
        assert_eq!(named(" "), "download");
        assert_eq!(file_name(&json!("ui://a/b/trip.csv?x=1"), &Value::Null), "trip.csv");
    }

    #[test]
    fn an_app_is_closed_once_it_has_finished() {
        let mut talk = Talk::new();
        assert_eq!(talk.host.wind_down(), None);
        talk.start();
        let asked = talk.host.wind_down().unwrap();
        assert_eq!(asked["method"], "ui/resource-teardown");
        assert!(talk.say(json!({ "jsonrpc": "2.0", "id": "x", "result": {} })).is_empty());
        let done = talk.say(json!({ "jsonrpc": "2.0", "id": asked["id"], "result": {} }));
        assert_eq!(done, [Out::WoundDown]);
    }
}
