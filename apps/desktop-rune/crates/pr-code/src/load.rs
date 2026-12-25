//! Asks the server for a pull request's parts and puts the answers in its [`Review`].

use std::time::Duration;

use rune::Tx;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use t3_core::{App, StreamEvent};
use t3_prefs::t;
use t3_ui::{Toast, toast};

use crate::drafts::Drafts;
use crate::guide;
use crate::model::{Activity, CommentPage, Detail, DiffPage, FilesViewed};
use crate::patch::{self, File, Page};
use crate::reference::{self, Reference};
use crate::state::{Extra, Key, PrCode, Review, arrange, find, find_mut, shape};

/// Pull requests whose diff stays in memory after their page closes.
const KEEP: usize = 6;
const DIFF_TIMEOUT: Duration = Duration::from_secs(60);
/// Presses this close together are sent as one write.
const VIEWED_DELAY: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Code,
    Guide,
    Button,
}

/// A part of the pull request came on screen.
pub fn open(app: &mut App, tx: &mut Tx, key: &Key, part: Part) {
    let all = &mut app.get_mut::<PrCode>().reviews;
    if !all.contains_key(key) && all.len() >= KEEP {
        all.retain(|_, review| {
            review.mounts > 0 || review.guide.is_running() || !review.notes.replies.is_empty()
        });
    }
    let review = all.entry(key.clone()).or_default();
    review.mounts += 1;
    match part {
        Part::Code => review.code_open = true,
        Part::Guide => review.guide_open = true,
        Part::Button => {}
    }
    if review.mounts == 1 || review.reference.is_none() {
        start(app, tx, key);
    } else {
        fill(app, tx, key);
    }
}

pub fn close(app: &mut App, tx: &mut Tx, key: &Key, part: Part) {
    send_viewed(app, tx, key);
    let Some(review) = find_mut(app, key) else { return };
    review.mounts = review.mounts.saturating_sub(1);
    match part {
        Part::Code => review.code_open = false,
        Part::Guide => review.guide_open = false,
        Part::Button => {}
    }
    if review.mounts == 0 {
        review.feed = None;
    }
}

/// Loads a pull request, or what changed since it was last on screen.
fn start(app: &mut App, tx: &mut Tx, key: &Key) {
    let Some(reference) = reference::resolve(app, &key.environment, &key.url) else {
        // The project list has not arrived. `projects_changed` tries again.
        return;
    };
    identify(app, key, reference);
    follow(app, key);
    refresh(app, tx, key);
}

pub fn identify(app: &mut App, key: &Key, reference: Reference) {
    if find(app, key).is_some_and(|review| review.reference.is_some()) {
        return;
    }
    let drafts = Drafts::load(app, &reference.key());
    if let Some(review) = find_mut(app, key) {
        review.reference = Some(reference);
        review.reviewing = !drafts.is_empty();
        review.drafts = drafts;
        review.commits_shown = 10;
    }
}

/// Tries again for the ones on screen that no project matched, and after a lost connection.
pub fn projects_changed(app: &mut App, tx: &mut Tx, environment: &str, reconnected: bool) {
    let waiting: Vec<Key> = app
        .get::<PrCode>()
        .reviews
        .iter()
        .filter(|(key, review)| {
            &*key.environment == environment
                && review.mounts > 0
                && (reconnected || review.reference.is_none())
        })
        .map(|(key, _)| key.clone())
        .collect();
    for key in waiting {
        start(app, tx, &key);
    }
}

fn follow(app: &mut App, key: &Key) {
    let to = key.clone();
    let feed = app.subscribe(
        &key.environment,
        "pullRequests.subscribeRefreshes",
        json!({ "scoped": true }),
        move |app, tx, event| {
            if let StreamEvent::Values(values) = event {
                for value in values {
                    announced(app, tx, &to, &value);
                }
            }
        },
    );
    if let Some(review) = find_mut(app, key) {
        review.feed = feed;
    }
}

