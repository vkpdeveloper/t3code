//! The rules that need no app: matching, naming and reading references.

use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Ref {
    pub name: String,
    pub is_remote: bool,
    pub remote_name: Option<String>,
    pub current: bool,
    pub is_default: bool,
    pub worktree_path: Option<String>,
}

/// Where picking a ref takes the thread.
#[derive(Debug, PartialEq)]
pub(crate) struct Target {
    /// The folder Git runs in.
    pub cwd: String,
    /// The worktree the thread ends up in. None is the project folder.
    pub worktree: Option<String>,
    /// The ref is checked out there already.
    pub reuse: bool,
    pub stays: bool,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Selection {
    Reuse,
    MoveThenSwitch,
    Switch,
}

impl Target {
    pub fn selection(&self, on_server: bool) -> Selection {
        if self.stays {
            Selection::Switch
        } else if self.reuse {
            Selection::Reuse
        } else if on_server {
            Selection::MoveThenSwitch
        } else {
            Selection::Switch
        }
    }
}

/// `project_checkout` is the root of the repository the project folder is in, once known.
pub(crate) fn target(
    project: &str,
    project_checkout: Option<&str>,
    worktree: Option<&str>,
    picked: &Ref,
) -> Target {
    let (cwd, next, reuse) = match &picked.worktree_path {
        Some(path) => {
            let own = match project_checkout {
                Some(root) => trimmed(root) == trimmed(path),
                None => is_inside(project, path),
            };
            (path.clone(), (!own).then(|| path.clone()), true)
        }
        None => {
            let next = worktree.filter(|_| !picked.is_default).map(str::to_owned);
            (next.clone().unwrap_or_else(|| project.to_owned()), next, false)
        }
    };
    let stays = next.as_deref() == worktree;
    Target { cwd, worktree: next, reuse, stays }
}

fn trimmed(path: &str) -> &str {
    let cut = path.trim_end_matches(['/', '\\']);
    if cut.is_empty() { path } else { cut }
}

/// `path` is `folder` or below it.
fn is_inside(path: &str, folder: &str) -> bool {
    let folder = trimmed(folder);
    let rest = trimmed(path).strip_prefix(folder);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '\\']) || folder == "/")
}

/// `path` as seen from `folder`, for a repository inside the project.
pub(crate) fn relative<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    is_inside(path, folder).then(|| path[trimmed(folder).len()..].trim_start_matches(['/', '\\']))
}

/// Refs cannot hold spaces, so a typed name joins its words with hyphens.
pub(crate) fn new_ref_name(typed: &str) -> String {
    typed.split_ascii_whitespace().collect::<Vec<_>>().join("-")
}

/// The branch Git makes when a remote one is checked out.
pub(crate) fn local_name(picked: &Ref) -> &str {
    if !picked.is_remote {
        return &picked.name;
    }
    let remote = picked.remote_name.as_deref();
    let named = remote.and_then(|remote| picked.name.strip_prefix(remote)?.strip_prefix('/'));
    let first = || picked.name.split_once('/').map(|(_, rest)| rest);
    named.or_else(first).filter(|rest| !rest.is_empty()).unwrap_or(&picked.name)
}

pub(crate) fn matches(name: &str, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    let name = name.to_lowercase();
    name.contains(&query) || name.contains(&new_ref_name(&query))
}

/// Keeps a listed worktree only if a fresh look inside it finds the ref still checked out there.
pub(crate) fn confirm(listed: &Ref, fresh: Option<&[Ref]>) -> Ref {
    let still = |fresh: &Ref| {
        fresh.name == listed.name
            && !fresh.is_remote
            && (fresh.current || fresh.worktree_path == listed.worktree_path)
    };
    let kept = fresh.is_some_and(|refs| refs.iter().any(still));
    let worktree_path = listed.worktree_path.clone().filter(|_| kept);
    Ref { worktree_path, ..listed.clone() }
}

pub(crate) fn default_base(refs: &[Ref]) -> Option<&Ref> {
    refs.iter().find(|item| item.is_default).or_else(|| refs.iter().find(|item| item.current))
}

