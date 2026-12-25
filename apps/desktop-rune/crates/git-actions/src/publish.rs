//! Publishing a checkout that has no remote: where to, under what name, and how it went.

use rune::{TextEdit, Tx};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::{App, Route, RpcError, intent};
use t3_prefs::{server, t};
use t3_ui::{close, is_open, open};

use crate::hosts::{HOSTS, Host, PublishTo, host_of};
use crate::logic::Step;
use crate::repos::{Git, Target, is_busy, refresh, ticket};
use crate::run::{call_busy, say, say_done, say_failed};
use crate::words;

pub(crate) const KEY: &str = "git-publish";

#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub(crate) enum Page {
    #[default]
    Provider,
    Repository,
    Summary,
}

pub(crate) struct Publish {
    target: Option<Target>,
    /// Answers for an earlier opening are ignored.
    ticket: u64,
    pub page: Page,
    /// What the server found out about each host. None while it is asking.
    pub found: Option<Vec<Found>>,
    picked: Option<&'static str>,
    pub repository: TextEdit,
    pub private: bool,
    pub advanced: bool,
    pub remote: TextEdit,
    pub ssh: bool,
    /// The server's answer for a host that depends on the checkout, and the host it was asked for.
    checkout_host: Option<(&'static str, Option<String>)>,
    pub sending: bool,
    pub error: Option<String>,
    pub done: Option<Published>,
}

impl Default for Publish {
    fn default() -> Self {
        Self {
            target: None,
            ticket: 0,
            page: Page::Provider,
            found: None,
            picked: None,
            repository: TextEdit::default(),
            private: true,
            advanced: false,
            remote: TextEdit::new("origin"),
            ssh: true,
            checkout_host: None,
            sending: false,
            error: None,
            done: None,
        }
    }
}

/// A host's tool on the server's machine and whether it is signed in.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Found {
    kind: String,
    label: String,
    status: String,
    #[serde(default)]
    install_hint: String,
    auth: Auth,
}

#[derive(Clone, Debug, Deserialize)]
struct Auth {
    status: String,
    #[serde(default)]
    account: Value,
    #[serde(default)]
    host: Value,
    #[serde(default)]
    detail: Value,
}

/// Effect's `Option` on the wire: `{ "_tag": "Some", "value": .. }`.
fn some(option: &Value) -> Option<&str> {
    option["value"].as_str().or_else(|| option.as_str())
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Published {
    pub repository: Repository,
    pub remote_name: String,
    pub branch: String,
    /// `pushed`, or `remote_added` when there was no commit to push.
    pub status: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Repository {
    pub provider: String,
    pub name_with_owner: String,
    pub url: String,
}

/// Whether a host can be published to, or what is missing.
#[derive(Debug, PartialEq)]
pub(crate) enum Ready {
    Yes,
    NotLooked,
    NoTool(String),
    SignedOut { host: String, detail: Option<String> },
}

impl Publish {
    pub fn ready(&self, host: &Host) -> Ready {
        match self.found(host.kind) {
            None => Ready::NotLooked,
            Some(it) if it.status != "available" => Ready::NoTool(it.install_hint.clone()),
            Some(it) if it.auth.status == "unauthenticated" => {
                let detail = some(&it.auth.detail).map(str::to_owned);
                Ready::SignedOut { host: it.label.clone(), detail }
            }
            Some(_) => Ready::Yes,
        }
    }

    fn found(&self, kind: &str) -> Option<&Found> {
        self.found.as_ref()?.iter().find(|it| it.kind == kind)
    }

    /// The hosts turned on in settings, those that work first.
    pub fn hosts(&self, offered: impl Fn(&str) -> bool) -> Vec<&'static Host> {
        let mut hosts: Vec<_> = HOSTS.iter().filter(|host| offered(host.kind)).collect();
        hosts.sort_by_key(|host| (self.ready(host) != Ready::Yes, host.label));
        hosts
    }

    /// The picked host, or the first that works. None while none does.
    pub fn host(&self, offered: impl Fn(&str) -> bool) -> Option<&'static Host> {
        let mut hosts = self.hosts(offered);
        hosts.retain(|host| self.ready(host) == Ready::Yes);
        let picked = hosts.iter().find(|host| Some(host.kind) == self.picked);
        picked.or(hosts.first()).copied()
    }

    /// The server the repository goes to, as far as it is known.
    pub fn address(&self, host: &Host) -> Option<String> {
        match host.publish_to {
            PublishTo::Always(address) => Some(address.into()),
            PublishTo::SignedIn => {
                let signed_in = self.found(host.kind).and_then(|it| some(&it.auth.host));
                Some(signed_in.unwrap_or("your server").into())
            }
            PublishTo::Checkout => {
                self.checkout_host.as_ref().filter(|(kind, _)| *kind == host.kind)?.1.clone()
            }
        }
    }

    pub fn can_send(&self, host: &Host) -> bool {
        let asking = host.publish_to == PublishTo::Checkout
            && self.checkout_host.as_ref().is_none_or(|(kind, _)| *kind != host.kind);
        let named = self.repository.text.trim().split_once('/');
        let named =
            named.is_some_and(|(owner, name)| !owner.trim().is_empty() && !name.trim().is_empty());
        named && !asking && !self.sending
    }

    fn payload(&self, host: &Host, cwd: &str) -> Value {
        let remote = self.remote.text.trim();
        let mut payload = json!({
            "cwd": cwd,
            "provider": host.kind,
            "repository": self.repository.text.trim(),
            "visibility": if self.private { "private" } else { "public" },
            "remoteName": if remote.is_empty() { "origin" } else { remote },
            "protocol": if self.ssh { "ssh" } else { "https" },
        });
        if host.publish_to == PublishTo::Checkout
            && let Some(address) = self.address(host)
        {
            payload["expectedHost"] = address.into();
        }
        payload
    }
}

