//! A tool's own small app in the chat (MCP Apps), and what it may do through T3 Code. The rules
//! are the web's (`McpAppFrame.tsx`): what can change something is asked first, and what opens or
//! covers something needs a click in the app.

use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use rune::{Cx, El, Tx, col, el};
use serde_json::{Map, Value, json};
use t3_core::{App, ThreadRef};
use t3_prefs::{t, tr};
use t3_store::{DetailChanged, Id, Item, ItemBody, NewMessage, Store, new_id};
use t3_ui::{Button, ButtonSize, Confirm, Toast};
use t3_web_view::{Gone, Permissions, WebView, app_shortcuts};

use crate::full;
use crate::host::{self, Ask, File, From, Host, Out, Setup};
use crate::html::note;
use crate::pages::{self, Page, Pages, Stage, What};
use crate::theme::PageTheme;

const FIRST_HEIGHT: f32 = 320.0;
const SHORTEST: f32 = 80.0;
const TALLEST: f32 = 2000.0;
const NOTE: f32 = 44.0;
/// How long an app may take to finish before it closes.
const WIND_DOWN: Duration = Duration::from_secs(2);
const LARGEST_FILE: usize = 25 * 1024 * 1024;

const DECLINED: &str = "Declined by the user.";

#[derive(Clone, Debug, PartialEq)]
pub struct ToolApp {
    /// The thread on screen, which the app writes to.
    pub thread: ThreadRef,
    /// The thread the item is part of, which can be a subagent's.
    owner: Id,
    item: Id,
    pub reference: Reference,
}

/// The app a tool's output points at.
#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    attachment: String,
    pub server: String,
    pub tool: String,
    pub permissions: Permissions,
    /// The sandbox capabilities reported to the app.
    sandbox: Value,
    border: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    Closed,
    /// It went to another page.
    Left,
    /// The server is too old to say which document is the app's.
    OldServer,
}

/// One run of an app.
pub struct Run {
    host: Host,
    document: Id,
    /// The size of the app on screen.
    size: [f32; 2],
    /// The tool it belongs to, as its server describes it.
    definition: Option<Value>,
    over: Option<Over>,
}

impl Run {
    pub fn new() -> Self {
        Self {
            host: Host::default(),
            document: new_id(),
            size: [0.0; 2],
            definition: None,
            over: None,
        }
    }

    pub fn is_over(&self) -> bool {
        self.over.is_some()
    }
}

/// The app an item shows. None without a web view to show it in.
pub fn tool_app(thread: &ThreadRef, item: &Item) -> Option<ToolApp> {
    if !t3_web_view::supported() {
        return None;
    }
    let ItemBody::DynamicTool(tool) = &item.body else { return None };
    let reference = Reference::read(tool.output.as_ref()?.get("t3McpApp")?)?;
    Some(ToolApp {
        thread: thread.clone(),
        owner: item.thread_id.clone(),
        item: item.id.clone(),
        reference,
    })
}

/// Whether [`tool_app`] has one.
pub fn is_tool_app(item: &Item) -> bool {
    let ItemBody::DynamicTool(tool) = &item.body else { return false };
    let named = tool.output.as_ref().and_then(|output| output.get("t3McpApp"));
    t3_web_view::supported() && named.and_then(Reference::read).is_some()
}

impl Reference {
    fn read(value: &Value) -> Option<Self> {
        let name = |name: &str| {
            let word = value[name].as_str()?;
            (!word.trim().is_empty() && word.len() <= 256).then(|| word.to_owned())
        };
        let resource = value["resourceUri"].as_str()?;
        if !resource.starts_with("ui://") || resource.len() > 4096 {
            return None;
        }
        let mut sandbox = Map::new();
        if let Some(csp) = value["csp"].as_object().filter(|csp| !csp.is_empty()) {
            sandbox.insert("csp".into(), Value::Object(csp.clone()));
        }
        // An opaque frame cannot use camera or microphone.
        let mut permissions = Map::new();
        for name in ["geolocation", "clipboardWrite"] {
            if value["permissions"][name].is_object() {
                permissions.insert(name.into(), value["permissions"][name].clone());
            }
        }
        let granted = Permissions {
            geolocation: permissions.contains_key("geolocation"),
            clipboard_write: permissions.contains_key("clipboardWrite"),
        };
        if !permissions.is_empty() {
            sandbox.insert("permissions".into(), permissions.into());
        }
        Some(Self {
            attachment: name("attachmentId")?,
            server: name("server")?,
            tool: name("tool")?,
            permissions: granted,
            sandbox: sandbox.into(),
            border: value["prefersBorder"] == true,
        })
    }
}

