//! Tabs the person opens on this computer's own server, where the app can show the page itself in
//! the system's web view. The server and its agents never hear of them.

use std::collections::{HashMap, HashSet};

use rune::{El, TextEdit, Tx, el, row};
use serde_json::Value;
use t3_core::{App, EnvironmentId, ThreadRef, WindowKey};
use t3_prefs::{client, t};
use t3_store::Timestamp;
use t3_thread_find::{Count, find_bar};
use t3_web_view::{Content, Event, Live, Profile, Room, State, Stored, WebView, app_shortcuts};

use crate::sessions::{Nav, Session, TabId};
use crate::state::{self, browser, browser_mut};
use crate::stream::Size;
use crate::surface::{PAGE, Placed};
use crate::{annotate, capture, history, toolbar};

/// Each page is a process of its own. The others load again when their tab is picked.
const MOST_RUNNING: usize = 6;
const FIND: &str = "browser-find";

pub struct WebTabs {
    live: Live,
    views: HashMap<TabId, View>,
    shown: Option<TabId>,
    /// The window the panel is in. A web view is part of the window it was made in.
    window: Option<WindowKey>,
    find: Find,
    pub own_for_scenes: Option<EnvironmentId>,
}

struct View {
    page: WebView,
    screenshots: HashSet<t3_store::Id>,
    window: Option<WindowKey>,
    /// What it said last. After a page that did not open, this is the one before it.
    last: State,
}

#[derive(Default)]
struct Find {
    open: bool,
    query: TextEdit,
    found: Option<bool>,
}

pub enum PictureFor {
    Screenshot,
    Annotation,
}

impl Default for WebTabs {
    fn default() -> Self {
        Self {
            live: Live::new(MOST_RUNNING),
            views: HashMap::new(),
            shown: None,
            window: None,
            find: Find::default(),
            own_for_scenes: None,
        }
    }
}

/// Whether a page can open here: its `localhost` is then the one the thread's work runs on.
pub fn usable(app: &App, environment: &str) -> bool {
    let is_own = || {
        let own = t3_backend::connection(app, t3_backend::LOCAL);
        own.is_some_and(|own| own.environment.as_deref() == Some(environment))
    };
    let for_scene = browser(app).web.own_for_scenes.as_deref() == Some(environment);
    t3_web_view::supported() && (for_scene || is_own())
}

/// Opens a new tab, which takes after the one a page opened it from.
pub fn open(app: &mut App, tx: &mut Tx, thread: &ThreadRef, url: &str, opener: Option<Session>) {
    let settings = client::settings(app);
    let like = opener.unwrap_or_else(|| Session {
        viewport: settings.browser_default_viewport.clone(),
        color_scheme: Some(settings.browser_default_appearance.as_str().into()),
        zoom_factor: Some(settings.browser_default_zoom_factor),
        profile_id: Some(settings.browser_default_profile_id.clone()),
        ..Session::default()
    });
    let session = Session {
        opener_tab_id: Some(like.tab_id.clone()).filter(|tab| !tab.is_empty()),
        tab_id: t3_store::new_id(),
        nav_status: Nav::Loading { url: url.into(), title: String::new() },
        can_go_back: false,
        can_go_forward: false,
        updated_at: Timestamp::now().to_iso(),
        ..like
    };
    let entry = browser_mut(app).threads.entry(thread.clone()).or_default();
    entry.tabs.open_own(session);
    entry.blank = false;
    state::sync(app, tx);
}

/// Forgets the page of a closed tab.
pub fn end(app: &mut App, tab: &str) {
    let web = &mut browser_mut(app).web;
    web.live.end(tab);
    web.views.remove(tab);
}

/// The panel came on screen in the window whose turn it is.
pub fn shown_in(app: &mut App) {
    let window = app.window().cloned();
    browser_mut(app).web.window = window;
}

/// The page on screen, when it is one of these.
pub fn shown(app: &App) -> Option<&WebView> {
    let tab = browser(app).tab().filter(|tab| tab.is_own())?;
    let web = &browser(app).web;
    let view = web.views.get(&tab.tab_id)?;
    (view.window == web.window).then_some(&view.page)
}

