//! What the buttons, reasons and questions say, in the web app's words so its translations apply.

use t3_core::{App, RpcError};
use t3_prefs::{t, t_in};

use crate::hosts::term;
use crate::logic::{Action, Block, NoNewBranch, Step};
use crate::progress::{Doing, Failure};
use crate::status::Status;

/// Commit and Push are also nouns elsewhere, so the web app marks these as verbs.
fn verb(app: &App, word: &str) -> String {
    t_in(app, "verb, git action", word, &[])
}

pub(crate) fn term_of(status: Option<&Status>) -> &'static str {
    term(status.and_then(Status::provider))
}

pub(crate) fn step(app: &App, step: Step, term: &str) -> String {
    let named = |source: &str| t(app, source, &[("term", term.into())]);
    match step {
        Step::Commit => verb(app, "Commit"),
        Step::Push => verb(app, "Push"),
        Step::CommitPush => t!(app, "Commit & push"),
        Step::CommitPushPr => {
            named("Commit, push & {term, select, mr {MR} cr {change request} other {PR}}")
        }
        Step::PushPr => {
            named("Push & create {term, select, mr {MR} cr {change request} other {PR}}")
        }
        Step::CreatePr => named("Create {term, select, mr {MR} cr {change request} other {PR}}"),
        Step::ViewPr => {
            let short = match term {
                "mr" => "MR",
                "cr" => "change request",
                _ => "PR",
            };
            t!(app, "View {shortLabel}", shortLabel = short)
        }
        Step::Pull => t!(app, "Pull"),
        Step::Publish => t!(app, "Publish repository"),
        Step::Sync => t!(app, "Sync ref"),
    }
}

/// Why the header button is off.
pub(crate) fn main_block(app: &App, block: Block, term: &str) -> String {
    match block {
        Block::Detached => t!(
            app,
            "Create and checkout a ref before pushing or opening a {term, select, \
             mr {merge request} cr {change request} other {pull request}}.",
            term = term
        ),
        Block::Diverged => t!(app, "Branch has diverged from upstream. Rebase/merge first."),
        Block::NothingAhead => t!(app, "No local commits to push."),
        Block::UpToDate => t!(app, "Branch is up to date. No action needed."),
        block => menu_block(app, Step::Commit, block, term),
    }
}

/// Why a menu item is off.
pub(crate) fn menu_block(app: &App, step: Step, block: Block, term: &str) -> String {
    let named = |source: &str| t(app, source, &[("term", term.into())]);
    match (step, block) {
        (_, Block::Busy) => t!(app, "Git action in progress."),
        (_, Block::NoStatus) => t!(app, "Git status is unavailable."),
        (Step::Push, Block::Detached) => {
            t!(app, "Detached HEAD: check out a branch before pushing.")
        }
        (Step::Push, Block::Behind) => {
            t!(app, "Branch is behind upstream. Pull/rebase before pushing.")
        }
        (Step::Push, Block::NothingAhead) => t!(app, "No local commits to push."),
        (Step::CreatePr, Block::Detached) => named(
            "Detached HEAD: check out a branch before creating a {term, select, \
             mr {merge request} cr {change request} other {pull request}}.",
        ),
        (Step::CreatePr, Block::NothingAhead) => named(
            "No local commits to include in a {term, select, \
             mr {merge request} cr {change request} other {pull request}}.",
        ),
        (Step::CreatePr, Block::Behind) => named(
            "Branch is behind upstream. Pull/rebase before creating a {term, select, \
             mr {merge request} cr {change request} other {pull request}}.",
        ),
        _ => t!(app, "Worktree is clean. Make changes before committing."),
    }
}

pub(crate) fn notice(app: &App, block: Block, term: &str) -> String {
    match block {
        Block::Detached => t!(
            app,
            "Detached HEAD: create and check out a branch to enable push and {term, select, \
             mr {merge request} cr {change request} other {pull request}} actions.",
            term = term
        ),
        _ => t!(app, "Behind upstream. Pull/rebase first."),
    }
}

pub(crate) struct Question {
    pub title: String,
    pub body: String,
    pub go: String,
}

