//! Browsing pull requests across every connected server.
//!
//! The page fills [`PAGE`]; [`open`] shows one pull request on it.

mod actions;
mod changes;
mod facets;
mod filters;
mod header;
mod hosts;
mod load;
mod merge;
mod model;
mod order;
mod page;
mod prefs;
mod query;
mod read;
mod row;
mod state;
mod states;
mod views;

use rune::Tx;
use t3_core::intent::{Connected, Disconnected, Navigate};
use t3_core::{App, EnvironmentId, Route, Slot};
use t3_pr_detail::ShowPullRequest;
use t3_store::ShellChanged;

pub const PAGE: &str = "pull-requests";

pub fn register(app: &mut App) {
    let list = state::PrList::load(app);
    app.insert(list);
    app.fill(Slot::Page(PAGE), page::view);
    t3_images::register(app);
    app.on::<Navigate>(|app, tx, to| match to.0 {
        Route::Page(PAGE) => {
            load::show(app, tx);
            tx.focus_when_shown(page::LIST, false);
        }
        _ => load::hide(app),
    });
    app.on::<Connected>(|app, tx, id| load::connected(app, tx, &id.0));
    app.on::<Disconnected>(|app, tx, id| load::disconnected(app, tx, &id.0));
    app.on::<ShowPullRequest>(|app, tx, show| {
        if app.route == Route::Page(PAGE) {
            actions::select(app, tx, &show.environment, &show.url);
        }
    });
    // Projects decide which server is asked about which repository.
    app.on::<ShellChanged>(|app, tx, _| load::shell_changed(app, tx));
}

/// Goes to the page with this pull request open beside the list.
pub fn open(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, url: &str) {
    app.emit(tx, Navigate(Route::Page(PAGE)));
    actions::select(app, tx, environment, url);
}
