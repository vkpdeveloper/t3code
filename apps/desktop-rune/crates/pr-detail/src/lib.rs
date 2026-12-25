//! Pull request detail, activity, checks, merge actions.
//!
//! [`panel`] shows one pull request by its address, on the pull requests page and in the right
//! panel. It loads when it appears and follows the server while it is open.

mod actions;
mod forge;
mod handoff;
mod link;
mod logic;
mod picks;
mod prompt;
mod state;
mod talk;
mod view;
mod wire;

use rune::{Cx, El, Tx};
use t3_core::{App, EnvironmentId};
use t3_pr_code::{ShowCode, ShowGuide};

use crate::state::{Key, Tab};
pub use link::{dialog as link_dialog, open as open_link_dialog};

/// Emitted on the pull requests page when another part of a stack is chosen there. Beside a
/// thread the right panel opens it instead.
pub struct ShowPullRequest {
    pub environment: EnvironmentId,
    pub url: String,
}

/// Call it after `t3_pr_code::register`, which learns here how to start a thread.
pub fn register(app: &mut App) {
    state::register(app);
    app.insert_per_window::<link::Linking>();
    app.on::<ShowCode>(|app, tx, ShowCode { environment, url }| {
        state::show_tab(app, tx, &Key::new(environment, url), Tab::Code);
    });
    app.on::<ShowGuide>(|app, tx, ShowGuide { environment, url }| {
        state::show_tab(app, tx, &Key::new(environment, url), Tab::Guide);
    });
    app.command("pullRequest.copyNumber", |app, tx| {
        if let Some(key) = state::front(app) {
            view::copy_number(app, tx, &key);
        }
    });
    t3_pr_code::on_hand_off(app, |app, tx, environment, url, task| {
        let key = Key::new(environment, url);
        handoff::check_out(app, tx, &key, handoff::Checkout::Worktree, Some(task));
    });
}

/// One pull request, filling its parent.
pub fn panel(app: &App, cx: &mut Cx<App>, environment: &EnvironmentId, url: &str) -> El {
    view::panel(app, cx, environment, url)
}

/// A pull request as the server would describe it, for scenes without one.
#[doc(hidden)]
pub fn seed(
    app: &mut App,
    environment: &EnvironmentId,
    url: &str,
    [detail, activity, stack, threads]: [serde_json::Value; 4],
) {
    state::seed(app, &Key::new(environment, url), detail, activity, stack, threads);
}

/// The first page of artifacts, with one of them open. Its HTML is what `list` says it is.
#[doc(hidden)]
pub fn seed_artifacts(
    app: &mut App,
    environment: &EnvironmentId,
    url: &str,
    list: serde_json::Value,
    open: Option<u64>,
) {
    state::seed_artifacts(app, &Key::new(environment, url), list, open);
}

/// What pressing the tab at `index` of Summary, Guide, Timeline, Code and Artifacts does.
#[doc(hidden)]
pub fn show(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, url: &str, index: usize) {
    let tab = [Tab::Summary, Tab::Guide, Tab::Timeline, Tab::Code, Tab::Artifacts][index];
    state::show_tab(app, tx, &Key::new(environment, url), tab);
}
