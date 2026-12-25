//! One open issue: reading it, its older comments, and every write to it.

use std::collections::HashSet;
use std::sync::Arc;

use rune::{TextEdit, Tx};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::{now_ms, server, t};
use t3_store::Store;
use t3_ui::{Toast, toast};

use crate::IssueChanged;
use crate::links;
use crate::model::{Comment, CommentsPage, Detail, IssueRef, IssueState, LinkedThread, Reaction};
use crate::state::{
    Again, ask, issues, issues_mut, listed, load_trackers, projects_of, reload, scope_of,
};

/// An issue by the server it is read through and its address.
pub type DetailKey = (EnvironmentId, String);

/// Opening an issue again within this shows what is held without asking.
const FRESH_FOR: i64 = 15_000;

/// Text being changed in place.
#[derive(Default)]
pub struct Editing {
    pub text: TextEdit,
    pub saving: bool,
}

impl Editing {
    /// Takes the keyboard at once: the pencil that was pressed to get here is gone.
    fn new(text: String) -> Self {
        let mut text = TextEdit::new(text);
        text.focused = true;
        Self { text, saving: false }
    }
}

/// The labels or people ticked in an open picker. They are written once, when it closes.
#[derive(Clone, Debug, PartialEq)]
pub struct Picks {
    pub kind: PickKind,
    pub names: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickKind {
    Labels,
    Assignees,
}

#[derive(Default)]
pub struct Issue {
    pub reference: Option<IssueRef>,
    pub detail: Option<Detail>,
    pub loading: bool,
    pub failure: Option<String>,
    ticket: u64,
    read_at: i64,
    pub older: Vec<Comment>,
    /// Where the pages in `older` started, and where the next one does.
    older_from: Option<String>,
    older_next: Option<String>,
    pub loading_older: bool,
    pub title: Option<Editing>,
    pub body: Option<Editing>,
    /// The comment being changed.
    pub comment: Option<(String, Editing)>,
    pub draft: TextEdit,
    pub reply_to: Option<String>,
    /// The next comment goes to the customer, where the tracker tells the two apart.
    pub public: bool,
    pub posting: bool,
    pub picks: Option<Picks>,
    /// Threads the server says name this issue, archived ones included.
    pub threads: Vec<LinkedThread>,
}

impl Issue {
    /// Where the next page of older comments starts.
    pub fn next_older(&self) -> Option<&str> {
        if self.older_from.is_some() {
            return self.older_next.as_deref();
        }
        self.detail.as_ref()?.comments_cursor.as_deref()
    }

    /// Every comment held, each once.
    pub fn comments(&self) -> Vec<&Comment> {
        let mut seen = HashSet::new();
        let recent = self.detail.iter().flat_map(|detail| &detail.comments);
        recent.chain(&self.older).filter(|comment| seen.insert(&comment.id)).collect()
    }

    pub fn find_comment(&self, id: &str) -> Option<&Comment> {
        self.comments().into_iter().find(|comment| comment.id == id)
    }
}

pub fn held<'a>(app: &'a App, key: &DetailKey) -> Option<&'a Issue> {
    issues(app).issues.get(key)
}

pub fn held_mut<'a>(app: &'a mut App, key: &DetailKey) -> &'a mut Issue {
    issues_mut(app).issues.entry(key.clone()).or_default()
}

/// The issue came on screen.
pub fn shown(app: &mut App, tx: &mut Tx, key: &DetailKey) {
    let issue = held_mut(app, key);
    if issue.loading || (issue.detail.is_some() && issue.read_at > now_ms() - FRESH_FOR) {
        return;
    }
    read(app, tx, key, false);
}