const CHECKOUT_COMMANDS: [(&str, &[&str], &[&str]); 9] = [
    ("gh", &["pr"], &["checkout", "co"]),
    ("glab", &["mr"], &["checkout"]),
    ("fj", &["pr"], &["checkout", "co"]),
    ("gt", &["pr"], &["checkout", "co"]),
    ("tea", &["pr", "pull", "pulls"], &["checkout", "co"]),
    ("origin", &["pr"], &["checkout"]),
    ("cafe", &["pr"], &["checkout"]),
    ("src", &["pr"], &["checkout"]),
    ("az", &["repos"], &["pr"]),
];

/// What follows a host's checkout command, as copied from its site: `gh pr checkout 42`.
fn checkout_argument(input: &str) -> Option<&str> {
    let word = |text: &'_ str| -> Option<(String, usize)> {
        let start = text.len() - text.trim_start().len();
        let end = text[start..].find(char::is_whitespace)? + start;
        Some((text[start..end].to_lowercase(), end))
    };
    let (tool, end) = word(input)?;
    let mut rest = &input[end..];
    let (noun, end) = word(rest)?;
    rest = &rest[end..];
    if tool == "gh" && noun == "co" {
        return Some(rest.trim());
    }
    let (verb, end) = word(rest)?;
    rest = &rest[end..];
    let known = CHECKOUT_COMMANDS.iter().any(|(name, nouns, verbs)| {
        *name == tool && nouns.contains(&noun.as_str()) && verbs.contains(&verb.as_str())
    });
    if !known {
        return None;
    }
    if tool == "az" {
        let (verb, end) = word(rest)?;
        return (verb == "checkout").then(|| azure_argument(&rest[end..]))?;
    }
    Some(rest.trim())
}

fn azure_argument(rest: &str) -> Option<&str> {
    let mut words = rest.split_whitespace();
    let named = words.by_ref().find_map(|word| match word {
        "--id" => Some(None),
        _ => word.strip_prefix("--id=").map(Some),
    });
    match named {
        Some(Some(id)) => Some(id),
        Some(None) => words.next(),
        None => Some(rest.trim()),
    }
}

/// A pull request someone typed or pasted: a URL, a checkout command, `42` or `#42`. Returns what
/// the server takes.
pub(crate) fn pull_request_reference(input: &str) -> Option<String> {
    let input = input.trim();
    let reference = checkout_argument(input).unwrap_or(input);
    let quoted = ['"', '\''].iter().find_map(|&quote| {
        let inner = reference.strip_prefix(quote)?.strip_suffix(quote)?;
        (!inner.is_empty() && !inner.contains(char::is_whitespace)).then_some(inner)
    });
    let reference = quoted.unwrap_or(reference);
    if pull_request_path(reference).is_some() {
        return Some(reference.to_owned());
    }
    let digits = reference.strip_prefix('#').unwrap_or(reference);
    let number = digits.bytes().all(|byte| byte.is_ascii_digit()).then(|| digits.parse::<u64>());
    // The server reads it as a JavaScript number.
    matches!(number, Some(Ok(1..=9_007_199_254_740_991))).then(|| digits.to_owned())
}

/// Host, repository and number of a pull request page on any of the hosts the app knows.
pub(crate) fn pull_request_path(url: &str) -> Option<(String, String, u64)> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    if rest.contains(char::is_whitespace) {
        return None;
    }
    let rest = rest.split(['?', '#']).next()?;
    let (host, path) = rest.split_once('/')?;
    let parts: Vec<&str> = path.split('/').collect();
    let found = |kind: usize| {
        let number = parts.get(kind + 1)?.parse::<u64>().ok().filter(|number| *number > 0)?;
        let mut owner = &parts[..kind];
        if let [group @ .., "-"] = owner {
            owner = group;
        }
        if let ["codebase", own @ ..] = owner {
            owner = own;
        }
        let whole = owner.iter().all(|part| !part.is_empty());
        (owner.len() >= 2 && whole).then(|| (host.to_owned(), owner.join("/"), number))
    };
    parts.iter().enumerate().find_map(|(at, part)| {
        let fits = match *part {
            "pull" | "pull-requests" => at == 2 || (at == 3 && parts[0] == "codebase"),
            "pulls" => at >= 2,
            "merge_requests" => at >= 3 && parts[at - 1] == "-" && parts[0] != "groups",
            "pullrequest" => at >= 2 && parts[at - 2] == "_git",
            _ => false,
        };
        fits.then(|| found(at)).flatten()
    })
}