/// The server says something changed. The first word after connecting only sets the mark.
fn announced(app: &mut App, tx: &mut Tx, key: &Key, event: &Value) {
    let revision = event.as_u64().or_else(|| event.get("revision")?.as_u64()).unwrap_or(0);
    let stream = event.get("streamId").and_then(Value::as_str).map(str::to_owned);
    let Some(review) = find_mut(app, key) else { return };
    let known = review.revision.replace((stream.clone(), revision));
    let is_new = known.is_some_and(|known| known != (stream, revision));
    let ours = review.reference.as_ref().is_some_and(|own| concerns(event.get("scope"), own));
    if is_new && ours {
        refresh(app, tx, key);
    }
}

fn concerns(scope: Option<&Value>, own: &Reference) -> bool {
    let Some(scope) = scope.filter(|scope| scope.is_object()) else { return true };
    let is = |value: &Value, name: &str| {
        value.as_str().is_some_and(|value| value.eq_ignore_ascii_case(name))
    };
    let listed = |list: &str, name: &str| match scope.get(list).and_then(Value::as_array) {
        Some(values) => values.iter().any(|value| is(value, name)),
        None => true,
    };
    let project = scope.get("projectId").is_none_or(|id| is(id, &own.project));
    let reference = scope.get("reference").filter(|it| it.is_object()).is_none_or(|other| {
        other.get("number").and_then(Value::as_u64) == Some(own.number)
            && other.get("repository").is_none_or(|name| is(name, &own.repository))
    });
    project
        && reference
        && listed("projectIds", &own.project)
        && listed("repositories", &own.repository)
}

pub fn refresh(app: &mut App, tx: &mut Tx, key: &Key) {
    ask(app, key, "pullRequests.detail", json!({}), detail);
    ask(app, key, "pullRequests.activity", json!({}), activity);
    if find(app, key).is_some_and(Review::tracks_viewed) {
        read_viewed(app, key);
    }
    let loaded: Vec<_> = find(app, key)
        .into_iter()
        .flat_map(|review| &review.pages)
        .filter(|(_, pages)| !pages.list.is_empty())
        .map(|(commit, _)| commit.clone())
        .collect();
    for commit in loaded {
        page(app, key, commit, None);
    }
    if find(app, key).is_some_and(|review| review.guide_open || review.guide.is_loaded()) {
        guide::load(app, key);
    }
    fill(app, tx, key);
}

/// Loads what the open parts need and do not have.
pub fn fill(app: &mut App, _tx: &mut Tx, key: &Key) {
    let Some(review) = find(app, key).filter(|review| review.reference.is_some()) else { return };
    let empty = review.shown_pages().is_none_or(|p| p.list.is_empty() && p.error.is_none());
    let (code, tour) = (review.code_open && empty, review.guide_open);
    let commit = review.commit.clone();
    if code {
        page(app, key, commit, None);
    }
    if tour {
        if !find(app, key).is_some_and(|review| review.guide.is_loaded()) {
            guide::load(app, key);
        }
        guide::want_files(app, key);
    }
}

/// Calls a method about the pull request. `done` gets the decoded answer, or why there is none.
pub fn ask<T: DeserializeOwned + 'static>(
    app: &App,
    key: &Key,
    method: &str,
    more: Value,
    done: impl FnOnce(&mut App, &mut Tx, &Key, Result<T, String>) + Send + 'static,
) {
    let Some(reference) = find(app, key).and_then(|review| review.reference.as_ref()) else {
        return;
    };
    let to = key.clone();
    app.call(&key.environment, method, reference.with(more), move |app, tx, answer| {
        let answer = answer.map_err(|error| reason(&error)).and_then(decode);
        done(app, tx, &to, answer);
    });
}

fn decode<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|error| error.to_string())
}

