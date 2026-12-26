//! Where a link in a message leads, and the private destinations the rewritten text uses so the
//! renderer can tell a file, a thread and an address apart without looking anything up.

use t3_core::ThreadRef;
use t3_core::intent::PictureSource;

use crate::paths::{self, FileLink, percent_decode, percent_encode};

const FILE: &str = "t3-file:";
/// A file behind words of its own, which reads as an ordinary link.
const NAMED_FILE: &str = "t3-named-file:";
const THREAD: &str = "t3-thread-at:";
const IMAGE: &str = "t3-image:";
const HOSTED_THREADS: &str = "https://app.t3.codes/threads/";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    File(FileLink),
    NamedFile(FileLink),
    Thread(ThreadRef),
    Image(String),
    /// A place in the same message.
    Fragment(String),
    Web(String),
}

/// A thread as a link names it. Old links leave the environment out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadLink {
    pub environment: Option<String>,
    pub thread: String,
}

pub fn file_href(file: &FileLink, named: bool) -> String {
    let mut href =
        format!("{}{}", if named { NAMED_FILE } else { FILE }, percent_encode(&file.path));
    if let Some(line) = file.line {
        href.push_str(&format!("#L{line}"));
        if let Some(column) = file.column {
            href.push_str(&format!("C{column}"));
        }
        if let Some(end) = file.end_line {
            href.push_str(&format!("-L{end}"));
        }
    }
    href
}

pub fn thread_href(thread: &ThreadRef) -> String {
    format!("{THREAD}{}#{}", percent_encode(&thread.environment), percent_encode(&thread.thread))
}

pub fn image_href(source: &str) -> String {
    format!("{IMAGE}{}", percent_encode(source))
}

/// Reads a destination out of rewritten text.
pub fn target(href: &str) -> Target {
    if let Some(rest) = href.strip_prefix(FILE) {
        return Target::File(read_file(rest));
    }
    if let Some(rest) = href.strip_prefix(NAMED_FILE) {
        return Target::NamedFile(read_file(rest));
    }
    if let Some((environment, thread)) = href.strip_prefix(THREAD).and_then(|r| r.split_once('#')) {
        return Target::Thread(ThreadRef {
            environment: percent_decode(environment).into(),
            thread: percent_decode(thread).into(),
        });
    }
    if let Some(source) = href.strip_prefix(IMAGE) {
        return Target::Image(percent_decode(source));
    }
    match href.strip_prefix('#') {
        Some(fragment) => Target::Fragment(percent_decode(fragment)),
        None => Target::Web(href.to_owned()),
    }
}

fn read_file(rest: &str) -> FileLink {
    // The encoded path has no `#` or `:12` of its own to confuse the two.
    let (path, place) = rest.split_once('#').unwrap_or((rest, ""));
    let number = |text: &str| text.parse().ok();
    let (start, end) = place.split_once('-').unwrap_or((place, ""));
    let (line, column) = start.split_once('C').unwrap_or((start, ""));
    FileLink {
        path: percent_decode(path),
        line: number(line.trim_start_matches('L')),
        column: number(column),
        end_line: number(end.trim_start_matches('L')),
    }
}

/// Reads `t3-thread://` links and the hosted app's thread pages.
pub fn thread_link(href: &str) -> Option<ThreadLink> {
    if let Some(thread) = href.strip_prefix("t3-thread://v1/") {
        let thread = percent_decode(thread.trim_end_matches('/'));
        return (!thread.is_empty()).then_some(ThreadLink { environment: None, thread });
    }
    let scoped =
        href.strip_prefix("t3-thread://v2/").or_else(|| href.strip_prefix(HOSTED_THREADS))?;
    let (environment, thread) = scoped.trim_end_matches('/').split_once('/')?;
    let plain = |part: &str| {
        let valid = |c: char| c.is_ascii_alphanumeric() || "_%.-:".contains(c);
        (!part.is_empty() && part.chars().all(valid)).then(|| percent_decode(part))
    };
    Some(ThreadLink { environment: Some(plain(environment)?), thread: plain(thread)? })
}

