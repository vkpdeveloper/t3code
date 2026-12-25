//! Which issue a web address names, and through which project it can be read. An address only
//! resolves on a host one of the projects lives on, so a lookalike stays an ordinary link.

use std::sync::Arc;

use t3_store::{Project, RepositoryIdentity};

use crate::model::{IssueRef, TrackerBinding, Trackers};

const LINEAR: &str = "linear";
const LINEAR_HOST: &str = "linear.app";

/// A repository whose issues are a project's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub tracker: String,
    pub host: String,
    pub scope: String,
}

/// The project's repository, then the fork its `origin` remote names when that is on the same host.
pub fn bindings(identity: &RepositoryIdentity) -> Vec<Binding> {
    let Some(tracker) = identity.provider.as_deref().filter(|kind| *kind != "unknown") else {
        return Vec::new();
    };
    let host_of = |key: &str| key.split('/').next().unwrap_or("").trim().to_lowercase();
    let host = host_of(&identity.canonical_key);
    let owned = || Some(format!("{}/{}", identity.owner.as_ref()?, identity.name.as_ref()?));
    let path = identity.display_name.clone().or_else(owned);
    let bind = |path: String| {
        let scope = if tracker == "azure-devops" { azure_scope(&host, &path)? } else { path };
        Some(Binding { tracker: tracker.to_owned(), host: host.clone(), scope })
    };
    let Some(primary) = path.and_then(bind) else { return Vec::new() };
    let fork = identity.origin.as_ref().and_then(|origin| {
        let key = origin.get("canonicalKey")?.as_str()?;
        let (_, path) = key.split_once('/').filter(|_| host_of(key) == host)?;
        let named = origin.get("displayName").and_then(|name| name.as_str());
        bind(named.unwrap_or(path).to_owned())
    });
    let fork = fork.filter(|fork| !fork.scope.eq_ignore_ascii_case(&primary.scope));
    [primary].into_iter().chain(fork).collect()
}

/// Work items belong to an Azure project, which is above the repository.
fn azure_scope(host: &str, path: &str) -> Option<String> {
    let parts: Vec<String> = path.split('/').filter(|part| !part.is_empty()).map(decoded).collect();
    let at = parts.iter().position(|part| part == "_git");
    let legacy = host.ends_with(".visualstudio.com");
    match at {
        Some(2) => Some(parts[..2].join("/")),
        Some(0) if legacy => parts.get(1).cloned(),
        Some(1) if host == "dev.azure.com" => Some(format!("{}/{}", parts[0], parts.get(2)?)),
        Some(1) if legacy && parts[0].eq_ignore_ascii_case("defaultcollection") => {
            parts.get(2).cloned()
        }
        Some(1) if legacy => Some(parts[0].clone()),
        _ => None,
    }
}

fn decoded(part: &str) -> String {
    let bytes = part.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = part.get(at + 1..at + 3).filter(|_| bytes[at] == b'%');
        match hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| part.to_owned())
}

struct Address<'a> {
    secure: bool,
    /// With its port.
    authority: String,
    path: Vec<&'a str>,
}

fn address(url: &str) -> Option<Address<'_>> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let secure = scheme.eq_ignore_ascii_case("https");
    if !secure && !scheme.eq_ignore_ascii_case("http") {
        return None;
    }
    let rest = rest.split(['?', '#']).next()?;
    let (authority, path) = rest.split_once('/')?;
    let authority = authority.rsplit('@').next()?.to_lowercase();
    Some(Address { secure, authority, path: path.split('/').collect() })
}

/// The scope and number a path names on a host of `tracker`, in the scope's lower case.
fn issue_path(tracker: &str, path: &[&str]) -> Option<(String, String)> {
    let route: &[&[&str]] = match tracker {
        "gitlab" => &[&["-", "issues"], &["-", "issues", "incident"], &["-", "work_items"]],
        "azure-devops" => &[&["_workitems", "edit"]],
        "github" | "gitcafe" | "tanstack-source" | "forgejo" => &[&["issues"]],
        _ => return None,
    };
    route.iter().find_map(|route| {
        let at = (1..path.len()).find(|at| path[*at..].starts_with(route))?;
        let number: u64 = path.get(at + route.len())?.parse().ok().filter(|number| *number > 0)?;
        let scope = &path[..at];
        let fits = match tracker {
            "gitlab" => scope.len() >= 2 && scope[0] != "groups",
            "forgejo" => scope.len() >= 2,
            "azure-devops" => scope.len() <= 2,
            _ => scope.len() == 2,
        };
        let scope = scope.iter().map(|part| decoded(part)).collect::<Vec<_>>().join("/");
        let scope = scope.trim_start_matches('@').to_lowercase();
        fits.then(|| (scope, number.to_string()))
    })
}

