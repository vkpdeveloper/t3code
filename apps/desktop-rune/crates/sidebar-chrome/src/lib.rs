//! The sidebar around its list: brand and window controls, new thread, page links, search and the
//! project filter above it, notices and the way to settings below it. Also page history, which
//! everything that emits [`Navigate`](t3_core::intent::Navigate) relies on.
//!
//! What the list needs from here:
//!
//! ```ignore
//! let scope = scope(app);
//! if let Some(recent) = recent_searches(app) { return recent } // in place of the list
//! let query = search_query(app);                               // empty when not searching
//! let shown = store.threads().filter(|(env, thread)| scope.contains(env, &thread.project_id));
//! ```
//!
//! Once, in `register`, the list calls [`provide_results`] so arrows and Enter in the search field
//! know what it shows. After it settles, archives or snoozes something it calls [`show_undo`].

mod footer;
mod groups;
mod header;
mod history;
mod host_pressure;
mod pressure_view;
mod provider_updates;
mod scope;
mod scope_menu;
mod search;
mod top_bar;
mod undo;
mod update;

pub use footer::{hidden_links, set_link_hidden};
pub use groups::{Member, ProjectGroup, checkout_key};
pub use history::{can_go_back, can_go_forward, go_back, go_forward};
pub use host_pressure::set_host_pressure;
pub use provider_updates::set_provider_updates;
use rune::{Cx, El, col};
pub use scope::{
    EnvironmentName, Scope, clear_scope, environments, scope, set_environments_hidden,
    set_project_order, set_scope, toggle_scope,
};
pub use scope_menu::group_icon;
pub use search::{
    clear_search, highlighted_result, provide_results, recent_searches, search_query,
};
use t3_core::App;
pub use top_bar::{HEIGHT as TOP_BAR_HEIGHT, content_inset, fit_bar, is_open, toggle};
pub use undo::{UndoAction, show_undo, undo};
pub use update::{AppUpdate, UpdateStage};

pub fn register(app: &mut App) {
    history::register(app);
    top_bar::register(app);
    scope::register(app);
    scope_menu::register(app);
    search::register(app);
    undo::register(app);
    host_pressure::register(app);
    pressure_view::register(app);
    provider_updates::register(app);
    footer::register(app);
}

/// Above the list.
pub fn header(app: &App, cx: &mut Cx<App>) -> El {
    col().w_full().child(top_bar::view(app, cx)).child(header::view(app))
}

/// Below the list.
pub fn footer(app: &App, _cx: &mut Cx<App>) -> El {
    footer::view(app)
}

/// The keys of a command as [`t3_ui::Button::shortcut`] and [`t3_ui::keycaps`] take them.
fn keys(app: &App, command: &str) -> Option<String> {
    Some(t3_prefs::keys::keycaps(app, command).join("+")).filter(|keys| !keys.is_empty())
}
