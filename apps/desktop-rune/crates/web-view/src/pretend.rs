//! Where there is no web view yet. Scenes and tests can turn on a stand-in that shows no page: it
//! writes down what it is asked and lets them send what a page would.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use rune::{Color, El, NativeView, TextStyle, col, text};

use crate::{Content, Emit, Event, State, Stored, WantsKey, shell_script};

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
    /// The addresses opened, and which one it is on.
    visited: RefCell<(Vec<String>, usize)>,
    last_used: Cell<Option<Instant>>,
}

impl Page {
    pub fn new(_: &NativeView, content: Content, emit: Emit) -> Option<Self> {
        if !supported() {
            return None;
        }
        let page = Self {
            emit,
            asked: RefCell::default(),
            visited: RefCell::default(),
            last_used: Cell::new(None),
        };
        match content {
            Content::Framed(framed) => {
                page.ask(shell_script(&framed));
                page.visited.borrow_mut().0.push(framed.url);
            }
            Content::Browser(browser) => page.open(&browser.url),
        }
        Some(page)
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
        let url = self.url().split(['?', '#']).next().unwrap_or_default().to_owned();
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
        self.ask(format!("open {url}"));
        let (visited, at) = &mut *self.visited.borrow_mut();
        visited.truncate(*at + 1);
        visited.push(url.to_owned());
        *at = visited.len() - 1;
        self.tell_state(visited, *at);
    }

    fn url(&self) -> String {
        let (visited, at) = &*self.visited.borrow();
        visited.get(*at).cloned().unwrap_or_default()
    }

    fn go_to(&self, find: impl Fn(usize) -> Option<usize>) {
        let (visited, at) = &mut *self.visited.borrow_mut();
        if let Some(next) = find(*at).filter(|next| *next < visited.len()) {
            *at = next;
            self.tell_state(visited, next);
        }
    }

    fn tell_state(&self, visited: &[String], at: usize) {
        (self.emit)(Event::State(State {
            url: visited[at].clone(),
            title: String::new(),
            loading: false,
            can_go_back: at > 0,
            can_go_forward: at + 1 < visited.len(),
        }));
    }

    pub fn back(&self) {
        self.ask("back");
        self.go_to(|at| at.checked_sub(1));
    }

    pub fn forward(&self) {
        self.ask("forward");
        self.go_to(|at| Some(at + 1));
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

    pub fn toggle_developer_tools(&self) {
        self.ask("developer tools");
    }

    pub fn clear(&self, what: Stored) {
        self.ask(format!("clear {what:?}"));
    }

    pub fn take_picture(&self, _: std::sync::Arc<str>) {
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
