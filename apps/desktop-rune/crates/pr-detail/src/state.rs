//! Open pull requests and how they stay current.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use rune::{TextEdit, Tx};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use t3_core::intent::Connected;
use t3_core::{App, EnvironmentId, RpcError, StreamEvent, Subscription};
use t3_prefs::{parse_time, server, ui_state};

use crate::forge::{self, Forge, Link};
use crate::talk::Filter;
use crate::wire::*;

/// How many closed panels keep their data, so going back to one shows it at once.
const KEPT: usize = 12;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub environment: EnvironmentId,
    pub url: Arc<str>,
}

impl Key {
    pub fn new(environment: &EnvironmentId, url: &str) -> Self {
        Self { environment: environment.clone(), url: url.into() }
    }
}

#[derive(Default)]
pub struct Panels {
    prs: HashMap<Key, Pr>,
    refreshes: HashMap<EnvironmentId, Subscription>,
    clock: u64,
    /// The merge method picked last, offered first wherever the project names none.
    pub method: Option<MergeMethod>,
    /// A checkout is being prepared for a new thread. One at a time.
    pub handing_off: bool,
}

/// Something read from the server, kept while a newer copy is on its way.
pub struct Remote<T> {
    pub value: Option<Rc<T>>,
    pub error: Option<Failure>,
    pub loading: bool,
    turn: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub text: String,
    /// The host has no such pull request, or hides it from this account.
    pub missing: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Summary,
    Guide,
    Timeline,
    Code,
    Artifacts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerKind {
    Reviewers,
    Labels,
}

/// The open list of people or labels. Choices are sent together when it closes.
pub struct Picker {
    pub kind: PickerKind,
    pub search: TextEdit,
    pub candidates: Remote<Candidates>,
    /// Candidates changed from what they were, by id.
    pub draft: HashMap<String, (Candidate, bool)>,
}

/// The Artifacts tab: a page of them, and the one that is open.
pub struct ArtifactPage {
    pub page: u32,
    pub list: Remote<Artifacts>,
    pub open: Option<u64>,
    /// The open one's HTML.
    pub html: Remote<Artifacts>,
}

impl Default for ArtifactPage {
    fn default() -> Self {
        Self { page: 1, list: Remote::default(), open: None, html: Remote::default() }
    }
}

pub struct Pr {
    pub link: Link,
    pub project: Option<String>,
    pub detail: Remote<Detail>,
    pub activity: Remote<Activity>,
    pub stack: Remote<Option<Stack>>,
    pub threads: Remote<LinkedThreads>,
    pub artifacts: ArtifactPage,
    /// The commit shown when the panel opened. Merges and reviews hold to it.
    pub head: Option<String>,
    pub tab: Tab,
    pub condensed: bool,
    pub title: Option<TextEdit>,
    pub body: Option<TextEdit>,
    pub comment: Option<(String, TextEdit)>,
    pub method: Option<MergeMethod>,
    /// The button waiting for its second press.
    pub armed: Option<(String, u32)>,
    /// Actions on their way. True once the host agreed, until the new detail is here.
    pub busy: HashMap<String, bool>,
    /// Reactions pressed but not confirmed yet, by subject ("" is the description).
    pub reacting: HashMap<(String, Emoji), bool>,
    /// Sections, cards and groups whose open state differs from how they start.
    pub flipped: HashSet<String>,
    /// Pages of older conversations asked for.
    pub pages: usize,
    pub picker: Option<Picker>,
    viewers: u32,
    used: u64,
    turns: u32,
    /// The poll that is this panel's own. Reopening starts another.
    poll: u32,
}

impl<T> Default for Remote<T> {
    fn default() -> Self {
        Self { value: None, error: None, loading: false, turn: 0 }
    }
}

impl<T> Remote<T> {
    pub fn get(&self) -> Option<&T> {
        self.value.as_deref()
    }

    /// Forgets the answer, and drops one still on its way.
    fn clear(&mut self) {
        *self = Self { turn: self.turn + 1, ..Self::default() };
    }