/// Starts the page of the tab on screen, unless it runs already.
pub fn settle(app: &mut App) {
    let tab = browser(app).tab().filter(|tab| tab.is_own());
    let wanted = tab.map(|tab| (tab.tab_id.clone(), tab.url().unwrap_or_default().to_owned()));
    let profile = tab.map(|tab| profile(app, tab.profile_id.as_deref())).unwrap_or_default();
    let state = browser_mut(app);
    let next = wanted.as_ref().map(|(tab, _)| tab);
    if state.web.shown.as_ref() != next {
        if let Some(old) = state.web.shown.take() {
            state.web.live.leave(&old);
            if let Some(view) = state.web.views.get_mut(&old) {
                view.screenshots.clear();
            }
        }
        state.web.shown = next.cloned();
        state.web.find = Find::default();
        (state.annotation, state.error_details) = (None, false);
        state.device = Default::default();
    }
    let (Some((tab, url)), Some(thread)) = (wanted, state.shown.clone()) else {
        return;
    };
    if let Room::InPlaceOf(other) = state.web.live.enter(&tab, true) {
        state.web.views.remove(other.as_str());
    }
    let window = browser(app).web.window.clone();
    if browser(app).web.views.get(&tab).is_some_and(|view| view.window == window) {
        return;
    }
    let content = Content::Browser(t3_web_view::Browser { url, profile });
    let own = tab.clone();
    let hears = move |app: &mut App, tx: &mut Tx, event| hear(app, tx, &thread, &own, event);
    let page = app.within(window.as_ref(), |app| WebView::new(app, content, hears));
    if let Some(page) = page {
        let view = View { page, window, screenshots: HashSet::new(), last: State::default() };
        browser_mut(app).web.views.insert(tab, view);
    }
}

fn profile(app: &App, id: Option<&str>) -> Profile {
    match id {
        None | Some("default") => Profile::Main,
        Some(id) if state::is_incognito(app, Some(id)) => Profile::Private(id.into()),
        Some(id) => Profile::Named(id.into()),
    }
}

#[cfg(target_os = "macos")]
pub fn clear_profile(
    app: &mut App,
    tx: &mut Tx,
    id: &str,
    remove: bool,
    done: impl Fn(bool) + 'static,
) {
    let profile = profile(app, Some(id));
    if remove && app.try_get::<state::Browser>().is_some() {
        close_profile(browser_mut(app), id);
        state::sync(app, tx);
    }
    t3_web_view::clear_profile(&profile, remove, done);
}

#[cfg(any(target_os = "macos", test))]
fn close_profile(browser: &mut state::Browser, id: &str) {
    for thread in browser.threads.values_mut() {
        let tabs: Vec<_> = thread
            .tabs
            .visible()
            .filter(|tab| tab.is_own() && tab.profile_id.as_deref() == Some(id))
            .map(|tab| tab.tab_id.clone())
            .collect();
        for tab in tabs {
            thread.tabs.remove(&tab);
            browser.web.live.end(&tab);
            browser.web.views.remove(&tab);
        }
    }
}

