//! Several servers, one list: which server reads which repository, and how their answers add up.

use std::collections::{BTreeMap, HashMap, HashSet};

use t3_core::EnvironmentId;

use crate::model::{ListResult, ProjectError, Provider, Row};

/// One request may name this many projects.
const PROJECTS_PER_READ: usize = 100;

/// Newest first; what has no readable time goes last.
pub fn recency(left: Option<i64>, right: Option<i64>) -> std::cmp::Ordering {
    // `None` sorts below every time, so the reversed comparison already puts it last.
    right.cmp(&left)
}

#[derive(Clone, Debug, Default)]
pub struct Merged {
    /// Who each server is signed in as, by server and host.
    pub viewers: HashMap<(EnvironmentId, String), String>,
    pub providers: Vec<Provider>,
    pub rows: Vec<Row>,
    pub errors: Vec<ProjectError>,
    pub truncated: bool,
}

impl Merged {
    pub fn viewer(&self, row: &crate::model::Entry) -> Option<String> {
        let held = || self.viewers.get(&(row.environment.clone(), row.host.clone())).cloned();
        let viewer = row.viewer.clone().or_else(held)?.trim().to_lowercase();
        (!viewer.is_empty()).then_some(viewer)
    }

    pub fn authored_by_viewer(&self, row: &crate::model::Entry) -> bool {
        self.viewer(row).is_some_and(|viewer| row.author_login().trim().to_lowercase() == viewer)
    }
}

/// The first server to answer keeps a change request several of them read, and a newer copy from
/// that same server replaces it.
pub fn merge<'a>(
    answers: impl IntoIterator<Item = (&'a EnvironmentId, &'a ListResult, &'a [Row])>,
) -> Merged {
    let mut merged = Merged::default();
    let mut held: HashMap<String, usize> = HashMap::new();
    for (environment, answer, rows) in answers {
        for (host, login) in &answer.viewers {
            merged.viewers.insert((environment.clone(), host.clone()), login.clone());
        }
        for provider in &answer.providers {
            match merged.providers.iter_mut().find(|held| held.host == provider.host) {
                Some(held) => {
                    let searches = held.searches_on_host && provider.searches_on_host;
                    if !held.configured {
                        *held = provider.clone();
                    }
                    held.searches_on_host = searches;
                }
                None => merged.providers.push(provider.clone()),
            }
        }
        for row in rows {
            match held.get(&row.url) {
                None => {
                    held.insert(row.url.clone(), merged.rows.len());
                    merged.rows.push(row.clone());
                }
                Some(&at) => {
                    let current = &mut merged.rows[at];
                    if current.environment == row.environment && row.updated > current.updated {
                        *current = row.clone();
                    }
                }
            }
        }
        for error in &answer.errors {
            if !merged.errors.contains(error) {
                merged.errors.push(error.clone());
            }
        }
        merged.truncated |= answer.truncated;
    }
    merged.rows.sort_by(|left, right| recency(left.updated, right.updated));
    merged
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub environment: EnvironmentId,
    pub project: String,
    /// The repository, the same on every server that has a copy.
    pub repository: Option<String>,
    pub host: Option<String>,
}

/// What each server's answers said about the hosts it can read.
#[derive(Clone, Debug, Default)]
pub struct HostReads {
    configured: HashMap<(EnvironmentId, String), bool>,
    of_project: HashMap<(EnvironmentId, String), String>,
}

impl HostReads {
    pub fn remember(&mut self, environment: &EnvironmentId, providers: &[Provider]) {
        for provider in providers {
            let host = provider.host.to_lowercase();
            for project in provider.project_ids.iter().flatten() {
                self.of_project.insert((environment.clone(), project.clone()), host.clone());
            }
            self.configured.insert((environment.clone(), host), provider.configured);
        }
    }

    fn unreadable(&self, candidate: &Candidate) -> bool {
        let seen = self.of_project.get(&(candidate.environment.clone(), candidate.project.clone()));
        let Some(host) = seen.or(candidate.host.as_ref()) else { return false };
        self.configured.get(&(candidate.environment.clone(), host.clone())) == Some(&false)
    }
}

/// One server's part of the list. `projects` is `None` when it reads everything it has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Share {
    pub environment: EnvironmentId,
    pub projects: Option<Vec<String>>,
}

