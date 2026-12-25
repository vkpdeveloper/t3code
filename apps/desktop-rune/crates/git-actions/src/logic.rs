//! Which action is offered in which state. Words are in [`crate::words`].

use crate::status::Status;

/// The actions the server runs in one go, named as it names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Commit,
    Push,
    CreatePr,
    CommitPush,
    CommitPushPr,
}

impl Action {
    pub fn wire(self) -> &'static str {
        match self {
            Action::Commit => "commit",
            Action::Push => "push",
            Action::CreatePr => "create_pr",
            Action::CommitPush => "commit_push",
            Action::CommitPushPr => "commit_push_pr",
        }
    }

    pub fn commits(self) -> bool {
        matches!(self, Action::Commit | Action::CommitPush | Action::CommitPushPr)
    }

    /// Creating a pull request is past the point where stopping leaves a clean state.
    pub fn cancellable(self) -> bool {
        matches!(self, Action::Push | Action::CommitPush)
    }
}

/// What the header button says. Several say different things and run the same [`Action`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Commit,
    Push,
    CommitPush,
    CommitPushPr,
    PushPr,
    CreatePr,
    ViewPr,
    Pull,
    Publish,
    /// Ahead and behind at once. Always blocked, as it takes a rebase or a merge.
    Sync,
}

impl Step {
    pub fn action(self) -> Option<Action> {
        match self {
            Step::Commit => Some(Action::Commit),
            Step::Push => Some(Action::Push),
            Step::CommitPush => Some(Action::CommitPush),
            Step::CommitPushPr => Some(Action::CommitPushPr),
            Step::PushPr | Step::CreatePr => Some(Action::CreatePr),
            Step::ViewPr | Step::Pull | Step::Publish | Step::Sync => None,
        }
    }
}

/// Why an action cannot run now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Block {
    Busy,
    NoStatus,
    Detached,
    Clean,
    Behind,
    Diverged,
    NothingAhead,
    UpToDate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Offer {
    pub step: Step,
    pub block: Option<Block>,
}

fn ready(step: Step) -> Offer {
    Offer { step, block: None }
}

fn blocked(step: Step, block: Block) -> Offer {
    Offer { step, block: Some(block) }
}

/// The one action the header button offers.
pub(crate) fn main_offer(status: Option<&Status>, busy: bool) -> Offer {
    if busy {
        return blocked(Step::Commit, Block::Busy);
    }
    let Some(status) = status else { return blocked(Step::Commit, Block::NoStatus) };
    let (local, remote) = (&status.local, &status.remote);
    if local.ref_name.is_none() {
        return blocked(Step::Commit, Block::Detached);
    }
    let on_remote = local.has_primary_remote;
    let (ahead, behind) = (remote.ahead_count > 0, remote.behind_count > 0);
    // Neither an open pull request nor the default branch has a pull request left to create.
    let no_new_pr = status.open_pr().is_some() || local.is_default_ref;

    if local.has_working_tree_changes {
        return ready(match () {
            _ if behind || !on_remote => Step::Commit,
            _ if no_new_pr => Step::CommitPush,
            _ => Step::CommitPushPr,
        });
    }
    if !remote.has_upstream && !on_remote {
        return ready(Step::Publish);
    }
    if remote.has_upstream && ahead && behind {
        return blocked(Step::Sync, Block::Diverged);
    }
    if remote.has_upstream && behind {
        return ready(Step::Pull);
    }
    if ahead {
        return ready(match () {
            _ if !on_remote => Step::Publish,
            _ if no_new_pr => Step::Push,
            _ => Step::PushPr,
        });
    }
    if status.open_pr().is_some() {
        return ready(Step::ViewPr);
    }
    if !remote.has_upstream {
        return blocked(Step::Push, Block::NothingAhead);
    }
    if status.ahead_of_default() > 0 && !local.is_default_ref {
        return ready(if on_remote { Step::CreatePr } else { Step::Publish });
    }
    blocked(Step::Commit, Block::UpToDate)
}

