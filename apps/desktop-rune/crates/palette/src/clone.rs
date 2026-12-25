//! Cloning a repository: which hosts are offered, finding the repository, and where it goes.

use std::collections::HashMap;

use rune::Tx;
use serde_json::{Value, json};
use t3_core::intent::Navigate;
use t3_core::{App, EnvironmentId, Route};
use t3_prefs::{server, t};
use t3_store::Timestamp;
use t3_ui::{Toast, toast};

use crate::item::{Button, Item, Lead};
use crate::new_thread::{failed, new_thread};
use crate::state::{Page, Purpose, begin, close, finish, palette, palette_mut, push, refresh};
use crate::{add_project, browse, paths};

#[derive(Debug, PartialEq)]
pub struct Host {
    pub kind: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    /// Cloned over https, or over ssh.
    https: bool,
}

const fn host(kind: &'static str, label: &'static str, hint: &'static str, https: bool) -> Host {
    Host { kind, label, hint, https }
}

const HOSTS: [Host; 9] = [
    host("github", "GitHub", "owner/repo", true),
    host("gitlab", "GitLab", "group/project", false),
    host("bitbucket", "Bitbucket", "workspace/repository", false),
    host("bitbucket-data-center", "Bitbucket Data Center", "PROJECT/repository", false),
    host("azure-devops", "Azure DevOps", "project/repository", false),
    host("forgejo", "Forgejo / Gitea", "owner/repo", true),
    host("tanstack-source", "TanStack Source", "owner/repo", true),
    host("cursor-origin", "Cursor Origin", "owner/repo", true),
    host("gitcafe", "GitCafe", "owner/repo", false),
];

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Url,
    Host(&'static Host),
}

/// A repository on its way to a folder.
#[derive(Clone, Debug, PartialEq)]
pub struct CloneOf {
    pub remote: String,
    /// `owner/name`, for one that was looked up.
    pub repository: Option<String>,
    /// The folders it brings, `name` or `host/owner/name`.
    pub folder: String,
}

/// Why each host cannot be used on a machine. None is ready.
#[derive(Default)]
pub struct Hosts(HashMap<String, Option<String>>);

/// Asks a machine which code hosts it is signed in to.
pub fn discover(app: &mut App, environment: &EnvironmentId) {
    let home = environment.clone();
    app.call(environment, "server.discoverSourceControl", json!({}), move |app, _, answer| {
        let Ok(value) = answer else { return };
        let found = value["sourceControlProviders"].as_array().into_iter().flatten();
        let hosts =
            found.filter_map(|it| Some((it["kind"].as_str()?.to_owned(), problem(app, it))));
        let hosts = Hosts(hosts.collect());
        palette_mut(app).hosts.insert(home, hosts);
        refresh(app, false);
    });
}

fn problem(app: &App, host: &Value) -> Option<String> {
    let word = |value: &Value| value.as_str().filter(|text| !text.is_empty()).map(str::to_owned);
    if host["status"] != "available" {
        return word(&host["installHint"]).or(Some(String::new()));
    }
    if host["auth"]["status"] != "unauthenticated" {
        return None;
    }
    word(&host["auth"]["detail"]).or_else(|| {
        let label = host["label"].as_str().unwrap_or_default();
        let text = "{provider} is not authenticated. Open Source Control settings for setup \
                    guidance.";
        Some(t(app, text, &[("provider", label.into())]))
    })
}

/// The hosts turned on for a machine, ready ones first.
pub fn sources(app: &App, environment: &EnvironmentId) -> Vec<Item> {
    let known = palette(app).hosts.get(environment);
    let offered = &server::settings(app, environment).offered_source_control_providers;
    let problem = |host: &Host| match known {
        None => None,
        Some(hosts) => hosts.0.get(host.kind).cloned().unwrap_or_else(|| {
            let text = "Provider status unavailable. Open Source Control settings and rescan.";
            Some(t(app, text, &[]))
        }),
    };
    let on = |host: &&Host| {
        offered.get(host.kind).and_then(Value::as_bool).unwrap_or(host.kind == "github")
    };
    let mut hosts: Vec<_> = HOSTS.iter().filter(on).map(|host| (problem(host), host)).collect();
    hosts.sort_by_key(|(problem, host)| (problem.is_some(), host.label));
    hosts.into_iter().map(|(problem, host)| source(app, environment, host, problem)).collect()
}

