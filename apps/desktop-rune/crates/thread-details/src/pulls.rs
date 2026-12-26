//! Which of a thread's pull requests to show, and in which order.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use rune::{El, Tx};
use t3_core::{App, ThreadRef};
use t3_store::{Id, Project, PullRequestLink, PullRequestState, Store};
use t3_ui::motion;

use crate::live::PullRef;
use crate::pull_row::{Pull, row_of};
use crate::row::more;
use crate::state::{fold, is_unfolded, set_unfolded};
use crate::workspace::repository;

/// Pull requests built on one another, base first. `depths` counts the steps from the base.
pub struct Chain<'a> {
    pub layers: Vec<&'a PullRequestLink>,
    pub depths: Vec<usize>,
}

impl<'a> Chain<'a> {
    fn top_first(&self) -> Vec<&'a PullRequestLink> {
        let mut order: Vec<usize> = (0..self.layers.len()).collect();
        order.sort_by_key(|index| Reverse((self.depths[*index], *index)));
        order.into_iter().map(|index| self.layers[index]).collect()
    }
}

fn is_open(link: &PullRequestLink) -> bool {
    link.snapshot.as_ref().is_none_or(|it| it.state == PullRequestState::Open)
}

fn key(link: &PullRequestLink) -> (String, String, u64) {
    let host = link.host.trim().to_lowercase();
    let host = match host.as_str() {
        "altssh.gitlab.com" => "gitlab.com".into(),
        "ssh.bitbucket.org" | "altssh.bitbucket.org" => "bitbucket.org".into(),
        _ => host,
    };
    (host, link.repository.trim().to_lowercase(), link.number)
}

fn visible(links: &[PullRequestLink]) -> Vec<&PullRequestLink> {
    links.iter().filter(|link| &*link.source != "stack-dismissed").collect()
}

/// It was merged or closed before the pull request it seems to build on was linked here.
fn landed_before(link: &PullRequestLink, parent: &PullRequestLink) -> bool {
    let Some(snapshot) = link.snapshot.as_ref().filter(|_| !is_open(link)) else { return false };
    let landed = snapshot.merged_at.as_deref().or(snapshot.closed_at.as_deref());
    landed.and_then(t3_prefs::parse_time).is_some_and(|at| at < parent.linked_at.0)
}

fn stack_id(link: &PullRequestLink) -> Option<String> {
    link.stack.as_ref()?.get("id").map(|id| id.to_string())
}

fn stack_layers(link: &PullRequestLink) -> Vec<u64> {
    let layers = link.stack.as_ref().and_then(|stack| stack.get("layers")?.as_array());
    let numbers = layers.into_iter().flatten().filter_map(|it| it.get("number")?.as_u64());
    numbers.collect()
}

/// Group visible pull requests by the host's stack, then by matching branches.
pub fn chains<'a>(links: &[&'a PullRequestLink]) -> Vec<Chain<'a>> {
    let mut chains = Vec::new();
    let mut stacks: Vec<(_, Vec<&PullRequestLink>)> = Vec::new();
    let mut placed = HashSet::new();
    for link in links {
        let Some(id) = stack_id(link) else { continue };
        let (host, repository, _) = key(link);
        placed.insert(key(link));
        let id = (host, repository, id);
        match stacks.iter_mut().find(|(known, _)| *known == id) {
            Some((_, members)) => members.push(link),
            None => stacks.push((id, vec![link])),
        }
    }
    for (_, mut members) in stacks {
        // One member's copy of the stack can lag behind another's.
        let covers = |layers: &Vec<u64>| {
            members.iter().filter(|member| layers.contains(&member.number)).count()
        };
        let layers = members.iter().map(|member| stack_layers(member));
        let layers = layers.rev().max_by_key(|it| (covers(it), it.len())).unwrap_or_default();
        let place = |number| layers.iter().position(|it| *it == number).unwrap_or(usize::MAX);
        members.sort_by_key(|member| place(member.number));
        chains.push(Chain { depths: (0..members.len()).collect(), layers: members });
    }
    if placed.is_empty() {
        return derived(links);
    }
    let rest: Vec<_> = links.iter().copied().filter(|it| !placed.contains(&key(it))).collect();
    chains.extend(derived(&rest));
    chains
}