pub fn workflow_run(href: &str) -> Option<t3_core::intent::Panel> {
    let query = href.strip_prefix("/workflows?")?.split('#').next()?;
    let param = |name| {
        let (_, value) = query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(key, _)| *key == name)?;
        let value = percent_decode(&value.replace('+', " "));
        (!value.trim().is_empty()).then(|| value.into())
    };
    Some(t3_core::intent::Panel::WorkflowRun { environment: param("env")?, run: param("run")? })
}

pub fn is_thread_scheme(text: &str) -> bool {
    text.starts_with("t3-thread://") || text.starts_with(HOSTED_THREADS)
}

/// Whether a click may leave the app for this address. Scripts and unknown schemes never may.
pub fn is_safe_address(href: &str) -> bool {
    let Some((scheme, _)) = href.split_once(':') else { return true };
    if scheme.contains(['/', '?', '#']) {
        return true;
    }
    ["http", "https", "irc", "ircs", "mailto", "xmpp"]
        .iter()
        .any(|allowed| scheme.eq_ignore_ascii_case(allowed))
}

/// The host of a web address, without its port.
pub fn web_host(href: &str) -> Option<&str> {
    let rest = href.strip_prefix("https://").or_else(|| href.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?.split(':').next()?;
    (!host.is_empty()).then_some(host)
}

/// The code host a web address belongs to, by the id its mark is saved under.
pub fn code_host(host: &str) -> Option<&'static str> {
    let host = host.strip_prefix("www.").unwrap_or(host);
    [
        ("github.com", "github"),
        ("gitlab.com", "gitlab"),
        ("bitbucket.org", "bitbucket"),
        ("codeberg.org", "forgejo"),
        ("dev.azure.com", "azure-devops"),
    ]
    .iter()
    .find(|(known, _)| *known == host)
    .map(|(_, id)| *id)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    PullRequest,
    Issue,
}

/// Whether an address is one pull request or one issue on a code host.
pub fn change(href: &str) -> Option<Change> {
    let host = web_host(href)?;
    // Self-hosted forges are recognised by the shape of the address below plus a telling name.
    if code_host(host).is_none()
        && !["git", "forge", "gitea"].iter().any(|word| host.contains(word))
    {
        return None;
    }
    let path = href.split(['?', '#']).next()?.split_once(host)?.1;
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let at = parts.iter().skip(2).position(|part| {
        matches!(
            *part,
            "pull" | "pulls" | "merge_requests" | "pull-requests" | "pullrequest" | "issues"
        )
    })? + 2;
    let number = parts.get(at + 1)?;
    if !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(if parts[at] == "issues" { Change::Issue } else { Change::PullRequest })
}

/// What the author meant by a destination, before any of it is rewritten.
pub enum Written {
    File(FileLink),
    Thread(ThreadLink),
    Fragment,
    Web,
    /// Nothing a click may open; only the words are kept.
    Blocked,
}

pub fn read(href: &str) -> Written {
    if href.starts_with('#') {
        return Written::Fragment;
    }
    if let Some(thread) = thread_link(href) {
        return Written::Thread(thread);
    }
    if workflow_run(href).is_some() {
        return Written::Web;
    }
    if let Some(file) = paths::from_destination(href) {
        return Written::File(file);
    }
    if is_safe_address(href) && !href.is_empty() { Written::Web } else { Written::Blocked }
}

/// The destination behind a picture that is a link, as the text around it would write it.
pub fn destination(href: &str) -> Option<String> {
    match read(href) {
        Written::File(file) => Some(file_href(&file, true)),
        Written::Thread(link) => {
            let environment = link.environment?.as_str().into();
            Some(thread_href(&ThreadRef { environment, thread: link.thread.as_str().into() }))
        }
        Written::Fragment | Written::Web => Some(href.to_owned()),
        Written::Blocked => None,
    }
}