fn hear(app: &mut App, tx: &mut Tx, thread: &ThreadRef, tab: &TabId, event: Event) {
    let browser = browser_mut(app);
    let session = browser.threads.get_mut(thread).and_then(|entry| entry.tabs.own_mut(tab));
    let (Some(session), Some(view)) = (session, browser.web.views.get_mut(tab)) else {
        return;
    };
    match event {
        Event::State(now) => {
            view.last = now.clone();
            let before = session.nav_status.clone();
            if now.loading {
                session.nav_status = Nav::Loading { url: now.url, title: now.title };
            } else if !matches!(before, Nav::LoadFailed { .. }) {
                session.nav_status = Nav::Success { url: now.url, title: now.title };
            }
            settle_history(session, &view.last);
            let arrived = matches!(session.nav_status, Nav::Success { .. });
            if arrived && session.nav_status != before {
                remember(app, thread, tab);
            }
            state::sync(app, tx);
        }
        Event::Failed { url, message } => {
            session.nav_status = failure(url, message);
            settle_history(session, &view.last);
            state::sync(app, tx);
        }
        Event::Crashed => {
            session.nav_status = failure(view.last.url.clone(), "The page stopped working".into());
            state::sync(app, tx);
        }
        Event::OpenElsewhere(url) => {
            if url.starts_with("http:") || url.starts_with("https:") {
                let opener = session.clone();
                open(app, tx, thread, &url, Some(opener));
            } else if view.page.is_in_use() {
                // A page's script can press its own links, and must not start another app.
                t3_ui::open_link(app, tx, &url);
            }
        }
        Event::Downloaded(path) => capture::downloaded(app, tx, thread.clone(), path),
        Event::DownloadFailed(name) => {
            state::failed(app, tx, "Could not download file", &name);
        }
        Event::Found(found) => {
            let find = &mut browser.web.find;
            find.found = (!find.query.text.is_empty()).then_some(found);
        }
        Event::Picture(request, png) => {
            if browser.shown.as_ref() != Some(thread) || browser.web.shown.as_ref() != Some(tab) {
                return;
            }
            let png = png.map(Into::into);
            if view.screenshots.remove(&request) {
                capture::save_screenshot(app, tx, thread.clone(), tab.clone(), png);
            } else if let Some(mark) = &mut browser.annotation
                && mark.request.as_ref() == Some(&request)
            {
                mark.request = None;
                annotate::pictured(app, tx, png);
            }
        }
        Event::Key(event) => {
            if let Some(on_key) = app.on_key {
                on_key(app, &event, tx);
            }
        }
        Event::Selection(..)
        | Event::Message(_)
        | Event::Loaded
        | Event::Gone(_)
        | Event::Escape
        | Event::Hovered(_) => tx.live_only(),
    }
}

/// A page that did not open is not in the web view's history: back means the one before it.
fn settle_history(session: &mut Session, last: &State) {
    let failed = matches!(session.nav_status, Nav::LoadFailed { .. });
    let covers = failed && !last.url.is_empty() && session.url() != Some(&last.url);
    session.can_go_back = last.can_go_back || covers;
    session.can_go_forward = last.can_go_forward;
}

fn failure(url: String, message: String) -> Nav {
    let description = message.trim_end_matches('.').to_owned();
    Nav::LoadFailed { url, title: String::new(), code: 0, description, download: None }
}

fn remember(app: &mut App, thread: &ThreadRef, tab: &TabId) {
    let session = browser(app).threads.get(thread).and_then(|entry| entry.tabs.get(tab));
    let Some((session, url)) = session.and_then(|session| Some((session, session.url()?))) else {
        return;
    };
    if !state::is_incognito(app, session.profile_id.as_deref()) {
        let (url, title) = (url.to_owned(), session.title().map(str::to_owned));
        history::visit(app, thread, &url, title);
    }
}

/// The tab on screen, when it is one of these.
pub fn tab_mut(app: &mut App) -> Option<&mut Session> {
    let tab = browser(app).tab()?.tab_id.clone();
    let browser = browser_mut(app);
    browser.threads.get_mut(browser.shown.as_ref()?)?.tabs.own_mut(&tab)
}

/// Draws the page, in its device's size when it has one.
pub fn view(app: &App, tab: &Session) -> El {
    let area = el()
        .key(PAGE)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .shrink()
        .clip_rounded(0.0)
        .fill(app.colors.canvas)
        .on_layout_tx(|app: &mut App, [_, _, width, height], tx| {
            let browser = browser_mut(app);
            (browser.room, browser.scale) = ([width, height], tx.scale());
        });
    let (Some(page), Some(size)) = (shown(app), page_size(app)) else {
        return area;
    };
    let placed = Placed::new(browser(app).room, &tab.viewport, size);
    page.set_zoom(placed.scale(size)[0]);
    let host = el().key(tab.tab_id.to_string());
    let host = match toolbar::size(&tab.viewport) {
        None => host.absolute(0.0, 0.0).w_full().h_full(),
        Some(_) => host.absolute(placed.x, placed.y).size(placed.width, placed.height),
    };
    let dark = match tab.color_scheme.as_deref() {
        Some("light") => false,
        Some("dark") => true,
        _ => app.colors.is_dark(),
    };
    let marking = browser(app).annotation.as_ref();
    area.child(page.place(host, dark, app_shortcuts(app)))
        .children(marking.map(|it| annotate::overlay(app, it, placed, size)))
        .children(find_view(app))
}

