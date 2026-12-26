//! What a pull request's state allows and how it reads. No views and no calls here.

use std::collections::HashSet;

use crate::forge::Forge;
use crate::wire::*;

pub fn merge_methods(detail: &Detail) -> Vec<MergeMethod> {
    let known = &detail.capabilities.merge_methods;
    known.iter().copied().filter(|method| detail.merge_capabilities.allows(*method)).collect()
}

pub fn update_methods(detail: &Detail) -> Vec<UpdateMethod> {
    let allowed = &detail.viewer_permissions.update_methods;
    detail
        .capabilities
        .update_methods
        .iter()
        .copied()
        .filter(|method| *method != UpdateMethod::Unknown && allowed.contains(method))
        .collect()
}

/// Whether the action applies now, the forge has it and the viewer may take it.
pub fn can(detail: &Detail, action: Action) -> bool {
    let allowed = detail.capabilities.actions.contains(&action)
        && detail.viewer_permissions.actions.contains(&action);
    if !allowed {
        return false;
    }
    let open = detail.state == State::Open;
    let mergeable = !detail.is_draft
        && detail.mergeability != Mergeability::Conflicting
        && !merge_methods(detail).is_empty();
    match action {
        Action::Reopen => detail.state == State::Closed,
        Action::Revert => detail.state == State::Merged,
        Action::DeleteBranch => !open && detail.capabilities.delete_branch,
        _ if !open => false,
        Action::UpdateBranch => {
            detail.base_comparison == BaseComparison::Behind
                && detail.mergeability == Mergeability::Mergeable
                && !update_methods(detail).is_empty()
        }
        Action::ApproveWorkflows => detail.workflow_approvals_required.unwrap_or(0) > 0,
        Action::Ready => detail.is_draft,
        Action::Draft => !detail.is_draft,
        Action::Merge => mergeable,
        Action::EnableAutoMerge => mergeable && detail.auto_merge_enabled == Some(false),
        Action::DisableAutoMerge => detail.auto_merge_enabled == Some(true),
        Action::Close => true,
        Action::Unknown => false,
    }
}

/// The one control beside the title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Primary {
    Merged,
    Closed,
    Resolve,
    Ready,
    Armed,
    AutoMerge,
    Merge,
}

pub fn primary(detail: &Detail) -> Option<Primary> {
    match detail.state {
        State::Merged => return Some(Primary::Merged),
        State::Closed => return Some(Primary::Closed),
        _ => {}
    }
    if detail.mergeability == Mergeability::Conflicting {
        return Some(Primary::Resolve);
    }
    if detail.is_draft {
        return can(detail, Action::Ready).then_some(Primary::Ready);
    }
    if detail.auto_merge_enabled == Some(true) {
        return Some(Primary::Armed);
    }
    let waits = !matches!(checks_state(&detail.checks), None | Some(ChecksState::Passing));
    if waits && can(detail, Action::EnableAutoMerge) {
        return Some(Primary::AutoMerge);
    }
    can(detail, Action::Merge).then_some(Primary::Merge)
}

/// Whether the menu offers a merge that the main button does not.
pub fn shows_merge_now(detail: &Detail) -> bool {
    detail.merge_queue.is_none()
        && !detail.unresolved_threads_block_merge
        && matches!(primary(detail), Some(Primary::AutoMerge | Primary::Armed))
        && can(detail, Action::Merge)
}

pub fn shows_methods(detail: &Detail) -> bool {
    detail.merge_queue.is_none() && can(detail, Action::Merge) && merge_methods(detail).len() > 1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChecksState {
    Passing,
    Failing,
    Pending,
}

impl Check {
    pub fn failed(&self) -> bool {
        matches!(self.status, CheckStatus::Failure | CheckStatus::Cancelled)
    }

    pub fn waits(&self) -> bool {
        matches!(self.status, CheckStatus::Pending | CheckStatus::ActionRequired)
    }

    /// An Actions run held back until a maintainer lets it start.
    pub fn awaits_approval(&self) -> bool {
        self.status == CheckStatus::ActionRequired
            && self.url.as_deref().is_some_and(|url| {
                url.split_once("/actions/runs/")
                    .is_some_and(|(_, id)| id.starts_with(|c: char| c.is_ascii_digit()))
            })
    }
}

pub fn checks_state(checks: &[Check]) -> Option<ChecksState> {
    if checks.iter().any(Check::failed) {
        Some(ChecksState::Failing)
    } else if checks.iter().any(Check::waits) {
        Some(ChecksState::Pending)
    } else {
        let passed = checks.iter().any(|check| check.status == CheckStatus::Success);
        passed.then_some(ChecksState::Passing)
    }
}

/// How the checks stand in one line, as counts for the views to word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChecksSummary {
    None,
    Failing(usize, usize),
    AwaitingApproval(usize),
    AwaitingAction(usize),
    Running(usize, usize),
    AllPassed,
    Passed(usize, usize),
}