/// Ported from `classifyMarkdownImageSource`. A host path never reaches the network as written:
/// the server signs an address for it first.
pub fn image_source(source: &str, root: Option<&str>) -> Option<PictureSource> {
    let source = source.trim();
    let lower = source.get(..8).unwrap_or(source).to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("data:") {
        return Some(PictureSource::Direct(source.to_owned()));
    }
    if source.starts_with("//") {
        return Some(PictureSource::Direct(format!("https:{source}")));
    }
    if source.is_empty() || source.starts_with(['#', '?']) {
        return None;
    }
    let is_url = lower.starts_with("file:");
    let written = if is_url {
        paths::from_destination(source)?.path
    } else {
        percent_decode(source.split(['?', '#']).next()?)
    };
    if written.starts_with("\\\\") {
        return None;
    }
    if paths::is_absolute(&written) {
        return Some(PictureSource::Host { path: written, relative: false });
    }
    if written.starts_with("~/") || written.contains("://") || written.starts_with("javascript:") {
        return None;
    }
    Some(PictureSource::Host { path: paths::join(root?, &written), relative: true })
}

pub fn is_video(source: &str) -> bool {
    let path = source.split(['?', '#']).next().unwrap_or(source).to_ascii_lowercase();
    [".mp4", ".webm", ".mov", ".m4v", ".mkv"].iter().any(|ending| path.ends_with(ending))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_destinations_round_trip() {
        let file = FileLink {
            path: "a b/(c)#1.ts".into(),
            line: Some(4),
            end_line: Some(9),
            column: None,
        };
        assert_eq!(target(&file_href(&file, false)), Target::File(file));
        let thread = ThreadRef { environment: "a/b".into(), thread: "t 1".into() };
        assert_eq!(target(&thread_href(&thread)), Target::Thread(thread));
    }

    #[test]
    fn scripts_and_unknown_schemes_are_blocked() {
        for href in ["javascript:alert(1)", "JAVASCRIPT:x", "vscode://a", "data:text/html,x"] {
            assert!(matches!(read(href), Written::Blocked), "{href}");
        }
        assert!(matches!(read("https://a.dev"), Written::Web));
    }

    #[test]
    fn workflow_links_keep_the_server_and_run_instead_of_opening_a_path() {
        let href = "/workflows?run=review%2F2+draft&env=studio#result";
        assert!(matches!(read(href), Written::Web));
        assert_eq!(
            workflow_run(href),
            Some(t3_core::intent::Panel::WorkflowRun {
                environment: "studio".into(),
                run: "review/2 draft".into()
            })
        );
        assert!(workflow_run("/workflows?run=+&env=studio").is_none());
        assert!(workflow_run("https://example.org/workflows?run=2&env=s").is_none());
    }

    #[test]
    fn thread_links_in_every_spelling() {
        let link = |href| thread_link(href).map(|l| (l.environment, l.thread));
        assert_eq!(link("t3-thread://v1/abc"), Some((None, "abc".into())));
        assert_eq!(link("t3-thread://v2/e%20x/abc"), Some((Some("e x".into()), "abc".into())));
        assert_eq!(link("https://app.t3.codes/threads/e/t"), Some((Some("e".into()), "t".into())));
        assert_eq!(link("https://app.t3.codes/settings"), None);
    }

    #[test]
    fn pull_requests_and_issues_by_address() {
        assert_eq!(change("https://github.com/a/b/pull/12/files"), Some(Change::PullRequest));
        assert_eq!(
            change("https://gitlab.com/a/b/c/-/merge_requests/3"),
            Some(Change::PullRequest)
        );
        assert_eq!(change("https://github.com/a/b/issues/7#x"), Some(Change::Issue));
        assert_eq!(change("https://github.com/a/b/pulls"), None);
    }

    #[test]
    fn a_host_image_needs_a_workspace_when_it_is_relative() {
        assert_eq!(image_source("shots/a.png", None), None);
        assert_eq!(
            image_source("shots/a.png", Some("/repo")),
            Some(PictureSource::Host { path: "/repo/shots/a.png".into(), relative: true })
        );
        assert_eq!(image_source("~/a.png", Some("/repo")), None);
    }
}
