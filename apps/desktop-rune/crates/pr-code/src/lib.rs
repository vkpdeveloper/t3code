//! Pull request diff, review comments and guide.
//!
//! The pull request page shows [`tab`] for its code, [`guide_tab`] for its guide, and puts
//! [`review_button`] over whichever is open. All three read the same state, kept per environment
//! and address, and load what they need when they appear.

mod act;
mod compose;
mod drafts;
mod folds;
mod guide;
mod handoff;
mod load;
mod model;
mod order;
mod patch;
mod reactions;
mod reference;
mod review;
mod state;
mod tab;
mod threads;
mod toolbar;
mod tree;
mod viewed;

use rune::{Cx, El, Tx};
use t3_core::intent::Connected;
use t3_core::{App, EnvironmentId};
use t3_store::ShellChanged;

use crate::state::{Key, PrCode};

pub fn register(app: &mut App) {
    app.insert(PrCode::default());
    app.insert(handoff::Checkout::default());
    app.on::<ShellChanged>(|app, tx, ShellChanged(environment)| {
        load::projects_changed(app, tx, environment, false);
    });
    app.on::<Connected>(|app, tx, Connected(environment)| {
        load::projects_changed(app, tx, environment, true);
    });
}

/// The code tab of a pull request.
pub fn tab(app: &App, cx: &mut Cx<App>, environment: &EnvironmentId, url: &str) -> El {
    tab::view(app, cx, &Key::new(environment, url))
}

/// The guide tab: a tour of the change, or how to get one written.
pub fn guide_tab(app: &App, cx: &mut Cx<App>, environment: &EnvironmentId, url: &str) -> El {
    guide::tab(app, cx, &Key::new(environment, url))
}

/// Whether to offer the guide tab: guides are turned on for this server.
pub fn has_guide_tab(app: &App, environment: &EnvironmentId) -> bool {
    t3_prefs::server::settings(app, environment).review_guides_enabled
}

/// The floating button that opens the comment and review form. Place it over the page's bottom
/// right corner; empty where nothing can be written.
pub fn review_button(app: &App, cx: &mut Cx<App>, environment: &EnvironmentId, url: &str) -> El {
    review::button(app, cx, &Key::new(environment, url))
}

/// Scrolls the code tab to a file, loading more of the diff if it has to.
pub fn reveal_file(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, url: &str, path: &str) {
    let key = Key::new(environment, url);
    let review = app.get_mut::<PrCode>().reviews.entry(key.clone()).or_default();
    review.code.wanted = Some(path.to_owned());
    if state::shape(app, &key).hide_tests && order::is_test(path) {
        state::hide_tests(app, &key, false);
    }
    load::reveal_wanted(app, tx, &key);
}

/// Shows one commit in the code tab, or every commit with `None`.
pub fn select_commit(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    url: &str,
    commit: Option<&str>,
) {
    let key = Key::new(environment, url);
    app.get_mut::<PrCode>().reviews.entry(key.clone()).or_default();
    load::select_commit(app, tx, &key, commit.map(str::to_owned));
}

/// Emitted when something here asks for the code tab, such as "Open in Code" in the guide.
pub struct ShowCode {
    pub environment: EnvironmentId,
    pub url: String,
}

/// Emitted when something here asks for the guide tab, such as the "guide is ready" toast.
pub struct ShowGuide {
    pub environment: EnvironmentId,
    pub url: String,
}

/// Work for an agent: what to ask it, and labelled text to attach.
#[derive(Clone, Debug, Default)]
pub struct Task {
    pub prompt: String,
    pub context: Vec<(String, String)>,
}

/// Opens a thread on the pull request at this address and hands it the task.
pub type HandOff = fn(&mut App, &mut Tx, &EnvironmentId, &str, Task);

/// Says how to start a thread on a pull request when none is open beside it. Until this is
/// called, what needs an agent only shows next to an open thread. Call it after [`register`].
pub fn on_hand_off(app: &mut App, open: HandOff) {
    app.get_mut::<handoff::Checkout>().0 = Some(open);
}

/// Takes a server's answer as if it had just arrived, for scenes without a server. `method` is
/// the one that would have been called, or `diff` for a page of the diff.
#[doc(hidden)]
pub fn feed(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    url: &str,
    method: &str,
    json: serde_json::Value,
) {
    load::feed(app, tx, &Key::new(environment, url), method, json);
}

/// `one` or `many`, whichever fits `count`.
fn counted(app: &App, one: &str, many: &str, count: usize) -> String {
    t3_prefs::t(app, if count == 1 { one } else { many }, &[("count", count.into())])
}