/// The words of a failed Git call. `detail` is Git's own.
pub(crate) fn failure(error: &t3_core::RpcError) -> String {
    let detail = match error {
        t3_core::RpcError::Failed(value) => value.get("detail").and_then(Value::as_str),
        _ => None,
    };
    detail.filter(|text| !text.trim().is_empty()).map_or_else(|| error.to_string(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn branch(name: &str) -> Ref {
        Ref { name: name.into(), ..Ref::default() }
    }

    #[test]
    fn picking_a_ref_moves_the_thread_to_its_checkout() {
        let at = |path: &str| Ref { worktree_path: Some(path.into()), ..branch("x") };
        let own = target("/p/app", Some("/p"), None, &at("/p"));
        assert_eq!((own.worktree, own.reuse, own.stays), (None, true, true));
        let own = target("/p/app", None, None, &at("/p/"));
        assert_eq!(own.worktree, None);
        // A sibling whose name starts the same is another checkout.
        let other = target("/p", None, None, &at("/p-two"));
        assert_eq!((other.worktree.as_deref(), other.stays), (Some("/p-two"), false));
        let free = target("/p", None, Some("/w"), &branch("x"));
        assert_eq!((free.cwd.as_str(), free.reuse, free.stays), ("/w", false, true));
        // The default branch belongs in the project folder.
        let main = target("/p", None, Some("/w"), &Ref { is_default: true, ..branch("main") });
        assert_eq!((main.cwd.as_str(), main.worktree, main.stays), ("/p", None, false));
    }

    #[test]
    fn a_server_thread_moves_before_git_changes_a_shared_checkout() {
        let main = Ref { is_default: true, ..branch("main") };
        let from_tree = target("/p", None, Some("/w"), &main);
        assert_eq!(from_tree.selection(true), Selection::MoveThenSwitch);
        assert_eq!(from_tree.selection(false), Selection::Switch);
        let checked_out = Ref { worktree_path: Some("/p".into()), ..main };
        let reuse = target("/p", None, Some("/w"), &checked_out);
        assert_eq!(reuse.selection(true), Selection::Reuse);
        assert_eq!(target("/p", None, None, &checked_out).selection(true), Selection::Switch);
    }

    #[test]
    fn a_worktree_counts_only_while_the_ref_is_checked_out_there() {
        let listed = Ref { worktree_path: Some("/w".into()), ..branch("x") };
        let current = Ref { current: true, ..branch("x") };
        assert_eq!(confirm(&listed, Some(&[current])).worktree_path.as_deref(), Some("/w"));
        assert_eq!(confirm(&listed, Some(&[branch("x")])).worktree_path, None);
        assert_eq!(confirm(&listed, None).worktree_path, None);
    }

    #[test]
    fn remote_refs_lose_their_remote() {
        let remote = |name: &str, remote: Option<&str>| {
            let remote_name = remote.map(str::to_owned);
            local_name(&Ref { is_remote: true, remote_name, ..branch(name) }).to_owned()
        };
        assert_eq!(remote("origin/feat/a", Some("origin")), "feat/a");
        assert_eq!(remote("my/fork/feat", Some("my/fork")), "feat");
        assert_eq!(remote("origin/feat/a", None), "feat/a");
        assert_eq!(new_ref_name("  my new\tbranch "), "my-new-branch");
        assert!(matches("feat/my-new-branch", "My new"));
    }

    #[test]
    fn pull_requests_are_read_from_whatever_was_pasted() {
        let read = |text: &str| pull_request_reference(text);
        for text in
            ["42", "#42", " gh pr checkout 42 ", "gh co '42'", "az repos pr checkout --id 42"]
        {
            assert_eq!(read(text).as_deref(), Some("42"), "{text}");
        }
        for url in [
            "https://github.com/a/b/pull/7/files",
            "https://gitlab.com/a/b/c/-/merge_requests/7",
            "https://codeberg.org/a/b/pulls/7",
            "https://bitbucket.org/a/b/pull-requests/7",
            "https://dev.azure.com/org/project/_git/repo/pullrequest/7",
        ] {
            assert_eq!(read(url).as_deref(), Some(url));
            assert_eq!(read(&format!("gh pr checkout {url}")).as_deref(), Some(url));
        }
        for text in ["", "0", "feat/42", "gh pr checkout", "https://github.com/a/b/issues/7", "-1"]
        {
            assert_eq!(read(text), None, "{text}");
        }
    }
}
