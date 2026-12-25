//! The settings window: its navigation, search and scope choice around every page, and the pages
//! General, Chat, Threads, Diffs, Labs, About, Archive, Desktop pet, Drift and licences.
//!
//! For the crates that fill the other pages:
//!
//! - [`frame`] draws the heading, the scope sentence and the scroller. A page returns only its
//!   sections, usually `t3_ui::SettingsSection`s in a column.
//! - [`scope::environment`] and [`scope::project`] say whose settings to show. Load again on
//!   [`ScopeChanged`].
//! - Search finds a row by its key, so give each row the id it has in the web app's
//!   `settingsSearch.ts`. [`is_wanted`] tells whether something folded away has to open for it.
//! - [`open_setting`] goes to any setting from anywhere.

mod drafts;
mod frame;
mod index;
mod jump;
mod models;
mod nav;
mod notice;
mod pages;
mod rows;
pub mod scope;
mod scope_menus;
mod sections;
mod wake;

use std::collections::{HashMap, HashSet};

pub use drafts::Drafts;
pub use frame::frame;
pub use jump::{is_wanted, open_setting};
pub use rows::advanced;
use rune::TextEdit;
pub use scope::ScopeChanged;
use t3_core::intent::Navigate;
use t3_core::{App, Route};
use t3_ui::{Toast, toast};

/// What the settings window remembers while the app runs.
#[derive(Default)]
struct Settings {
    selection: scope::Selection,
    query: TextEdit,
    /// The highlighted search result.
    active: usize,
    /// The narrow layout's search, opened over the page.
    search_open: bool,
    /// Where closing settings goes back to.
    back: Option<Route>,
    offsets: HashMap<&'static str, f32>,
    jump: Option<jump::Jump>,
    mark: Option<jump::Mark>,
    /// The row being opened, once the page has it.
    seen: std::cell::Cell<Option<&'static str>>,
    marks: u32,
    /// Advanced groups the person opened.
    unfolded: HashSet<&'static str>,
    /// Text being typed into a field, by the field's key, until it is saved.
    drafts: Drafts,
}

pub fn register(app: &mut App) {
    app.insert(Settings::default());
    scope::register(app);
    models::register(app);
    pages::register(app);
    app.on::<Navigate>(|app, tx, Navigate(route)| frame::arrive(app, tx, route));
    app.on::<t3_prefs::SaveFailed>(|app, tx, failed| {
        let title = t3_prefs::t(app, "Setting not saved", &[]);
        let failed = Toast::error(title).key("setting-not-saved").description(&failed.message);
        toast(app, tx, failed);
    });
}