pub fn summarize(checks: &[Check]) -> ChecksSummary {
    let count = |keep: fn(&Check) -> bool| checks.iter().filter(|check| keep(check)).count();
    let total = checks.len();
    let failed = count(Check::failed);
    let approval = count(Check::awaits_approval);
    let action = count(|check| check.status == CheckStatus::ActionRequired);
    let running = count(Check::waits);
    let passed = count(|check| check.status == CheckStatus::Success);
    match () {
        () if total == 0 => ChecksSummary::None,
        () if failed > 0 => ChecksSummary::Failing(failed, total),
        () if approval > 0 && approval == action => ChecksSummary::AwaitingApproval(approval),
        () if action > 0 => ChecksSummary::AwaitingAction(action),
        () if running > 0 => ChecksSummary::Running(running, total),
        () if passed == total => ChecksSummary::AllPassed,
        () => ChecksSummary::Passed(passed, total),
    }
}

/// Checks that need someone first, then the running ones, then the rest.
pub fn ordered(checks: &[Check]) -> Vec<&Check> {
    let rank = |check: &&Check| match check.status {
        _ if check.failed() => 0,
        CheckStatus::ActionRequired => 0,
        CheckStatus::Pending => 1,
        _ => 2,
    };
    let mut ordered: Vec<&Check> = checks.iter().collect();
    ordered.sort_by_key(rank);
    ordered
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Approved,
    ChangesRequested,
    Dismissed,
}

impl Comment {
    pub fn outcome(&self) -> Option<Outcome> {
        let state = self.review_state.as_deref()?.to_lowercase().replace('_', "-");
        match state.as_str() {
            "approved" => Some(Outcome::Approved),
            "changes-requested" => Some(Outcome::ChangesRequested),
            "dismissed" => Some(Outcome::Dismissed),
            _ => None,
        }
    }
}

/// Whether a verdict still speaks for the code as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freshness {
    Current,
    Outdated,
    Historical,
}