/// Whether settings offer a host. GitHub is on until it is turned off, the others the reverse.
pub(crate) fn offered(app: &App) -> impl Fn(&str) -> bool + use<'_> {
    let publish = &app.get::<Git>().publish;
    let environment = publish.target.as_ref().map_or("", |it| &it.checkout.environment);
    let chosen = &server::settings(app, environment).offered_source_control_providers;
    |kind| chosen.get(kind).and_then(Value::as_bool).unwrap_or(kind == "github")
}

fn state(app: &mut App) -> &mut Publish {
    &mut app.get_mut::<Git>().publish
}

pub(crate) fn show(app: &mut App, tx: &mut Tx, target: Target) {
    let mine = ticket();
    let environment = target.checkout.environment.clone();
    *state(app) = Publish { target: Some(target), ticket: mine, ..Publish::default() };
    open(app, tx, KEY);
    look(app, &environment, mine);
}

fn look(app: &App, environment: &str, mine: u64) {
    app.call(environment, "server.discoverSourceControl", json!({}), move |app, _, result| {
        if state(app).ticket == mine {
            found(app, result);
        }
    });
}

pub(crate) fn found(app: &mut App, answer: Result<Value, RpcError>) {
    let hosts = answer.map(|it| Vec::<Found>::deserialize(&it["sourceControlProviders"]));
    let error = hosts.as_ref().err().map(|error| words::error(app, error));
    let publish = state(app);
    publish.found = Some(hosts.ok().and_then(Result::ok).unwrap_or_default());
    publish.error = error;
    settle(app);
}

/// Starts the name with the account the current host is signed in as, and finds out its address.
fn settle(app: &mut App) {
    let Some(host) = app.get::<Git>().publish.host(offered(app)) else { return };
    let publish = state(app);
    let account = publish.found(host.kind).and_then(|it| some(&it.auth.account));
    publish.repository = TextEdit::new(account.map(|it| format!("{it}/")).unwrap_or_default());
    let known = publish.checkout_host.as_ref().is_some_and(|(kind, _)| *kind == host.kind);
    if host.publish_to != PublishTo::Checkout || known {
        return;
    }
    let (mine, Some(target)) = (publish.ticket, publish.target.clone()) else { return };
    let (environment, cwd) = (&target.checkout.environment, &target.checkout.cwd);
    let payload = json!({ "cwd": cwd, "provider": host.kind });
    app.call(environment, "sourceControl.publishHost", payload, move |app, _, result| {
        let address = result.ok().and_then(|it| it["host"].as_str().map(str::to_owned));
        let publish = state(app);
        if publish.ticket == mine {
            publish.checkout_host = Some((host.kind, address));
        }
    });
}

pub(crate) fn pick(app: &mut App, host: &'static Host) {
    state(app).picked = Some(host.kind);
    settle(app);
}

pub(crate) fn go(app: &mut App, tx: &mut Tx, page: Page) {
    let publish = state(app);
    (publish.page, publish.error) = (page, None);
    if page == Page::Repository {
        tx.focus("git-publish-repository", tx.by_keys());
    }
    tx.animated();
}

pub(crate) fn open_settings(app: &mut App, tx: &mut Tx) {
    close(app, tx, KEY);
    app.emit(tx, intent::Navigate(Route::Settings("source-control")));
}