    pub fn set(&mut self, value: T) {
        self.value = Some(Rc::new(value));
        self.error = None;
    }
}

impl Pr {
    fn new(link: Link) -> Self {
        Self {
            link,
            project: None,
            detail: Remote::default(),
            activity: Remote::default(),
            stack: Remote::default(),
            threads: Remote::default(),
            artifacts: ArtifactPage::default(),
            head: None,
            tab: Tab::default(),
            condensed: false,
            title: None,
            body: None,
            comment: None,
            method: None,
            armed: None,
            busy: HashMap::new(),
            reacting: HashMap::new(),
            flipped: HashSet::new(),
            pages: 0,
            picker: None,
            viewers: 0,
            used: 0,
            turns: 0,
            poll: 0,
        }
    }

    pub fn forge(&self) -> Forge {
        self.detail.get().map_or(self.link.forge, |detail| Forge::from_kind(&detail.provider))
    }

    pub fn reference(&self) -> Value {
        json!({
            "projectId": self.project,
            "host": self.link.host,
            "repository": self.link.repository,
            "number": self.link.number,
        })
    }

    /// Commits arrived since the panel opened, so what is on screen is no longer the newest.
    pub fn is_stale(&self) -> bool {
        let newest = self.detail.get().and_then(|detail| detail.head_sha.as_ref());
        matches!((&self.head, newest), (Some(shown), Some(newest)) if shown != newest)
    }

    /// Whether something that starts open or closed is open now.
    pub fn is_open(&self, key: &str, starts_open: bool) -> bool {
        self.flipped.contains(key) != starts_open
    }

    pub fn turn(&mut self) -> u32 {
        self.turns += 1;
        self.turns
    }

    pub fn is_busy(&self, what: &str) -> bool {
        self.busy.contains_key(what)
    }

    pub fn is_armed(&self, id: &str) -> bool {
        self.armed.as_ref().is_some_and(|(armed, _)| armed == id)
    }

    fn is_shown(&self) -> bool {
        self.viewers > 0
    }
}

impl Panels {
    pub fn pr(&self, key: &Key) -> Option<&Pr> {
        self.prs.get(key)
    }
}

pub fn pr<'a>(app: &'a App, key: &Key) -> Option<&'a Pr> {
    app.try_get::<Panels>()?.pr(key)
}

/// The panel on screen that opened last.
pub fn front(app: &App) -> Option<Key> {
    let shown = app.get::<Panels>().prs.iter().filter(|(_, pr)| pr.is_shown());
    shown.max_by_key(|(_, pr)| pr.used).map(|(key, _)| key.clone())
}

pub fn pr_mut<'a>(app: &'a mut App, key: &Key) -> Option<&'a mut Pr> {
    app.get_mut::<Panels>().prs.get_mut(key)
}

pub fn register(app: &mut App) {
    app.insert(Panels::default());
    app.on::<Connected>(|app, tx, Connected(environment)| {
        app.get_mut::<Panels>().refreshes.remove(environment);
        for key in shown(app, environment) {
            watch(app, environment);
            reload(app, tx, &key);
        }
    });
    // A pull request opened before its project was known finds it here.
    app.on::<t3_store::ShellChanged>(|app, tx, t3_store::ShellChanged(environment)| {
        for key in shown(app, environment) {
            if pr(app, &key).is_some_and(|pr| pr.project.is_none()) {
                reload(app, tx, &key);
            }
        }
    });
}

fn shown(app: &App, environment: &EnvironmentId) -> Vec<Key> {
    let prs = app.get::<Panels>().prs.iter();
    prs.filter(|(key, pr)| key.environment == *environment && pr.is_shown())
        .map(|(key, _)| key.clone())
        .collect()
}

/// The panel appeared: shows what is known and asks for the rest.
pub fn open(app: &mut App, tx: &mut Tx, key: &Key) {
    let Some(link) = forge::parse(&key.url) else { return };
    let panels = app.get_mut::<Panels>();
    panels.clock += 1;
    let clock = panels.clock;
    let pr = panels.prs.entry(key.clone()).or_insert_with(|| Pr::new(link));
    pr.viewers += 1;
    pr.used = clock;
    pr.condensed = false;
    pr.head = None;
    watch(app, &key.environment);
    reload(app, tx, key);
    let Some(pr) = pr_mut(app, key) else { return };
    pr.poll = pr.turn();
    let turn = pr.poll;
    poll(app, key, turn);
}

