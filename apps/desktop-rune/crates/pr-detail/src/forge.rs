//! What differs between the places pull requests live: their addresses, words and commands.

use t3_core::{App, EnvironmentId};
use t3_store::Store;
use t3_ui::Brand;

use crate::wire::Detail;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Forge {
    GitHub,
    GitLab,
    Forgejo,
    Bitbucket,
    BitbucketDataCenter,
    AzureDevOps,
    GitCafe,
    CursorOrigin,
    TanStackSource,
}

/// A pull request's address taken apart.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub forge: Forge,
    /// As projects name the host: lower case, and with its port where the forge needs it.
    pub host: String,
    pub repository: String,
    pub number: u64,
    pub repository_url: String,
}

impl Forge {
    /// Unknown kinds read as GitHub, as in the web app.
    pub fn from_kind(kind: &str) -> Self {
        match kind {
            "gitlab" => Self::GitLab,
            "forgejo" => Self::Forgejo,
            "bitbucket" => Self::Bitbucket,
            "bitbucket-data-center" => Self::BitbucketDataCenter,
            "azure-devops" => Self::AzureDevOps,
            "gitcafe" => Self::GitCafe,
            "cursor-origin" => Self::CursorOrigin,
            "tanstack-source" => Self::TanStackSource,
            _ => Self::GitHub,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::GitHub => "GitHub",
            Self::GitLab => "GitLab",
            Self::Forgejo => "Forgejo",
            Self::Bitbucket => "Bitbucket",
            Self::BitbucketDataCenter => "Bitbucket Data Center",
            Self::AzureDevOps => "Azure DevOps",
            Self::GitCafe => "GitCafe",
            Self::CursorOrigin => "Cursor Origin",
            Self::TanStackSource => "TanStack Source",
        }
    }

    pub fn brand(self) -> Brand {
        match self {
            Self::GitHub => Brand::GithubHost,
            Self::GitLab => Brand::GitlabHost,
            Self::Forgejo => Brand::ForgejoHost,
            Self::Bitbucket => Brand::BitbucketHost,
            Self::BitbucketDataCenter => Brand::BitbucketDataCenterHost,
            Self::AzureDevOps => Brand::AzureDevopsHost,
            Self::GitCafe => Brand::GitcafeHost,
            Self::CursorOrigin => Brand::CursorOriginHost,
            Self::TanStackSource => Brand::TanstackSourceHost,
        }
    }