/// Hosts say more in `detail` than in the message around it.
fn reason(error: &t3_core::RpcError) -> String {
    match error {
        t3_core::RpcError::Failed(value) => value
            .get("detail")
            .and_then(Value::as_str)
            .map_or_else(|| error.to_string(), str::to_owned),
        _ => error.to_string(),
    }
}

pub fn detail(app: &mut App, _tx: &mut Tx, key: &Key, answer: Result<Detail, String>) {
    let Some(review) = find_mut(app, key) else { return };
    match answer {
        Ok(detail) => {
            let first = review.detail.is_none();
            review.detail = Some(detail);
            review.detail_error = None;
            if first && review.tracks_viewed() {
                read_viewed(app, key);
            }
        }
        Err(error) => review.detail_error = Some(error),
    }
}

pub fn activity(app: &mut App, tx: &mut Tx, key: &Key, answer: Result<Activity, String>) {
    let Some(review) = find_mut(app, key) else { return };
    // A failed refresh leaves what was there.
    let Ok(activity) = answer else { return };
    review.activity = activity;
    review.activity_loaded = true;
    // A commit that was rebased away reads as the whole change.
    if review.commit.is_some() && review.selected_commit().is_none() {
        select_commit(app, tx, key, None);
        return;
    }
    review.annotate();
}

pub fn refresh_activity(app: &App, key: &Key) {
    ask(app, key, "pullRequests.activity", json!({}), activity);
}

pub fn select_commit(app: &mut App, tx: &mut Tx, key: &Key, commit: Option<String>) {
    let Some(review) = find_mut(app, key) else { return };
    if review.commit != commit {
        review.commit = commit;
        review.notes.draft = None;
        review.code.last_viewed = None;
        review.code.extras.clear();
        review.code.state.set_selection(None);
        review.code.state.scroll_to_file(0, tx);
        arrange(app, key);
    }
    fill(app, tx, key);
}

/// Loads the page of the diff starting at `cursor`, the first with `None`.
pub fn page(app: &mut App, key: &Key, commit: Option<String>, cursor: Option<String>) {
    let bare = shape(app, key).hide_whitespace;
    let Some(review) = find_mut(app, key) else { return };
    let Some(reference) = review.reference.clone() else { return };
    let pages = review.pages.entry(commit.clone()).or_default();
    pages.asked += 1;
    pages.loading = true;
    pages.error = None;
    let asked = pages.asked;
    let body = reference.with(json!({ "cursor": cursor, "commit": commit }));
    let to = key.clone();
    post(app, key, body, move |answer| {
        // Reading a large patch takes long enough to do before going back to the UI thread.
        let answer = answer.map(|answer| Page::read(cursor, answer));
        if let (true, Ok(page)) = (bare, &answer) {
            page.hide_whitespace();
        }
        move |app: &mut App, tx: &mut Tx| page_arrived(app, tx, &to, &commit, asked, answer)
    });
}

/// Posts to the diff route on another thread. `read` runs there and returns what to do here.
fn post<F>(
    app: &App,
    key: &Key,
    body: Value,
    read: impl FnOnce(Result<DiffPage, String>) -> F + Send + 'static,
) where
    F: FnOnce(&mut App, &mut Tx) + Send + 'static,
{
    let (Some(server), Some(handle)) = (app.environments.get(&key.environment), app.handle.clone())
    else {
        return;
    };
    let url = format!("{}/api/pull-requests/diff", server.http_base.trim_end_matches('/'));
    let Some(signer) = t3_cloud::signer(app, &key.environment) else { return };
    std::thread::spawn(move || {
        let then = read(request(&url, &signer, &body));
        handle.update(then);
    });
}