/// How to ask the server for the issue at `url`: through the project that owns its repository or
/// team, else through any project on the same host. Linear needs `trackers`.
pub fn resolve(
    url: &str,
    projects: &[Arc<Project>],
    trackers: Option<&Trackers>,
) -> Option<IssueRef> {
    let address = address(url)?;
    let host = address.authority.split(':').next().unwrap_or("");
    let mut lender = None;
    for project in projects {
        let identity = project.repository_identity.as_ref();
        for binding in identity.map(bindings).unwrap_or_default() {
            if binding.host != host && binding.host != address.authority {
                continue;
            }
            let Some((scope, key)) = issue_path(&binding.tracker, &address.path) else { continue };
            let own = binding.scope.to_lowercase();
            // On legacy Azure hosts the default collection may be left out.
            let same = own == scope
                || (host.ends_with(".visualstudio.com")
                    && own == scope.trim_start_matches("defaultcollection/"));
            let reference = IssueRef {
                project_id: project.id.clone(),
                tracker: binding.tracker,
                host: Some(binding.host),
                scope: if same { own } else { scope },
                key,
                account_id: None,
            };
            if same {
                return Some(reference);
            }
            lender.get_or_insert(reference);
        }
    }
    lender.or_else(|| linear(&address, projects, trackers?))
}

/// Whether only [`Trackers`] can resolve the address.
pub fn needs_trackers(url: &str) -> bool {
    address(url).is_some_and(|address| linear_path(&address).is_some())
}

/// `https://linear.app/{workspace}/issue/{TEAM}-{number}`: the workspace, team and key.
fn linear_path<'a>(address: &Address<'a>) -> Option<(&'a str, &'a str, &'a str)> {
    let [workspace, "issue", key, ..] = address.path[..] else { return None };
    let (team, number) = key.rsplit_once('-')?;
    let named = team.starts_with(|c: char| c.is_ascii_uppercase())
        && team.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    let numbered = !number.starts_with('0') && number.parse::<u64>().is_ok();
    let ours = address.secure && address.authority == LINEAR_HOST;
    (ours && named && numbered && !workspace.is_empty()).then_some((workspace, team, key))
}