    /// "pull request" or what this forge calls it.
    pub fn term(self) -> &'static str {
        if self == Self::GitLab { "merge request" } else { "pull request" }
    }

    pub fn term_title(self) -> &'static str {
        if self == Self::GitLab { "Merge request" } else { "Pull request" }
    }

    pub fn short(self) -> &'static str {
        if self == Self::GitLab { "MR" } else { "PR" }
    }

    /// Activity may lack the viewer's own approval here, so "You approved" cannot be told.
    pub fn omits_verdicts(self) -> bool {
        self == Self::GitLab
    }

    /// Its dismissed reviews stay part of the conversation.
    pub fn keeps_dismissed(self) -> bool {
        self == Self::GitLab
    }

    pub fn reacts_to_reviews(self) -> bool {
        !matches!(self, Self::GitCafe | Self::GitLab | Self::BitbucketDataCenter)
    }

    pub fn reacts_to_description(self) -> bool {
        self != Self::BitbucketDataCenter
    }

    pub fn profile_url(self, login: &str, is_bot: bool, repository_url: &str) -> Option<String> {
        let origin = origin(repository_url)?;
        match self {
            Self::GitHub if is_bot || login.ends_with("[bot]") => None,
            Self::TanStackSource if login.ends_with("[bot]") => None,
            Self::GitHub | Self::GitLab => Some(format!("{origin}/{login}")),
            Self::TanStackSource => Some(format!("{origin}/@{login}")),
            _ => None,
        }
    }

    /// The page that lists a pull request's artifacts.
    pub fn artifacts_url(self, url: &str) -> Option<String> {
        let below = self == Self::GitHub && url.starts_with("https://github.com/");
        below.then(|| format!("{}/artifacts", url.trim_end_matches('/')))
    }

    pub fn checkout_command(self, detail: &Detail, repository_url: &str) -> Option<String> {
        let number = detail.number;
        let plain = |text: &str, extra: &str| {
            !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
        };
        match self {
            Self::GitHub => Some(format!("gh pr checkout {number}")),
            Self::GitLab => Some(format!("glab mr checkout {number}")),
            Self::GitCafe => Some(format!("cafe pr checkout {number}")),
            Self::CursorOrigin => Some(format!("origin pr checkout {number}")),
            Self::TanStackSource => Some(format!("src pr checkout {number}")),
            Self::AzureDevOps => Some(format!("az repos pr checkout --id {number}")),
            Self::Forgejo => Some(format!(
                "git fetch '{}' refs/pull/{number}/head && git checkout -B pulls/{number} FETCH_HEAD",
                repository_url.replace('\'', "'\\''")
            )),
            Self::Bitbucket => {
                let head = detail.head_repository_name_with_owner.as_deref()?;
                (plain(head, "._-/") && plain(&detail.head_branch, "._-/")).then(|| {
                    let branch = &detail.head_branch;
                    format!(
                        "git clone --single-branch --branch {branch} https://bitbucket.org/{head}.git t3code-pr-{number}"
                    )
                })
            }
            // Its clone address follows from the server's own settings, which are not sent.
            Self::BitbucketDataCenter => None,
        }
    }
}

fn origin(url: &str) -> Option<&str> {
    let after = url.find("://")? + 3;
    Some(url[after..].find('/').map_or(url, |slash| &url[..after + slash]))
}

/// Reads a pull request's address. Forges that share a path shape are told apart by host.
pub fn parse(url: &str) -> Option<Link> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let scheme = &url[..url.len() - rest.len()];
    let rest = rest.split(['?', '#']).next()?;
    let (authority, path) = rest.split_once('/')?;
    let authority = authority.to_lowercase();
    let host = authority.split(':').next()?.to_owned();
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let find = |words: &[&str]| {
        (0..parts.len()).find_map(|at| {
            let number = parts.get(at + words.len())?.parse().ok().filter(|number| *number > 0)?;
            parts[at..].starts_with(words).then_some((at, number))
        })
    };
    let link = |forge, host: &str, from: usize, to: usize, number| {
        let page = parts[..to].join("/");
        let repository = parts[from..to].join("/").to_lowercase();
        (to > from).then(|| Link {
            forge,
            host: host.to_owned(),
            repository,
            number,
            repository_url: format!("{scheme}{authority}/{page}"),
        })
    };
    if matches!(host.as_str(), "git.cafe" | "staging.git.cafe") {
        let (at, number) = find(&["pull"]).or_else(|| find(&["pulls"]))?;
        return link(Forge::GitCafe, &host, 0, at, number);
    }
    if host == "source.tanstack.com" {
        let (at, number) = find(&["pull"])?;
        let mut link = link(Forge::TanStackSource, &host, 0, at, number)?;
        link.repository = link.repository.trim_start_matches('@').replace("%40", "");
        return Some(link);
    }
    if matches!(host.as_str(), "cursor.com" | "www.cursor.com") {
        let (at, number) = find(&["pull"]).filter(|(at, _)| *at == 3 && parts[0] == "codebase")?;
        return link(Forge::CursorOrigin, "origin.cursor.com", 1, at, number);
    }
    if let Some((at, number)) = find(&["pullrequest"]).filter(|_| parts.contains(&"_git")) {
        return link(Forge::AzureDevOps, &authority, 0, at, number);
    }
    if let Some((at, number)) = find(&["-", "merge_requests"]).filter(|_| parts[0] != "groups") {
        return link(Forge::GitLab, &host, 0, at, number);
    }
    if let Some((at, number)) = find(&["pull"]).filter(|(at, _)| *at == 2) {
        return link(Forge::GitHub, &host, 0, at, number);
    }
    if let Some((at, number)) = find(&["pulls"]).filter(|(at, _)| *at >= 2) {
        return link(Forge::Forgejo, &authority, 0, at, number);
    }
    let (at, number) = find(&["pull-requests"])?;
    if at >= 4 && matches!(parts[at - 4], "projects" | "users") && parts[at - 2] == "repos" {
        let mut link = link(Forge::BitbucketDataCenter, &authority, 0, at, number)?;
        let person = if parts[at - 4] == "users" { "~" } else { "" };
        link.repository = format!("{person}{}/{}", parts[at - 3], parts[at - 1]).to_lowercase();
        return Some(link);
    }
    (at == 2 && host.split('.').any(|label| label == "bitbucket"))
        .then(|| link(Forge::Bitbucket, &host, 0, at, number))?
}

