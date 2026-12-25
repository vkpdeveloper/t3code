//! What a row says about the thread's pull requests, in one badge.

use std::collections::{HashMap, HashSet};

use rune::Color;
use t3_core::App;
use t3_prefs::t;
use t3_store::{PullRequestLink, PullRequestState, Thread};
use t3_ui::{Icon, pull_request_mark};

/// What the host last said, `None` when it has not said anything yet.
type State = Option<&'static str>;

pub struct Badge {
    pub icon: Icon,
    pub color: Color,
    pub text: String,
    /// Read aloud and shown on hover.
    pub label: String,
    pub url: String,
}

pub fn state(link: &PullRequestLink) -> State {
    let snapshot = link.snapshot.as_ref()?;
    Some(match snapshot.state {
        PullRequestState::Open if snapshot.is_draft => "draft",
        PullRequestState::Closed => "closed",
        PullRequestState::Merged => "merged",
        _ => "open",
    })
}

fn state_name(app: &App, state: &str) -> String {
    let name = match state {
        "draft" => "Draft",
        "closed" => "Closed",
        "merged" => "Merged",
        _ => "Open",
    };
    t(app, name, &[])
}

/// The state of several at once: done only when all of them are.
fn overall(states: &[State]) -> &'static str {
    let all = |wanted| states.iter().all(|state| *state == Some(wanted));
    if all("draft") {
        "draft"
    } else if states.iter().any(|state| matches!(state, None | Some("open" | "draft"))) {
        "open"
    } else if all("merged") {
        "merged"
    } else {
        "closed"
    }
}

pub fn mark(app: &App, state: State) -> (Icon, Color) {
    match state {
        Some(state) => pull_request_mark(app, state),
        None => (Icon::GitPullRequestArrow, app.colors.text_muted),
    }
}

pub fn has_badge(thread: &Thread) -> bool {
    match &thread.pull_requests {
        Some(_) => thread.shown_pull_requests().next().is_some(),
        None => thread.linked_pull_request.is_some() || thread.branch_pull_request.is_some(),
    }
}

pub fn badge(app: &App, thread: &Thread) -> Option<Badge> {
    if thread.pull_requests.is_none() {
        // An older server names one pull request and nothing about it.
        let link = thread.linked_pull_request.as_ref().or(thread.branch_pull_request.as_ref())?;
        let (icon, color) = mark(app, None);
        let label = t!(app, "PR #{number}, status pending", number = link.number as i64);
        return Some(Badge {
            icon,
            color,
            text: format!("#{}", link.number),
            label,
            url: link.url.clone(),
        });
    }
    let links: Vec<&PullRequestLink> = thread.shown_pull_requests().collect();
    let first = *links.first()?;
    let states: Vec<State> = links.iter().map(|link| state(link)).collect();
    let all = overall(&states);
    let (count, all_name) = (links.len() as i64, state_name(app, all).to_lowercase());
    if links.len() > 1 && stacks(&links).len() == 1 {
        let args = [("count", count.into()), ("state", all_name.into())];
        return Some(Badge {
            icon: Icon::Layers,
            color: pull_request_mark(app, all).1,
            text: count.to_string(),
            label: t(app, "Stack of {count} pull requests, {state}", &args),
            url: first.url.clone(),
        });
    }
    let own = title(app, first);
    let (icon, color) = mark(app, if links.len() > 1 { Some(all) } else { states[0] });
    let (text, label) = if links.len() > 1 {
        let args =
            [("tooltip", own.into()), ("others", (count - 1).into()), ("state", all_name.into())];
        let label = "{tooltip}, and {others} more linked; overall {state}";
        (format!("+{count}"), t(app, label, &args))
    } else {
        (format!("#{}", first.number), own)
    };
    Some(Badge { icon, color, text, label, url: first.url.clone() })
}

/// `PR #12 - Open: Fix the thing`.
fn title(app: &App, link: &PullRequestLink) -> String {
    let number = link.number as i64;
    match (&link.snapshot, state(link)) {
        (Some(snapshot), Some(state)) => {
            format!("PR #{number} - {}: {}", state_name(app, state), snapshot.title)
        }
        _ => t!(app, "PR #{number}, status pending", number = number),
    }
}

/// Splits links into chains, each with the one that merges first at its start. A pull request
/// belongs to the one whose branch it wants to merge into.
pub fn stacks<'a>(links: &[&'a PullRequestLink]) -> Vec<Vec<&'a PullRequestLink>> {
    let branches: HashMap<(&str, &str), usize> = links
        .iter()
        .enumerate()
        .filter_map(|(at, link)| {
            let snapshot = link.snapshot.as_ref()?;
            Some(((link.repository.as_str(), snapshot.head_branch.as_str()), at))
        })
        .collect();
    let below = |at: usize| {
        let base = &links[at].snapshot.as_ref()?.base_branch;
        branches.get(&(links[at].repository.as_str(), base.as_str())).copied()
    };
    // Each link by how far it sits above the first of its chain.
    let mut chains: Vec<(usize, Vec<(usize, usize)>)> = Vec::new();
    for at in 0..links.len() {
        let (mut root, mut height, mut seen) = (at, 0, HashSet::from([at]));
        while let Some(next) = below(root).filter(|next| seen.insert(*next)) {
            (root, height) = (next, height + 1);
        }
        match chains.iter_mut().find(|(first, _)| *first == root) {
            Some((_, chain)) => chain.push((height, at)),
            None => chains.push((root, vec![(height, at)])),
        }
    }
    let ordered = |(_, mut chain): (usize, Vec<(usize, usize)>)| {
        chain.sort_unstable();
        chain.into_iter().map(|(_, at)| links[at]).collect()
    };
    chains.into_iter().map(ordered).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(number: u64, head: &str, base: &str) -> PullRequestLink {
        serde_json::from_value(serde_json::json!({
            "host": "github.com", "repository": "a/b", "number": number, "url": "",
            "source": "manual", "linkedAt": "2026-01-01T00:00:00.000Z",
            "snapshot": {
                "state": "open", "title": "", "headBranch": head, "baseBranch": base,
                "isDraft": false, "syncedAt": "2026-01-01T00:00:00.000Z",
            },
        }))
        .unwrap()
    }

    fn numbers(links: &[PullRequestLink]) -> Vec<Vec<u64>> {
        let links: Vec<_> = links.iter().collect();
        stacks(&links).iter().map(|chain| chain.iter().map(|link| link.number).collect()).collect()
    }

    #[test]
    fn links_chain_by_the_branch_they_merge_into() {
        let links =
            [link(3, "c", "b"), link(1, "a", "main"), link(2, "b", "a"), link(9, "z", "main")];
        assert_eq!(numbers(&links), [vec![1, 2, 3], vec![9]]);
    }

    #[test]
    fn branches_that_point_at_each_other_end() {
        let count: usize =
            numbers(&[link(1, "a", "b"), link(2, "b", "a")]).iter().map(Vec::len).sum();
        assert_eq!(count, 2);
    }

    #[test]
    fn one_open_pull_request_keeps_the_rest_open() {
        assert_eq!(overall(&[Some("merged"), None]), "open");
        assert_eq!(overall(&[Some("merged"), Some("closed")]), "closed");
        assert_eq!(overall(&[Some("draft"), Some("draft")]), "draft");
        assert_eq!(overall(&[Some("merged"), Some("merged")]), "merged");
    }
}
