//! The pull requests a `#` finds: the thread's own, the repository's latest and what the host
//! answers for a number or words.

use std::time::Duration;

use serde_json::{Value, json};
use t3_core::{App, ThreadRef};
use t3_store::{Store, Thread, Timestamp};

use crate::fold::fold;
use crate::rank::score_pull_request;
use crate::state::{Menus, rebuild};

/// How long typing has to rest before the host is asked.
const REST: Duration = Duration::from_millis(180);
const LIST_LIMIT: usize = 99;
const SHOWN: usize = 12;

/// Where a thread's pull requests are.
#[derive(Clone, Debug, PartialEq)]
pub struct Repository {
    pub project: String,
    /// `owner/name`, as the server names it.
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PullRequest {
    pub host: String,
    pub repository: String,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub author: String,
    pub head: String,
    pub base: String,
    pub state: String,
    pub draft: bool,
    pub updated: Option<Timestamp>,
}

impl PullRequest {
    fn read(value: &Value) -> Option<Self> {
        let text = |field: &str| value[field].as_str().unwrap_or_default().to_owned();
        let url = text("url");
        let host = value["host"].as_str().map(str::to_owned);
        Some(Self {
            host: host.unwrap_or_else(|| url.split('/').nth(2).unwrap_or_default().to_owned()),
            repository: text("repository"),
            number: value["number"].as_u64()?,
            title: text("title"),
            author: value["author"]["login"].as_str().unwrap_or_default().to_owned(),
            head: text("headBranch"),
            base: text("baseBranch"),
            state: text("state"),
            draft: value["isDraft"] == true,
            updated: value["updatedAt"].as_str().and_then(Timestamp::parse),
            url,
        })
    }

    pub fn key(&self) -> String {
        format!("{}/{}/{}", self.host, self.repository, self.number).to_lowercase()
    }

    pub fn is_in(&self, repository: &str) -> bool {
        self.repository.trim().eq_ignore_ascii_case(repository.trim())
    }

    /// Whether every word of the query is somewhere on its row.
    fn holds(&self, query: &str) -> bool {
        let Self { number, title, repository, head, author, base, .. } = self;
        let all = fold(&format!("#{number} {title} {repository} {head} {author} {base}"));
        fold(query).split_whitespace().all(|word| all.contains(word))
    }
}

#[derive(Clone, Debug, Default)]
struct Listing {
    entries: Vec<PullRequest>,
    /// Hosts that search themselves, so their answers count even where the row does not say why.
    searching: Vec<String>,
    failed: bool,
}

#[derive(Default)]
pub struct Pulls {
    repository: Option<Repository>,
    query: String,
    latest: Option<Listing>,
    listing: bool,
    /// What the host answered for words, or for a number that is not in a list.
    words: Option<(String, Listing)>,
    number: Option<(u64, Option<PullRequest>)>,
    /// Counts what is typed, so only the last wait asks.
    typed: u64,
}

impl Pulls {
    /// The connection was lost, and with it the answer.
    pub fn lost(&mut self) {
        self.listing = false;
    }

    /// The list closed, so nothing waits to ask any more.
    pub fn close(&mut self) {
        self.typed += 1;
    }

    fn wanted_number(&self) -> Option<u64> {
        let number: u64 = self.query.parse().ok()?;
        let listed = |listing: &Listing| listing.entries.iter().any(|pr| pr.number == number);
        (number > 0 && !self.latest.as_ref().is_some_and(listed)).then_some(number)
    }

    fn is_words(&self) -> bool {
        !self.query.bytes().all(|b| b.is_ascii_digit())
    }

    pub fn is_pending(&self) -> bool {
        self.repository.is_some()
            && (self.latest.is_none()
                || (self.is_words() && !self.has_words())
                || self.wanted_number().is_some_and(|number| !self.has_number(number)))
    }

    fn has_words(&self) -> bool {
        self.words.as_ref().is_some_and(|(query, _)| *query == self.query)
    }

    fn has_number(&self, number: u64) -> bool {
        self.number.as_ref().is_some_and(|(found, _)| *found == number)
    }

    pub fn failed(&self) -> bool {
        let words = self.words.as_ref().filter(|_| self.is_words()).map(|(_, listing)| listing);
        words.or(self.latest.as_ref()).is_some_and(|listing| listing.failed)
    }