/// The panel left. Its data stays for a while, its reads stop.
pub fn close(app: &mut App, key: &Key) {
    let panels = app.get_mut::<Panels>();
    if let Some(pr) = panels.prs.get_mut(key) {
        pr.viewers = pr.viewers.saturating_sub(1);
        pr.armed = None;
        pr.picker = None;
    }
    let hidden = panels.prs.iter().filter(|(_, pr)| !pr.is_shown() && !pr.has_draft());
    let mut hidden: Vec<(u64, Key)> = hidden.map(|(key, pr)| (pr.used, key.clone())).collect();
    hidden.sort_by_key(|(used, _)| std::cmp::Reverse(*used));
    for (_, key) in hidden.into_iter().skip(KEPT) {
        panels.prs.remove(&key);
    }
    let watched: HashSet<EnvironmentId> = panels
        .prs
        .iter()
        .filter(|(_, pr)| pr.is_shown())
        .map(|(key, _)| key.environment.clone())
        .collect();
    panels.refreshes.retain(|environment, _| watched.contains(environment));
}

impl Pr {
    fn has_draft(&self) -> bool {
        self.title.is_some() || self.body.is_some() || self.comment.is_some()
    }
}

pub fn needs_activity(tab: Tab) -> bool {
    matches!(tab, Tab::Summary | Tab::Timeline)
}

/// Reads everything the panel shows again. What is on screen stays until the answers are here.
pub fn reload(app: &mut App, tx: &mut Tx, key: &Key) {
    let Some(pr) = pr(app, key) else { return };
    let project = forge::project_for(app, &key.environment, &pr.link);
    let tab = pr.tab;
    let Some(pr) = pr_mut(app, key) else { return };
    pr.project = project;
    if pr.project.is_none() || !app.environments.contains_key(&key.environment) {
        tx.animated();
        return;
    }
    load_detail(app, tx, key);
    read(app, tx, key, "pullRequests.stack", json!({}), |pr| &mut pr.stack, |_, _, _| {});
    read(app, tx, key, "pullRequests.linkedThreads", json!({}), |pr| &mut pr.threads, |_, _, _| {});
    if needs_activity(tab) {
        load_activity(app, tx, key);
    }
    if tab == Tab::Artifacts {
        load_artifacts(app, tx, key);
    }
}

/// Has the server ask the host again instead of answering from what it remembers.
pub fn refresh(app: &mut App, _: &mut Tx, key: &Key) {
    let Some(pr) = pr(app, key) else { return };
    let payload = json!({ "reference": pr.reference() });
    let after = key.clone();
    app.call(&key.environment, "pullRequests.invalidate", payload, move |app, tx, _| {
        reload(app, tx, &after);
    });
}

pub fn load_detail(app: &mut App, tx: &mut Tx, key: &Key) {
    let before = pr(app, key).and_then(|pr| Some(pr.detail.get()?.updated_at.clone()));
    let fresh = json!({ "allowStale": false });
    read(
        app,
        tx,
        key,
        "pullRequests.detail",
        fresh,
        |pr| &mut pr.detail,
        move |app, tx, key| {
            let Some(pr) = pr_mut(app, key) else { return };
            pr.busy.retain(|_, done| !*done);
            let Some(detail) = pr.detail.value.clone() else { return };
            // A commit pushed while the panel is open waits for the person to ask for it.
            if pr.head.is_none() {
                pr.head = detail.head_sha.clone();
            }
            let moved = before.as_ref().is_some_and(|before| *before != detail.updated_at);
            if moved && needs_activity(pr.tab) {
                load_activity(app, tx, key);
            }
        },
    );
}

pub fn load_activity(app: &mut App, tx: &mut Tx, key: &Key) {
    read(app, tx, key, "pullRequests.activity", json!({}), |pr| &mut pr.activity, |_, _, _| {});
}

