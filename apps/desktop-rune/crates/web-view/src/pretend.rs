//! Where there is no web view yet. Scenes and tests can turn on a stand-in that shows no page: it
//! writes down what it is asked and lets them send what a page would.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use rune::{Color, El, NativeView, TextStyle, col, text};

use crate::{Content, Emit, Event, WantsKey, shell_script};

static PRETEND: AtomicBool = AtomicBool::new(false);

/// Makes [`crate::supported`] true with the stand-in. Never call it from the app.
#[doc(hidden)]
pub fn pretend() {
    PRETEND.store(true, Ordering::Relaxed);
}

pub fn supported() -> bool {
    PRETEND.load(Ordering::Relaxed)
}

pub struct Page {
    emit: Emit,
    asked: RefCell<Vec<String>>,
    url: RefCell<String>,
    last_used: Cell<Option<Instant>>,
}

impl Page {
    pub fn new(_: &NativeView, content: Content, emit: Emit) -> Option<Self> {
        let (url, first) = match content {
            Content::Framed(page) => (page.url.clone(), shell_script(&page)),
            Content::Browser(page) => (page.url.clone(), format!("open {}", page.url)),
        };
        let page = Self {
            emit,
            asked: RefCell::new(vec![first]),
            url: RefCell::new(url),
            last_used: Cell::new(None),
        };
        supported().then_some(page)
    }

    fn ask(&self, what: impl Into<String>) {
        self.asked.borrow_mut().push(what.into());
    }

    pub fn asked(&self) -> Vec<String> {
        self.asked.borrow().clone()
    }

    pub fn act(&self, event: Event) {
        self.last_used.set(Some(Instant::now()));
        (self.emit)(event);
    }

    pub fn stand_in(&self, host: El) -> El {
        let ink = Color::srgb_u8(0x80, 0x80, 0x88);
        let url = self.url.borrow().split(['?', '#']).next().unwrap_or_default().to_owned();
        let words = |line: String| text(line).font(TextStyle::new(12.0, 400.0)).color(ink);
        let note = col()
            .w_full()
            .h_full()
            .center()
            .gap(4.0)
            .child(words("Stand-in: a Mac shows the page here".into()))
            .child(words(url));
        host.border(1.0, ink.alpha(0.5)).child(note)
    }

    pub fn set_dark(&self, _: bool) {}

    pub fn set_wants_key(&self, _: WantsKey) {}

    pub fn run(&self, script: &str) {
        self.ask(script);
    }

    pub fn open(&self, url: &str) {
        url.clone_into(&mut self.url.borrow_mut());
        self.ask(format!("open {url}"));
    }

    pub fn back(&self) {
        self.ask("back");
    }

    pub fn forward(&self) {
        self.ask("forward");
    }

    pub fn reload(&self, fresh: bool) {
        self.ask(if fresh { "reload fresh" } else { "reload" });
    }

    pub fn stop(&self) {
        self.ask("stop");
    }

    pub fn find(&self, text: &str, backwards: bool) {
        self.ask(format!("find {text} backwards={backwards}"));
    }

    pub fn set_zoom(&self, zoom: f32) {
        self.ask(format!("zoom {zoom}"));
    }

    pub fn open_developer_tools(&self) {
        self.ask("developer tools");
    }

    pub fn take_picture(&self) {
        self.ask("picture");
    }

    pub fn focus(&self) {
        self.ask("focus");
    }

    pub fn is_focused(&self) -> bool {
        true
    }

    pub fn last_used(&self) -> Option<Instant> {
        self.last_used.get()
    }
}
