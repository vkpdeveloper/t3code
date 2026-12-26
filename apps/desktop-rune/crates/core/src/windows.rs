//! Windows beside the main one. All of them draw the same [`App`]. The page and the state added
//! with [`App::insert_per_window`] are each window's own, and trade places with the main window's
//! while it is that window's turn.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use rune::Tx;

use crate::intent::{ModalChanged, Navigate};
use crate::{App, Listener, Route};

/// What a window beside the main one was opened with. The main window has none.
pub type WindowKey = Arc<str>;

pub(crate) type States = HashMap<TypeId, Box<dyn Any>>;
pub(crate) type MakeState = fn() -> (TypeId, Box<dyn Any>);

/// Rune's name for the main window.
const MAIN: &str = "main";

/// These act on the whole app, so their keys bring the main window forward.
const MAIN_COMMANDS: [&str; 7] = [
    "commandPalette.toggle",
    "filePicker.toggle",
    "projectSearch.toggle",
    "chat.new",
    "chat.newLocal",
    "chat.newWithoutProject",
    "usage.open",
];

/// Overlays that belong to the main window's own chrome.
const MAIN_OVERLAYS: [&str; 4] = ["sidebar-toggle", "sidebar-row", "app-menu", "modal"];
/// Overlays with state of their own in every window. Any other has one state for the whole app, so
/// it shows only in the window the person works in.
const OWN_OVERLAYS: [&str; 7] = [
    "ui",
    "right-panel",
    "thread-details",
    "thread-find",
    "chat-pages",
    "window-zoom",
    "quit-hint",
];

/// How much a window can miss before it is caught up outside its turns.
const MOST_NEWS: usize = 64;

/// Overlays that are a part of the thread on screen, from the lowest up. All others, such as an
/// opened picture, cover them.
const THREAD_OVERLAYS: [&str; 3] = ["thread-details", "thread-find", "right-panel"];

pub(crate) type News = Vec<(TypeId, Rc<dyn Any>)>;

/// What another window keeps apart. During its own turn this holds the main window's instead.
pub(crate) struct Window {
    route: Route,
    own: States,
    news: News,
}

fn make<T: Default + 'static>() -> (TypeId, Box<dyn Any>) {
    (TypeId::of::<T>(), Box::new(T::default()))
}

