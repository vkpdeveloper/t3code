//! What the browser's example needs to drive the panel and look at what came of it.

use rune::Tx;
use serde_json::Value;
use t3_core::{App, EnvironmentId};
use t3_prefs::client::BrowserViewport;
use t3_web_view::WebView;

use crate::sessions::{Nav, TabId};
use crate::state::{self, browser, browser_mut};
use crate::{annotate, capture, chrome, web_tabs};

/// Treats the server of `environment` as this app's own, so pages open here.
pub fn own(app: &mut App, environment: EnvironmentId) {
    browser_mut(app).web.own_for_scenes = Some(environment);
}

pub struct Tab {
    pub id: TabId,
    pub url: String,
    pub title: String,
    pub is_open: bool,
    /// Why the page did not open.
    pub failed: Option<String>,
    pub can_go_back: bool,
    pub can_go_forward: bool,
}

pub fn tab(app: &App) -> Option<Tab> {
    let tab = browser(app).tab()?;
    Some(Tab {
        id: tab.tab_id.clone(),
        url: tab.url().unwrap_or_default().into(),
        title: tab.title().unwrap_or_default().into(),
        is_open: matches!(tab.nav_status, Nav::Success { .. }),
        failed: match &tab.nav_status {
            Nav::LoadFailed { description, .. } => Some(description.clone()),
            _ => None,
        },
        can_go_back: tab.can_go_back,
        can_go_forward: tab.can_go_forward,
    })
}

pub fn tabs(app: &App) -> usize {
    browser(app).thread().map_or(0, |thread| thread.tabs.visible().count())
}

pub fn page(app: &App) -> Option<&WebView> {
    web_tabs::shown(app)
}

/// Types an address and presses Enter.
pub fn enter(app: &mut App, tx: &mut Tx, address: &str) {
    browser_mut(app).address = rune::TextEdit::new(address);
    state::submit(app, tx);
}

pub fn new_tab(app: &mut App, tx: &mut Tx) {
    state::new_tab(app, tx);
}

pub fn close(app: &mut App, tx: &mut Tx, tab: &TabId) {
    state::close(app, tx, tab);
}

pub fn go_through_history(app: &mut App, tx: &mut Tx, delta: i32) {
    chrome::go_through_history(app, tx, delta);
}

pub fn reload(app: &mut App) {
    chrome::reload(app, false);
}

/// Appearance, zoom or clearing, as the menu sends them.
pub fn adjust(app: &mut App, change: Value) {
    state::adjust(app, change);
}

pub fn resize(app: &mut App, viewport: &BrowserViewport) {
    state::resize(app, viewport);
}

pub fn find(app: &mut App, tx: &mut Tx, query: &str) {
    web_tabs::find_for(app, tx, query);
}

pub fn found(app: &App) -> Option<bool> {
    web_tabs::found(app)
}

pub fn close_find(app: &mut App) {
    web_tabs::close_find(app);
}

/// Marks a part of the page, as dragging over it does.
pub fn mark(app: &mut App, tx: &mut Tx, from: [f32; 2], to: [f32; 2]) {
    annotate::mark_for_scene(app, tx, from, to);
}

pub fn unmark(app: &mut App) {
    browser_mut(app).annotation = None;
}

/// The width and height of the picture the marked part is cut from.
pub fn marked(app: &App) -> Option<(u32, u32)> {
    annotate::picture_size(app)
}

pub fn screenshot(app: &mut App, tx: &mut Tx) {
    capture::screenshot(app, tx);
}
