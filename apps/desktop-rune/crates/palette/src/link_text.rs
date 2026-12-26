//! Reads `t3code://new?..` links. Everything in one comes from outside.

use rune_url::Url;

/// Hosts a link may clone from: these names, or a self-hosted server that says what it runs.
const HOSTS: [&str; 6] = [
    "git.cafe",
    "dev.azure.com",
    "visualstudio.com",
    "codeberg.org",
    "source.tanstack.com",
    "origin.cursor.com",
];
const SOFTWARE: [&str; 5] = ["github", "gitlab", "bitbucket", "gitea", "forgejo"];

#[derive(Clone, Debug, PartialEq)]
pub struct Repository {
    pub host: String,
    pub path: String,
}

impl Repository {
    /// With its host, unless that is GitHub.
    pub fn name(&self) -> String {
        if self.host == "github.com" { self.path.clone() } else { self.key() }
    }

    pub fn key(&self) -> String {
        format!("{}/{}", self.host, self.path)
    }

    pub fn url(&self) -> String {
        format!("https://{}", self.key())
    }

    /// Whether a project with this canonical key is a checkout of it. GitCafe mirrors GitHub
    /// under the same paths.
    pub fn is_key(&self, key: &str) -> bool {
        let is = |host: &str| key.eq_ignore_ascii_case(&format!("{host}/{}", self.path));
        let is_mirror = self.host == "github.com" && (is("git.cafe") || is("staging.git.cafe"));
        is(&self.host) || is_mirror
    }
}

#[derive(Debug, PartialEq)]
pub struct Link {
    pub prompt: Option<String>,
    pub repository: Option<Repository>,
    /// A pull request's address, whose repository is `repository`.
    pub pull_request: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
}

/// None when it is not a new thread link. The error is a message for the person.
pub fn parse(link: &str) -> Option<Result<Link, &'static str>> {
    let url = Url::parse(link).ok()?;
    let ours = url.scheme() == "t3code" || url.scheme().starts_with("t3code-");
    if !ours || url.host_str() != Some("new") || !matches!(url.path(), "" | "/") {
        return None;
    }
    let parameter = |name: &str| {
        let found = url.query_pairs().find(|(key, _)| key == name);
        found.map(|(_, value)| value.into_owned())
    };
    let word =
        |name: &str| parameter(name).map(|it| it.trim().to_owned()).filter(|it| !it.is_empty());
    let prompt = parameter("prompt");
    if let Some(pr) = parameter("pr") {
        let read = pull_request(pr.trim()).map(|(repository, address)| Link {
            prompt,
            repository: Some(repository),
            pull_request: Some(address),
            provider: None,
            model: None,
        });
        return Some(read.ok_or("This link names a pull request T3 Code cannot read."));
    }
    let named = parameter("repo");
    let repository = named.as_deref().and_then(|named| repository(named.trim()));
    if named.is_some() && repository.is_none() {
        return Some(Err("This link names a repository T3 Code cannot read."));
    }
    Some(Ok(Link {
        prompt,
        repository,
        pull_request: None,
        provider: word("provider").map(|it| it.to_lowercase()),
        model: word("model"),
    }))
}

fn is_name(part: &str) -> bool {
    let fine = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~' | '@');
    !part.is_empty() && part.chars().all(fine) && !part.chars().all(|c| c == '.')
}

pub fn plain_prompt(raw: &str) -> Option<String> {
    let mut rest = raw;
    let mut out = String::new();
    while let Some((before, after)) = rest.split_once("](t3-context://v1/") {
        let (prefix, label) = before.rsplit_once('[')?;
        let (_, tail) = after.split_once(')')?;
        out.push_str(prefix.strip_suffix('!').unwrap_or(prefix));
        out.push_str(label);
        rest = tail;
    }
    out.push_str(rest);
    (!out.contains("t3-context://")).then_some(out)
}

pub fn share(
    prompt: &str,
    repository: Option<&Repository>,
    selection: Option<(&str, &str)>,
) -> String {
    let mut fields = vec![("prompt", prompt)];
    let url;
    if let Some(repo) = repository {
        url = if repo.host == "github.com" { repo.path.clone() } else { repo.url() };
        fields.push(("repo", &url));
        if let Some((provider, model)) = selection {
            fields.push(("provider", provider));
            if !model.is_empty() {
                fields.push(("model", model));
            }
        }
    }
    format!("https://app.t3.codes/new?{}", rune_url::form::encode_pairs(fields))
}