impl App {
    /// Like [`App::insert`], for state that each window has its own of.
    pub fn insert_per_window<T: Default + 'static>(&mut self) {
        self.makers.push(make::<T>);
        self.own.extend([make::<T>()]);
    }

    /// Like [`App::on`], for state added with [`App::insert_per_window`]: every window hears `T`,
    /// in its own turn. [`Navigate`] is only for the window that moves.
    pub fn on_per_window<T: 'static>(&mut self, hear: impl Fn(&mut App, &mut Tx, &T) + 'static) {
        let listener = Listener { per_window: true, ..Listener::new(hear) };
        self.listeners.entry(TypeId::of::<T>()).or_default().push(listener);
    }

    /// The window whose turn it is. None is the main one.
    pub fn window(&self) -> Option<&WindowKey> {
        self.window.as_ref()
    }

    /// The window beside the main one that shows `route`.
    pub fn window_of(&self, route: &Route) -> Option<&WindowKey> {
        let shows = |key: &WindowKey, window: &Window| {
            let own = if self.window.as_ref() == Some(key) { &self.route } else { &window.route };
            own == route
        };
        self.windows.iter().find(|(key, window)| shows(key, window)).map(|(key, _)| key)
    }

    /// Whether another window shows the page the main window is on, and this is the main window.
    pub fn is_elsewhere(&self) -> bool {
        self.window.is_none() && self.window_of(&self.route).is_some()
    }

    /// The page in the window the person works in.
    pub fn front_route(&self) -> &Route {
        if self.front == self.window {
            return &self.route;
        }
        // While another window has its turn, its entry holds what the main one shows.
        let window = self.front.as_ref().or(self.window.as_ref());
        window.and_then(|key| self.windows.get(key)).map_or(&self.route, |window| &window.route)
    }

    /// Makes the state of a new window and takes it to `route`. Opening it on screen is up to the
    /// caller.
    pub fn add_window(&mut self, tx: &mut Tx, key: WindowKey, route: Route) {
        let own = self.makers.iter().map(|make| make()).collect();
        let window = Window { route: route.clone(), own, news: Vec::new() };
        self.windows.insert(key.clone(), window);
        self.within(Some(&key), |app| {
            app.tell(tx, TypeId::of::<Navigate>(), &Navigate(route), true)
        });
    }

    /// Drops a window's state, after what it showed has been let go.
    pub fn remove_window(&mut self, tx: &mut Tx, key: &str) {
        let Some(key) = self.windows.get_key_value(key).map(|(key, _)| key.clone()) else { return };
        self.within(Some(&key), |app| {
            app.tell(tx, TypeId::of::<Navigate>(), &Navigate(Route::Home), true)
        });
        if self.window.as_ref() == Some(&key) {
            self.switch(None);
        }
        self.windows.remove(&key);
        if self.front.as_ref() == Some(&key) {
            self.front = None;
        }
    }

    /// Starts a window's turn, for `rune::App::turn_scope_with_key`.
    pub fn enter_window(&mut self, key: Option<&str>) {
        self.turns += 1;
        let key = key.and_then(|key| self.windows.get_key_value(key)).map(|(key, _)| key.clone());
        self.switch(key);
    }

    pub fn leave_window(&mut self, _: Option<&str>) {
        self.turns = self.turns.saturating_sub(1);
        if self.turns == 0 {
            self.switch(None);
        }
    }

    /// Runs `run` as part of a window's turn, or the main one's if that window has closed.
    pub fn within<R>(&mut self, key: Option<&WindowKey>, run: impl FnOnce(&mut App) -> R) -> R {
        let before = self.window.clone();
        self.switch(key.cloned());
        let done = run(self);
        self.switch(before);
        done
    }

    fn switch(&mut self, to: Option<WindowKey>) {
        let to = to.filter(|key| self.windows.contains_key(key));
        if self.window == to {
            return;
        }
        let from = std::mem::replace(&mut self.window, to.clone());
        for key in [from, to].into_iter().flatten() {
            if let Some(window) = self.windows.get_mut(&key) {
                std::mem::swap(&mut window.route, &mut self.route);
                std::mem::swap(&mut window.own, &mut self.own);
            }
        }
    }

    /// Says which window the person works in. Dialogs that the whole app shares show there.
    pub fn set_front(&mut self) {
        self.front = self.window.clone();
    }

    pub fn is_front(&self) -> bool {
        self.front == self.window
    }

    /// Hears what happened outside this window's turns. Returns whether there was anything.
    pub fn catch_up(&mut self, tx: &mut Tx) -> bool {
        let window = self.window.as_ref().and_then(|key| self.windows.get_mut(key));
        let news = window.map_or(&mut self.news, |window| &mut window.news);
        let news = std::mem::take(news);
        let only_window = self.window.is_some();
        for (kind, event) in &news {
            self.tell(tx, *kind, &**event, only_window);
        }
        !news.is_empty()
    }

    /// Where an overlay is drawn: the thread's own parts, then the rest, then `t3_ui`'s toasts.
    pub(crate) fn overlay_layer(name: &str) -> usize {
        let last = THREAD_OVERLAYS.len();
        let part = THREAD_OVERLAYS.iter().position(|part| *part == name);
        part.unwrap_or(if name == "ui" { last + 1 } else { last })
    }

    pub(crate) fn shows_overlay(&self, name: &str) -> bool {
        if THREAD_OVERLAYS.contains(&name) && self.is_elsewhere() {
            return false;
        }
        match &self.window {
            Some(_) if MAIN_OVERLAYS.contains(&name) => false,
            None if MAIN_OVERLAYS.contains(&name) => true,
            window => OWN_OVERLAYS.contains(&name) || *window == self.front,
        }
    }

    /// Sends a command of the whole app to the main window. Returns whether it was one.
    pub(crate) fn sent_to_main(&mut self, id: &str, tx: &mut Tx) -> bool {
        let command = MAIN_COMMANDS.iter().find(|command| **command == id);
        let (Some(_), Some(id), Some(handle)) = (&self.window, command, self.handle.clone()) else {
            return false;
        };
        handle.update(move |app: &mut App, tx: &mut Tx| {
            app.front = None;
            app.run_command(id, tx);
        });
        tx.focus_window(MAIN);
        true
    }

    /// A window beside the main one stays on its page. Another page shows in the window that has
    /// it, or else in the main window, which comes to the front.
    fn go_elsewhere(&mut self, tx: &mut Tx, route: &Route) {
        if self.route == *route {
            return;
        }
        if let Some(key) = self.window_of(route) {
            tx.focus_window(&**key);
            return;
        }
        let (Some(handle), route) = (self.handle.clone(), route.clone()) else { return };
        handle.update(move |app: &mut App, tx: &mut Tx| {
            app.front = None;
            app.emit(tx, Navigate(route));
        });
        tx.focus_window(MAIN);
    }

    pub(crate) fn tell_everyone<T: 'static>(&mut self, tx: &mut Tx, event: T) {
        if self.window.is_some()
            && let Some(Navigate(route)) = (&event as &dyn Any).downcast_ref()
        {
            return self.go_elsewhere(tx, route);
        }
        if let Some(Navigate(route)) = (&event as &dyn Any).downcast_ref() {
            if route.is_modal() {
                self.modal = Some(route.clone());
                tx.animated();
                return self.emit(tx, ModalChanged(Some(route.clone())));
            }
            self.close_modal(tx);
        }
        let kind = TypeId::of::<T>();
        let shared = self.listeners.get(&kind).is_some_and(|it| it.iter().any(|it| it.per_window));
        if self.windows.is_empty() || !shared || kind == TypeId::of::<Navigate>() {
            return self.tell(tx, kind, &event, false);
        }
        let event: Rc<dyn Any> = Rc::new(event);
        if tx.window_key().is_none_or(|key| key == MAIN) {
            self.within(None, |app| app.tell(tx, kind, &*event, false));
        } else if let Some(handle) = &self.handle {
            // What the main window does about it has to reach the main window.
            self.news.push((kind, Rc::clone(&event)));
            handle.update(|app: &mut App, tx: &mut Tx| {
                app.catch_up(tx);
            });
        }
        let keys: Vec<_> = self.windows.keys().cloned().collect();
        for key in keys {
            let Some(window) = self.windows.get_mut(&key) else { continue };
            window.news.push((kind, Rc::clone(&event)));
            // A covered window may not get a turn for a long time.
            if window.news.len() > MOST_NEWS {
                self.within(Some(&key), |app| app.catch_up(tx));
            }
        }
    }

    /// Runs the listeners of `kind`, or only those every window has.
    fn tell(&mut self, tx: &mut Tx, kind: TypeId, event: &dyn Any, only_window: bool) {
        for listener in self.listeners.get(&kind).cloned().unwrap_or_default() {
            if listener.per_window || !only_window {
                (listener.hear)(self, tx, event);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Draft(&'static str);

    #[test]
    fn each_window_keeps_its_own_page_and_state() {
        let mut app = App::default();
        app.insert_per_window::<Draft>();
        app.get_mut::<Draft>().0 = "main";
        let other: WindowKey = "thread-1".into();
        let own = app.makers.iter().map(|make| make()).collect();
        let window = Window { route: Route::Page("tasks"), own, news: Vec::new() };
        app.windows.insert(other.clone(), window);

        // A window's build runs inside its event turn, so turns nest.
        app.enter_window(Some(&other));
        app.enter_window(Some(&other));
        app.get_mut::<Draft>().0 = "other";
        app.set_front();
        assert!(!app.shows_overlay("sidebar-row"));
        app.leave_window(Some(&other));
        assert_eq!(app.route, Route::Page("tasks"));
        assert_eq!(app.within(None, |app| app.get::<Draft>().0), "main");
        assert_eq!(app.get::<Draft>().0, "other");
        app.leave_window(Some(&other));

        assert!(app.window().is_none() && !app.is_front());
        assert!(app.shows_overlay("sidebar-row"));
        assert_eq!(app.get::<Draft>().0, "main");
        assert_eq!(app.front_route(), &Route::Page("tasks"));
        assert!(!app.is_elsewhere());
        app.route = Route::Page("tasks");
        assert!(app.is_elsewhere());
    }
}
