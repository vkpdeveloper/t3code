//! What every feature crate builds on: the window state, live server access, theme and motion.
//! Features fill [`Slot`]s in the window and keep their own state in [`App`].

mod chat;
pub use chat::{ChatPane, Panes, SideThread};
pub mod demo;
pub mod intent;
pub mod motion;
pub mod session;
pub mod theme;
mod windows;

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use rune::{AppHandle, Cx, El, KeyEvent, Tx, el};
use rune_kit::Kit;
use serde_json::Value;
pub use t3_rpc::{RpcError, StreamEvent, Subscription};
pub use windows::WindowKey;

pub type EnvironmentId = Arc<str>;

/// A place in the window that one feature fills.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    Sidebar,
    Header,
    Timeline,
    Composer,
    RightPanel,
    Terminal,
    Page(&'static str),
    Settings(&'static str),
    /// Drawn above the window, in registration order.
    Overlay(&'static str),
}

/// A thread and the server it lives on.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ThreadRef {
    pub environment: EnvironmentId,
    pub thread: Arc<str>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Route {
    Home,
    Thread(ThreadRef),
    Page(&'static str),
    Settings(&'static str),
}

impl Route {
    /// Whether it opens over the page the person is on, instead of taking its place.
    pub fn is_modal(&self) -> bool {
        matches!(self, Route::Settings(_) | Route::Page("usage" | "wrapped"))
    }
}

pub type View = fn(&App, &mut Cx<App>) -> El;
pub type Command = fn(&mut App, &mut Tx);

type EventHandler = dyn Fn(&mut App, &mut Tx, &dyn Any);

#[derive(Clone)]
struct Listener {
    hear: Rc<EventHandler>,
    /// Other windows hear it too, each for itself.
    per_window: bool,
}

impl Listener {
    fn new<T: 'static>(hear: impl Fn(&mut App, &mut Tx, &T) + 'static) -> Self {
        let hear = Rc::new(move |app: &mut App, tx: &mut Tx, event: &dyn Any| {
            if let Some(event) = event.downcast_ref() {
                hear(app, tx, event);
            }
        });
        Self { hear, per_window: false }
    }
}

pub struct Environment {
    pub label: String,
    pub http_base: String,
    /// For the server's HTTP routes, sent as a bearer token.
    pub access_token: String,
    pub client: t3_rpc::Client,
}

/// The headers for one request: environment, method and address.
pub type Sign = fn(&App, &str, &str, &str) -> Vec<(&'static str, String)>;

pub struct App {
    pub kit: Kit,
    pub colors: theme::Colors,
    pub route: Route,
    /// The page open over `route` in the main window. Change it with [`intent::Navigate`].
    pub modal: Option<Route>,
    pub environments: HashMap<EnvironmentId, Environment>,
    pub handle: Option<AppHandle<App>>,
    /// Set by the feature that owns keyboard shortcuts. Returns whether it used the key.
    pub on_key: Option<fn(&mut App, &KeyEvent, &mut Tx) -> bool>,
    /// Set by the feature that signs requests to environments that refuse a bearer token.
    pub sign: Option<Sign>,
    views: Vec<(Slot, View)>,
    states: HashMap<TypeId, Box<dyn Any>>,
    commands: HashMap<&'static str, Command>,
    listeners: HashMap<TypeId, Vec<Listener>>,
    popups: RefCell<Vec<El>>,
    /// The state each window has its own of, as this window has it.
    own: windows::States,
    makers: Vec<windows::MakeState>,
    window: Option<WindowKey>,
    windows: HashMap<WindowKey, windows::Window>,
    front: Option<WindowKey>,
    /// What the main window has yet to hear from the others.
    news: windows::News,
    turns: usize,
}

impl Default for App {
    fn default() -> Self {
        Self {
            kit: theme::midnight(),
            colors: theme::colors(),
            route: Route::Home,
            modal: None,
            environments: HashMap::new(),
            handle: None,
            on_key: None,
            sign: None,
            views: Vec::new(),
            states: HashMap::new(),
            commands: HashMap::new(),
            listeners: HashMap::new(),
            popups: RefCell::default(),
            own: HashMap::new(),
            makers: Vec::new(),
            window: None,
            windows: HashMap::new(),
            front: None,
            news: Vec::new(),
            turns: 0,
        }
    }
}

impl App {
    /// Adds a feature's state. Call once per type while the app is being built.
    pub fn insert<T: 'static>(&mut self, state: T) {
        self.states.insert(TypeId::of::<T>(), Box::new(state));
    }

    /// Panics if the feature was never registered, which is a wiring mistake.
    #[track_caller]
    pub fn get<T: 'static>(&self) -> &T {
        self.try_get().unwrap_or_else(|| missing::<T>())
    }

    #[track_caller]
    pub fn get_mut<T: 'static>(&mut self) -> &mut T {
        let kind = TypeId::of::<T>();
        self.states
            .get_mut(&kind)
            .or_else(|| self.own.get_mut(&kind))
            .and_then(|state| state.downcast_mut())
            .unwrap_or_else(|| missing::<T>())
    }

    pub fn try_get<T: 'static>(&self) -> Option<&T> {
        let kind = TypeId::of::<T>();
        self.states.get(&kind).or_else(|| self.own.get(&kind))?.downcast_ref()
    }

    pub fn fill(&mut self, slot: Slot, view: View) {
        self.views.push((slot, view));
    }

    pub fn slot(&self, slot: &Slot, cx: &mut Cx<App>) -> Option<El> {
        let view = self.views.iter().find(|(s, _)| s == slot)?.1;
        Some(view(self, cx))
    }

    /// Hands kit popups their layer: `app.popups(|layer| menu.build(&app.kit, layer))`. The window
    /// collects them once per frame, so never build a popup inside `rune::memo`.
    pub fn popups<R>(&self, build: impl FnOnce(&mut Vec<El>) -> R) -> R {
        let mut layer = Vec::new();
        let built = build(&mut layer);
        self.popups.borrow_mut().append(&mut layer);
        built
    }

    /// Puts overlays and popups above the window body. Confirmations and toasts can come from any
    /// other overlay, so the `ui` one goes last.
    pub fn compose(&self, body: El, cx: &mut Cx<App>) -> El {
        let shown = |(slot, view): &(Slot, View)| match slot {
            Slot::Overlay(name) if self.shows_overlay(name) => {
                Some((App::overlay_layer(name), *view))
            }
            _ => None,
        };
        let mut overlays: Vec<_> = self.views.iter().filter_map(shown).collect();
        overlays.sort_by_key(|(layer, _)| *layer);
        let body = overlays.into_iter().fold(body, |body, (_, view)| body.child(view(self, cx)));
        // Rune sends input to stacked dialogs and menus by memory slot, not by what is on top,
        // unless a paint order changes something. The second one is what this moves past.
        let body = body.child(el().child(el().paint_order(1)).child(el()));
        rune_kit::root(body, self.popups.take())
    }

    /// Names an action so shortcuts, menus and the command palette can all run it. Ids are the
    /// ones in `packages/contracts/src/keybindings.ts`.
    pub fn command(&mut self, id: &'static str, run: Command) {
        self.commands.insert(id, run);
    }

    /// Returns false when no feature provides the command.
    pub fn run_command(&mut self, id: &str, tx: &mut Tx) -> bool {
        if self.sent_to_main(id, tx) {
            return true;
        }
        let Some(run) = self.commands.get(id).copied() else {
            return false;
        };
        run(self, tx);
        true
    }

    pub fn has_command(&self, id: &str) -> bool {
        self.commands.contains_key(id)
    }

    /// Hears every [`App::emit`] of `T`. The shared ones are in [`intent`].
    pub fn on<T: 'static>(&mut self, hear: impl Fn(&mut App, &mut Tx, &T) + 'static) {
        self.listeners.entry(TypeId::of::<T>()).or_default().push(Listener::new(hear));
    }

    /// Whether `route` is on screen, as the page or as the one open over it.
    pub fn shows(&self, route: &Route) -> bool {
        self.route == *route || self.modal.as_ref() == Some(route)
    }

    /// Goes back to the page under the one that is open over it.
    pub fn close_modal(&mut self, tx: &mut Tx) {
        if self.modal.take().is_some() {
            tx.animated();
            self.emit(tx, intent::ModalChanged(None));
        }
    }

    pub fn emit<T: 'static>(&mut self, tx: &mut Tx, event: T) {
        self.tell_everyone(tx, event);
    }

    /// Calls a server method; `reply` runs on the UI thread. An absent environment is a disconnect.
    pub fn call(
        &self,
        environment: &str,
        method: &str,
        payload: Value,
        reply: impl FnOnce(&mut App, &mut Tx, Result<Value, RpcError>) + Send + 'static,
    ) {
        let Some(handle) = self.handle.clone() else { return };
        let window = self.window.clone();
        let finish = move |result| {
            handle.update(move |app: &mut App, tx: &mut Tx| {
                app.within(window.as_ref(), |app| reply(app, tx, result));
            });
        };
        match self.environments.get(environment) {
            Some(environment) => environment.client.call(method, payload, finish),
            None => finish(Err(RpcError::Disconnected("the connection is closed".into()))),
        }
    }

    /// Follows a server stream on the UI thread until the subscription is dropped.
    pub fn subscribe(
        &self,
        environment: &str,
        method: &str,
        payload: Value,
        on: impl Fn(&mut App, &mut Tx, StreamEvent) + Send + Sync + 'static,
    ) -> Option<Subscription> {
        let client = &self.environments.get(environment)?.client;
        let handle = self.handle.clone()?;
        let on = Arc::new(on);
        let window = self.window.clone();
        Some(client.subscribe(method, payload, move |event| {
            let (on, window) = (Arc::clone(&on), window.clone());
            handle.update(move |app: &mut App, tx: &mut Tx| {
                app.within(window.as_ref(), |app| on(app, tx, event));
            });
        }))
    }
}

#[track_caller]
fn missing<T>() -> ! {
    panic!("{} was not registered with App::insert", std::any::type_name::<T>())
}