/// Finds how to ask for the issue, from the list, from a thread it is linked to, or from its
/// address.
fn reference(app: &App, key: &DetailKey) -> Option<IssueRef> {
    let (environment, url) = key;
    if let Some(row) = listed(app, key) {
        return Some(row.entry.reference());
    }
    let threads = app.try_get::<Store>().into_iter().flat_map(|store| store.threads());
    let mut links =
        threads.filter(|(at, _)| *at == environment).flat_map(|(_, thread)| &thread.issues);
    if let Some(link) = links.find(|link| *link.url == **url) {
        return Some(IssueRef {
            project_id: link.project_id.clone(),
            tracker: link.tracker.to_string(),
            host: Some(link.host.to_string()),
            scope: link.scope.to_string(),
            key: link.key.to_string(),
            account_id: None,
        });
    }
    let trackers = issues(app).trackers.get(environment).and_then(|trackers| trackers.ready());
    links::resolve(url, &projects_of(app, environment), trackers)
}

/// Asks for the issue. `refresh` has the server read the tracker, not its shared copy.
pub fn read(app: &mut App, tx: &mut Tx, key: &DetailKey, refresh: bool) {
    tx.animated();
    if held_mut(app, key).reference.is_none() {
        let found = reference(app, key);
        if found.is_none() {
            let waiting = links::needs_trackers(&key.1)
                && issues(app).trackers.get(&key.0).is_none_or(|it| it.ready().is_none());
            let failure = t(app, "This issue is not in one of this environment's projects.", &[]);
            let issue = held_mut(app, key);
            issue.loading = waiting;
            issue.failure = (!waiting).then_some(failure);
            if waiting {
                load_trackers(app, &key.0);
            }
            return;
        }
        held_mut(app, key).reference = found;
    }
    let issue = held_mut(app, key);
    let mut input = json!(issue.reference);
    if refresh {
        input["refresh"] = json!(true);
    }
    issue.ticket += 1;
    issue.loading = true;
    let (ticket, key) = (issue.ticket, key.clone());
    ask::<Detail>(app, &key.0.clone(), "issues.detail", input, move |app, tx, answer| {
        let issue = held_mut(app, &key);
        if issue.ticket != ticket {
            return;
        }
        issue.loading = false;
        issue.read_at = now_ms();
        tx.animated();
        match answer {
            Ok(detail) => {
                // Older pages belong to the cursor they started from.
                if issue.older_from != detail.comments_cursor {
                    issue.older.clear();
                    issue.older_from = None;
                    issue.older_next = None;
                }
                issue.failure = None;
                issue.detail = Some(detail);
                refresh_row(app, tx, &key);
                read_threads(app, &key);
            }
            Err(error) => issue.failure = Some(error),
        }
    });
}

/// Issues that were waiting for the tracker accounts to know who to ask.
pub fn resolve_waiting(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    let all = issues(app).issues.iter();
    let waiting = all
        .filter(|(key, issue)| key.0 == *environment && issue.loading && issue.reference.is_none());
    let keys: Vec<DetailKey> = waiting.map(|(key, _)| key.clone()).collect();
    let failed = issues(app).trackers.get(environment).and_then(|trackers| match trackers {
        crate::state::Load::Failed(reason) => Some(reason.clone()),
        _ => None,
    });
    for key in keys {
        match &failed {
            Some(reason) => {
                let issue = held_mut(app, &key);
                issue.loading = false;
                issue.failure = Some(reason.clone());
            }
            None => read(app, tx, &key, false),
        }
    }
    tx.animated();
}

/// The list shows what was just read.
fn refresh_row(app: &mut App, tx: &mut Tx, key: &DetailKey) {
    let state = issues_mut(app);
    let Some(detail) = state.issues.get(key).and_then(|issue| issue.detail.as_ref()) else {
        return;
    };
    let page = state.lists.get_mut(&key.0).and_then(|list| list.page.as_mut());
    let rows = page.into_iter().flat_map(|page| &mut page.entries);
    let mut changed = false;
    for row in rows.filter(|row| row.issue.url == key.1 && row.issue != detail.issue) {
        row.issue = detail.issue.clone();
        changed = true;
    }
    if changed {
        crate::state::regroup(app, tx);
    }
}