fn request(url: &str, signer: &t3_cloud::Signer, body: &Value) -> Result<DiffPage, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(DIFF_TIMEOUT))
        .http_status_as_error(false)
        .build()
        .into();
    let sent = signer.sign(agent.post(url)).send_json(body);
    let mut response = sent.map_err(|error| error.to_string())?;
    let status = response.status();
    // The default limit of 10 MB is less than a large page takes.
    let content = response.body_mut().with_config().limit(256 << 20);
    if status.is_success() {
        return content.read_json().map_err(|error| error.to_string());
    }
    let said = content.read_json::<Value>().ok().and_then(|body| {
        let text = |name: &str| body.get(name).and_then(Value::as_str).map(str::to_owned);
        text("detail").or_else(|| text("message")).or_else(|| text("reason"))
    });
    Err(said.unwrap_or_else(|| status.to_string()))
}

pub fn page_arrived(
    app: &mut App,
    tx: &mut Tx,
    key: &Key,
    commit: &Option<String>,
    asked: u64,
    answer: Result<Page, String>,
) {
    let Some(review) = find_mut(app, key) else { return };
    let pages = review.pages.entry(commit.clone()).or_default();
    if pages.asked != asked {
        return;
    }
    pages.loading = false;
    match answer {
        Ok(page) => match pages.list.iter().position(|old| old.cursor == page.cursor) {
            Some(at) if pages.list[at].answer == page.answer => {}
            Some(at) => {
                // Later cursors belong to the diff this page has just replaced.
                pages.list.truncate(at);
                pages.list.push(page);
            }
            None => pages.list.push(page),
        },
        Err(error) => pages.error = Some(error),
    }
    if review.commit == *commit {
        review.code.extras.retain(|_, extra| !matches!(extra, Extra::Failed));
        arrange(app, key);
        load_visible(app, key);
        reveal_wanted(app, tx, key);
    }
    if commit.is_none() {
        guide::want_files(app, key);
    }
}

/// Loads the next page, unless one is loading or the last try failed.
pub fn next_page(app: &mut App, key: &Key, commit: Option<String>) -> bool {
    let next = find(app, key)
        .and_then(|review| review.pages.get(&commit))
        .filter(|pages| !pages.loading && pages.error.is_none())
        .and_then(|pages| pages.next_cursor().map(str::to_owned));
    let Some(cursor) = next else { return false };
    page(app, key, commit, Some(cursor));
    true
}

/// Tries the page that failed again.
pub fn retry(app: &mut App, key: &Key) {
    let Some(review) = find(app, key) else { return };
    let commit = review.commit.clone();
    let cursor = review.shown_pages().and_then(|pages| pages.next_cursor().map(str::to_owned));
    page(app, key, commit, cursor);
}

/// Loads more once the end of the diff is near.
pub fn load_visible(app: &mut App, key: &Key) -> bool {
    let Some(review) = find(app, key).filter(|review| review.code_open) else { return false };
    let state = &review.code.state;
    let near = state.visible_rows().end + 40 >= state.row_count();
    let commit = review.commit.clone();
    near && next_page(app, key, commit)
}

/// Scrolls to the file asked for, or loads on until it turns up.
pub fn reveal_wanted(app: &mut App, tx: &mut Tx, key: &Key) {
    let Some(review) = find_mut(app, key) else { return };
    let Some(path) = review.code.wanted.clone() else { return };
    if let Some(index) = review.code.state.file_index(&path) {
        review.code.wanted = None;
        review.fold(&path, false);
        review.code.state.scroll_to_file(index, tx);
        return;
    }
    let commit = review.commit.clone();
    let waiting = review.shown_pages().is_none_or(|pages| pages.loading);
    if !next_page(app, key, commit)
        && !waiting
        && let Some(review) = find_mut(app, key)
    {
        review.code.wanted = None;
    }
}

