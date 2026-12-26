//! Web pages inside the window, in the web view the system comes with.
//!
//! ```ignore
//! let view = WebView::new(app, Content::Browser(browser), |app, tx, event| { .. });
//! view.place(el().grow(1.0).w_full(), wants_key)
//! ```
//!
//! Only the Mac has one so far (WKWebView). [`supported`] is false elsewhere, and features keep
//! what they show without it. A [`WebView`] is one page: keep it in the app's state, place it in
//! the tree while it should show, and drop it to end the page. Rune moves, clips, fades and hides
//! it with the element it is placed on, and draws dialogs and menus over it.

// Only the Mac side uses all of it.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

mod live;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(not(target_os = "macos"))]
mod pretend;
mod rules;
mod shortcuts;

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use rune::{El, KeyEvent, NativeView, Tx};
use serde_json::{Value, json};
use t3_core::App;

pub use live::{Live, Room};
#[cfg(target_os = "macos")]
use mac as system;
#[cfg(target_os = "macos")]
pub use mac::clear_profile;
#[cfg(not(target_os = "macos"))]
use pretend as system;
#[cfg(not(target_os = "macos"))]
pub use pretend::pretend;
pub use shortcuts::app_shortcuts;

/// Whether this computer can show web pages in the app.
pub fn supported() -> bool {
    system::supported()
}

pub enum Content {
    Framed(Framed),
    Browser(Browser),
}

/// A page an agent made. It runs in a sandboxed frame without cookies, cannot leave its own
/// address, open windows, or load anything from this machine or its network.
#[derive(Clone, Debug)]
pub struct Framed {
    /// The signed address of the page's file, with its query and fragment.
    pub url: String,
    pub title: String,
    pub permissions: Permissions,
    /// Set for a tool app: what its document proves itself with before it is heard.
    pub proof: Option<String>,
}

/// What a tool app says it needs. Everything else is refused without asking.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Permissions {
    pub geolocation: bool,
    pub clipboard_write: bool,
}

/// A page the person browses to themselves.
#[derive(Clone, Debug)]
pub struct Browser {
    pub url: String,
    pub profile: Profile,
}

/// Where a browser page keeps its cookies.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Profile {
    #[default]
    Main,
    /// Kept apart from the others by its id.
    Named(String),
    /// Forgotten when its last page closes.
    Private(String),
}

/// What a profile keeps on this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stored {
    /// Sign-ins and the site storage cleared with them.
    Cookies,
    Cache,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gone {
    /// The document never proved itself.
    Missing,
    /// It went to another page.
    Navigated,
}

#[derive(Clone, Debug)]
pub enum Event {
    /// JSON a framed page sent.
    Message(String),
    /// A trusted context click in a document. The window supplies the pointer position.
    Selection(String, (f32, f32)),
    /// The framed page finished loading.
    Loaded,
    /// A tool app's document is no longer the one that was loaded.
    Gone(Gone),
    /// Escape, which the page had no use for.
    Escape,
    /// A key `wants_key` asked for.
    Key(KeyEvent),
    /// The pointer came over the page or left it, which the element under it may not hear.
    Hovered(bool),
    State(State),
    Failed {
        url: String,
        message: String,
    },
    /// The page's process ended.
    Crashed,
    /// The page asked for another window, or for an address another app opens.
    OpenElsewhere(String),
    Downloaded(PathBuf),
    DownloadFailed(String),
    /// Whether [`WebView::find`] found anything.
    Found(bool),
    /// The PNG [`WebView::take_picture`] asked for. `None` when the page could not be drawn.
    Picture(Arc<str>, Option<Vec<u8>>),
}

/// Sends events to the app from whichever callback they arrive in.
type Emit = Arc<dyn Fn(Event) + Send + Sync>;

/// Whether the app wants a key even while a page has focus.
pub type WantsKey = Rc<dyn Fn(&KeyEvent) -> bool>;

pub struct WebView {
    slot: NativeView,
    page: system::Page,
    zoom: Cell<f32>,
}

impl WebView {
    /// `None` where [`supported`] is false.
    pub fn new(
        app: &App,
        content: Content,
        on: impl Fn(&mut App, &mut Tx, Event) + Send + Sync + 'static,
    ) -> Option<Self> {
        let handle = app.handle.clone()?;
        let window = app.window().cloned();
        let on = Arc::new(on);
        let emit: Emit = Arc::new(move |event| {
            let (on, window) = (Arc::clone(&on), window.clone());
            handle.update(move |app: &mut App, tx: &mut Tx| {
                app.within(window.as_ref(), |app| on(app, tx, event));
            });
        });
        let slot = NativeView::new();
        let page = system::Page::new(&slot, content, emit)?;
        slot.set_occupied(true);
        Some(Self { slot, page, zoom: Cell::new(1.0) })
    }

    /// Shows the page over `host`, which gives it its size. `wants_key` names the keys that go to
    /// the app while the page has focus.
    pub fn place(&self, host: El, dark: bool, wants_key: WantsKey) -> El {
        self.page.set_dark(dark);
        self.page.set_wants_key(wants_key);
        let host = self.page.stand_in(host);
        // Under the window's own drawing, menus and dialogs cover it as they cover everything.
        if NativeView::under_supported() {
            host.native_view_under(&self.slot)
        } else {
            host.native_view(&self.slot)
        }
    }