impl ToolApp {
    /// What to ask the server for: the app's page, bound to this run of it.
    pub fn file(&self, run: &Run) -> Value {
        let mut name = String::new();
        for letter in self.reference.tool.chars() {
            match letter {
                'a'..='z' | 'A'..='Z' | '0'..='9' | '_' | '.' | '-' => name.push(letter),
                _ if name.ends_with('-') => {}
                _ => name.push('-'),
            }
        }
        name.truncate(80);
        json!({
            "_tag": "attachment",
            "attachmentId": self.reference.attachment,
            "fileName": format!("{name}.html"),
            "mimeType": "text/html",
            "disposition": "inline",
            "renderIntent": "mcp-app",
            "mcpAppDocumentId": run.document,
        })
    }

    pub fn title(&self, app: &App) -> String {
        t(app, "{server} app", &[("server", self.reference.server.clone().into())])
    }

    fn key(&self, app: &App) -> String {
        pages::key(app, &self.thread, &self.item)
    }

    /// The input of a call about this app's item.
    fn input(&self, rest: Value) -> Value {
        let mut input = json!({ "threadId": self.owner, "itemId": self.item });
        if let (Some(input), Value::Object(rest)) = (input.as_object_mut(), rest) {
            input.extend(rest);
        }
        input
    }

    fn call(
        &self,
        app: &App,
        method: &str,
        rest: Value,
        reply: impl FnOnce(&mut App, &mut Tx, Result<Value, String>) + Send + 'static,
    ) {
        app.call(&self.thread.environment, method, self.input(rest), move |app, tx, result| {
            reply(app, tx, result.map_err(|error| error.to_string()));
        });
    }
}

/// About how tall the app is, for a list that has not drawn it yet.
pub fn estimate(app: &App, shown: &ToolApp) -> f32 {
    height(app.get::<Pages>().page(&shown.key(app)))
}

fn height(page: Option<&Page>) -> f32 {
    match page {
        Some(page) if page.tool.is_over() || page.stage == Stage::Failed => NOTE,
        page => page.and_then(|page| page.height).unwrap_or(FIRST_HEIGHT),
    }
}

/// The app, as wide as what it is in.
pub fn view(app: &App, cx: &Cx<App>, shown: &ToolApp) -> El {
    let key = shown.key(app);
    let page = app.get::<Pages>().page(&key);
    let what = What::Tool(shown.clone());
    let frame = el()
        .key(key.clone())
        .w_full()
        .h(height(page))
        .on_mount({
            let (key, what) = (key.clone(), what.clone());
            move |app: &mut App, tx: &mut Tx| pages::enter(app, tx, &key, what.clone(), false)
        })
        .on_unmount({
            let key = key.clone();
            move |app: &mut App, tx: &mut Tx| pages::leave(app, tx, &key)
        });
    let Some(page) = page else { return frame };
    let start = |label: &str| {
        let (key, what) = (key.clone(), what.clone());
        Button::new(t(app, label, &[]))
            .key(format!("{key}:start"))
            .size(ButtonSize::Sm)
            .on_press(move |app, tx| pages::start(app, tx, &key, what.clone(), true))
            .build(app)
    };
    let server = || shown.reference.server.clone().into();
    if let Some(over) = page.tool.over {
        let (words, button) = match over {
            Over::Closed => {
                let words = t(app, "The {server} app was closed", &[("server", server())]);
                (words, Some(start("Show app")))
            }
            Over::Left => {
                let words = "The {server} app left its page and was stopped";
                (t(app, words, &[("server", server())]), Some(start("Show app")))
            }
            Over::OldServer => {
                let words = "The {server} app needs a newer {name} server on this environment. \
                             Update the server to use it.";
                let name = ("name", "T3 Code".into());
                (t(app, words, &[("server", server()), name]), None)
            }
        };
        return frame.child(note(app, &words, button));
    }
    match (&page.view, page.stage) {
        // The full screen has it.
        (Some(_), _) if full::shows(app, &key) => frame,
        (Some(view), _) => {
            let host = place(app, cx, &key, view);
            if shown.reference.border {
                let border = app.colors.hairline;
                return frame.child(
                    col()
                        .w_full()
                        .h_full()
                        .radius(8.0)
                        .clip_rounded(8.0)
                        .border(1.0, border)
                        .padding(1.0)
                        .child(host),
                );
            }
            frame.child(host)
        }
        (None, Stage::Waiting) => {
            frame.child(note(app, &shown.title(app), Some(start("Show app"))))
        }
        (None, Stage::Failed) => {
            let words = t(app, "Unable to load the {server} app", &[("server", server())]);
            frame.child(note(app, &words, Some(start("Try again"))))
        }
        _ => frame,
    }
}