/// A repository checked out on several servers is read by one: the one that can be reached and
/// can read its host, then the first in order.
pub fn share_out(
    candidates: &[Candidate],
    environments: &[EnvironmentId],
    hosts: &HostReads,
    unreachable: &HashSet<EnvironmentId>,
) -> Vec<Share> {
    let rank = |environment: &EnvironmentId| environments.iter().position(|id| id == environment);
    let cost = |candidate: &Candidate| {
        let away = unreachable.contains(&candidate.environment);
        (2 * u8::from(away) + u8::from(hosts.unreadable(candidate)), rank(&candidate.environment))
    };
    let mut owners: HashMap<String, &Candidate> = HashMap::new();
    let known = candidates.iter().filter(|candidate| rank(&candidate.environment).is_some());
    for candidate in known.clone() {
        let Some(repository) = &candidate.repository else { continue };
        let owner = owners.entry(repository.to_lowercase()).or_insert(candidate);
        if cost(candidate) < cost(owner) {
            *owner = candidate;
        }
    }
    let mut listed: BTreeMap<Option<usize>, (Vec<String>, usize)> = BTreeMap::new();
    for candidate in known {
        let (projects, total) = listed.entry(rank(&candidate.environment)).or_default();
        *total += 1;
        let owner = candidate.repository.as_ref().and_then(|r| owners.get(&r.to_lowercase()));
        if owner.is_none_or(|owner| owner.environment == candidate.environment) {
            projects.push(candidate.project.clone());
        }
    }
    let mut shares = Vec::new();
    for (rank, (projects, total)) in listed {
        let Some(environment) = rank.and_then(|rank| environments.get(rank)) else { continue };
        if projects.len() == total {
            shares.push(Share { environment: environment.clone(), projects: None });
            continue;
        }
        shares.extend(projects.chunks(PROJECTS_PER_READ).map(|chunk| Share {
            environment: environment.clone(),
            projects: Some(chunk.to_vec()),
        }));
    }
    shares
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::model::Entry;

    fn env(id: &str) -> EnvironmentId {
        id.into()
    }

    fn row(environment: &str, url: &str, updated: Option<i64>, title: &str) -> Row {
        Arc::new(Entry {
            environment: env(environment),
            url: url.into(),
            updated,
            title: title.into(),
            ..Entry::default()
        })
    }

    fn titles(merged: &Merged) -> Vec<&str> {
        merged.rows.iter().map(|row| row.title.as_str()).collect()
    }

    #[test]
    fn first_server_keeps_a_shared_row_and_order_is_newest_first() {
        let (a, b) = (env("a"), env("b"));
        let answer = ListResult::default();
        let first = [
            row("a", "u/1", Some(10), "old copy"),
            row("a", "u/2", None, "undated"),
            row("a", "u/1", Some(20), "new copy"),
        ];
        let second =
            [row("b", "u/1", Some(99), "other server"), row("b", "u/3", Some(30), "third")];
        let merged = merge([(&a, &answer, &first[..]), (&b, &answer, &second[..])]);
        assert_eq!(titles(&merged), ["third", "new copy", "undated"]);
    }

    #[test]
    fn a_host_searches_only_if_every_server_can() {
        let provider = |searches_on_host, configured| ListResult {
            providers: vec![Provider {
                host: "github.com".into(),
                searches_on_host,
                configured,
                ..Provider::default()
            }],
            ..ListResult::default()
        };
        let (a, b) = (env("a"), env("b"));
        let (left, right) = (provider(true, false), provider(false, true));
        let merged = merge([(&a, &left, &[][..]), (&b, &right, &[][..])]);
        assert!(merged.providers[0].configured && !merged.providers[0].searches_on_host);
    }

    fn candidate(environment: &str, project: &str, repository: Option<&str>) -> Candidate {
        Candidate {
            environment: env(environment),
            project: project.into(),
            repository: repository.map(Into::into),
            host: Some("github.com".into()),
        }
    }

    fn share(environment: &str, projects: Option<&[&str]>) -> Share {
        let projects = projects.map(|ids| ids.iter().map(|id| (*id).to_owned()).collect());
        Share { environment: env(environment), projects }
    }

    #[test]
    fn a_shared_repository_is_read_once_by_the_server_that_can() {
        let environments = [env("a"), env("b")];
        let candidates = [
            candidate("a", "a1", Some("github.com/acme/atlas")),
            candidate("a", "a2", None),
            candidate("b", "b1", Some("GitHub.com/Acme/Atlas")),
            candidate("b", "b2", Some("github.com/acme/other")),
        ];
        let mut hosts = HostReads::default();
        let none = HashSet::new();
        let split = share_out(&candidates, &environments, &hosts, &none);
        assert_eq!(split, [share("a", None), share("b", Some(&["b2"]))]);

        let away = HashSet::from([env("a")]);
        let split = share_out(&candidates, &environments, &hosts, &away);
        assert_eq!(split, [share("a", Some(&["a2"])), share("b", None)]);

        hosts.remember(
            &env("a"),
            &[Provider { host: "GitHub.com".into(), configured: false, ..Provider::default() }],
        );
        let split = share_out(&candidates, &environments, &hosts, &none);
        assert_eq!(split, [share("a", Some(&["a2"])), share("b", None)]);
    }

    #[test]
    fn a_server_with_nothing_of_its_own_is_not_asked_and_long_lists_split() {
        let environments = [env("a"), env("b")];
        let mut candidates = vec![candidate("a", "a1", Some("r")), candidate("b", "b1", Some("r"))];
        let split = share_out(&candidates, &environments, &HostReads::default(), &HashSet::new());
        assert_eq!(split, [share("a", None)]);
        candidates.extend((0..150).map(|i| candidate("b", &format!("p{i}"), None)));
        let split = share_out(&candidates, &environments, &HostReads::default(), &HashSet::new());
        let sizes = split.iter().map(|share| share.projects.as_ref().map_or(0, Vec::len));
        assert_eq!(sizes.collect::<Vec<_>>(), [0, 100, 50]);
    }
}
