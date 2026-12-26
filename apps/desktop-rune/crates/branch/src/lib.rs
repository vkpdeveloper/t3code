//! Where a thread works: its project, machine, checkout and branch.
//!
//! A new thread has no record on the server, so its choice lives here until the first message:
//!
//! ```ignore
//! begin_draft(app, tx, &thread, project);          // whoever makes the thread's id
//! toolbar(app, cx, &thread);                       // under the composer
//! match workspace(app, &thread) {                  // on send
//!     Ok(workspace) => launch_thread(app, tx, &env, NewThread { workspace, .. }, done),
//!     Err(why) => show(why),
//! };
//! ```
//!
//! The draft ends by itself once the thread has started. Call [`end_draft`] when it is thrown away.

mod actions;
mod checkout;
mod draft;
mod logic;
mod picker;
mod place;
mod pull_request;
mod repositories;
mod rows;
mod toolbar;

use std::collections::{HashMap, HashSet};

use t3_core::{App, EnvironmentId, ThreadRef, intent};
use t3_store::{Id, ShellChanged};

pub use draft::{
    Balancing, Draft, DraftMoved, Machine, Mode, PullRequestCheckout, balance_draft,
    balanced_machines, begin_draft, draft, end_draft, is_finding_base, is_same_repository,
    keep_machine_while, launches, move_draft, show_balancing, start_beside, workspace,
};
pub use place::project_folder;
pub use pull_request::open_pull_request_checkout;
pub use toolbar::toolbar;

#[derive(Default)]
pub(crate) struct Branches {
    pub drafts: HashMap<ThreadRef, Draft>,
    pub checkouts: HashMap<(EnvironmentId, String), checkout::Checkout>,
    pub repositories: HashMap<(EnvironmentId, Id), Vec<repositories::Repository>>,
    /// Branches shown before the checkout reports them.
    pub holds: HashMap<ThreadRef, actions::Hold>,
    /// The latest pick of each thread. An older one still being confirmed gives way.
    pub picks: HashMap<ThreadRef, u64>,
    /// The pick of "No project" that waits for its folder. Any newer pick takes its place.
    pub making_scratch: Option<u64>,
    pub tickets: u64,
    /// Drafts whose base branch is being looked for on the machine they moved to.
    pub carrying: HashSet<ThreadRef>,
    pub balancing: HashMap<ThreadRef, Balancing>,
    pub keeps_machine: Option<fn(&App, &ThreadRef) -> bool>,
    pub picker: picker::Picker,
    /// The thread whose toolbar is drawn. The home page has no thread in its route.
    pub shown: Option<ThreadRef>,
    pub repository_filter: rune::TextEdit,
    pub base_branch: rune::TextEdit,
    pub dialog: Option<pull_request::Checkout>,
}

impl Branches {
    pub fn ticket(&mut self) -> u64 {
        self.tickets += 1;
        self.tickets
    }
}

/// A project's folder has its repository now, so what was known of it is out of date.
pub fn cloned(app: &mut App, environment: &EnvironmentId, project: &t3_store::Id) {
    let project = app.get::<t3_store::Store>().project(environment, project);
    if let Some(folder) = project.map(|it| it.workspace_root.clone()) {
        checkout::reload(app, environment, &folder);
    }
}

pub fn register(app: &mut App) {
    let drafts = draft::saved(app);
    app.insert(Branches { drafts, ..Branches::default() });
    app.on::<intent::Connected>(|app, _, intent::Connected(environment)| {
        checkout::reconnected(app, environment);
    });
    app.on::<ShellChanged>(|app, tx, ShellChanged(environment)| {
        draft::retire(app, tx, environment);
        actions::prune_holds(app);
    });
    app.command("composer.workspace", |app, tx| picker::open(app, tx, picker::Column::Project));
    app.command("composer.branch", |app, tx| picker::open(app, tx, picker::Column::Branch));
    app.command("composer.host", |app, tx| picker::open(app, tx, picker::Column::Machine));
    app.command("composer.toggleWorktree", actions::toggle_worktree);
    app.command("composer.previousWorktree", actions::use_previous_worktree);
}