/// The app itself, which hears about the size it gets.
pub fn place(app: &App, cx: &Cx<App>, key: &str, view: &WebView) -> El {
    let slot = format!("{key}:app");
    let host = el().key(slot.clone()).w_full().h_full();
    let host = view.place(host, app.colors.is_dark(), app_shortcuts(app));
    let [width, height] = cx.layout_size(&slot).unwrap_or_default();
    // Mounted anew for every size.
    let measure = el().key(format!("{slot}:{width}x{height}")).absolute(0.0, 0.0).on_mount({
        let key = key.to_owned();
        move |app: &mut App, _: &mut Tx| {
            if width > 0.0
                && let Some(page) = app.get_mut::<Pages>().page_mut(&key)
            {
                page.tool.size = [width, height];
                context_changed(app, &key);
            }
        }
    });
    host.child(measure)
}

/// Asks for what the app is told about itself.
pub fn begin(app: &mut App, key: &str, turn: u64) {
    let Some(shown) = shown(app, key) else { return };
    load(app, &shown);
    let named = json!({ "name": shown.reference.tool });
    let key = key.to_owned();
    shown.call(app, "mcpApps.toolInfo", named, move |app, _, reply| {
        let Some(page) = app.get_mut::<Pages>().run(&key, turn) else { return };
        page.tool.definition = reply.ok().and_then(|mut info| match info["tool"].take() {
            Value::Null => None,
            tool => Some(tool),
        });
        context_changed(app, &key);
    });
}

/// The chat gets a long output only when something asks for it.
fn load(app: &mut App, shown: &ToolApp) {
    let detail = app.get::<Store>().detail(&shown.thread);
    if detail.and_then(|detail| detail.item(&shown.item)).is_some_and(|item| item.is_partial()) {
        t3_store::load_item(app, &shown.thread, &shown.item);
    }
}

fn shown(app: &App, key: &str) -> Option<ToolApp> {
    match &app.get::<Pages>().page(key)?.what {
        What::Tool(shown) => Some(shown.clone()),
        What::Html { .. } => None,
    }
}

fn context(app: &App, key: &str) -> Map<String, Value> {
    let theme = PageTheme::now(app);
    let page = app.get::<Pages>().page(key);
    let [width, height] = page.map_or([0.0; 2], |page| page.tool.size);
    let is_full = full::shows(app, key);
    let mut context = json!({
        "theme": theme.appearance(),
        "styles": { "variables": theme.app_variables() },
        "displayMode": if is_full { "fullscreen" } else { "inline" },
        "availableDisplayModes": ["inline", "fullscreen"],
        "containerDimensions": if is_full {
            json!({ "width": width, "height": height })
        } else {
            json!({ "width": width, "maxHeight": TALLEST })
        },
        "platform": "desktop",
        "locale": tr(app).code(),
        "userAgent": format!("t3-code/{}", version()),
        "deviceCapabilities": { "touch": false, "hover": true },
        "safeAreaInsets": { "top": 0, "right": 0, "bottom": 0, "left": 0 },
    });
    if let Some(zone) = jiff::tz::TimeZone::system().iana_name() {
        context["timeZone"] = zone.into();
    }
    if let Some(tool) = page.and_then(|page| page.tool.definition.as_ref()) {
        context["toolInfo"] = json!({ "tool": tool });
    }
    match context {
        Value::Object(context) => context,
        _ => Map::new(),
    }
}

fn version() -> &'static str {
    option_env!("T3CODE_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
}

/// Tells the app about its theme, size and the rest, if any of it is different.
pub fn context_changed(app: &mut App, key: &str) {
    if !app.get::<Pages>().page(key).is_some_and(|page| page.tool.host.is_ready()) {
        return;
    }
    let context = context(app, key);
    let Some(page) = app.get_mut::<Pages>().page_mut(key) else { return };
    let changed = page.tool.host.context_changed(&context);
    if let (Some(changed), Some(view)) = (changed, &page.view) {
        view.send(&changed);
    }
}

