//! What the app knows about the places change requests live, as `packages/source-control-*` say.

use t3_store::RepositoryIdentity;

pub fn label(kind: &str) -> &'static str {
    match kind {
        "github" => "GitHub",
        "gitlab" => "GitLab",
        "bitbucket" => "Bitbucket",
        "bitbucket-data-center" => "Bitbucket Data Center",
        "azure-devops" => "Azure DevOps",
        "forgejo" => "Forgejo",
        "gitcafe" => "GitCafe",
        "cursor-origin" => "Cursor Origin",
        "tanstack-source" => "TanStack Source",
        _ => "host",
    }
}

/// `host.example:8443` out of an http address.
fn authority(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    (!host.is_empty()).then(|| host.to_lowercase())
}

/// The host a repository's change requests are listed under.
pub fn of(identity: &RepositoryIdentity) -> Option<String> {
    let kind = identity.provider.as_deref()?;
    let named = || {
        let first = identity.canonical_key.split('/').next().unwrap_or_default();
        if first.is_empty() { kind.to_owned() } else { first.to_lowercase() }
    };
    // These run on anyone's server, where the port is part of telling two apart.
    if matches!(kind, "forgejo" | "bitbucket-data-center") {
        let remote = || identity.locator.get("remoteUrl").and_then(|url| authority(url.as_str()?));
        return identity
            .web_url
            .as_deref()
            .and_then(authority)
            .or_else(remote)
            .or_else(|| Some(named()));
    }
    Some(named())
}

/// What can be done to a change request when its server is too old to say.
pub fn actions_when_unreported(kind: &str) -> &'static [&'static str] {
    if kind == "github" { &["close", "merge", "ready", "reopen"] } else { &[] }
}

/// Whether one read covers the whole host, rather than one read for each repository.
pub fn lists_whole_host(kind: &str) -> bool {
    kind == "github"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_hosted_forges_keep_their_port() {
        let identity = |provider: &str, web_url: Option<&str>| RepositoryIdentity {
            canonical_key: "Git.Acme.dev/acme/atlas".into(),
            provider: Some(provider.into()),
            web_url: web_url.map(Into::into),
            ..Default::default()
        };
        let web = Some("https://git.acme.dev:8443/acme/atlas");
        assert_eq!(of(&identity("github", web)).as_deref(), Some("git.acme.dev"));
        assert_eq!(of(&identity("forgejo", web)).as_deref(), Some("git.acme.dev:8443"));
        assert_eq!(of(&identity("forgejo", None)).as_deref(), Some("git.acme.dev"));
    }
}
