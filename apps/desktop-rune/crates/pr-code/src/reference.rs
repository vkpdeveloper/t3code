//! Finds which project and repository a pull request's address belongs to.

use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_store::Store;

/// The fields every `pullRequests.*` call starts with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    pub project: String,
    pub host: String,
    pub repository: String,
    pub number: u64,
}

impl Reference {
    pub fn payload(&self) -> Value {
        json!({
            "projectId": self.project,
            "host": self.host,
            "repository": self.repository,
            "number": self.number,
        })
    }

    /// [`Self::payload`] with the fields of `more` added.
    pub fn with(&self, more: Value) -> Value {
        let mut payload = self.payload();
        if let (Some(payload), Value::Object(more)) = (payload.as_object_mut(), more) {
            payload.extend(more.into_iter().filter(|(_, value)| !value.is_null()));
        }
        payload
    }

    /// Names the pull request in saved drafts. Ignores case where hosts do.
    pub fn key(&self) -> String {
        json!([self.project, self.host.to_lowercase(), self.repository.to_lowercase(), self.number])
            .to_string()
    }
}

struct Address {
    host: String,
    repository: String,
    number: u64,
}

fn parse(url: &str) -> Option<Address> {
    let rest = url.split_once("://")?.1;
    let rest = rest.split(['?', '#']).next()?;
    let (host, path) = rest.split_once('/')?;
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let mark = parts.iter().rposition(|part| {
        matches!(*part, "pull" | "pulls" | "merge_requests" | "pull-requests" | "pullrequest")
    })?;
    let number = parts.get(mark + 1)?.parse().ok()?;
    let host = host.rsplit('@').next()?.to_lowercase();
    let (name, host) = match (host.split(':').next()?, parts[mark]) {
        ("cursor.com" | "www.cursor.com", _) => (parts.get(1..mark)?, "origin.cursor.com".into()),
        // Only these two name a self-hosted server together with its port.
        (_, "pulls" | "pull-requests") => (&parts[..mark], host),
        (bare, _) if !parts.contains(&"_git") => (&parts[..mark], bare.to_owned()),
        _ => (&parts[..mark], host),
    };
    let repository = match name {
        // Bitbucket Data Center: a project's repository, or a person's.
        [.., "projects", owner, "repos", name] => format!("{owner}/{name}"),
        [.., "users", owner, "repos", name] => format!("~{owner}/{name}"),
        _ => name.iter().filter(|part| **part != "-").copied().collect::<Vec<_>>().join("/"),
    };
    let repository = match host.as_str() {
        "source.tanstack.com" => repository.trim_start_matches('@').replace("%40", ""),
        _ => repository,
    };
    (!repository.is_empty()).then_some(Address { host, repository, number })
}

/// None until the project list has loaded, or when no project here can speak for the address.
pub fn resolve(app: &App, environment: &EnvironmentId, url: &str) -> Option<Reference> {
    let Address { host, repository, number } = parse(url)?;
    let store = app.try_get::<Store>()?;
    let bare = host.split(':').next().unwrap_or_default().to_owned();
    let wanted = format!("{bare}/{repository}").to_lowercase();
    let projects = || store.projects().filter(|(id, _)| *id == environment).map(|(_, p)| p);
    let host_of = |key: &str| key.split('/').next().unwrap_or_default().to_lowercase();
    let identity = |project: &t3_store::Project| {
        project.repository_identity.as_ref().map(|identity| identity.canonical_key.to_lowercase())
    };
    let project = projects()
        .find(|project| identity(project).is_some_and(|key| key == wanted))
        .or_else(|| projects().find(|p| identity(p).is_some_and(|key| host_of(&key) == bare)))?;
    Some(Reference { project: project.id.to_string(), host, repository, number })
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn reads_the_address_of_each_host() {
        let read = |url| parse(url).map(|a| (a.host, a.repository, a.number));
        let is = |url, host: &str, repository: &str, number| {
            assert_eq!(read(url), Some((host.into(), repository.into(), number)), "{url}");
        };
        is("https://github.com/acme/shop/pull/12/files#diff-1", "github.com", "acme/shop", 12);
        is("https://git.acme.dev/a/b/c/-/merge_requests/7", "git.acme.dev", "a/b/c", 7);
        is("https://bitbucket.org/acme/shop/pull-requests/3", "bitbucket.org", "acme/shop", 3);
        is("https://codeberg.org/acme/shop/pulls/9", "codeberg.org", "acme/shop", 9);
        is("http://git.local:3000/me/app/pulls/3", "git.local:3000", "me/app", 3);
        let server = "https://bitbucket.acme.dev/projects/CORE/repos/api/pull-requests/9/overview";
        is(server, "bitbucket.acme.dev", "CORE/api", 9);
        is("https://cursor.com/codebase/acme/web/pull/4", "origin.cursor.com", "acme/web", 4);
        assert_eq!(read("https://github.com/acme/shop/issues/12"), None);
        assert_eq!(read("not an address"), None);
    }
}