fn source(app: &App, home: &EnvironmentId, host: &'static Host, problem: Option<String>) -> Item {
    let to = Page::Repository(home.clone(), Source::Host(host));
    let title = t(app, "{provider} repository", &[("provider", host.label.into())]);
    let lead = Lead::Host(host.kind);
    let open = move |app: &mut App, tx: &mut Tx| push(app, tx, to.clone(), "");
    let mut item = Item::new(format!("source:{}", host.kind), title, lead, open)
        .terms(&["clone", "remote", "repository", "repo", host.kind, host.hint])
        .more();
    match problem {
        None => {
            let clone = [("label", host.label.into()), ("hint", host.hint.into())];
            item.under = crate::item::Under::Note(t(app, "Clone {label} {hint}", &clone));
        }
        Some(problem) => {
            item.disabled = true;
            item.more = false;
            item.under = crate::item::Under::Note(problem);
            item.button = Some(Button {
                label: t(app, "Setup Required", &[]),
                run: std::rc::Rc::new(|app, tx| {
                    close(app, tx);
                    app.emit(tx, Navigate(Route::Settings("source-control")));
                }),
            });
        }
    }
    item
}

/// `owner/repo` alone means GitHub.
fn remote_of(typed: &str) -> String {
    let fine = |part: &str| {
        !part.is_empty()
            && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            && !matches!(part, "." | "..")
    };
    match typed.split_once('/') {
        Some((owner, name)) if fine(owner) && fine(name) => {
            let name = name.strip_suffix(".git").unwrap_or(name);
            format!("https://github.com/{owner}/{name}.git")
        }
        _ => typed.to_owned(),
    }
}

/// Enter on the repository step.
pub fn look_up(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, source: &Source) {
    let typed = palette(app).typed().trim().to_owned();
    if typed.is_empty() || palette(app).working {
        return;
    }
    let host = match source {
        Source::Url => return choose_folder(app, tx, environment, remote_of(&typed), None),
        Source::Host(host) => *host,
    };
    let owner_only = typed.strip_suffix('/').is_some_and(|owner| !owner.contains('/'));
    if host.kind == "github" && owner_only {
        let title = t(app, "Repository name incomplete", &[]);
        let help = t(app, "Enter the full owner/repository name.", &[]);
        return toast(app, tx, Toast::error(title).description(help));
    }
    if !add_project::connected(app, tx, environment) {
        return;
    }
    let (home, visit) = (environment.clone(), begin(app));
    let input = json!({ "provider": host.kind, "repository": typed });
    app.call(environment, "sourceControl.lookupRepository", input, move |app, tx, answer| {
        if !finish(app, visit) {
            return;
        }
        match answer {
            Ok(found) => {
                let word = |key: &str| found[key].as_str().unwrap_or_default().to_owned();
                let remote = word(if host.https { "url" } else { "sshUrl" });
                choose_folder(app, tx, &home, remote, Some(word("nameWithOwner")));
            }
            Err(error) => failed(app, tx, "Repository lookup failed", &error),
        }
    });
}

fn choose_folder(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    remote: String,
    repository: Option<String>,
) {
    let settings = server::settings(app, environment);
    let layout = settings.ghq_clone_layout.then(|| paths::clone_host_path(&remote)).flatten();
    let folder = layout
        .unwrap_or_else(|| paths::clone_name(repository.as_deref().unwrap_or(remote.as_str())));
    let base = paths::first(&settings.add_project_base_directory);
    let typed = if folder.is_empty() { base } else { paths::join(&base, &folder) };
    let clone = CloneOf { remote, repository, folder };
    browse::forget(app);
    push(app, tx, Page::Folder(environment.clone(), Purpose::Clone(clone)), &typed);
}

pub fn request(remote: &str, to: &str) -> Value {
    json!({
        "projectId": t3_store::new_id(),
        "title": paths::name(to),
        "createdAt": Timestamp::now().to_iso(),
        "remoteUrl": remote,
        "destinationPath": to,
    })
}

/// Starts the clone, which goes on by itself, and opens its project.
pub fn start(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, clone: &CloneOf, to: String) {
    if !add_project::connected(app, tx, environment) {
        return;
    }
    let (home, visit) = (environment.clone(), begin(app));
    app.call(
        environment,
        "projectClone.start",
        request(&clone.remote, &to),
        move |app, tx, answer| {
            let here = finish(app, visit);
            match answer {
                Ok(value) if here => {
                    close(app, tx);
                    new_thread(app, tx, &home, value["projectId"].as_str().unwrap_or_default());
                }
                Ok(_) => {}
                Err(error) => failed(app, tx, "Clone failed", &error),
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_bare_owner_and_name_means_github() {
        assert_eq!(remote_of("owner/repo"), "https://github.com/owner/repo.git");
        assert_eq!(remote_of("owner/repo.git"), "https://github.com/owner/repo.git");
        for whole in ["git@github.com:owner/repo.git", "https://host/a/b", "a/b/c", "../repo"] {
            assert_eq!(remote_of(whole), whole);
        }
    }
}