/// Team keys repeat across workspaces, so only an account of the workspace in the link will do.
fn linear(address: &Address, projects: &[Arc<Project>], trackers: &Trackers) -> Option<IssueRef> {
    let (workspace, team, key) = linear_path(address)?;
    let accounts: Vec<Option<&str>> = trackers
        .trackers
        .iter()
        .chain(&trackers.accounts)
        .filter(|account| {
            let named = account.workspace.as_deref();
            account.tracker == LINEAR
                && account.account.is_some()
                && named.is_some_and(|name| name.eq_ignore_ascii_case(workspace))
        })
        .map(|account| account.account_id.as_deref())
        .collect();
    let bound: Vec<(&Arc<Project>, &TrackerBinding)> = projects
        .iter()
        .filter_map(|project| {
            let added = trackers.account_bindings.get(&*project.id);
            Some((project, added.or_else(|| trackers.bindings.get(&*project.id))?))
        })
        .filter(|(_, binding)| {
            binding.tracker == LINEAR && accounts.contains(&binding.account_id.as_deref())
        })
        .collect();
    let scope_in = |binding: &TrackerBinding| {
        let mut scopes = std::iter::once(&binding.scope).chain(&binding.additional_scopes);
        scopes.find(|scope| scope.eq_ignore_ascii_case(team)).cloned()
    };
    let own = bound.iter().find_map(|(project, binding)| Some((*project, scope_in(binding)?)));
    let (project, scope) = match own {
        Some(own) => own,
        None => (bound.first()?.0, team.to_owned()),
    };
    Some(IssueRef {
        project_id: project.id.clone(),
        tracker: LINEAR.to_owned(),
        host: Some(LINEAR_HOST.to_owned()),
        scope,
        key: key.to_owned(),
        account_id: None,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn project(id: &str, provider: &str, key: &str, name: &str, origin: Value) -> Arc<Project> {
        let project = json!({
            "id": id, "title": id, "workspaceRoot": "/", "createdAt": "2026-01-01T00:00:00Z",
            "updatedAt": "2026-01-01T00:00:00Z",
            "repositoryIdentity": {
                "canonicalKey": key, "provider": provider, "displayName": name, "origin": origin,
            },
        });
        Arc::new(serde_json::from_value(project).unwrap())
    }

    fn found(url: &str, projects: &[Arc<Project>]) -> Option<(String, String, String)> {
        let it = resolve(url, projects, None)?;
        Some((it.project_id.to_string(), it.scope, it.key))
    }

    fn named(project: &str, scope: &str, key: &str) -> Option<(String, String, String)> {
        Some((project.into(), scope.into(), key.into()))
    }

    #[test]
    fn a_link_prefers_the_project_that_owns_it_and_borrows_any_on_the_host() {
        let fork = json!({ "canonicalKey": "github.com/me/atlas" });
        let projects = [
            project("other", "github", "github.com/acme/other", "acme/other", Value::Null),
            project("atlas", "github", "github.com/acme/atlas", "Acme/Atlas", fork),
        ];
        let at = |url| found(url, &projects);
        assert_eq!(at("https://github.com/acme/atlas/issues/7"), named("atlas", "acme/atlas", "7"));
        assert_eq!(at("https://github.com/me/atlas/issues/7#x"), named("atlas", "me/atlas", "7"));
        assert_eq!(at("https://github.com/x/y/issues/3?a=1"), named("other", "x/y", "3"));
        assert_eq!(at("https://github.com/acme/atlas/pull/7"), None);
        assert_eq!(at("https://github.com/acme/atlas/issues/0"), None);
        assert_eq!(at("https://github.com.evil.test/acme/atlas/issues/7"), None);
    }

    #[test]
    fn each_host_has_its_own_address() {
        let one = |kind, key: &str, name: &str| [project("p", kind, key, name, Value::Null)];
        let lab = one("gitlab", "git.acme.test/team/sub/app", "team/sub/app");
        let work = "https://git.acme.test:8443/Team/sub/app/-/work_items/12";
        assert_eq!(found(work, &lab), named("p", "team/sub/app", "12"));
        assert_eq!(found("https://git.acme.test/groups/team/-/issues/1", &lab), None);

        let azure =
            one("azure-devops", "dev.azure.com/acme/big app/_git/app", "acme/Big%20App/_git/app");
        let item = "https://dev.azure.com/acme/Big%20App/_workitems/edit/5";
        assert_eq!(found(item, &azure), named("p", "acme/big app", "5"));
    }

    #[test]
    fn linear_needs_an_account_of_that_workspace() {
        let projects = [
            project("a", "github", "github.com/a/a", "a/a", Value::Null),
            project("b", "github", "github.com/b/b", "b/b", Value::Null),
        ];
        let trackers: Trackers = serde_json::from_value(json!({
            "trackers": [{ "tracker": "linear", "accountId": "1", "workspace": "acme", "account": "ada" }],
            "bindings": {
                "a": { "tracker": "linear", "accountId": "1", "scope": "OPS" },
                "b": { "tracker": "linear", "accountId": "1", "scope": "WEB", "additionalScopes": ["ENG"] },
            },
        }))
        .unwrap();
        let at = |url| resolve(url, &projects, Some(&trackers)).map(|it| (it.project_id, it.scope));
        assert_eq!(
            at("https://linear.app/acme/issue/ENG-9/title"),
            Some(("b".into(), "ENG".into()))
        );
        assert_eq!(at("https://linear.app/acme/issue/NEW-9"), Some(("a".into(), "NEW".into())));
        assert_eq!(at("https://linear.app/elsewhere/issue/ENG-9"), None);
        assert!(needs_trackers("https://linear.app/acme/issue/ENG-9"));
        assert!(!needs_trackers("https://github.com/a/a/issues/9"));
    }
}