/// Chains read off the branches: one builds on another when its base is the other's head.
fn derived<'a>(links: &[&'a PullRequestLink]) -> Vec<Chain<'a>> {
    let mut heads = HashMap::<_, Vec<&PullRequestLink>>::new();
    for &link in links {
        if let Some(snapshot) = &link.snapshot {
            let (host, repository, _) = key(link);
            heads.entry((host, repository, &snapshot.head_branch)).or_default().push(link);
        }
    }
    // Reusing a branch leaves older, closed requests behind.
    for candidates in heads.values_mut().filter(|set| set.len() > 1) {
        candidates.retain(|link| is_open(link));
    }
    let parent_of = |link: &PullRequestLink| {
        let base = &link.snapshot.as_ref()?.base_branch;
        let (host, repository, _) = key(link);
        let [parent] = heads.get(&(host, repository, base))?.as_slice() else { return None };
        (!std::ptr::eq(*parent, link) && !landed_before(link, parent)).then(|| key(parent))
    };
    let parents: Vec<_> = links.iter().map(|link| parent_of(link)).collect();
    let mut children: HashMap<_, Vec<&'a PullRequestLink>> = HashMap::new();
    for (link, parent) in links.iter().zip(&parents) {
        if let Some(parent) = parent {
            children.entry(parent.clone()).or_default().push(link);
        }
    }
    let mut placed = HashSet::new();
    let mut chains = Vec::new();
    let bases = links.iter().zip(&parents).filter(|(_, parent)| parent.is_none());
    for start in bases.map(|(link, _)| *link) {
        let mut chain = Chain { layers: Vec::new(), depths: Vec::new() };
        let mut pending = vec![(start, 0)];
        while let Some((link, depth)) = pending.pop() {
            if !placed.insert(key(link)) {
                continue;
            }
            chain.layers.push(link);
            chain.depths.push(depth);
            let above = children.get(&key(link)).into_iter().flatten().rev();
            pending.extend(above.map(|link| (*link, depth + 1)));
        }
        if !chain.layers.is_empty() {
            chains.push(chain);
        }
    }
    // A cycle has no base. Show each of its links independently.
    for link in links {
        if !placed.contains(&key(link)) {
            chains.push(Chain { layers: vec![link], depths: vec![0] });
        }
    }
    chains
}

/// The pull request the thread is about.
fn current<'a>(links: &[&'a PullRequestLink]) -> Option<&'a PullRequestLink> {
    let open: Vec<_> = links.iter().copied().filter(|it| is_open(it)).collect();
    if let [only] = open[..] {
        return Some(only);
    }
    let chains = chains(links);
    if open.is_empty() {
        if let [chain] = &chains[..] {
            return chain.top_first().first().copied();
        }
        let updated = |link: &PullRequestLink| {
            let snapshot = link.snapshot.as_ref();
            snapshot.and_then(|it| it.updated_at).unwrap_or(link.linked_at).0
        };
        // The first of equals, where `max_by_key` would take the last.
        return links.iter().copied().rev().max_by_key(|link| updated(link));
    }
    let tops = chains.iter().filter_map(|chain| {
        let open: Vec<_> = chain.top_first().into_iter().filter(|it| is_open(it)).collect();
        let newest = open.iter().map(|link| link.linked_at.0).max()?;
        Some((newest, open[0]))
    });
    let tops: Vec<_> = tops.collect();
    tops.into_iter().rev().max_by_key(|(newest, _)| *newest).map(|(_, link)| link)
}

/// The current one first, then the rest chain by chain, top first.
fn ordered(links: &[PullRequestLink]) -> Vec<&PullRequestLink> {
    let links = visible(links);
    let Some(current) = current(&links) else { return Vec::new() };
    let mut ordered = vec![current];
    for link in chains(&links).iter().flat_map(Chain::top_first) {
        if key(link) != key(current) {
            ordered.push(link);
        }
    }
    ordered
}

fn canonical(project: &Project) -> Option<&str> {
    Some(&project.repository_identity.as_ref()?.canonical_key)
}

/// Merge settings belong to the project that holds the repository, the thread's own first.
fn project_for(app: &App, thread: &ThreadRef, own: &Id, host: &str, repository: &str) -> Id {
    let store = app.get::<Store>();
    let wanted = format!("{host}/{repository}");
    let holds =
        |project: &Project| canonical(project).is_some_and(|key| key.eq_ignore_ascii_case(&wanted));
    if store.project(&thread.environment, own).is_some_and(|project| holds(project)) {
        return own.clone();
    }
    let mut projects = store.projects();
    let found = projects
        .find(|(environment, project)| **environment == thread.environment && holds(project));
    found.map_or_else(|| own.clone(), |(_, project)| project.id.clone())
}

fn pull_of(app: &App, thread: &ThreadRef, own: &Id, link: &PullRequestLink) -> Pull {
    let snapshot = link.snapshot.as_ref();
    let state = snapshot.map(|it| match it.state {
        PullRequestState::Merged => "merged",
        PullRequestState::Closed => "closed",
        _ if it.is_draft => "draft",
        _ => "open",
    });
    Pull {
        at: PullRef {
            project: project_for(app, thread, own, &link.host, &link.repository),
            host: link.host.clone(),
            repository: link.repository.clone(),
            number: link.number,
        },
        url: link.url.clone(),
        title: snapshot.map(|it| it.title.clone()),
        state,
        link: Some(link.clone()),
    }
}