/// Asks for one file the diff left out.
pub fn withheld(app: &mut App, key: &Key, path: &str) {
    let Some(review) = find_mut(app, key) else { return };
    let Some(reference) = review.reference.clone() else { return };
    review.code.extras.insert(path.to_owned(), Extra::Loading);
    let commit = review.commit.clone();
    let body = reference.with(json!({ "path": path, "commit": commit }));
    let (to, path) = (key.clone(), path.to_owned());
    post(app, key, body, move |answer| {
        let extra = match answer {
            Ok(answer) => {
                let cut = patch::has_cut_lines(&answer.patch);
                let page = Page::read(None, answer);
                match page.files.into_iter().find(|file: &File| file.path() == path) {
                    Some(file) => Extra::Loaded { file: Box::new(file), cut },
                    None => Extra::Failed,
                }
            }
            Err(_) => Extra::Failed,
        };
        move |app: &mut App, _: &mut Tx| {
            let Some(review) = find_mut(app, &to).filter(|review| review.commit == commit) else {
                return;
            };
            if matches!(extra, Extra::Loaded { .. }) {
                review.fold(&path, false);
            }
            review.code.extras.insert(path, extra);
            arrange(app, &to);
        }
    });
}

/// Fetches both versions of a file, so the lines around its changes can be shown.
pub fn text(app: &mut App, tx: &mut Tx, key: &Key, index: usize) {
    let Some(review) = find_mut(app, key) else { return };
    let Some(file) = review.code.files.get(index) else { return };
    if let Some(Extra::Loaded { cut: true, .. }) = review.code.extras.get(file.path()) {
        // The whole file would not match the cut lines.
        review.code.state.fail_file_text(index);
        let reason = t(app, "Unchanged lines are unavailable in a file with cut lines.", &[]);
        return failed(app, tx, "Could not load the rest of this file", &reason);
    }
    let (path, object) = (file.path().to_owned(), file.object.clone());
    let more = json!({
        "commit": review.commit,
        "changeType": file.change_type(),
        "oldPath": file.old_path(),
        "newPath": path,
    });
    ask(app, key, "pullRequests.diffFileContents", more, move |app, tx, key, answer| {
        text_arrived(app, tx, key, path, object, answer);
    });
}

fn text_arrived(
    app: &mut App,
    tx: &mut Tx,
    key: &Key,
    path: String,
    object: Option<String>,
    answer: Result<Value, String>,
) {
    let text = answer.and_then(|value| {
        let text = value.get("newContents").and_then(Value::as_str);
        text.map(str::to_owned).ok_or_else(String::new)
    });
    let Some(review) = find_mut(app, key) else { return };
    let Some(index) = review.code.state.file_index(&path) else { return };
    match text {
        Ok(text) => {
            let text: std::sync::Arc<str> = text.into();
            review.code.texts.insert(path.clone(), (object, text.clone()));
            review.code.state.attach_file_text(index, text);
            t3_diff::spring_under(tx, crate::tab::head_key(&path));
        }
        Err(error) => {
            review.code.state.fail_file_text(index);
            failed(app, tx, "Could not load the rest of this file", &error);
        }
    }
}

fn read_viewed(app: &mut App, key: &Key) {
    let Some(review) = find(app, key) else { return };
    let started = review.viewed.read_started();
    ask(app, key, "pullRequests.filesViewed", json!({}), move |app, _, key, answer| {
        viewed(app, key, &started, answer);
    });
}

pub fn viewed(
    app: &mut App,
    key: &Key,
    started: &std::collections::HashSet<String>,
    answer: Result<FilesViewed, String>,
) {
    let Some(review) = find_mut(app, key) else { return };
    match answer {
        Ok(answer) => {
            review.viewed.read_finished(started, answer);
            arrange(app, key);
        }
        Err(error) => review.viewed.error = Some(error),
    }
}

/// Marks files as read or not, now here and shortly on the host.
pub fn mark_viewed(app: &mut App, key: &Key, paths: &[String], viewed: bool) {
    let Some(review) = find_mut(app, key) else { return };
    for path in paths {
        let file = review.code.files.iter().find(|file| file.path() == path);
        // A commit's version of a file is not the one the host keeps marks for.
        let object = file.and_then(|file| file.object.clone());
        let revision = object.filter(|_| viewed && review.commit.is_none());
        review.viewed.press(path, viewed, revision);
        review.follow_viewed(path, viewed);
    }
    let key = key.clone();
    t3_ui::after(app, VIEWED_DELAY, move |app, tx| send_viewed(app, tx, &key));
}

