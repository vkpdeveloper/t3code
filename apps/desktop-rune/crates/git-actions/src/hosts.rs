//! The hosts a repository can live on, as `packages/source-control-*` define them.

/// Where the address in front of a new repository's name comes from.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum PublishTo {
    Always(&'static str),
    /// The server you signed in to.
    SignedIn,
    /// The server has to look at the checkout.
    Checkout,
}

pub(crate) struct Host {
    pub kind: &'static str,
    pub label: &'static str,
    /// What a repository's path looks like.
    pub path_hint: &'static str,
    pub publish_to: PublishTo,
}

const fn host(
    kind: &'static str,
    label: &'static str,
    path_hint: &'static str,
    publish_to: PublishTo,
) -> Host {
    Host { kind, label, path_hint, publish_to }
}

use PublishTo::{Always, Checkout, SignedIn};

pub(crate) static HOSTS: [Host; 9] = [
    host("github", "GitHub", "owner/repo", Always("github.com")),
    host("cursor-origin", "Cursor Origin", "owner/repo", Always("origin.cursor.com")),
    host("gitlab", "GitLab", "group/project", Checkout),
    host("gitcafe", "GitCafe", "owner/repo", Always("git.cafe")),
    host("tanstack-source", "TanStack Source", "owner/repo", Always("source.tanstack.com")),
    host("forgejo", "Forgejo / Gitea", "owner/repo", SignedIn),
    host("bitbucket", "Bitbucket", "workspace/repository", Always("bitbucket.org")),
    host("bitbucket-data-center", "Bitbucket Data Center", "PROJECT/repository", SignedIn),
    host("azure-devops", "Azure DevOps", "project/repository", Always("dev.azure.com")),
];

pub(crate) fn host_of(kind: &str) -> Option<&'static Host> {
    HOSTS.iter().find(|host| host.kind == kind)
}

/// Which word the host uses, for the `term` in messages: a merge request (`mr`), a pull request
/// (`pr`), or a change request (`cr`) where the host is unknown.
pub(crate) fn term(kind: Option<&str>) -> &'static str {
    match kind {
        Some("gitlab") => "mr",
        Some(kind) if host_of(kind).is_none() => "cr",
        _ => "pr",
    }
}