/// The pull request Git found for the branch, for a thread that has none linked.
fn of_branch(app: &App, thread: &ThreadRef) -> Option<Pull> {
    let store = app.get::<Store>();
    let record = store.thread(thread)?;
    let project = store.project(&thread.environment, &record.project_id)?;
    let (host, path) = canonical(project)?.split_once('/')?;
    let at = |number| PullRef {
        project: record.project_id.clone(),
        host: host.to_owned(),
        repository: path.to_owned(),
        number,
    };
    let found = repository(app, thread).and_then(|vcs| vcs.remote.as_ref()?.pr.as_ref());
    if let Some(pull) = found {
        let state = match &*pull.state {
            "merged" => "merged",
            "closed" => "closed",
            _ if pull.is_draft == Some(true) => "draft",
            _ => "open",
        };
        let (url, title) = (pull.url.clone(), Some(pull.title.clone()));
        return Some(Pull { at: at(pull.number), url, title, state: Some(state), link: None });
    }
    let saved = record.branch_pull_request.as_ref()?;
    let url = saved.url.clone();
    Some(Pull { at: at(saved.number), url, title: None, state: None, link: None })
}

fn list(app: &App, thread: &ThreadRef) -> Vec<Pull> {
    let Some(record) = app.get::<Store>().thread(thread) else { return Vec::new() };
    let links = record.pull_requests.as_deref().unwrap_or_default();
    let linked = ordered(links).into_iter();
    let linked: Vec<_> =
        linked.map(|link| pull_of(app, thread, &record.project_id, link)).collect();
    if linked.is_empty() { of_branch(app, thread).into_iter().collect() } else { linked }
}

fn is_open_list(app: &App, thread: &ThreadRef) -> bool {
    is_unfolded(app, &fold(thread, "pullRequests"), false)
}

/// The ones whose details are worth asking the host for.
pub(crate) fn on_screen(app: &App, thread: &ThreadRef) -> Vec<PullRef> {
    let count = if is_open_list(app, thread) { usize::MAX } else { 1 };
    list(app, thread).into_iter().take(count).map(|pull| pull.at).collect()
}

pub(crate) fn rows(app: &App, thread: &ThreadRef) -> Vec<El> {
    let pulls = list(app, thread);
    let open = is_open_list(app, thread);
    let mut rows = Vec::new();
    for (index, pull) in pulls.iter().enumerate() {
        let content = row_of(app, thread, pull);
        if index == 0 {
            rows.push(content);
            continue;
        }
        if index == 1 {
            let name = fold(thread, "pullRequests");
            let press =
                move |app: &mut App, tx: &mut Tx| set_unfolded(app, tx, &name, !open, false);
            rows.push(more(app, "pulls", open, pulls.len() - 1, press));
        }
        let at = &pull.at;
        let key = format!("pull-row-{}/{}#{}", at.host, at.repository, at.number);
        rows.push(motion::expand(key, open, content));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn link(number: u64, linked: i64, state: &str, base: &str, head: &str) -> PullRequestLink {
        let at = |ms: i64| format!("2026-01-01T00:00:{ms:02}.000Z");
        let value: Value = json!({
            "host": "github.com", "repository": "acme/atlas", "number": number,
            "url": format!("https://github.com/acme/atlas/pull/{number}"),
            "source": "agent", "linkedAt": at(linked),
            "snapshot": {
                "state": state, "title": "", "headBranch": head, "baseBranch": base,
                "isDraft": false, "updatedAt": at(linked), "syncedAt": at(linked),
            },
        });
        serde_json::from_value(value).expect("a link")
    }

    fn numbers(links: &[PullRequestLink]) -> Vec<u64> {
        ordered(links).iter().map(|link| link.number).collect()
    }

    #[test]
    fn the_only_open_one_leads() {
        let links = [
            link(1, 1, "merged", "main", "a"),
            link(2, 2, "open", "main", "b"),
            link(3, 3, "closed", "main", "c"),
        ];
        assert_eq!(numbers(&links), [2, 1, 3]);
    }

    #[test]
    fn a_stack_leads_with_its_top() {
        let links = [
            link(1, 5, "open", "main", "a"),
            link(3, 3, "open", "b", "c"),
            link(2, 2, "open", "a", "b"),
        ];
        assert_eq!(numbers(&links), [3, 2, 1]);
    }

    #[test]
    fn the_newest_of_several_open_ones_leads() {
        let links = [link(1, 1, "open", "main", "a"), link(2, 2, "open", "main", "b")];
        assert_eq!(numbers(&links), [2, 1]);
    }

    #[test]
    fn branches_that_point_at_each_other_still_show() {
        let links = [link(1, 1, "open", "b", "a"), link(2, 2, "open", "a", "b")];
        assert_eq!(numbers(&links).len(), 2);
    }

    #[test]
    fn a_dismissed_one_stays_away() {
        let mut dismissed = link(1, 1, "open", "main", "a");
        dismissed.source = "stack-dismissed".into();
        assert!(numbers(&[dismissed]).is_empty());
    }
}