fn send_viewed(app: &mut App, _tx: &mut Tx, key: &Key) {
    let Some(batch) = find_mut(app, key).and_then(|review| review.viewed.take_unsent()) else {
        return;
    };
    let files: Vec<Value> = batch
        .files
        .iter()
        .map(|(path, viewed, revision)| match revision {
            Some(revision) => json!({ "path": path, "viewed": viewed, "revision": revision }),
            None => json!({ "path": path, "viewed": viewed }),
        })
        .collect();
    let more = json!({ "files": files });
    ask(app, key, "pullRequests.setFilesViewed", more, move |app, tx, key, answer| {
        let answer: Result<Value, String> = answer;
        if let Some(review) = find_mut(app, key) {
            review.viewed.settle(&batch, answer.is_ok());
        }
        if let Err(error) = answer {
            arrange(app, key);
            failed(app, tx, "Could not update viewed files", &error);
        }
        read_viewed(app, key);
    });
}

/// The next comments of a long conversation.
pub fn more_comments(app: &mut App, key: &Key, thread: &str) {
    let Some(review) = find_mut(app, key) else { return };
    let Some(first) = review.thread(thread).map(|thread| thread.next_comments_cursor.clone())
    else {
        return;
    };
    let more = review.notes.more.entry(thread.to_owned()).or_default();
    let cursor = if more.comments.is_empty() { first } else { more.next.clone() };
    let Some(cursor) = cursor.filter(|_| !more.loading) else { return };
    more.loading = true;
    let thread = thread.to_owned();
    let input = json!({ "threadId": thread, "cursor": cursor });
    ask(app, key, "pullRequests.threadComments", input, move |app, tx, key, answer| {
        let answer: Result<CommentPage, String> = answer;
        let Some(review) = find_mut(app, key) else { return };
        let more = review.notes.more.entry(thread).or_default();
        more.loading = false;
        match answer {
            Ok(page) => {
                more.comments.extend(page.comments);
                more.next = page.next_cursor;
            }
            Err(error) => failed(app, tx, "More comments could not be loaded", &error),
        }
    });
}

pub fn failed(app: &mut App, tx: &mut Tx, title: &str, reason: &str) {
    let title = t(app, title, &[]);
    let message = Toast::error(title);
    let message = if reason.is_empty() { message } else { message.description(reason) };
    toast(app, tx, message);
}

/// See [`crate::feed`].
pub fn feed(app: &mut App, tx: &mut Tx, key: &Key, method: &str, json: Value) {
    app.get_mut::<PrCode>().reviews.entry(key.clone()).or_default();
    if let Some(reference) = reference::resolve(app, &key.environment, &key.url) {
        identify(app, key, reference);
    }
    match method {
        "pullRequests.detail" => detail(app, tx, key, decode(json)),
        "pullRequests.activity" => activity(app, tx, key, decode(json)),
        "pullRequests.filesViewed" => viewed(app, key, &Default::default(), decode(json)),
        "pullRequests.diffFileContents" => {
            let path = json["path"].as_str().unwrap_or_default().to_owned();
            text_arrived(app, tx, key, path, None, Ok(json));
        }
        "pullRequests.reviewGuide" => guide::arrived(app, tx, key, decode(json)),
        "diff" => {
            let Some(review) = find_mut(app, key) else { return };
            let commit = review.commit.clone();
            let pages = review.pages.entry(commit.clone()).or_default();
            let cursor = pages.next_cursor().map(str::to_owned);
            let asked = pages.asked;
            let answer = decode(json).map(|answer| Page::read(cursor, answer));
            page_arrived(app, tx, key, &commit, asked, answer);
        }
        _ => {}
    }
}