pub fn freshness(review: &Comment, commits: &[Commit]) -> Freshness {
    match review.approval_confirmed {
        Some(true) => Freshness::Current,
        Some(false) => Freshness::Historical,
        None => {
            let newest = commits
                .iter()
                .filter_map(|commit| t3_prefs::parse_time(&commit.committed_date))
                .max();
            if newest.is_some_and(|newest| review.at() < newest) {
                Freshness::Outdated
            } else {
                Freshness::Current
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reviewer {
    pub login: String,
    pub avatar_url: Option<String>,
    pub outcome: Option<Outcome>,
    pub freshness: Freshness,
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Everyone asked for a review or who gave one, with their latest standing verdict.
pub fn reviewers(detail: &Detail, activity: Option<&Activity>) -> Vec<Reviewer> {
    let mut verdicts: Vec<(Reviewer, i64)> = Vec::new();
    if let Some(activity) = activity {
        for review in activity.comments.iter().filter(|it| it.kind == CommentKind::Review) {
            let Some(outcome) = review.outcome() else { continue };
            let entry = Reviewer {
                login: review.login().to_owned(),
                avatar_url: review.author.as_ref().and_then(|author| author.avatar_url.clone()),
                outcome: Some(outcome),
                freshness: freshness(review, &activity.commits),
            };
            let at = review.at();
            match verdicts.iter_mut().find(|(other, _)| same(&other.login, &entry.login)) {
                Some(known) if known.1 <= at => *known = (entry, at),
                Some(_) => {}
                None => verdicts.push((entry, at)),
            }
        }
        verdicts.retain(|(it, _)| {
            it.outcome != Some(Outcome::Dismissed) && it.freshness != Freshness::Historical
        });
        for person in activity.current_approvers.iter().flatten() {
            verdicts.retain(|(it, _)| !same(&it.login, &person.login));
            let entry = Reviewer {
                login: person.login.clone(),
                avatar_url: person.avatar_url.clone(),
                outcome: Some(Outcome::Approved),
                freshness: Freshness::Current,
            };
            verdicts.push((entry, i64::MAX));
        }
    }
    let asked = activity.and_then(|it| it.reviewers.as_ref()).unwrap_or(&detail.reviewers);
    let mut people: Vec<Reviewer> = Vec::new();
    for person in asked {
        let known = verdicts.iter().position(|(it, _)| same(&it.login, &person.login));
        people.push(match known {
            Some(at) => verdicts.remove(at).0,
            None => Reviewer {
                login: person.login.clone(),
                avatar_url: person.avatar_url.clone(),
                outcome: None,
                freshness: Freshness::Current,
            },
        });
    }
    people.extend(verdicts.into_iter().map(|(it, _)| it));
    people
}

/// Whether to offer an approval beside the title, or say it was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Approval {
    Offer,
    Given,
}

pub fn approval(detail: &Detail, activity: Option<&Activity>) -> Option<Approval> {
    let viewer = detail.viewer.as_deref()?;
    let author = detail.author.as_ref().is_some_and(|author| same(&author.login, viewer));
    let may = detail.capabilities.review.verdicts.contains(&Verdict::Approve)
        && detail.viewer_permissions.verdicts.contains(&Verdict::Approve);
    if detail.state != State::Open || detail.is_draft || author || !may {
        return None;
    }
    if Forge::from_kind(&detail.provider).omits_verdicts()
        && activity.is_none_or(|it| it.current_approvers.is_none())
    {
        return None;
    }
    let given = reviewers(detail, Some(activity?)).iter().any(|it| {
        same(&it.login, viewer)
            && it.outcome == Some(Outcome::Approved)
            && it.freshness == Freshness::Current
    });
    Some(if given { Approval::Given } else { Approval::Offer })
}

fn is_viewer(detail: &Detail, actor: Option<&Actor>) -> bool {
    match (&detail.viewer, actor) {
        (Some(viewer), Some(actor)) => same(viewer, &actor.login),
        _ => false,
    }
}

pub fn can_edit(detail: &Detail) -> bool {
    detail.capabilities.edit.change_request
        && detail.viewer_permissions.edit_change_request.unwrap_or_else(|| {
            is_viewer(detail, detail.author.as_ref())
                || detail.viewer_permissions.actions.contains(&Action::Merge)
        })
}

pub fn can_edit_comment(detail: &Detail, comment: &Comment) -> bool {
    detail.capabilities.edit.comment
        && matches!(comment.kind, CommentKind::Issue | CommentKind::Line)
        && comment.can_edit.unwrap_or_else(|| is_viewer(detail, comment.author.as_ref()))
}

pub fn can_resolve(detail: &Detail, thread: &Thread) -> bool {
    detail.capabilities.review.resolve
        && detail.viewer_permissions.resolve
        && thread.can_resolve != Some(false)
}

pub fn can_react(detail: &Detail, comment: &Comment) -> bool {
    detail.capabilities.reactions
        && (comment.kind != CommentKind::Review
            || Forge::from_kind(&detail.provider).reacts_to_reviews())
}

/// Layers a merge of this one takes with it, bottom first, or why none can.
pub fn merge_scope(stack: &Stack, number: u64) -> (Vec<&Layer>, bool) {
    let upto = stack.layers.iter().position(|layer| layer.number == number);
    let layers: Vec<&Layer> = stack.layers[..upto.map_or(0, |at| at + 1)]
        .iter()
        .filter(|layer| layer.state != State::Merged)
        .collect();
    let ready = !layers.is_empty()
        && layers.iter().all(|it| it.head_sha.is_some() && it.state == State::Open && !it.is_draft);
    (layers, ready)
}

/// Text without the comments people hide in templates. None when nothing is left to read.
pub fn visible_body(body: &str) -> Option<String> {
    let mut left = body;
    let mut visible = String::with_capacity(body.len());
    while let Some(start) = left.find("<!--") {
        visible.push_str(&left[..start]);
        left = left[start..].find("-->").map_or("", |end| &left[start + end + 3..]);
    }
    visible.push_str(left);
    let visible = visible.trim();
    (!visible.is_empty()).then(|| visible.to_owned())
}

/// Every comment of the conversation once, however it arrived.
pub fn comment_count(activity: &Activity) -> usize {
    let threads = activity.review_threads.iter().chain(&activity.overview_threads);
    let ids: HashSet<&str> = activity
        .comments
        .iter()
        .chain(threads.flat_map(|thread| &thread.comments))
        .map(|comment| comment.id.as_str())
        .collect();
    activity.comment_count.max(ids.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open() -> Detail {
        let actions = vec![Action::Merge, Action::Ready, Action::EnableAutoMerge, Action::Close];
        Detail {
            state: State::Open,
            mergeability: Mergeability::Mergeable,
            capabilities: Capabilities {
                actions: actions.clone(),
                merge_methods: vec![MergeMethod::Merge, MergeMethod::Squash],
                ..Default::default()
            },
            viewer_permissions: Permissions { actions, ..Default::default() },
            merge_capabilities: MergeCapabilities { squash: true, ..Default::default() },
            ..Default::default()
        }
    }

    fn check(status: CheckStatus) -> Check {
        Check { status, ..Default::default() }
    }

    #[test]
    fn main_button_follows_the_state() {
        let mut detail = open();
        assert_eq!(primary(&detail), Some(Primary::Merge));
        assert_eq!(merge_methods(&detail), [MergeMethod::Squash]);

        detail.auto_merge_enabled = Some(false);
        detail.checks = vec![check(CheckStatus::Pending)];
        assert_eq!(primary(&detail), Some(Primary::AutoMerge));
        assert!(shows_merge_now(&detail));
        detail.unresolved_threads_block_merge = true;
        assert!(!shows_merge_now(&detail));
        assert_eq!(primary(&detail), Some(Primary::AutoMerge));

        detail.viewer_permissions.actions.clear();
        assert_eq!(primary(&detail), None);

        detail.mergeability = Mergeability::Conflicting;
        assert_eq!(primary(&detail), Some(Primary::Resolve));
    }

    #[test]
    fn a_failure_outweighs_what_still_runs() {
        let checks =
            [CheckStatus::Success, CheckStatus::Pending, CheckStatus::Failure].map(check).to_vec();
        assert_eq!(checks_state(&checks), Some(ChecksState::Failing));
        assert_eq!(summarize(&checks), ChecksSummary::Failing(1, 3));
        assert_eq!(ordered(&checks)[0].status, CheckStatus::Failure);
        assert_eq!(checks_state(&[check(CheckStatus::Skipped)]), None);
    }

    #[test]
    fn only_the_latest_verdict_of_a_person_counts() {
        let review = |state: &str, at: &str| Comment {
            kind: CommentKind::Review,
            author: Some(Actor { login: "Sam".into(), ..Default::default() }),
            review_state: Some(state.into()),
            created_at: at.into(),
            ..Default::default()
        };
        let activity = Activity {
            comments: vec![
                review("APPROVED", "2026-01-02T00:00:00Z"),
                review("CHANGES_REQUESTED", "2026-01-01T00:00:00Z"),
            ],
            ..Default::default()
        };
        let detail = Detail {
            reviewers: vec![Actor { login: "sam".into(), ..Default::default() }],
            ..open()
        };
        let people = reviewers(&detail, Some(&activity));
        assert_eq!(people.len(), 1);
        assert_eq!(people[0].outcome, Some(Outcome::Approved));
    }

    #[test]
    fn hidden_comments_leave_nothing_to_read() {
        assert_eq!(visible_body("<!-- template -->\n"), None);
        assert_eq!(visible_body("a <!-- b --> c").as_deref(), Some("a  c"));
    }
}