fn read_threads(app: &mut App, key: &DetailKey) {
    if !server::capability(app, &key.0, "issueLinkedThreads") {
        return;
    }
    let Some(detail) = held(app, key).and_then(|issue| issue.detail.as_ref()) else { return };
    let issue = &detail.issue;
    let input = json!({
        "tracker": issue.tracker, "host": issue.host, "scope": issue.scope, "key": issue.key,
    });
    let key = key.clone();
    #[derive(serde::Deserialize)]
    struct Answer {
        threads: Vec<LinkedThread>,
    }
    ask::<Answer>(app, &key.0.clone(), "issues.linkedThreads", input, move |app, tx, answer| {
        // Live threads are known without it, so a failure costs only the archived ones.
        if let Ok(answer) = answer {
            held_mut(app, &key).threads = answer.threads;
            tx.animated();
        }
    });
}

pub fn load_older(app: &mut App, tx: &mut Tx, key: &DetailKey) {
    let issue = held_mut(app, key);
    let Some(cursor) = issue.next_older().map(str::to_owned) else { return };
    if issue.loading_older {
        return;
    }
    issue.loading_older = true;
    tx.animated();
    let mut input = json!(issue.reference);
    input["cursor"] = json!(cursor);
    let from = issue.detail.as_ref().and_then(|detail| detail.comments_cursor.clone());
    let key = key.clone();
    ask::<CommentsPage>(app, &key.0.clone(), "issues.comments", input, move |app, tx, answer| {
        let issue = held_mut(app, &key);
        issue.loading_older = false;
        tx.animated();
        let now = issue.detail.as_ref().and_then(|detail| detail.comments_cursor.clone());
        match answer {
            // Refreshed meanwhile, and starting elsewhere.
            Ok(_) if now != from => {}
            Ok(page) => {
                issue.older.extend(page.comments);
                issue.older_from = from;
                issue.older_next = page.next_cursor;
            }
            Err(_) => {
                let title = t(app, "Older comments could not be read", &[]);
                toast(app, tx, Toast::error(title));
            }
        }
    });
}

// Writes. Each shows at once, then the issue is read again whether it worked or not.

struct Write {
    method: &'static str,
    input: Value,
    failure: &'static str,
}

fn write(
    app: &mut App,
    tx: &mut Tx,
    key: &DetailKey,
    write: Write,
    done: impl FnOnce(&mut App, &mut Tx, bool) + Send + 'static,
) {
    let issue = held_mut(app, key);
    // A read already on its way would show the issue as it was before.
    issue.ticket += 1;
    issue.loading = false;
    let mut input = json!(issue.reference);
    if let (Some(input), Value::Object(fields)) = (input.as_object_mut(), write.input) {
        input.extend(fields);
    }
    tx.animated();
    let (key, failure) = (key.clone(), write.failure);
    // Lists show none of what is said about an issue.
    let listed = matches!(write.method, "issues.update" | "issues.setState");
    ask::<Value>(app, &key.0.clone(), write.method, input, move |app, tx, answer| {
        done(app, tx, answer.is_ok());
        match answer {
            Ok(_) if listed => {
                let (environment, url) = key.clone();
                app.emit(tx, IssueChanged { environment, url });
            }
            Ok(_) => {}
            Err(reason) => {
                let title = t(app, failure, &[]);
                toast(app, tx, Toast::error(title).description(reason));
            }
        }
        read(app, tx, &key, false);
    });
}

fn change(app: &mut App, key: &DetailKey, change: impl FnOnce(&mut Detail)) {
    if let Some(detail) = &mut held_mut(app, key).detail {
        change(detail);
    }
}

pub fn move_to(app: &mut App, tx: &mut Tx, key: &DetailKey, state: IssueState) {
    let input = json!({ "state": state.name });
    change(app, key, |detail| detail.issue.state = state);
    refresh_row(app, tx, key);
    let failure = "The state could not be changed";
    write(app, tx, key, Write { method: "issues.setState", input, failure }, |_, _, _| {});
}