pub fn load_artifacts(app: &mut App, tx: &mut Tx, key: &Key) {
    let Some(pr) = pr(app, key) else { return };
    let extra = json!({ "page": pr.artifacts.page, "headSha": pr.head });
    read(app, tx, key, "pullRequests.artifacts", extra, |pr| &mut pr.artifacts.list, |_, _, _| {});
}

pub fn turn_artifacts(app: &mut App, tx: &mut Tx, key: &Key, page: u32) {
    let Some(pr) = pr_mut(app, key) else { return };
    pr.artifacts.page = page;
    pr.artifacts.open = None;
    pr.artifacts.list.clear();
    pr.artifacts.html.clear();
    load_artifacts(app, tx, key);
}

/// Opens one, or closes it when it is open. Its HTML is only read now.
pub fn open_artifact(app: &mut App, tx: &mut Tx, key: &Key, number: u64) {
    let Some(pr) = pr_mut(app, key) else { return };
    tx.animated();
    let opening = pr.artifacts.open != Some(number);
    pr.artifacts.open = opening.then_some(number);
    if !opening {
        return;
    }
    pr.artifacts.html.clear();
    let known = pr.artifacts.list.get();
    let item = known.and_then(|list| list.items.iter().find(|item| item.number == number));
    let Some(at) = item.and_then(|item| item.html_updated_at.as_ref()) else { return };
    let extra = json!({ "page": pr.artifacts.page, "headSha": pr.head,
        "html": { "number": number, "updatedAt": at } });
    read(app, tx, key, "pullRequests.artifacts", extra, |pr| &mut pr.artifacts.html, |_, _, _| {});
}

/// Reads one part of a pull request, then runs `then` whether or not it worked. An answer to an
/// older question is dropped.
fn read<T: DeserializeOwned + 'static>(
    app: &mut App,
    tx: &mut Tx,
    key: &Key,
    method: &str,
    extra: Value,
    part: fn(&mut Pr) -> &mut Remote<T>,
    then: impl FnOnce(&mut App, &mut Tx, &Key) + Send + 'static,
) {
    let Some(pr) = pr_mut(app, key).filter(|pr| pr.project.is_some()) else { return };
    let payload = merged(pr.reference(), extra);
    let remote = part(pr);
    remote.turn += 1;
    remote.loading = true;
    let turn = remote.turn;
    tx.animated();
    let key = key.clone();
    app.call(&key.environment.clone(), method, payload, move |app, tx, result| {
        let Some(pr) = pr_mut(app, &key) else { return };
        let remote = part(pr);
        if remote.turn != turn {
            return;
        }
        remote.loading = false;
        tx.animated();
        let decoded = result.map_err(|error| Failure::from(&error)).and_then(|value| {
            T::deserialize(value)
                .map_err(|error| Failure { text: error.to_string(), missing: false })
        });
        match decoded {
            Ok(value) => remote.set(value),
            Err(failure) => remote.error = Some(failure),
        }
        then(app, tx, &key);
    });
}

pub fn merged(mut base: Value, extra: Value) -> Value {
    if let (Value::Object(base), Value::Object(extra)) = (&mut base, extra) {
        base.extend(extra);
    }
    base
}

impl From<&RpcError> for Failure {
    fn from(error: &RpcError) -> Self {
        let missing = matches!(error, RpcError::Failed(value) if value["reason"] == "not-found");
        Self { text: readable(&error.to_string()).unwrap_or_default(), missing }
    }
}

/// What the host said, without the server's wrapping. None when it is only tool noise.
pub fn readable(message: &str) -> Option<String> {
    let mut text = message.trim();
    let wrapped = text.strip_prefix("Pull request operation ");
    let wrapped = wrapped.or_else(|| text.strip_prefix("Issue operation "));
    if let Some((_, detail)) = wrapped.and_then(|rest| rest.split_once("failed:")) {
        text = detail.trim();
    }
    let lower = text.trim_end_matches('.').to_lowercase();
    let noise = lower.is_empty()
        || lower.ends_with("cli command failed")
        || lower.contains("exited with code")
        || lower == "unknown error";
    if noise {
        return None;
    }
    if text.chars().count() <= 320 {
        return Some(text.to_owned());
    }
    Some(text.chars().take(319).chain(['\u{2026}']).collect())
}