pub(crate) fn send(app: &mut App, tx: &mut Tx) {
    let publish = &app.get::<Git>().publish;
    let host = publish.host(offered(app)).filter(|host| publish.can_send(host));
    let (Some(host), Some(target)) = (host, publish.target.clone()) else { return };
    if is_busy(app, &target.checkout) {
        return;
    }
    let (mine, payload) = (publish.ticket, publish.payload(host, &target.checkout.cwd));
    let publish = state(app);
    (publish.sending, publish.error) = (true, None);
    let at = target.clone();
    let method = "sourceControl.publishRepository";
    let reply = move |app: &mut App, tx: &mut Tx, result: Result<Value, RpcError>| {
        refresh(app, &at.checkout);
        let result = match result {
            Ok(value) => Published::deserialize(value).map_err(|error| error.to_string()),
            Err(error) => Err(words::error(app, &error)),
        };
        let watched = is_open(app, KEY);
        let publish = state(app);
        if publish.ticket == mine {
            publish.sending = false;
        }
        match result {
            Ok(done) if watched && publish.ticket == mine => {
                (publish.done, publish.page) = (Some(done), Page::Summary);
                tx.animated();
            }
            Err(error) if watched && publish.ticket == mine => publish.error = Some(error),
            // The dialog was closed meanwhile, so the outcome needs another place.
            Ok(done) => {
                let (title, text) = result_words(app, &done);
                say(app, tx, &at, say_done(title, Some(text)));
            }
            Err(error) => {
                let title = t!(app, "Publish failed");
                say_failed(app, tx, &at, title, error);
            }
        }
    };
    call_busy(app, &target, Step::Publish, method, payload, reply);
    if !is_busy(app, &target.checkout) {
        let publish = state(app);
        (publish.sending, publish.error) = (false, Some("not connected".into()));
    }
    tx.animated();
}

pub(crate) fn result_words(app: &App, done: &Published) -> (String, String) {
    if done.status == "pushed" {
        let provider = host_of(&done.repository.provider).map_or("", |host| host.label);
        let live = t!(
            app,
            "{branch} is now live on {provider}.",
            branch = done.branch.as_str(),
            provider = provider
        );
        return (t!(app, "Repository published"), live);
    }
    let text = t!(
        app,
        "Remote \"{remote}\" is set up. Make a commit and push it to share your code.",
        remote = done.remote_name.as_str()
    );
    (t!(app, "Repository created"), text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(kind: &str, status: &str, auth: Value) -> Value {
        json!({ "kind": kind, "label": kind, "status": status, "installHint": "Install it",
            "version": { "_tag": "None" }, "detail": { "_tag": "None" }, "auth": auth })
    }

    fn publish() -> Publish {
        let account = json!({ "_tag": "Some", "value": "ada" });
        let none = json!({ "_tag": "None" });
        let signed_in =
            json!({ "status": "authenticated", "account": account, "host": none, "detail": none });
        let signed_out =
            json!({ "status": "unauthenticated", "account": none, "host": none, "detail": none });
        let found = json!([
            found("github", "missing", signed_out.clone()),
            found("bitbucket", "available", signed_out),
            found("gitlab", "available", signed_in),
        ]);
        Publish { found: serde_json::from_value(found).ok(), ..Publish::default() }
    }

    #[test]
    fn hosts_that_work_come_first_and_one_is_picked() {
        let publish = publish();
        let kinds: Vec<_> = publish.hosts(|_| true).iter().map(|host| host.kind).collect();
        assert_eq!(kinds[..3], ["gitlab", "azure-devops", "bitbucket"]);
        assert_eq!(publish.host(|_| true).map(|host| host.kind), Some("gitlab"));
        assert!(publish.host(|kind| kind == "github").is_none());
        let state = |kind| publish.ready(host_of(kind).unwrap());
        assert_eq!(state("github"), Ready::NoTool("Install it".into()));
        assert_eq!(state("azure-devops"), Ready::NotLooked);
        assert!(matches!(state("bitbucket"), Ready::SignedOut { detail: None, .. }));
    }

    #[test]
    fn a_repository_needs_an_owner_a_name_and_a_known_address() {
        let (mut publish, gitlab) = (publish(), host_of("gitlab").unwrap());
        publish.repository = TextEdit::new("group/sub/project");
        assert!(!publish.can_send(gitlab), "the server has not said which host");
        publish.checkout_host = Some(("gitlab", Some("git.example.com".into())));
        assert!(publish.can_send(gitlab));
        assert_eq!(publish.payload(gitlab, "/x")["expectedHost"], "git.example.com");
        publish.repository = TextEdit::new("ada/");
        assert!(!publish.can_send(gitlab));
    }
}