    /// Sends a message to a framed page.
    pub fn send(&self, message: &Value) {
        self.page.run(&format!("t3Send({message})"));
    }

    pub fn open(&self, url: &str) {
        self.page.open(url);
    }

    pub fn back(&self) {
        self.page.back();
    }

    pub fn forward(&self) {
        self.page.forward();
    }

    /// `fresh` leaves out everything kept from the last load.
    pub fn reload(&self, fresh: bool) {
        self.page.reload(fresh);
    }

    pub fn stop(&self) {
        self.page.stop();
    }

    /// Selects the next match and scrolls to it. Answers with [`Event::Found`].
    pub fn find(&self, text: &str, backwards: bool) {
        self.page.find(text, backwards);
    }

    /// Cheap to call with the zoom it already has.
    pub fn set_zoom(&self, zoom: f32) {
        if self.zoom.replace(zoom) != zoom {
            self.page.set_zoom(zoom);
        }
    }

    /// Opens or closes the page's developer tools, which have a window of their own.
    pub fn toggle_developer_tools(&self) {
        self.page.toggle_developer_tools();
    }

    /// Forgets what the page's profile keeps, for every site.
    pub fn clear(&self, what: Stored) {
        self.page.clear(what);
    }

    /// Answers with [`Event::Picture`].
    pub fn take_picture(&self, request: Arc<str>) {
        self.page.take_picture(request);
    }

    pub fn focus(&self) {
        self.page.focus();
    }

    pub fn is_focused(&self) -> bool {
        self.page.is_focused()
    }

    /// Whether the person pressed a key or the pointer in the page that recently, and is still in
    /// it. A page cannot fake this, so it is what lets a page open a link.
    pub fn is_in_use(&self) -> bool {
        const RECENT: Duration = Duration::from_secs(5);
        self.is_focused() && self.page.last_used().is_some_and(|at| at.elapsed() < RECENT)
    }

    /// What was asked of the page, in place of a real one.
    #[cfg(not(target_os = "macos"))]
    #[doc(hidden)]
    pub fn asked(&self) -> Vec<String> {
        self.page.asked()
    }

    /// Acts as the page would.
    #[cfg(not(target_os = "macos"))]
    #[doc(hidden)]
    pub fn act(&self, event: Event) {
        self.page.act(event);
    }
}

/// The document a framed page sits in. It has no script of its own.
const SHELL: &str = "<!doctype html><html><head><meta charset=\"utf-8\">\
<meta name=\"referrer\" content=\"no-referrer\">\
<meta http-equiv=\"Content-Security-Policy\" content=\"script-src 'none'; object-src 'none'\">\
<style>html,body{margin:0;height:100%;overflow:hidden;background:transparent}\
iframe{display:block;width:100%;height:100%;border:0;background:transparent}</style>\
</head><body></body></html>";

fn shell_script(page: &Framed) -> String {
    let allowed = [
        // A tool app asks the app instead.
        (page.proof.is_none(), "fullscreen"),
        (page.permissions.geolocation, "geolocation"),
        (page.permissions.clipboard_write, "clipboard-write"),
    ];
    let allow: Vec<&str> = allowed.iter().filter(|(on, _)| *on).map(|(_, name)| *name).collect();
    let config = json!({
        "url": page.url, "title": page.title, "allow": allow.join("; "), "proof": page.proof,
    });
    let script = include_str!("shell.js");
    format!("({})({config})", script.trim_end().trim_end_matches(';'))
}

/// A name in the Downloads folder nothing has yet: `report.pdf`, then `report 2.pdf`.
pub fn free_download_path(name: &str) -> Option<PathBuf> {
    let folder = PathBuf::from(std::env::var_os("HOME")?).join("Downloads");
    let name = Path::new(name).file_name()?.to_string_lossy().into_owned();
    let (stem, ending) = match name.rsplit_once('.') {
        Some((stem, ending)) if !stem.is_empty() => (stem.to_owned(), format!(".{ending}")),
        _ => (name.clone(), String::new()),
    };
    let numbered = (2..1000).map(|count| folder.join(format!("{stem} {count}{ending}")));
    std::iter::once(folder.join(&name)).chain(numbered).find(|path| !path.exists())
}

/// `https://host:port/`, the server a page comes from.
fn origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next().filter(|host| !host.is_empty())?;
    Some(format!("{scheme}://{host}/"))
}

/// What our scripts send.
fn read_note(note: &str) -> Option<(String, Value)> {
    let mut note: Value = serde_json::from_str(note).ok()?;
    Some((note["kind"].as_str()?.to_owned(), note["data"].take()))
}

fn selected_text(data: &Value) -> Option<&str> {
    let text = data.as_str()?;
    (!text.trim().is_empty() && text.encode_utf16().nth(8000).is_none()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_only_accepts_bounded_text() {
        assert_eq!(selected_text(&json!("sample")), Some("sample"));
        assert_eq!(selected_text(&json!({"text":"ok", "action":"cite"})), None);
        assert_eq!(selected_text(&json!(" ")), None);
        assert!(selected_text(&json!("🌿".repeat(4000))).is_some());
        assert!(selected_text(&json!("🌿".repeat(4001))).is_none());
    }
}