/// How large the page thinks it is, once the panel has a size.
pub fn page_size(app: &App) -> Option<Size> {
    let tab = browser(app).tab().filter(|tab| tab.is_own())?;
    let room = browser(app).room;
    let [width, height] =
        toolbar::size(&tab.viewport).map_or(room, |size| size.map(|side| side as f32));
    let zoom = tab.zoom_factor.unwrap_or(1.0) as f32;
    let has_room = room.iter().all(|side| *side >= 1.0);
    has_room.then_some(Size { width: width / zoom, height: height / zoom })
}

/// Whether there is a page on screen to take a picture of.
pub fn is_drawn(app: &App) -> bool {
    let failed = |tab: &Session| matches!(tab.nav_status, Nav::LoadFailed { .. });
    shown(app).is_some() && !browser(app).tab().is_some_and(failed)
}

pub fn go_through_history(app: &mut App, tx: &mut Tx, delta: i32) {
    let failed = browser(app).tab().and_then(|tab| match &tab.nav_status {
        Nav::LoadFailed { url, .. } => Some((tab.tab_id.clone(), url.clone())),
        _ => None,
    });
    if let Some((tab, url)) = failed.filter(|_| delta < 0)
        && let Some(last) = browser(app).web.views.get(&tab).map(|view| view.last.clone())
        && last.url != url
        && let Some(session) = tab_mut(app)
    {
        session.nav_status = Nav::Success { url: last.url.clone(), title: last.title.clone() };
        settle_history(session, &last);
        return state::sync(app, tx);
    }
    if let Some(page) = shown(app) {
        if delta < 0 { page.back() } else { page.forward() }
    }
}

pub fn go(app: &mut App, url: &str) {
    if let Some(page) = shown(app) {
        page.open(url);
        page.focus();
    }
    if let Some(tab) = tab_mut(app) {
        tab.nav_status = Nav::Loading { url: url.into(), title: String::new() };
    }
}

pub fn reload(app: &mut App, fresh: bool) {
    let Some(page) = shown(app) else {
        return;
    };
    // The page before it is the one the web view would load again.
    match browser(app).tab().map(|tab| &tab.nav_status) {
        Some(Nav::LoadFailed { url, .. }) => page.open(url),
        _ => page.reload(fresh),
    }
}

/// Does what `preview.adjust` does on the server, if the tab on screen is one of these.
pub fn adjust(app: &mut App, change: &Value) -> bool {
    match change["clear"].as_str().zip(shown(app)) {
        Some(("cookies", page)) => page.clear(Stored::Cookies),
        Some((_, page)) => page.clear(Stored::Cache),
        None => {}
    }
    let Some(tab) = tab_mut(app) else {
        return false;
    };
    if let Some(scheme) = change["colorScheme"].as_str() {
        tab.color_scheme = Some(scheme.into());
    }
    tab.zoom_factor = change["zoomFactor"].as_f64().or(tab.zoom_factor);
    true
}

pub fn take_picture(app: &mut App, purpose: PictureFor) {
    let browser = browser_mut(app);
    let web = &mut browser.web;
    let Some(view) = web.shown.as_ref().and_then(|tab| web.views.get_mut(tab)) else { return };
    let request = t3_store::new_id();
    match purpose {
        PictureFor::Screenshot => {
            view.screenshots.insert(request.clone());
        }
        PictureFor::Annotation => {
            let Some(mark) = &mut browser.annotation else { return };
            mark.request = Some(request.clone());
        }
    }
    view.page.take_picture(request);
}

pub fn open_find(app: &mut App, tx: &mut Tx) {
    if is_drawn(app) {
        browser_mut(app).web.find.open = true;
        tx.focus_when_shown(format!("{FIND}-field"), false);
    }
}