/// Everything the menu lists, with what holds each back.
pub(crate) fn menu_offers(status: Option<&Status>, busy: bool) -> Vec<Offer> {
    let Some(status) = status else { return Vec::new() };
    let (local, remote) = (&status.local, &status.remote);
    let first = |blocks: &[(bool, Block)]| {
        let busy = busy.then_some(Block::Busy);
        busy.or_else(|| blocks.iter().find(|(holds, _)| *holds).map(|(_, block)| *block))
    };
    let detached = (local.ref_name.is_none(), Block::Detached);
    let behind = (remote.behind_count > 0, Block::Behind);

    let clean = (!local.has_working_tree_changes, Block::Clean);
    let mut offers = vec![Offer { step: Step::Commit, block: first(&[clean]) }];
    if !local.has_primary_remote {
        if local.is_repo {
            offers.push(Offer { step: Step::Publish, block: first(&[]) });
        }
        return offers;
    }
    let nothing = (remote.ahead_count == 0, Block::NothingAhead);
    offers.push(Offer { step: Step::Push, block: first(&[detached, behind, nothing]) });
    offers.push(if status.open_pr().is_some() {
        ready(Step::ViewPr)
    } else {
        let nothing = (status.ahead_of_default() == 0, Block::NothingAhead);
        Offer { step: Step::CreatePr, block: first(&[detached, nothing, behind]) }
    });
    offers
}

/// Words at the end of the menu for a state that needs a terminal.
pub(crate) fn menu_notice(status: Option<&Status>) -> Option<Block> {
    let status = status?;
    if status.local.ref_name.is_none() {
        return Some(Block::Detached);
    }
    let only_behind = !status.local.has_working_tree_changes
        && status.remote.behind_count > 0
        && status.remote.ahead_count == 0;
    only_behind.then_some(Block::Behind)
}

/// Whether to ask first, because the action would push to the default branch.
pub(crate) fn asks_first(status: Option<&Status>, action: Action, new_branch: bool) -> bool {
    !new_branch
        && action != Action::Commit
        && status.is_some_and(|it| it.local.is_default_ref && it.local.ref_name.is_some())
}

/// Why the question about the default branch cannot offer a new branch instead. The server names
/// the branch after the commit it makes, so without a commit there is no name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoNewBranch {
    NothingToCommit,
    ActionDoesNotCommit,
}

pub(crate) fn new_branch_block(status: Option<&Status>, action: Action) -> Option<NoNewBranch> {
    if status.is_some_and(|it| !it.local.has_working_tree_changes) {
        return Some(NoNewBranch::NothingToCommit);
    }
    (!action.commits()).then_some(NoNewBranch::ActionDoesNotCommit)
}