/// `owner/name` alone means GitHub.
pub fn repository(named: &str) -> Option<Repository> {
    let (host, path) = match named.split_once("://") {
        None => ("github.com".to_owned(), named.to_owned()),
        Some(_) => {
            let url =
                Url::parse(named).ok().filter(|url| matches!(url.scheme(), "http" | "https"))?;
            let host = url.host_str()?.to_lowercase();
            (host.strip_prefix("www.").unwrap_or(&host).to_owned(), url.path().to_owned())
        }
    };
    let ends = |known: &&str| host == **known || host.ends_with(&format!(".{known}"));
    let known = HOSTS.iter().any(ends) || SOFTWARE.iter().any(|it| host.contains(it));
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let parts: Vec<&str> = path.split('/').collect();
    let deep =
        if matches!(&*host, "github.com" | "bitbucket.org" | "codeberg.org") { 2 } else { 8 };
    let fine = (2..=deep).contains(&parts.len()) && parts.iter().all(|part| is_name(part));
    (known && fine).then(|| Repository { host, path: path.to_owned() })
}

/// `owner/name/12`, `owner/name#12` or an address.
fn pull_request(named: &str) -> Option<(Repository, String)> {
    if !named.contains("://") {
        let (path, number) = named.rsplit_once(['#', '/'])?;
        let (found, number) = (repository(path)?, number.parse::<u64>().ok()?);
        let address = format!("{}/pull/{number}", found.url());
        return Some((found, address));
    }
    let address = named.split(['?', '#']).next()?;
    let parts: Vec<&str> = address.split('/').collect();
    let mark = parts.iter().rposition(|part| {
        matches!(*part, "pull" | "pulls" | "merge_requests" | "pull-requests" | "pullrequest")
    })?;
    let number: u64 = parts.get(mark + 1)?.parse().ok()?;
    let root = parts[..mark].join("/");
    let found = repository(root.strip_suffix("/-").unwrap_or(&root))?;
    Some((found, format!("https://{}/{}/{number}", root.split_once("://")?.1, parts[mark])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(query: &str) -> Result<Link, &'static str> {
        parse(&format!("t3code://new?{query}")).expect("a new thread link")
    }

    #[test]
    fn a_shared_prompt_round_trips_without_local_context_ids() {
        let plain = plain_prompt(
            "Read [a+b](t3-context://v1/file/local-id) & ![photo](t3-context://v1/image/img)",
        )
        .unwrap();
        let repo = repository("https://gitlab.com/g/p").unwrap();
        let url = share(&plain, Some(&repo), Some(("git", "m/1")));
        let deep = url.replace("https://app.t3.codes/", "t3code://");
        let link = parse(&deep).unwrap().unwrap();
        assert_eq!(link.prompt.as_deref(), Some("Read a+b & photo"));
        assert_eq!(link.repository, Some(repo));
        assert_eq!(link.provider.as_deref(), Some("git"));
        assert_eq!(link.model.as_deref(), Some("m/1"));
    }

    #[test]
    fn a_link_names_its_repository_or_pull_request() {
        let repository = |query: &str| read(query).map(|link| link.repository.map(|it| it.key()));
        let acme = Ok(Some("github.com/acme/shop".to_owned()));
        assert_eq!(repository("prompt=hi&repo=acme/shop"), acme);
        assert_eq!(repository("prompt=hi&repo=https://www.github.com/acme/shop.git"), acme);
        assert_eq!(repository("prompt=hi"), Ok(None));
        for bad in
            ["acme", "../shop", "https://evil.example/a/b", "file:///etc/passwd", "acme/-/x y"]
        {
            let query = format!("prompt=hi&repo={bad}");
            assert!(repository(&query).is_err(), "{bad}");
        }

        let pull_request = |query: &str| read(query).map(|link| link.pull_request);
        let twelve = Ok(Some("https://github.com/acme/shop/pull/12".to_owned()));
        assert_eq!(pull_request("pr=acme/shop/12"), twelve);
        assert_eq!(pull_request("pr=acme/shop%2312"), twelve);
        assert_eq!(pull_request("pr=https://github.com/acme/shop/pull/12/files?w=1"), twelve);
        let merge = "https://gitlab.com/a/b/c/-/merge_requests/7";
        let query = format!("pr={merge}");
        assert_eq!(pull_request(&query), Ok(Some(merge.into())));
        assert!(pull_request("pr=https://github.com/acme/shop/issues/12").is_err());
        assert_eq!(parse("t3code://auth/callback?code=1"), None);
    }

    #[test]
    fn a_mirror_counts_as_the_github_repository() {
        let shop = Repository { host: "github.com".into(), path: "acme/Shop".into() };
        assert!(shop.is_key("github.com/acme/shop") && shop.is_key("git.cafe/acme/shop"));
        assert!(!shop.is_key("gitlab.com/acme/shop"));
    }
}