/// Sends the app the call it belongs to, as far as it is known.
fn tell_call(app: &mut App, key: &str) {
    let Some(shown) = shown(app, key) else { return };
    let detail = app.get::<Store>().detail(&shown.thread);
    let Some(item) = detail.and_then(|detail| detail.item(&shown.item)) else { return };
    let ItemBody::DynamicTool(tool) = &item.body else { return };
    let input = tool.input.clone();
    let result = tool.output.as_ref().and_then(|output| output.get("result")).cloned();
    let Some(page) = app.get_mut::<Pages>().page_mut(key) else { return };
    let messages = page.tool.host.tool_call(&input, result.as_ref());
    if let Some(view) = &page.view {
        messages.iter().for_each(|message| view.send(message));
    }
}

/// The rest of a tool call arrived, or something needs an answer from the person.
pub fn thread_changed(app: &mut App, tx: &mut Tx, DetailChanged(thread): &DetailChanged) {
    let waiting = app.get::<Pages>().running(|page| {
        matches!(&page.what, What::Tool(shown) if shown.thread == *thread)
            && !page.tool.host.has_result()
    });
    for key in waiting {
        if let Some(shown) = shown(app, &key) {
            load(app, &shown);
        }
        tell_call(app, &key);
    }
    if awaits_person(app, thread) {
        full::step_aside(app, tx, thread);
    }
}

fn awaits_person(app: &App, thread: &ThreadRef) -> bool {
    app.get::<Store>().detail(thread).is_some_and(|detail| {
        !detail.pending_requests().is_empty() || !detail.pending_questions().is_empty()
    })
}

/// The app's document is gone.
pub fn gone(app: &mut App, tx: &mut Tx, key: &str, reason: Gone) {
    let over = match reason {
        Gone::Missing => Over::OldServer,
        Gone::Navigated => Over::Left,
    };
    end(app, tx, key, over);
}

pub fn end(app: &mut App, tx: &mut Tx, key: &str, over: Over) {
    full::close_tool(app, tx, key);
    pages::end_view(app, key);
    if let Some(page) = app.get_mut::<Pages>().page_mut(key) {
        page.tool.over = Some(over);
    }
    tx.animated();
}

pub fn hear(app: &mut App, tx: &mut Tx, key: &str, json: &str) {
    let context = context(app, key);
    let Some(page) = app.get_mut::<Pages>().page_mut(key) else { return };
    let What::Tool(shown) = page.what.clone() else { return };
    let asker = Asker { key: key.to_owned(), turn: page.turn, app: Arc::new(shown) };
    let setup =
        Setup { version: version(), sandbox: &asker.app.reference.sandbox, context: &context };
    for out in page.tool.host.receive(json, &setup) {
        match out {
            Out::Send(message) => asker.send(app, &message),
            Out::Ready => tell_call(app, key),
            Out::Height(height) => {
                if full::shows(app, key) {
                    continue;
                }
                let height = height.clamp(SHORTEST, TALLEST).round();
                let page = app.get_mut::<Pages>().page_mut(key);
                if page.is_some_and(|page| page.height.replace(height) != Some(height)) {
                    tx.instant();
                }
            }
            Out::Close if full::close_tool(app, tx, key) => {}
            Out::Close => asker.wind_down(app, tx),
            Out::WoundDown => end(app, tx, key, Over::Closed),
            Out::Ask(id, ask) => asker.take(app, tx, id, ask),
        }
    }
}

/// The app a request came from.
#[derive(Clone)]
struct Asker {
    key: String,
    turn: u64,
    app: Arc<ToolApp>,
}

/// What the person is asked before an app gets its way.
struct Question {
    title: String,
    body: String,
    action: String,
}

