//! What the three pages share: which servers there are, starting and stopping with the page, and
//! the clock behind "5m ago".

use std::cell::Cell;
use std::time::Duration;

use rune::{Cx, El, ScrollSpec, Tx, col, row, text};
use t3_core::{App, Environment, EnvironmentId, RpcError};
use t3_prefs::server;
use t3_store::Store;
use t3_ui::{Button, ButtonKind, ButtonSize, MenuItem, Toast, after, font, menu, toast};

/// Every server the app knows, this machine's first, then by name.
pub fn environments(app: &App) -> Vec<(&EnvironmentId, &Environment)> {
    let primary = server::primary_environment(app);
    let mut all: Vec<_> = app.environments.iter().collect();
    all.sort_by_key(|(id, environment)| {
        (primary.as_ref() != Some(*id), environment.label.to_lowercase(), (*id).clone())
    });
    all
}

pub fn is_connected(app: &App, environment: &str) -> bool {
    let stale = app.try_get::<Store>().and_then(|store| store.shell(environment));
    app.environments.contains_key(environment) && !stale.is_some_and(|shell| shell.is_stale())
}

pub fn environment_label(app: &App, environment: &str) -> String {
    app.environments.get(environment).map_or_else(String::new, |found| found.label.clone())
}

pub fn machine_kind<'a>(app: &'a App, environment: &str) -> &'a str {
    let config = server::config(app, environment);
    let chosen = config.and_then(|config| config.get("settings")?["environmentIcon"].as_str());
    let found = || config?.get("environment")?["platform"]["machine"].as_str();
    chosen.or_else(found).unwrap_or("server")
}

/// Whether something a page needs once per visit has been started.
#[derive(Default)]
pub struct Visit(Cell<bool>);

impl Visit {
    /// Runs `start` after this frame, the first time the page is drawn.
    pub fn begin(&self, app: &App, start: fn(&mut App, &mut Tx)) {
        if !self.0.replace(true)
            && let Some(handle) = &app.handle
        {
            handle.update(start);
        }
    }

    pub fn is_on(&self) -> bool {
        self.0.get()
    }

    pub fn end(&self) {
        self.0.set(false);
    }
}

/// Redraws a page that shows how long ago things were, for as long as it is on screen: drawing it
/// asks for the next tick.
#[derive(Default)]
pub struct Clock(Cell<bool>);

impl Clock {
    pub fn tick(&self, app: &App, delay: Duration, of: fn(&App) -> &Clock) {
        if !self.0.replace(true) {
            after(app, delay, move |app, _| of(app).0.set(false));
        }
    }
}

pub fn failed(app: &mut App, tx: &mut Tx, title: String, error: &RpcError) {
    toast(app, tx, Toast::error(title).description(error.to_string()));
}

/// The bar at the top of a page, with what `content` puts in it.
pub fn page_header(app: &App, cx: &Cx<App>, title: &str) -> El {
    let bar = row()
        .w_full()
        .h(52.0)
        .gap(10.0)
        .items_center()
        .child(text(title).font(font::HEADING).color(app.colors.text).role("heading"));
    t3_sidebar_chrome::fit_bar(app, cx, "page-header", [20.0; 2], bar)
}

/// A quiet button that names what is picked and opens the choices, each an id and a name.
pub fn picker(
    app: &App,
    label: String,
    lead: Option<El>,
    now: &str,
    options: Vec<(String, String)>,
    pick: impl Fn(&mut App, &mut Tx, &str) + Clone + 'static,
) -> El {
    let shown = options.iter().find(|(id, _)| id == now).map_or(&label, |(_, name)| name);
    let mut trigger = Button::new(shown.clone())
        .key(format!("pick-{label}"))
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .chevron();
    if let Some(lead) = lead {
        trigger = trigger.lead_el(lead);
    }
    let trigger = trigger.build(app).max_w(224.0).label(format!("{label}: {shown}"));
    menu(app, &format!("pick-menu-{label}"), trigger, |menu| {
        menu.label(label.clone()).items(options.iter().map(|(id, name)| {
            let (picked, pick) = (id.clone(), pick.clone());
            MenuItem::new(name.clone())
                .key(id)
                .radio(id == now)
                .on_select(move |app: &mut App, tx: &mut Tx| pick(app, tx, &picked))
        }))
    })
}

/// A column that fills what is left and scrolls.
pub fn scroller(key: &str) -> El {
    col().key(key.to_owned()).w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default())
}
