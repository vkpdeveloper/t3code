//! The pages that run: where their files are, which may run at once, and what they send.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use rune::Tx;
use serde_json::{Value, json};
use t3_core::intent::Connected;
use t3_core::{App, EnvironmentId, ThreadRef};
use t3_prefs::client::ClientSettingsChanged;
use t3_settings_appearance::library::ThemeChanged;
use t3_web_view::{Content, Event, Framed, Live, Room, WebView};

use crate::html_page::{Follower, HtmlPage};
use crate::theme::PageTheme;
use crate::tool_app::{self, ToolApp};
use crate::{full, links};

/// Each page is a process with a renderer of its own.
const MOST_RUNNING: usize = 6;
/// How long a page out of sight keeps what someone did in it.
const KEPT: Duration = Duration::from_secs(120);
const HEIGHTS_KEPT: usize = 200;

/// A page to show.
#[derive(Clone)]
pub enum What {
    Html {
        thread: ThreadRef,
        page: HtmlPage,
        /// In the full screen dialog rather than the chat.
        full: bool,
    },
    Tool(ToolApp),
}

impl What {
    pub fn thread(&self) -> &ThreadRef {
        match self {
            Self::Html { thread, .. } => thread,
            Self::Tool(app) => &app.thread,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Waiting for its address.
    Asking,
    Running,
    /// Too many others are on screen.
    Waiting,
    Failed,
}

pub struct Page {
    pub what: What,
    pub stage: Stage,
    pub view: Option<WebView>,
    pub document: Option<t3_documents::Html>,
    pub loaded: bool,
    pub hovered: bool,
    /// What the page said about its height.
    pub height: Option<f32>,
    pub tool: tool_app::Run,
    follower: Follower,
    /// In the chat, rather than kept for a while after it scrolled away.
    pub on_screen: bool,
    /// Tells this run from an earlier one under the same key.
    pub turn: u64,
}

pub struct Pages {
    live: Live,
    pages: HashMap<String, Page>,
    turns: u64,
    heights: Vec<Height>,
}

/// How tall a page was at a width.
struct Height {
    attachment: String,
    width: f32,
    height: f32,
}

impl Default for Pages {
    fn default() -> Self {
        Self { live: Live::new(MOST_RUNNING), pages: HashMap::new(), turns: 0, heights: Vec::new() }
    }
}

impl Pages {
    pub fn page(&self, key: &str) -> Option<&Page> {
        self.pages.get(key)
    }

    pub fn page_mut(&mut self, key: &str) -> Option<&mut Page> {
        self.pages.get_mut(key)
    }

    /// The page, if it is still the same run.
    pub fn run(&mut self, key: &str, turn: u64) -> Option<&mut Page> {
        self.pages.get_mut(key).filter(|page| page.turn == turn)
    }

    /// The keys of the pages with a web view that `wanted` picks.
    pub fn running(&self, wanted: impl Fn(&Page) -> bool) -> Vec<String> {
        let running = self.pages.iter().filter(|(_, page)| page.view.is_some() && wanted(page));
        running.map(|(key, _)| key.clone()).collect()
    }

    pub fn views(&self) -> impl Iterator<Item = (&str, &WebView)> {
        self.pages.iter().filter_map(|(key, page)| Some((key.as_str(), page.view.as_ref()?)))
    }

    /// How tall a page was the last time it was this wide.
    pub fn remembered(&self, page: &HtmlPage, width: f32) -> Option<f32> {
        let mut known = self.heights.iter().filter(|it| it.attachment == page.attachment);
        known.find(|it| it.width == width.round()).map(|it| it.height)
    }

    /// How tall a page was the last time it was shown.
    pub fn last_height(&self, page: &HtmlPage) -> Option<f32> {
        let mut latest = self.heights.iter().rev();
        latest.find(|it| it.attachment == page.attachment).map(|it| it.height)
    }

    fn remember(&mut self, page: &HtmlPage, width: f32, height: f32) {
        let width = width.round();
        self.heights.retain(|it| it.attachment != page.attachment || it.width != width);
        if self.heights.len() >= HEIGHTS_KEPT {
            self.heights.remove(0);
        }
        self.heights.push(Height { attachment: page.attachment.clone(), width, height });
    }
}

pub fn register(app: &mut App) {
    app.insert(Pages::default());
    app.on::<ThemeChanged>(|app, _, _| tell_theme(app));
    app.on::<ClientSettingsChanged>(|app, _, _| tell_theme(app));
    app.on::<Connected>(|app, tx, Connected(environment)| ask_again(app, tx, environment));
}

/// One key per window, since a web view is part of the window it was made in.
pub fn key(app: &App, thread: &ThreadRef, name: &str) -> String {
    let window = app.window().map(|window| window.to_string()).unwrap_or_default();
    format!("page:{window}:{}:{name}", thread.environment)
}

/// The page is in the chat, on screen or close to it. `insists` runs it even in place of another
/// that is on screen.
pub fn enter(app: &mut App, tx: &mut Tx, key: &str, what: What, insists: bool) {
    let pages = app.get_mut::<Pages>();
    if let Some(page) = pages.pages.get_mut(key) {
        page.on_screen = true;
        if page.stage == Stage::Running {
            pages.live.enter(key, insists);
            return;
        }
        if matches!(&page.what, What::Tool(_)) && page.tool.is_over() {
            return;
        }
    }
    start(app, tx, key, what, insists);
}

/// Starts the page over.
pub fn start(app: &mut App, tx: &mut Tx, key: &str, what: What, insists: bool) {
    let pages = app.get_mut::<Pages>();
    let room = pages.live.enter(key, insists);
    if let Room::InPlaceOf(other) = &room {
        let is_on_screen = pages.pages.get(other).is_some_and(|page| page.on_screen);
        if is_on_screen && let Some(page) = pages.pages.get_mut(other) {
            page.stage = Stage::Waiting;
            page.view = None;
            page.document = None;
            page.loaded = false;
        } else {
            pages.pages.remove(other);
        }
    }
    pages.turns += 1;
    let turn = pages.turns;
    let tool = tool_app::Run::new();
    let resource = match &what {
        What::Html { page, .. } => html_file(page),
        What::Tool(tool_app) => tool_app.file(&tool),
    };
    let environment = what.thread().environment.clone();
    let stage = if room == Room::None { Stage::Waiting } else { Stage::Asking };
    let page = Page {
        what,
        stage,
        view: None,
        document: None,
        loaded: false,
        hovered: false,
        height: None,
        tool,
        follower: Follower::default(),
        on_screen: true,
        turn,
    };
    pages.pages.insert(key.to_owned(), page);
    tx.animated();
    if stage == Stage::Waiting {
        return;
    }
    let key = key.to_owned();
    if !t3_web_view::supported() {
        let source = t3_timeline_user::Source::resource(&environment, &resource);
        return t3_timeline_user::fetch_html(app, &source, move |app, tx, document| {
            let Some(page) = app.get_mut::<Pages>().run(&key, turn) else { return };
            if let Some(document) = document {
                page.document = Some(document);
                page.stage = Stage::Running;
            } else {
                fail(app, &key);
            }
            tx.animated();
        });
    }
    app.call(&environment, "assets.createUrl", json!({ "resource": resource }), {
        move |app, tx, reply| {
            if app.get_mut::<Pages>().run(&key, turn).is_none() {
                return;
            }
            let shown = reply.ok().and_then(|address| open(app, tx, &key, turn, &address));
            if shown.is_none() {
                fail(app, &key);
            }
        }
    });
}

fn html_file(page: &HtmlPage) -> Value {
    json!({
        "_tag": "attachment",
        "attachmentId": page.attachment,
        "fileName": page.file_name(),
        "mimeType": "text/html",
        "disposition": "inline",
    })
}

/// Shows the page at the address the server gave out for it.
fn open(app: &mut App, tx: &mut Tx, key: &str, turn: u64, address: &Value) -> Option<()> {
    let what = app.get::<Pages>().page(key)?.what.clone();
    let environment = app.environments.get(&what.thread().environment)?;
    let base = environment.http_base.trim_end_matches('/');
    let url = format!("{base}{}", address["relativeUrl"].as_str()?);
    let theme = PageTheme::now(app);
    let with = |query: &str| {
        let mark = if url.contains('?') { '&' } else { '?' };
        format!("{url}{mark}{query}")
    };
    let framed = match &what {
        What::Html { page, full, .. } => {
            let start = theme.fragment();
            // A page in the chat must not scroll the chat, and its sandbox opens no mail links.
            let url = if *full {
                format!("{}{start}&t3-inert-links", with("t3-fullscreen="))
            } else {
                format!("{url}{start}&t3-inert-links&t3-contain-scroll")
            };
            Framed { url, title: page.title.clone(), permissions: Default::default(), proof: None }
        }
        What::Tool(tool_app) => {
            let Some(proof) = address["mcpAppDocumentProof"].as_str() else {
                tool_app::end(app, tx, key, tool_app::Over::OldServer);
                return Some(());
            };
            let url = with(&format!("t3-color-scheme={}", theme.appearance()));
            Framed {
                url,
                title: tool_app.title(app),
                permissions: tool_app.reference.permissions,
                proof: Some(proof.to_owned()),
            }
        }
    };
    let owned = key.to_owned();
    let view = WebView::new(app, Content::Framed(framed), move |app, tx, event| {
        if app.get_mut::<Pages>().run(&owned, turn).is_some() {
            hear(app, tx, &owned, event);
        }
    })?;
    let page = app.get_mut::<Pages>().page_mut(key)?;
    page.view = Some(view);
    page.stage = Stage::Running;
    if matches!(what, What::Tool(_)) {
        tool_app::begin(app, key, turn);
    }
    Some(())
}

/// The page scrolled far away, or its thread closed.
pub fn leave(app: &mut App, tx: &mut Tx, key: &str) {
    let pages = app.get_mut::<Pages>();
    let Some(page) = pages.pages.get_mut(key) else { return };
    page.on_screen = false;
    page.hovered = false;
    let turn = page.turn;
    pages.live.leave(key);
    if page.stage == Stage::Running || page.tool.is_over() {
        let key = key.to_owned();
        t3_ui::after(app, KEPT, move |app, tx| {
            let page = app.get_mut::<Pages>().run(&key, turn);
            if page.is_some_and(|page| !page.on_screen) && !full::shows(app, &key) {
                stop(app, tx, &key);
            }
        });
    } else {
        stop(app, tx, key);
    }
    fill_room(app, tx);
}

/// Ends the page and forgets it.
pub fn stop(app: &mut App, tx: &mut Tx, key: &str) {
    let pages = app.get_mut::<Pages>();
    pages.live.end(key);
    pages.pages.remove(key);
    fill_room(app, tx);
}

/// Keeps the page's place in the chat, without a web view.
pub fn end_view(app: &mut App, key: &str) {
    let pages = app.get_mut::<Pages>();
    pages.live.end(key);
    if let Some(page) = pages.pages.get_mut(key) {
        page.view = None;
        page.loaded = false;
    }
}

fn fail(app: &mut App, key: &str) {
    end_view(app, key);
    if let Some(page) = app.get_mut::<Pages>().page_mut(key) {
        page.stage = Stage::Failed;
    }
}

/// Starts a page that waited for another to go.
fn fill_room(app: &mut App, tx: &mut Tx) {
    let pages = app.get::<Pages>();
    let waits = |(key, page): (&String, &Page)| {
        (page.stage == Stage::Waiting && page.on_screen).then(|| (key.clone(), page.what.clone()))
    };
    let on_screen =
        pages.pages.values().filter(|page| page.on_screen && page.stage == Stage::Running);
    if on_screen.count() < MOST_RUNNING
        && let Some((key, what)) = pages.pages.iter().find_map(waits)
    {
        start(app, tx, &key, what, false);
    }
}

/// A dropped connection leaves requests without an answer.
fn ask_again(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    let pages = app.get::<Pages>().pages.iter();
    let stuck = pages.filter(|(_, page)| {
        page.on_screen
            && matches!(page.stage, Stage::Asking | Stage::Failed)
            && page.what.thread().environment == *environment
    });
    let stuck: Vec<_> = stuck.map(|(key, page)| (key.clone(), page.what.clone())).collect();
    for (key, what) in stuck {
        start(app, tx, &key, what, false);
    }
}

fn tell_theme(app: &mut App) {
    let pages = app.get::<Pages>();
    let running = pages.running(|_| true);
    if running.is_empty() {
        return;
    }
    let message = PageTheme::now(app).message();
    for key in running {
        let page = app.get::<Pages>().page(&key);
        match page.map(|page| (&page.what, &page.view)) {
            Some((What::Html { .. }, Some(view))) => view.send(&message),
            _ => tool_app::context_changed(app, &key),
        }
    }
}

fn hear(app: &mut App, tx: &mut Tx, key: &str, event: Event) {
    let theme = matches!(event, Event::Loaded).then(|| PageTheme::now(app));
    let Some(page) = app.get_mut::<Pages>().page_mut(key) else { return };
    match event {
        Event::Hovered(hovered) => page.hovered = hovered,
        Event::Selection(text, point) => {
            let What::Html { thread, full, .. } = &page.what else { return };
            if page.on_screen && page.loaded {
                let dialog = full.then_some(full::DIALOG);
                let thread = thread.clone();
                t3_timeline_user::select::web_menu(app, tx, thread, text, point, dialog);
            }
        }
        Event::Key(event) => {
            if let Some(on_key) = app.on_key {
                on_key(app, &event, tx);
            }
        }
        Event::Crashed | Event::Failed { .. } => {
            full::close_tool(app, tx, key);
            fail(app, key);
        }
        Event::Escape => full::close(app, tx, key),
        Event::Loaded => {
            page.loaded = true;
            // Covers a theme that changed while the page was loading.
            if let (What::Html { .. }, Some(view), Some(theme)) = (&page.what, &page.view, theme) {
                view.send(&theme.message());
            }
        }
        Event::Gone(reason) => tool_app::gone(app, tx, key, reason),
        Event::Message(json) => match &page.what {
            What::Tool(_) => tool_app::hear(app, tx, key, &json),
            What::Html { .. } => {
                let message: Value = serde_json::from_str(&json).unwrap_or_default();
                if message["jsonrpc"] == "2.0" {
                    hear_html(app, tx, key, &message);
                }
            }
        },
        // Only pages in the browser panel say these.
        Event::State(_)
        | Event::OpenElsewhere(_)
        | Event::Downloaded(_)
        | Event::DownloadFailed(_)
        | Event::Found(_)
        | Event::Picture(..) => {}
    }
}

fn hear_html(app: &mut App, tx: &mut Tx, key: &str, message: &Value) {
    let pages = app.get_mut::<Pages>();
    let Some(page) = pages.pages.get_mut(key) else { return };
    let What::Html { thread, page: html, full } = &page.what else { return };
    let method = message["method"].as_str().unwrap_or_default();
    let params = &message["params"];
    if method == "ui/notifications/size-changed" {
        let height = params["height"].as_f64().filter(|height| *height > 0.0);
        let Some(height) = height.map(|height| height as f32) else { return };
        let shown = page.follower.follow(height, Instant::now());
        // Said again on every small change, which would redraw the chat for nothing.
        if page.height.replace(shown) == Some(shown) {
            tx.live_only();
        }
        // In full screen the width is another one at every zoom.
        if let (false, Some(width)) = (full, params["width"].as_f64()) {
            let html = html.clone();
            pages.remember(&html, width as f32, height);
        }
        return;
    }
    // A page can focus itself, so only what someone just did in it lets it open anything.
    if !page.view.as_ref().is_some_and(WebView::is_in_use) {
        return;
    }
    let thread = thread.clone();
    match method {
        "ui/open-link" => {
            let answer = links::open_link(app, tx, &thread, message);
            let page = app.get::<Pages>().page(key);
            let view = page.and_then(|page| page.view.as_ref());
            if let (Some(answer), Some(view)) = (answer, view) {
                view.send(&answer);
            }
        }
        "t3/notifications/open-image" => links::open_pictures(app, tx, &thread, params),
        _ => {}
    }
}