pub fn find_for(app: &mut App, tx: &mut Tx, query: &str) {
    open_find(app, tx);
    browser_mut(app).web.find.query = TextEdit::new(query);
    find(app, false);
}

pub fn found(app: &App) -> Option<bool> {
    browser(app).web.find.found
}

fn find(app: &mut App, backwards: bool) {
    let query = browser(app).web.find.query.text.clone();
    if query.is_empty() {
        browser_mut(app).web.find.found = None;
    } else if let Some(page) = shown(app) {
        page.find(&query, backwards);
    }
}

pub fn close_find(app: &mut App) {
    browser_mut(app).web.find = Find::default();
    if let Some(page) = shown(app) {
        page.focus();
    }
}

/// Over the top right corner of the page.
fn find_view(app: &App) -> Option<El> {
    let state = Some(&browser(app).web.find).filter(|find| find.open)?;
    let count = match state.found {
        None => Count::Idle,
        Some(true) => Count::Found,
        Some(false) => Count::Matches { active: 0, total: 0 },
    };
    let bar = find_bar(FIND, t(app, "Find in page", &[]), &state.query)
        .on_edit(|app| &mut browser_mut(app).web.find.query)
        .on_change(|app, _| find(app, false))
        .on_step(|app, _, delta| find(app, delta < 0))
        .on_close(|app, _| close_find(app))
        .count(count)
        .build(app);
    let bar = el().grow(1.0).shrink().max_w(320.0).child(bar);
    let place = row().key("browser-find-place").justify_end().child(bar);
    Some(place.pin(Some(12.0), Some(8.0), Some(12.0), None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_late_picture_cannot_fill_a_new_annotation_or_follow_a_thread_switch() {
        let mut app = App::default();
        let host =
            rune::App::new(rune::AppSpec::new("test", (320.0, 240.0), App::default, |_, _| el()));
        app.handle = Some(host.handle());
        app.insert(state::Browser::default());
        t3_web_view::pretend();
        let thread = ThreadRef { environment: "local".into(), thread: "one".into() };
        let tab: TabId = "page".into();
        let browser = browser_mut(&mut app);
        browser.shown = Some(thread.clone());
        browser
            .threads
            .entry(thread.clone())
            .or_default()
            .tabs
            .open_own(Session { tab_id: tab.clone(), ..Default::default() });
        settle(&mut app);
        let mut tx = Tx::default();
        let mark = |app: &mut App| {
            browser_mut(app).annotation = Some(annotate::Annotation::default());
            take_picture(app, PictureFor::Annotation);
            state::browser(app).annotation.as_ref().unwrap().request.clone().unwrap()
        };
        let old = mark(&mut app);
        take_picture(&mut app, PictureFor::Screenshot);
        let new = mark(&mut app);
        hear(&mut app, &mut tx, &thread, &tab, Event::Picture(old, None));
        assert_eq!(state::browser(&app).annotation.as_ref().unwrap().request, Some(new));
        assert_eq!(state::browser(&app).web.views[&tab].screenshots.len(), 1);
        browser_mut(&mut app).shown = None;
        settle(&mut app);
        assert!(state::browser(&app).web.views[&tab].screenshots.is_empty());
        assert!(state::browser(&app).annotation.is_none());
    }

    #[test]
    fn removing_a_profile_closes_its_tabs_even_in_hidden_threads() {
        let mut browser = state::Browser::default();
        for id in ["one", "two"] {
            let thread = ThreadRef { environment: "local".into(), thread: id.into() };
            let tabs = &mut browser.threads.entry(thread).or_default().tabs;
            for profile in ["keep", "remove"] {
                tabs.open_own(Session {
                    tab_id: format!("{id}-{profile}").into(),
                    profile_id: Some(profile.into()),
                    ..Default::default()
                });
            }
        }
        close_profile(&mut browser, "remove");
        for thread in browser.threads.values() {
            assert_eq!(thread.tabs.visible().count(), 1);
            assert_eq!(thread.tabs.active().unwrap().profile_id.as_deref(), Some("keep"));
        }
    }
}