/// Follows the server's word that something changed, for as long as a panel is open.
fn watch(app: &mut App, environment: &EnvironmentId) {
    if app.get::<Panels>().refreshes.contains_key(environment) {
        return;
    }
    let from = environment.clone();
    let hear = move |app: &mut App, tx: &mut Tx, event| {
        let StreamEvent::Values(values) = event else { return };
        for key in shown(app, &from) {
            let touched = pr(app, &key).is_some_and(|pr| {
                pr.detail.value.is_some() && values.iter().any(|value| concerns(value, pr))
            });
            if touched {
                reload(app, tx, &key);
            }
        }
    };
    let payload = json!({ "scoped": true });
    let refreshes = app.subscribe(environment, "pullRequests.subscribeRefreshes", payload, hear);
    if let Some(subscription) = refreshes {
        app.get_mut::<Panels>().refreshes.insert(environment.clone(), subscription);
    }
}

/// Whether a refresh names this pull request, or names nothing and so means everything.
fn concerns(refresh: &Value, pr: &Pr) -> bool {
    // The first value only says where the count stands.
    if refresh["revision"] == 0 || *refresh == 0 {
        return false;
    }
    let scope = &refresh["scope"];
    if let Some(repositories) = scope["repositories"].as_array() {
        return repositories.iter().any(|it| {
            it["repository"]
                .as_str()
                .is_some_and(|name| name.eq_ignore_ascii_case(&pr.link.repository))
        });
    }
    let reference = &scope["reference"];
    if reference.is_object() {
        return reference["number"] == pr.link.number
            && reference["repository"]
                .as_str()
                .is_none_or(|name| name.eq_ignore_ascii_case(&pr.link.repository));
    }
    let project = pr.project.as_deref();
    match (scope["projectId"].as_str(), scope["projectIds"].as_array()) {
        (Some(id), _) => Some(id) == project,
        (None, Some(ids)) => ids.iter().any(|id| id.as_str() == project),
        (None, None) => true,
    }
}

/// Asks for the checks again while the pull request is open and its panel is on screen.
fn poll(app: &mut App, key: &Key, turn: u32) {
    let checks = pr(app, key).and_then(|pr| pr.detail.get()).map(|detail| &detail.checks);
    let settled = checks.is_some_and(|it| !it.is_empty() && !it.iter().any(Check::waits));
    let wait = Duration::from_secs(if settled { 60 } else { 45 });
    let key = key.clone();
    t3_ui::after(app, wait, move |app, _| {
        let supported = server::capability(app, &key.environment, "pullRequestChecks");
        let Some(pr) = pr_mut(app, &key).filter(|pr| pr.is_shown() && pr.poll == turn) else {
            return;
        };
        let open = pr.detail.get().is_some_and(|detail| detail.state == State::Open);
        let idle = !pr.detail.loading && pr.project.is_some();
        let reference = pr.reference();
        if supported && open && idle {
            let (from, to) = (key.environment.clone(), key.clone());
            app.call(&from, "pullRequests.checks", reference, move |app, tx, result| {
                let Ok(value) = result else { return };
                let Ok(Some(reply)) = Option::<ChecksReply>::deserialize(value) else { return };
                if let Some(pr) = pr_mut(app, &to) {
                    merge_checks(&mut pr.detail, reply);
                    tx.animated();
                }
            });
        }
        poll(app, &key, turn);
    });
}

fn merge_checks(detail: &mut Remote<Detail>, reply: ChecksReply) {
    let Some(known) = detail.get() else { return };
    let at = |time: &Option<String>| time.as_deref().and_then(parse_time);
    let older =
        matches!((at(&reply.observed_at), at(&known.observed_at)), (Some(a), Some(b)) if a < b);
    if older || (known.checks == reply.checks && reply.workflow_approvals_required.is_none()) {
        return;
    }
    let mut next = known.clone();
    next.checks = reply.checks;
    next.observed_at = reply.observed_at;
    if reply.workflow_approvals_required.is_some() {
        next.workflow_approvals_required = reply.workflow_approvals_required;
    }
    detail.value = Some(Rc::new(next));
}