pub fn edit_title(app: &mut App, tx: &mut Tx, key: &DetailKey) {
    let issue = held_mut(app, key);
    let title = issue.detail.as_ref().map(|detail| detail.issue.title.clone());
    issue.title = title.map(Editing::new);
    tx.instant();
}

pub fn save_title(app: &mut App, tx: &mut Tx, key: &DetailKey) {
    let issue = held_mut(app, key);
    let (Some(editing), Some(detail)) = (&mut issue.title, &issue.detail) else { return };
    let title = editing.text.text.trim().to_owned();
    if editing.saving {
        return;
    }
    if title.is_empty() || title == detail.issue.title {
        issue.title = None;
        tx.instant();
        return;
    }
    editing.saving = true;
    let (input, at) = (json!({ "title": title }), key.clone());
    let failure = "The issue could not be updated";
    write(
        app,
        tx,
        key,
        Write { method: "issues.update", input, failure },
        move |app, tx, saved| {
            let issue = held_mut(app, &at);
            if saved {
                issue.title = None;
                change(app, &at, |detail| detail.issue.title = title);
                refresh_row(app, tx, &at);
            } else if let Some(editing) = &mut issue.title {
                editing.saving = false;
            }
        },
    );
}

pub fn edit_body(app: &mut App, tx: &mut Tx, key: &DetailKey) {
    let issue = held_mut(app, key);
    let body = issue.detail.as_ref().map(|detail| detail.body.clone());
    issue.body = body.map(Editing::new);
    tx.instant();
}

pub fn save_body(app: &mut App, tx: &mut Tx, key: &DetailKey) {
    let issue = held_mut(app, key);
    let (Some(editing), Some(detail)) = (&mut issue.body, &issue.detail) else { return };
    let body = editing.text.text.clone();
    if editing.saving {
        return;
    }
    if body == detail.body {
        issue.body = None;
        tx.instant();
        return;
    }
    editing.saving = true;
    let (input, at) = (json!({ "body": body }), key.clone());
    let failure = "The issue could not be updated";
    write(app, tx, key, Write { method: "issues.update", input, failure }, move |app, _, saved| {
        let issue = held_mut(app, &at);
        if saved {
            issue.body = None;
            change(app, &at, |detail| detail.body = body);
        } else if let Some(editing) = &mut issue.body {
            editing.saving = false;
        }
    });
}

pub fn post_comment(app: &mut App, tx: &mut Tx, key: &DetailKey) {
    let issue = held_mut(app, key);
    let Some(detail) = &issue.detail else { return };
    let body = issue.draft.text.trim().to_owned();
    if body.is_empty() || issue.posting {
        return;
    }
    let mut input = json!({ "body": body });
    if detail.comment_audiences {
        input["audience"] = json!(if issue.public { "public" } else { "internal" });
    }
    let parent = issue.reply_to.clone().filter(|id| issue.find_comment(id).is_some());
    if let Some(parent) = &parent {
        input["parentId"] = json!(parent);
    }
    issue.posting = true;
    let at = key.clone();
    let failure = "The comment could not be posted";
    write(
        app,
        tx,
        key,
        Write { method: "issues.comment", input, failure },
        move |app, _, posted| {
            let issue = held_mut(app, &at);
            issue.posting = false;
            if posted {
                issue.draft.clear();
                issue.reply_to = None;
            }
        },
    );
}

pub fn edit_comment(app: &mut App, tx: &mut Tx, key: &DetailKey, id: &str) {
    let issue = held_mut(app, key);
    let Some(body) = issue.find_comment(id).map(|comment| comment.body.clone()) else { return };
    issue.comment = Some((id.to_owned(), Editing::new(body)));
    tx.instant();
}