    /// The rows for the query as it is, `linked` being the thread's own. While the host is asked,
    /// what is already here is searched, so rows stay in place.
    pub fn matches(&self, linked: &[PullRequest]) -> Vec<PullRequest> {
        let Some(repository) = &self.repository else { return Vec::new() };
        let is_linked = |pr: &PullRequest| linked.iter().any(|link| link.key() == pr.key());
        let number = self.number.iter().filter_map(|(_, found)| found.as_ref());
        let latest = self.latest.iter().flat_map(|listing| &listing.entries);
        let words = self.words.iter().flat_map(|(_, listing)| &listing.entries);
        let known = number.chain(latest).chain(words).filter(|pr| pr.is_in(&repository.name));

        let mut found: Vec<PullRequest> = if self.is_words() {
            let mine = linked.iter().filter(|pr| pr.holds(&self.query));
            let answered = self.words.as_ref().filter(|_| self.has_words());
            let searched = |pr: &&PullRequest| {
                let hosts = answered.map(|(_, listing)| &listing.searching);
                let host = hosts.is_some_and(|hosts| hosts.contains(&pr.host));
                let here = |(_, listing): &(String, Listing)| listing.entries.contains(pr);
                pr.holds(&self.query) || (host && answered.is_some_and(here))
            };
            mine.chain(known.filter(searched)).cloned().collect()
        } else {
            let named = |pr: &&PullRequest| pr.number.to_string().contains(&self.query);
            let mine = linked.iter().filter(|pr| pr.is_in(&repository.name));
            known.chain(mine).filter(named).cloned().collect()
        };

        let mut seen = std::collections::HashSet::new();
        found.retain(|pr| seen.insert(pr.key()));
        let score = |pr: &PullRequest| {
            if !self.is_words() {
                return i32::from(pr.number.to_string() == self.query);
            }
            let PullRequest { number, title, head, author, repository, .. } = pr;
            score_pull_request(*number, title, head, author, repository, &self.query)
        };
        found.sort_by_cached_key(|pr| {
            let (score, linked) = (score(pr), is_linked(pr));
            let first =
                if self.is_words() { (linked, score) } else { (score > 0, i32::from(linked)) };
            std::cmp::Reverse((first, pr.updated, pr.number))
        });
        found.truncate(SHOWN);
        found
    }
}

/// The thread's pull requests with what their host last said about them.
pub fn linked(thread: Option<&Thread>) -> Vec<PullRequest> {
    let links = thread.into_iter().flat_map(|thread| thread.pull_requests.iter().flatten());
    let read = |link: &t3_store::PullRequestLink| {
        let said = link.snapshot.as_ref().filter(|_| &*link.source != "stack-dismissed")?;
        Some(PullRequest {
            host: link.host.clone(),
            repository: link.repository.clone(),
            number: link.number,
            title: said.title.clone(),
            url: link.url.clone(),
            author: String::new(),
            head: said.head_branch.clone(),
            base: said.base_branch.clone(),
            state: said.state.as_str().to_owned(),
            draft: said.is_draft,
            updated: said.updated_at,
        })
    };
    links.filter_map(read).collect()
}

pub fn repository(app: &App, environment: &str, project: &str) -> Option<Repository> {
    let identity =
        app.get::<Store>().project(environment, project)?.repository_identity.as_ref()?;
    let full = identity.owner.as_ref().zip(identity.name.as_ref());
    let name = identity.display_name.clone().filter(|name| !name.is_empty());
    let name = name.or_else(|| full.map(|(owner, name)| format!("{owner}/{name}")))?;
    Some(Repository { project: project.to_owned(), name })
}

/// `opened` when the list was closed before, which asks for the latest again.
pub fn search(
    app: &mut App,
    thread: &ThreadRef,
    repository: Option<Repository>,
    query: &str,
    opened: bool,
) {
    let connected = app.environments.contains_key(&thread.environment);
    let Some(menu) = app.get_mut::<Menus>().find(thread) else { return };
    let pulls = &mut menu.pulls;
    if pulls.repository != repository {
        *pulls = Pulls { repository, typed: pulls.typed, ..Pulls::default() };
    }
    pulls.query = query.trim().to_owned();
    pulls.typed += 1;
    if pulls.repository.is_none() || !connected {
        return;
    }
    let typed = pulls.typed;
    let waits = pulls.is_pending() && !pulls.query.is_empty();
    if (opened || pulls.latest.is_none()) && !pulls.listing {
        pulls.listing = true;
        list(app, thread, None);
    }
    if waits {
        let thread = thread.clone();
        t3_ui::after(app, REST, move |app, _| rested(app, &thread, typed));
    }
}

/// Nothing was typed for a moment: asks for what is not here yet.
fn rested(app: &mut App, thread: &ThreadRef, typed: u64) {
    let Some(menu) = app.get_mut::<Menus>().find(thread) else { return };
    let pulls = &menu.pulls;
    if pulls.typed != typed {
        return;
    }
    if pulls.is_words() {
        if !pulls.has_words() {
            let query = pulls.query.clone();
            list(app, thread, Some(query));
        }
    } else if let Some(number) = pulls.wanted_number()
        && !pulls.has_number(number)
        && let Some(repository) = pulls.repository.clone()
    {
        let payload = json!({
            "projectId": repository.project, "repository": repository.name, "number": number,
        });
        let asked = thread.clone();
        app.call(&thread.environment, "pullRequests.detail", payload, move |app, _, reply| {
            let found = reply.ok().and_then(|reply| {
                let repository = repository.name.clone();
                Some(PullRequest { repository, ..PullRequest::read(&reply)? })
            });
            if let Some(menu) = app.get_mut::<Menus>().find(&asked) {
                menu.pulls.number = Some((number, found));
            }
            rebuild(app, &asked);
        });
    }
}

/// The repository's latest, or what its host finds for `query`.
fn list(app: &mut App, thread: &ThreadRef, query: Option<String>) {
    let Some(menu) = app.get_mut::<Menus>().find(thread) else { return };
    let Some(repository) = menu.pulls.repository.clone() else { return };
    let mut payload =
        json!({ "state": "all", "projectId": repository.project, "limit": LIST_LIMIT });
    if let Some(query) = &query {
        payload["query"] = json!(query);
    }
    let asked = thread.clone();
    app.call(&thread.environment, "pullRequests.list", payload, move |app, _, reply| {
        let listing = reply.map_or_else(
            |_| Listing { failed: true, ..Listing::default() },
            |reply| read_listing(&reply, &repository.project),
        );
        if let Some(menu) = app.get_mut::<Menus>().find(&asked)
            && menu.pulls.repository.as_ref() == Some(&repository)
        {
            match query {
                Some(query) => menu.pulls.words = Some((query, listing)),
                None => {
                    menu.pulls.listing = false;
                    menu.pulls.latest = Some(listing);
                }
            }
        }
        rebuild(app, &asked);
    });
}

fn read_listing(reply: &Value, project: &str) -> Listing {
    let mine = |value: &&Value| value["projectId"] == *project;
    let all = |field: &str| reply[field].as_array().map_or(&[][..], Vec::as_slice);
    let searching = all("providers").iter().filter(|provider| provider["searchesOnHost"] == true);
    Listing {
        entries: all("entries").iter().filter(mine).filter_map(PullRequest::read).collect(),
        searching: searching.filter_map(|p| p["host"].as_str().map(str::to_owned)).collect(),
        failed: all("errors").iter().any(|error| mine(&error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pull(number: u64, title: &str, updated: i64) -> PullRequest {
        PullRequest {
            host: "github.com".into(),
            repository: "o/r".into(),
            number,
            title: title.into(),
            updated: Some(Timestamp(updated)),
            ..PullRequest::default()
        }
    }

    fn found(pulls: &Pulls, linked: &[PullRequest]) -> Vec<u64> {
        pulls.matches(linked).iter().map(|pr| pr.number).collect()
    }

    #[test]
    fn the_exact_number_then_linked_then_latest() {
        let entries = vec![pull(12, "a", 1), pull(120, "b", 9), pull(212, "c", 5), pull(7, "d", 9)];
        let mut pulls = Pulls {
            repository: Some(Repository { project: "p".into(), name: "O/R".into() }),
            latest: Some(Listing { entries, ..Listing::default() }),
            query: "12".into(),
            ..Pulls::default()
        };
        assert_eq!(found(&pulls, &[pull(212, "c", 5)]), [12, 212, 120]);
        pulls.query = String::new();
        assert_eq!(found(&pulls, &[]), [120, 7, 212, 12]);
        assert!(!pulls.is_pending());
        pulls.query = "99".into();
        assert!(pulls.is_pending());
    }

    #[test]
    fn words_search_what_is_here_until_the_host_answers() {
        let entries = vec![pull(1, "Fix sync", 1), pull(2, "Other", 2)];
        let mut pulls = Pulls {
            repository: Some(Repository { project: "p".into(), name: "o/r".into() }),
            latest: Some(Listing { entries, ..Listing::default() }),
            query: "sync".into(),
            ..Pulls::default()
        };
        assert!(pulls.is_pending());
        assert_eq!(found(&pulls, &[]), [1]);
        let answer = Listing {
            entries: vec![pull(3, "Says it in the body", 3), pull(1, "Fix sync", 1)],
            searching: vec!["github.com".into()],
            failed: false,
        };
        pulls.words = Some(("sync".into(), answer));
        assert!(!pulls.is_pending());
        assert_eq!(found(&pulls, &[]), [1, 3]);
    }
}