/// The project a pull request is read through: its own, or one on the same host.
pub fn project_for(app: &App, environment: &EnvironmentId, link: &Link) -> Option<String> {
    let host = link.host.split(':').next().unwrap_or_default();
    let key = format!("{host}/{}", link.repository);
    let store = app.try_get::<Store>()?;
    let mut nearby = None;
    for (_, project) in store.projects().filter(|(owner, _)| *owner == environment) {
        let Some(identity) = &project.repository_identity else { continue };
        let own = identity.canonical_key.eq_ignore_ascii_case(&key)
            || identity.web_url.as_deref().is_some_and(|web| {
                web.trim_end_matches('/').eq_ignore_ascii_case(&link.repository_url)
            });
        if own {
            return Some(project.id.to_string());
        }
        if identity.canonical_key.split('/').next() == Some(host) {
            nearby.get_or_insert_with(|| project.id.to_string());
        }
    }
    nearby
}

#[cfg(test)]
mod tests {
    use super::{Forge, parse};

    #[test]
    fn addresses_name_their_forge_and_repository() {
        let read = |url: &str| {
            let link = parse(url).unwrap_or_else(|| panic!("{url}"));
            (link.forge, link.host, link.repository, link.number)
        };
        let is = |forge, host: &str, repository: &str, number| {
            (forge, host.to_owned(), repository.to_owned(), number)
        };
        assert_eq!(
            read("https://github.com/Acme/Web/pull/12/files?w=1#diff"),
            is(Forge::GitHub, "github.com", "acme/web", 12)
        );
        assert_eq!(
            read("https://gitlab.com/group/sub/app/-/merge_requests/7"),
            is(Forge::GitLab, "gitlab.com", "group/sub/app", 7)
        );
        assert_eq!(
            read("http://git.local:3000/me/app/pulls/3"),
            is(Forge::Forgejo, "git.local:3000", "me/app", 3)
        );
        assert_eq!(
            read("https://dev.azure.com/org/proj/_git/repo/pullrequest/5"),
            is(Forge::AzureDevOps, "dev.azure.com", "org/proj/_git/repo", 5)
        );
        assert_eq!(
            read("https://bitbucket.acme.dev/projects/CORE/repos/api/pull-requests/9/overview"),
            is(Forge::BitbucketDataCenter, "bitbucket.acme.dev", "core/api", 9)
        );
        assert_eq!(
            read("https://cursor.com/codebase/acme/web/pull/4"),
            is(Forge::CursorOrigin, "origin.cursor.com", "acme/web", 4)
        );
        assert_eq!(
            read("https://git.cafe/acme/web/pulls/4"),
            is(Forge::GitCafe, "git.cafe", "acme/web", 4)
        );
        assert_eq!(parse("https://github.com/acme/web/issues/12"), None);
        assert_eq!(parse("https://github.com/acme/web/pull/new"), None);
    }
}