impl Asker {
    /// The page, if its document is still the one that asked.
    fn page<'a>(&self, app: &'a mut App) -> Option<&'a mut Page> {
        let page = app.get_mut::<Pages>().run(&self.key, self.turn)?;
        (page.view.is_some() && !page.tool.is_over()).then_some(page)
    }

    fn send(&self, app: &mut App, message: &Value) {
        if let Some(view) = self.page(app).and_then(|page| page.view.as_ref()) {
            view.send(message);
        }
    }

    fn answer(&self, app: &mut App, id: &Value, answer: Result<Value, String>) {
        if let Some(page) = self.page(app) {
            let answer = page.tool.host.answer(id, answer);
            self.send(app, &answer);
        }
    }

    fn is_in_use(&self, app: &mut App) -> bool {
        self.page(app).and_then(|page| page.view.as_ref()).is_some_and(WebView::is_in_use)
    }

    fn wind_down(&self, app: &mut App, tx: &mut Tx) {
        let Some(page) = self.page(app) else { return };
        let Some(message) = page.tool.host.wind_down() else {
            return end(app, tx, &self.key, Over::Closed);
        };
        self.send(app, &message);
        let asker = self.clone();
        t3_ui::after(app, WIND_DOWN, move |app, tx| {
            if asker.page(app).is_some() {
                end(app, tx, &asker.key, Over::Closed);
            }
        });
    }

    fn take(&self, app: &mut App, tx: &mut Tx, id: Value, ask: Ask) {
        let server = self.app.reference.server.clone();
        match ask {
            Ask::CallTool { name, arguments } => self.call_tool(app, id, name, arguments),
            Ask::ReadResource(uri) => {
                self.request(app, id, "mcpApps.readResource", json!({ "uri": uri }), |it| it);
            }
            Ask::OpenLink(url) => {
                if !self.is_in_use(app) {
                    let words = "Links open only from a click in the app.";
                    return self.answer(app, &id, Err(words.to_owned()));
                }
                self.answer(app, &id, Ok(json!({})));
                full::close_tool(app, tx, &self.key);
                t3_markdown::open_address(app, tx, &self.app.thread, &url);
            }
            Ask::SendMessage(text) => {
                let title =
                    t(app, "Send this message from {server}?", &[("server", server.into())]);
                let send = t(app, "Send", &[]);
                let body = text.clone();
                let question = Question { title, body, action: send };
                self.ask(app, tx, id, question, move |asker, app, tx, id| {
                    let (asker, id) = (asker.clone(), id.clone());
                    let thread = asker.app.thread.clone();
                    let message = NewMessage::text(text.clone());
                    t3_store::send_message(app, tx, &thread, message, move |app, _, sent| {
                        let sent = sent.map(|()| json!({})).map_err(|error| error.to_string());
                        asker.answer(app, &id, sent);
                    });
                });
            }
            Ask::UpdateContext(mut context) => {
                context.insert(
                    "conversationThreadId".to_owned(),
                    self.app.thread.thread.to_string().into(),
                );
                let method = "mcpApps.updateModelContext";
                self.request(app, id, method, context.into(), |_| json!({}));
            }
            Ask::Fullscreen(wanted) => {
                let can = self.is_in_use(app)
                    && !awaits_person(app, &self.app.thread)
                    && !t3_ui::is_confirming(app);
                if !wanted {
                    full::close_tool(app, tx, &self.key);
                } else if can {
                    full::open_tool(app, tx, &self.key);
                }
                let mode = if wanted && can { "fullscreen" } else { "inline" };
                self.answer(app, &id, Ok(json!({ "mode": mode })));
            }
            Ask::Download(files) => {
                let names: Vec<&str> = files.iter().map(|file| file.name.as_str()).collect();
                let names = names.join(", ");
                let words = [("names", names.into()), ("server", server.into())];
                let title = t(app, "Save {names} from {server}?", &words);
                let save = t(app, "Save", &[]);
                let question = Question { title, body: String::new(), action: save };
                self.ask(app, tx, id, question, move |asker, app, tx, id| {
                    asker.save(app, tx, id.clone(), files.clone());
                });
            }
        }
    }

    /// Passes a request on to the server, and its answer back.
    fn request(&self, app: &App, id: Value, method: &str, rest: Value, read: fn(Value) -> Value) {
        let asker = self.clone();
        self.app.call(app, method, rest, move |app, _, reply| {
            asker.answer(app, &id, reply.map(read));
        });
    }

    fn call_tool(&self, app: &App, id: Value, name: String, arguments: Value) {
        let asker = self.clone();
        let named = json!({ "name": name });
        self.app.call(app, "mcpApps.toolInfo", named, move |app, tx, info| {
            let info = match info {
                Ok(info) => info,
                Err(error) => return asker.answer(app, &id, Err(error)),
            };
            if info["callable"] != true {
                let words = "This app cannot call that tool.";
                return asker.answer(app, &id, Err(words.to_owned()));
            }
            let call = json!({ "name": name, "arguments": arguments });
            let run = move |asker: &Asker, app: &mut App, _: &mut Tx, id: &Value| {
                let method = "mcpApps.callTool";
                asker.request(app, id.clone(), method, call.clone(), |it| host::tool_result(&it));
            };
            if info["readOnly"] == true {
                return run(&asker, app, tx, &id);
            }
            let tool = info["title"].as_str().unwrap_or(&name).to_owned();
            let server = asker.app.reference.server.clone();
            let words = [("server", server.into()), ("tool", tool.into())];
            let title = t(app, "Allow {server} to run {tool}?", &words);
            let body = serde_json::to_string_pretty(&arguments).unwrap_or_default();
            let allow = t(app, "Allow", &[]);
            asker.ask(app, tx, id, Question { title, body, action: allow }, run);
        });
    }

    /// Asks the person, over the chat rather than over the app, and goes ahead if they agree.
    fn ask(
        &self,
        app: &mut App,
        tx: &mut Tx,
        id: Value,
        Question { title, body, action }: Question,
        go: impl Fn(&Asker, &mut App, &mut Tx, &Value) + 'static,
    ) {
        if self.page(app).is_none() {
            return;
        }
        full::close_tool(app, tx, &self.key);
        if t3_ui::is_confirming(app) {
            let words = "T3 could not ask for approval here.";
            return self.answer(app, &id, Err(words.to_owned()));
        }
        let (agreed, declined) = ((self.clone(), id.clone()), (self.clone(), id));
        let question = Confirm::new(title)
            .action(action)
            .cancel_label(t(app, "Cancel", &[]))
            .unasked()
            .on_confirm(move |app, tx| {
                let (asker, id) = &agreed;
                if asker.page(app).is_some() {
                    go(asker, app, tx, id);
                }
            })
            .on_cancel(move |app, _| declined.0.answer(app, &declined.1, Err(DECLINED.into())));
        let question = if body.is_empty() { question } else { question.body(body) };
        t3_ui::confirm(app, tx, question);
    }

    /// Saves the first of `files` to Downloads, then the rest. The app only learns whether it
    /// went well.
    fn save(&self, app: &mut App, tx: &mut Tx, id: Value, mut files: Vec<File>) {
        if self.page(app).is_none() {
            return;
        }
        if files.is_empty() {
            return self.answer(app, &id, Ok(json!({})));
        }
        let File { name, from } = files.remove(0);
        let asker = self.clone();
        let saved = move |asker: &Asker, app: &mut App, tx: &mut Tx, bytes: Option<Vec<u8>>| {
            if let Err(why) = write(app, tx, &name, bytes) {
                let title = t(app, "Could not download file", &[]);
                t3_ui::toast(app, tx, Toast::error(title).description(why));
                return asker.answer(app, &id, Ok(json!({ "isError": true })));
            }
            asker.save(app, tx, id, files);
        };
        match from {
            From::Bytes(bytes) => saved(self, app, tx, Some(bytes)),
            From::Uri(uri) => {
                let input = json!({ "uri": uri });
                self.app.call(app, "mcpApps.readResource", input, move |app, tx, reply| {
                    let bytes = reply.ok().and_then(|it| host::resource_bytes(&it["contents"][0]));
                    if asker.page(app).is_some() {
                        saved(&asker, app, tx, bytes);
                    }
                });
            }
        }
    }
}