/// A new thread's checkout with nothing in it to act on, where the button would only be noise.
pub(crate) fn is_quiet(status: Option<&Status>, busy: bool, has_worked: bool) -> bool {
    let changed = status.is_some_and(|it| it.local.has_working_tree_changes);
    !has_worked && !busy && !changed && main_offer(status, false).block.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::PullRequest;

    /// A pushed topic branch with nothing left to do.
    fn synced() -> Status {
        let mut status = Status::default();
        status.local.is_repo = true;
        status.local.has_primary_remote = true;
        status.local.ref_name = Some("topic".into());
        status.remote.has_upstream = true;
        status
    }

    fn with(change: impl FnOnce(&mut Status)) -> Status {
        let mut status = synced();
        change(&mut status);
        status
    }

    fn pr(state: &str) -> Option<PullRequest> {
        let (title, url) = ("Fix".into(), "https://example.com/pull/7".into());
        Some(PullRequest { number: 7, title, url, state: state.into() })
    }

    fn main(change: impl FnOnce(&mut Status)) -> Offer {
        main_offer(Some(&with(change)), false)
    }

    fn menu(change: impl FnOnce(&mut Status)) -> Vec<(Step, Option<Block>)> {
        let offers = menu_offers(Some(&with(change)), false);
        offers.into_iter().map(|offer| (offer.step, offer.block)).collect()
    }

    #[test]
    fn uncommitted_changes_go_as_far_as_they_can() {
        let dirty = |s: &mut Status| s.local.has_working_tree_changes = true;
        assert_eq!(main(dirty), ready(Step::CommitPushPr));
        assert_eq!(main(|s| (dirty(s), s.remote.pr = pr("open")).1), ready(Step::CommitPush));
        assert_eq!(main(|s| (dirty(s), s.local.is_default_ref = true).1), ready(Step::CommitPush));
        assert_eq!(main(|s| (dirty(s), s.remote.behind_count = 1).1), ready(Step::Commit));
        assert_eq!(main(|s| (dirty(s), s.local.has_primary_remote = false).1), ready(Step::Commit));
        // A merged pull request is over, so the next change opens another.
        assert_eq!(main(|s| (dirty(s), s.remote.pr = pr("merged")).1), ready(Step::CommitPushPr));
    }

    #[test]
    fn local_commits_are_pushed() {
        assert_eq!(main(|s| s.remote.ahead_count = 1), ready(Step::PushPr));
        let with_pr = main(|s| (s.remote.ahead_count, s.remote.pr) = (1, pr("open")));
        assert_eq!(with_pr, ready(Step::Push));
        let on_main = main(|s| (s.remote.ahead_count, s.local.is_default_ref) = (1, true));
        assert_eq!(on_main, ready(Step::Push));
    }

    #[test]
    fn a_branch_without_upstream() {
        assert_eq!(
            main(|s| s.remote.has_upstream = false),
            blocked(Step::Push, Block::NothingAhead)
        );
        let ahead = main(|s| (s.remote.has_upstream, s.remote.ahead_count) = (false, 2));
        assert_eq!(ahead, ready(Step::PushPr));
        let on_main = main(|s| {
            (s.remote.has_upstream, s.remote.ahead_count) = (false, 2);
            s.local.is_default_ref = true;
        });
        assert_eq!(on_main, ready(Step::Push));
        let with_pr = main(|s| (s.remote.has_upstream, s.remote.pr) = (false, pr("open")));
        assert_eq!(with_pr, ready(Step::ViewPr));
    }

    #[test]
    fn a_checkout_without_remote_is_published() {
        let local = main(|s| (s.remote.has_upstream, s.local.has_primary_remote) = (false, false));
        assert_eq!(local, ready(Step::Publish));
        // It can track another local branch and still have nowhere to push.
        let tracking = main(|s| {
            (s.local.has_primary_remote, s.remote.ahead_count) = (false, 1);
        });
        assert_eq!(tracking, ready(Step::Publish));
        assert_eq!(
            menu(|s| s.local.has_primary_remote = false),
            [(Step::Commit, Some(Block::Clean)), (Step::Publish, None)]
        );
    }

    #[test]
    fn behind_pulls_and_diverged_stops() {
        assert_eq!(main(|s| s.remote.behind_count = 1), ready(Step::Pull));
        let both = main(|s| (s.remote.behind_count, s.remote.ahead_count) = (1, 1));
        assert_eq!(both, blocked(Step::Sync, Block::Diverged));
    }

    #[test]
    fn a_pushed_branch_gets_a_pull_request_then_shows_it() {
        assert_eq!(main(|s| s.remote.ahead_of_default_count = Some(1)), ready(Step::CreatePr));
        let open = main(|s| (s.remote.ahead_of_default_count, s.remote.pr) = (Some(1), pr("open")));
        assert_eq!(open, ready(Step::ViewPr));
        let on_main =
            main(|s| (s.remote.ahead_of_default_count, s.local.is_default_ref) = (Some(1), true));
        assert_eq!(on_main, blocked(Step::Commit, Block::UpToDate));
        assert_eq!(main(|_| {}), blocked(Step::Commit, Block::UpToDate));
    }

    #[test]
    fn nothing_runs_while_busy_detached_or_unknown() {
        let status = with(|s| s.local.has_working_tree_changes = true);
        assert_eq!(main_offer(Some(&status), true).block, Some(Block::Busy));
        assert_eq!(main_offer(None, false).block, Some(Block::NoStatus));
        assert_eq!(main(|s| s.local.ref_name = None).block, Some(Block::Detached));
        assert!(menu_offers(None, false).is_empty());
        let busy = menu_offers(Some(&status), true);
        assert!(busy.iter().all(|offer| offer.block == Some(Block::Busy)));
    }

    #[test]
    fn the_menu_says_what_holds_each_item_back() {
        use Block::*;
        let items =
            |commit, push, pr| [(Step::Commit, commit), (Step::Push, push), (Step::CreatePr, pr)];
        assert_eq!(menu(|_| {}), items(Some(Clean), Some(NothingAhead), Some(NothingAhead)));
        // Pushed but without a pull request: only that is left.
        assert_eq!(
            menu(|s| s.remote.ahead_of_default_count = Some(1)),
            items(Some(Clean), Some(NothingAhead), None)
        );
        assert_eq!(
            menu(|s| (s.local.has_working_tree_changes, s.remote.ahead_count) = (true, 1)),
            items(None, None, None)
        );
        assert_eq!(
            menu(|s| (s.remote.behind_count, s.remote.ahead_count) = (1, 1)),
            items(Some(Clean), Some(Behind), Some(Behind))
        );
        assert_eq!(
            menu(|s| s.local.ref_name = None),
            items(Some(Clean), Some(Detached), Some(Detached))
        );
        let open = menu(|s| (s.remote.pr, s.remote.ahead_count) = (pr("open"), 1));
        assert_eq!(open, [(Step::Commit, Some(Clean)), (Step::Push, None), (Step::ViewPr, None)]);
    }

    #[test]
    fn the_menu_explains_states_that_need_a_terminal() {
        assert_eq!(menu_notice(Some(&with(|s| s.local.ref_name = None))), Some(Block::Detached));
        assert_eq!(menu_notice(Some(&with(|s| s.remote.behind_count = 1))), Some(Block::Behind));
        let diverged = with(|s| (s.remote.behind_count, s.remote.ahead_count) = (1, 1));
        assert_eq!(menu_notice(Some(&diverged)), None);
        assert_eq!(menu_notice(Some(&synced())), None);
    }

    #[test]
    fn pushing_to_the_default_branch_asks_first() {
        let main = with(|s| s.local.is_default_ref = true);
        for action in [Action::Push, Action::CreatePr, Action::CommitPush, Action::CommitPushPr] {
            assert!(asks_first(Some(&main), action, false), "{action:?}");
            assert!(!asks_first(Some(&main), action, true), "{action:?} on a new branch");
            assert!(!asks_first(Some(&synced()), action, false), "{action:?} on a topic branch");
        }
        assert!(!asks_first(Some(&main), Action::Commit, false));
    }

    #[test]
    fn a_new_branch_needs_a_commit_to_be_named_after() {
        let dirty = with(|s| s.local.has_working_tree_changes = true);
        assert_eq!(new_branch_block(Some(&dirty), Action::CommitPush), None);
        assert_eq!(new_branch_block(None, Action::CommitPushPr), None);
        let push = new_branch_block(Some(&dirty), Action::Push);
        assert_eq!(push, Some(NoNewBranch::ActionDoesNotCommit));
        let clean = new_branch_block(Some(&synced()), Action::CommitPush);
        assert_eq!(clean, Some(NoNewBranch::NothingToCommit));
    }

    #[test]
    fn a_fresh_thread_stays_quiet_until_there_is_work() {
        assert!(is_quiet(Some(&synced()), false, false));
        assert!(!is_quiet(Some(&synced()), false, true));
        assert!(!is_quiet(Some(&synced()), true, false));
        let dirty = with(|s| s.local.has_working_tree_changes = true);
        assert!(!is_quiet(Some(&dirty), false, false));
        assert!(!is_quiet(Some(&with(|s| s.remote.behind_count = 1)), false, false));
    }
}