pub fn show_tab(app: &mut App, tx: &mut Tx, key: &Key, tab: Tab) {
    let Some(pr) = pr_mut(app, key) else { return };
    pr.tab = tab;
    pr.condensed = false;
    let missing = pr.activity.value.is_none() && !pr.activity.loading;
    tx.animated();
    if needs_activity(tab) && missing {
        load_activity(app, tx, key);
    }
    if tab == Tab::Artifacts {
        load_artifacts(app, tx, key);
    }
}

pub fn flip(app: &mut App, tx: &mut Tx, key: &Key, part: &str) {
    let Some(pr) = pr_mut(app, key) else { return };
    if !pr.flipped.remove(part) {
        pr.flipped.insert(part.to_owned());
    }
    tx.animated();
}

const FILTER: &str = "pullRequest.commentFilter";
const OLDEST_FIRST: &str = "pullRequest.oldestFirst";

pub fn filter(app: &App) -> Filter {
    ui_state::get(app, FILTER).unwrap_or_default()
}

pub fn set_filter(app: &mut App, tx: &mut Tx, filter: Filter) {
    ui_state::set(app, FILTER, &filter);
    tx.animated();
}

pub fn oldest_first(app: &App) -> bool {
    ui_state::get(app, OLDEST_FIRST).unwrap_or(false)
}

pub fn set_oldest_first(app: &mut App, tx: &mut Tx, on: bool) {
    ui_state::set(app, OLDEST_FIRST, &on);
    tx.animated();
}

/// The people or labels to choose from. `query` has the host search instead.
pub fn load_candidates(app: &mut App, tx: &mut Tx, key: &Key, query: Option<String>) {
    let Some(pr) = pr_mut(app, key) else { return };
    let reference = pr.reference();
    let Some(picker) = &mut pr.picker else { return };
    let kind = picker.kind;
    let method = match kind {
        PickerKind::Reviewers => "pullRequests.reviewerCandidates",
        PickerKind::Labels => "pullRequests.labelCandidates",
    };
    picker.candidates.turn += 1;
    picker.candidates.loading = true;
    let turn = picker.candidates.turn;
    let extra = query.map_or(json!({}), |query| json!({ "query": query }));
    tx.animated();
    let key = key.clone();
    app.call(&key.environment.clone(), method, merged(reference, extra), move |app, tx, result| {
        let picker = pr_mut(app, &key).and_then(|pr| pr.picker.as_mut());
        let Some(picker) = picker.filter(|it| it.kind == kind && it.candidates.turn == turn) else {
            return;
        };
        picker.candidates.loading = false;
        match result.map(Candidates::deserialize) {
            Ok(Ok(found)) => picker.candidates.set(found),
            Ok(Err(error)) => {
                picker.candidates.error = Some(Failure { text: error.to_string(), missing: false })
            }
            Err(error) => picker.candidates.error = Some(Failure::from(&error)),
        }
        tx.animated();
    });
}

/// Puts a pull request on screen without a server, for the example.
pub fn seed(
    app: &mut App,
    key: &Key,
    detail: Value,
    activity: Value,
    stack: Value,
    threads: Value,
) {
    let Some(link) = forge::parse(&key.url) else { return };
    let mut pr = Pr::new(link);
    let fixture = "fixture matches the wire";
    pr.detail.set(Detail::deserialize(detail).expect(fixture));
    pr.activity.set(Activity::deserialize(activity).expect(fixture));
    pr.stack.set(Option::deserialize(stack).expect(fixture));
    pr.threads.set(LinkedThreads::deserialize(threads).expect(fixture));
    pr.head = pr.detail.get().and_then(|detail| detail.head_sha.clone());
    app.get_mut::<Panels>().prs.insert(key.clone(), pr);
}

pub fn seed_artifacts(app: &mut App, key: &Key, list: Value, open: Option<u64>) {
    let Some(pr) = pr_mut(app, key) else { return };
    let list = || Artifacts::deserialize(&list).expect("fixture matches the wire");
    pr.artifacts.list.set(list());
    pr.artifacts.html.set(list());
    pr.artifacts.open = open;
}