fn write(app: &mut App, tx: &mut Tx, name: &str, bytes: Option<Vec<u8>>) -> Result<(), String> {
    let bytes = bytes.ok_or_else(|| format!("{name} has no contents."))?;
    if bytes.len() > LARGEST_FILE {
        return Err(format!("{name} is too large to save."));
    }
    let path = t3_web_view::free_download_path(name).ok_or("There is no Downloads folder.")?;
    let file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path);
    file.and_then(|mut file| file.write_all(&bytes)).map_err(|error| error.to_string())?;
    let saved = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let title = t(app, "Downloaded {name}", &[("name", saved.into())]);
    t3_ui::toast(app, tx, Toast::success(title));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_reference_is_an_app() {
        let whole = json!({
            "attachmentId": "a1", "server": "maps", "tool": "show map", "resourceUri": "ui://maps/a",
            "permissions": { "geolocation": {}, "camera": {}, "microphone": {} }, "prefersBorder": true,
        });
        let read = Reference::read(&whole).unwrap();
        assert!(read.permissions.geolocation);
        assert_eq!(read.sandbox["permissions"], json!({"geolocation": {}}));
        for (field, wrong) in
            [("resourceUri", json!("https://a.com")), ("server", json!(" ")), ("tool", json!(3))]
        {
            let mut other = whole.clone();
            other[field] = wrong;
            assert_eq!(Reference::read(&other), None, "{field}");
        }
    }
}