/// The question before an action pushes to the default branch.
pub(crate) fn question(
    app: &App,
    action: Action,
    commits: bool,
    branch: &str,
    term: &str,
) -> Question {
    let say = |source: &str| t(app, source, &[("branch", branch.into()), ("term", term.into())]);
    let creates_pr = matches!(action, Action::CreatePr | Action::CommitPushPr);
    let [title, body, go] = match (creates_pr, commits) {
        (false, true) => [
            "Commit & push to default ref?",
            "This action will commit and push changes on \"{branch}\". You can continue on this \
             ref or create a feature ref and run the same action there.",
            "Commit & push to {branch}",
        ],
        (false, false) => [
            "Push to default ref?",
            "This action will push local commits on \"{branch}\". You can continue on this ref or \
             create a feature ref and run the same action there.",
            "Push to {branch}",
        ],
        (true, true) => [
            "Commit, push & create {term, select, mr {MR} cr {change request} other {PR}} from \
             default ref?",
            "This action will commit, push, and create a {term, select, mr {merge request} \
             cr {change request} other {pull request}} on \"{branch}\". You can continue on this \
             ref or create a feature ref and run the same action there.",
            "Commit, push & create {term, select, mr {MR} cr {change request} other {PR}}",
        ],
        (true, false) => [
            "Push & create {term, select, mr {MR} cr {change request} other {PR}} from default \
             ref?",
            "This action will push local commits and create a {term, select, mr {merge request} \
             cr {change request} other {pull request}} on \"{branch}\". You can continue on this \
             ref or create a feature ref and run the same action there.",
            "Push & create {term, select, mr {MR} cr {change request} other {PR}}",
        ],
    };
    Question { title: say(title), body: say(body), go: say(go) }
}

pub(crate) fn no_new_branch(app: &App, reason: NoNewBranch, branch: &str) -> String {
    match reason {
        NoNewBranch::NothingToCommit => t!(
            app,
            "There are no changes to commit, so a feature branch can't be named. Create a branch \
             yourself or continue on {branch}.",
            branch = branch
        ),
        NoNewBranch::ActionDoesNotCommit => t!(
            app,
            "This action doesn't commit your changes, so a feature branch can't be named. Create \
             a branch yourself or continue on {branch}.",
            branch = branch
        ),
    }
}

/// The server's own phase labels are shown as they come.
pub(crate) fn doing(app: &App, doing: &Doing) -> String {
    match doing {
        Doing::Starting => t!(app, "Starting source control action..."),
        Doing::Phase(label) => (*label).to_owned(),
        Doing::Hook(hook) => t!(app, "Running {hook}...", hook = *hook),
    }
}

pub(crate) fn failure(app: &App, action: Action, failure: &Failure) -> String {
    match &failure.phase {
        Some(phase) => t!(
            app,
            "Source control action '{action}' failed during {phase}.",
            action = action.wire(),
            phase = phase.as_str()
        ),
        None => t!(
            app,
            "Source control action '{action}' failed during execution.",
            action = action.wire()
        ),
    }
}

/// What the server said went wrong. Its errors carry their words in `detail`; the message the web
/// app composes from them is not sent.
pub(crate) fn error(app: &App, error: &RpcError) -> String {
    let (RpcError::Failed(value) | RpcError::Defect(value)) = error else {
        return error.to_string();
    };
    let word = |name: &str| value[name].as_str().filter(|it| !it.trim().is_empty());
    match (word("detail"), word("message"), word("reason")) {
        (Some(detail), _, Some(reason)) if value["_tag"] == "GitCommandError" => {
            format!("{detail} ({reason})")
        }
        (Some(detail), None, _) => detail.to_owned(),
        (_, Some(message), _) => message.to_owned(),
        _ => t!(app, "An error occurred."),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn hosts_keep_their_own_words() {
        let app = App::default();
        assert_eq!(step(&app, Step::CommitPushPr, term(Some("gitlab"))), "Commit, push & MR");
        assert_eq!(step(&app, Step::PushPr, term(Some("github"))), "Push & create PR");
        assert_eq!(step(&app, Step::CreatePr, term(Some("unknown"))), "Create change request");
        assert_eq!(step(&app, Step::ViewPr, term(None)), "View PR");
        assert_eq!(
            menu_block(&app, Step::CreatePr, Block::Behind, term(Some("gitlab"))),
            "Branch is behind upstream. Pull/rebase before creating a merge request."
        );
        let asked = question(&app, Action::CommitPushPr, true, "main", "pr");
        assert_eq!(asked.title, "Commit, push & create PR from default ref?");
        assert_eq!(
            asked.body,
            "This action will commit, push, and create a pull request on \"main\". You can \
             continue on this ref or create a feature ref and run the same action there."
        );
        let asked = question(&app, Action::Push, false, "main", "pr");
        assert_eq!(
            (asked.title.as_str(), asked.go.as_str()),
            ("Push to default ref?", "Push to main")
        );
    }

    #[test]
    fn server_errors_lose_their_plumbing() {
        let app = App::default();
        let git = json!({ "_tag": "GitCommandError", "operation": "push", "cwd": "/x",
            "detail": "Push rejected", "reason": "push_rejected_by_remote" });
        let git = error(&app, &RpcError::Failed(git));
        assert_eq!(git, "Push rejected (push_rejected_by_remote)");
        let manager = json!({ "_tag": "GitManagerError", "detail": "HEAD is detached" });
        assert_eq!(error(&app, &RpcError::Failed(manager)), "HEAD is detached");
        assert_eq!(error(&app, &RpcError::Defect(json!({}))), "An error occurred.");
    }
}