pub fn save_comment(app: &mut App, tx: &mut Tx, key: &DetailKey) {
    let issue = held_mut(app, key);
    let Some((id, editing)) = &mut issue.comment else { return };
    let (id, body) = (id.clone(), editing.text.text.trim().to_owned());
    if editing.saving || body.is_empty() {
        return;
    }
    editing.saving = true;
    if issue.find_comment(&id).is_some_and(|comment| comment.body == body) {
        issue.comment = None;
        tx.instant();
        return;
    }
    let (input, at) = (json!({ "commentId": id, "body": body }), key.clone());
    let failure = "Could not save the comment";
    let write_it = Write { method: "issues.updateComment", input, failure };
    write(app, tx, key, write_it, move |app, _, saved| {
        let issue = held_mut(app, &at);
        if saved {
            issue.comment = None;
            each_comment(issue, &id, |comment| comment.body.clone_from(&body));
        } else if let Some((_, editing)) = &mut issue.comment {
            editing.saving = false;
        }
    });
}

pub fn delete_comment(app: &mut App, tx: &mut Tx, key: &DetailKey, id: &str) {
    let (input, at, id) = (json!({ "commentId": id }), key.clone(), id.to_owned());
    let failure = "Could not delete the comment";
    let write_it = Write { method: "issues.deleteComment", input, failure };
    write(app, tx, key, write_it, move |app, _, deleted| {
        let issue = held_mut(app, &at);
        if deleted {
            issue.older.retain(|comment| comment.id != id);
            change(app, &at, |detail| detail.comments.retain(|comment| comment.id != id));
        }
    });
}

fn each_comment(issue: &mut Issue, id: &str, change: impl Fn(&mut Comment)) {
    let recent = issue.detail.iter_mut().flat_map(|detail| &mut detail.comments);
    recent.chain(&mut issue.older).filter(|comment| comment.id == id).for_each(change);
}

/// Adds or takes back a reaction, on a comment or on the issue itself.
pub fn react(app: &mut App, tx: &mut Tx, key: &DetailKey, comment: Option<&str>, content: &str) {
    let issue = held_mut(app, key);
    let reactions = match comment {
        Some(id) => issue.find_comment(id).and_then(|comment| comment.reactions.as_ref()),
        None => issue.detail.as_ref().and_then(|detail| detail.reactions.as_ref()),
    };
    let mine = |all: &Vec<Reaction>| {
        all.iter().any(|reaction| reaction.content == content && reaction.viewer_has_reacted)
    };
    let reacted = !reactions.is_some_and(mine);
    let turn = |all: &mut Option<Vec<Reaction>>| toggle_reaction(all, content, reacted);
    let mut input = json!({ "content": content, "reacted": reacted });
    match comment {
        Some(id) => {
            input["subjectId"] = json!(id);
            each_comment(issue, id, |comment| turn(&mut comment.reactions));
        }
        None => change(app, key, |detail| turn(&mut detail.reactions)),
    }
    let failure = "The reaction could not be changed";
    write(app, tx, key, Write { method: "issues.react", input, failure }, |_, _, _| {});
}

fn toggle_reaction(all: &mut Option<Vec<Reaction>>, content: &str, reacted: bool) {
    let all = all.get_or_insert_default();
    match all.iter_mut().find(|reaction| reaction.content == content) {
        Some(reaction) => {
            reaction.count += if reacted { 1 } else { -1 };
            reaction.viewer_has_reacted = reacted;
        }
        None => all.push(Reaction {
            content: content.to_owned(),
            count: 1,
            actors: Vec::new(),
            viewer_has_reacted: true,
        }),
    }
    all.retain(|reaction| reaction.count > 0);
}

// Labels and assignees.

/// What is ticked: the open picker's own set, else what the issue has.
pub fn picked(issue: &Issue, kind: PickKind) -> Vec<String> {
    if let Some(picks) = issue.picks.as_ref().filter(|picks| picks.kind == kind) {
        return picks.names.clone();
    }
    let Some(detail) = &issue.detail else { return Vec::new() };
    match kind {
        PickKind::Labels => detail.issue.labels.iter().map(|label| label.name.clone()).collect(),
        PickKind::Assignees => {
            detail.issue.assignees.iter().map(|person| person.login.clone()).collect()
        }
    }
}

pub fn pick(app: &mut App, tx: &mut Tx, key: &DetailKey, kind: PickKind, name: &str) {
    let issue = held_mut(app, key);
    let mut names = picked(issue, kind);
    match names.iter().position(|held| held == name) {
        Some(at) => drop(names.remove(at)),
        None => names.push(name.to_owned()),
    }
    issue.picks = Some(Picks { kind, names });
    tx.animated();
}

/// The picker closed: what was ticked replaces the whole set, if it differs.
pub fn commit_picks(app: &mut App, tx: &mut Tx, key: &DetailKey) {
    let issue = held_mut(app, key);
    let Some(picks) = issue.picks.take() else { return };
    let before = picked(issue, picks.kind);
    let same =
        before.len() == picks.names.len() && before.iter().all(|it| picks.names.contains(it));
    let Some(reference) = issue.reference.clone().filter(|_| !same) else { return };
    let scope = [(key.0.clone(), scope_of(&reference))];
    // Searches the picker made are kept under their own key, so a found person is known too.
    let known = everyone(app, &scope[0].0, &scope[0].1);
    let labels = crate::state::offered(app, &scope, "").known.labels;
    let (input, failure) = match picks.kind {
        PickKind::Labels => {
            change(app, key, |detail| {
                let all: Vec<_> = detail.issue.labels.drain(..).chain(labels).collect();
                let find = |name: &String| all.iter().find(|label| label.name == *name).cloned();
                detail.issue.labels = picks.names.iter().filter_map(find).collect();
            });
            (json!({ "labels": picks.names }), "Could not change labels")
        }
        PickKind::Assignees => {
            let id_of = |login: &String| {
                let new = known.iter().find(|_| !before.contains(login));
                let person = new.and_then(|_| known.iter().find(|person| person.login == *login));
                person.and_then(|person| person.id.clone()).unwrap_or_else(|| login.clone())
            };
            let ids: Vec<String> = picks.names.iter().map(id_of).collect();
            change(app, key, |detail| {
                let held = std::mem::take(&mut detail.issue.assignees);
                let people = known.iter().map(|person| crate::model::Actor {
                    login: person.login.clone(),
                    name: person.name.clone(),
                    avatar_url: person.avatar_url.clone(),
                });
                let all: Vec<_> = held.into_iter().chain(people).collect();
                let find = |login: &String| all.iter().find(|it| it.login == *login).cloned();
                detail.issue.assignees = picks.names.iter().filter_map(find).collect();
            });
            (json!({ "assignees": ids }), "Could not change assignees")
        }
    };
    refresh_row(app, tx, key);
    write(app, tx, key, Write { method: "issues.update", input, failure }, |_, _, _| {});
}

/// Everyone any read of this scope named.
pub fn everyone(
    app: &App,
    environment: &EnvironmentId,
    scope: &crate::model::ScopeRef,
) -> Vec<crate::model::Person> {
    let prefix = crate::state::candidates_key(environment, scope, "");
    let reads = issues(app).candidates.iter().filter(|(key, _)| key.starts_with(&prefix));
    reads.filter_map(|(_, read)| read.ready()).flat_map(|read| read.assignees.clone()).collect()
}

/// Projects of the issue's server a thread can be started in, the issue's own first.
pub fn start_projects(app: &App, key: &DetailKey) -> Vec<Arc<t3_store::Project>> {
    let own = held(app, key).and_then(|issue| issue.reference.as_ref()).map(|it| &it.project_id);
    let mut projects = projects_of(app, &key.0);
    projects.sort_by_cached_key(|project| (Some(&project.id) != own, project.title.to_lowercase()));
    projects
}

/// A new issue exists: the lists hold it only once they are read again.
pub fn created(app: &mut App, tx: &mut Tx, key: DetailKey, reference: IssueRef) {
    held_mut(app, &key).reference = Some(reference);
    reload(app, tx, Again::Quietly);
    crate::state::select(app, tx, Some(key));
}
