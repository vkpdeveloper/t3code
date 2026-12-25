//! The threads an issue is worked on in: starting one, and linking or unlinking them.

use rune::{El, Tx, col};
use serde_json::json;
use t3_core::intent::{InsertText, Navigate};
use t3_core::{App, EnvironmentId, Route, RpcError, ThreadRef};
use t3_prefs::{server, t};
use t3_store::{
    IssueLink, ModelSelection, NewThread, Store, Timestamp, create_thread, link_issue, unlink_issue,
};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Dialog, Icon, MenuItem, Toast, close, is_open, menu, open,
    toast,
};

use crate::detail_state::{DetailKey, held, start_projects};
use crate::model::Summary;
use crate::picker::{Choice, Picker};
use crate::state::{issues, issues_mut};
use crate::words::reason;

const DIALOG: &str = "issue-link-thread";

fn is_same(link: &IssueLink, issue: &Summary) -> bool {
    *link.tracker == *issue.tracker
        && link.host.eq_ignore_ascii_case(&issue.host)
        && link.scope.eq_ignore_ascii_case(&issue.scope)
        && *link.key == *issue.key
}

fn issue_link(app: &App, key: &DetailKey) -> Option<IssueLink> {
    let held = held(app, key)?;
    let (issue, reference) = (&held.detail.as_ref()?.issue, held.reference.as_ref()?);
    Some(IssueLink {
        tracker: issue.tracker.as_str().into(),
        host: issue.host.as_str().into(),
        scope: issue.scope.as_str().into(),
        key: issue.key.as_str().into(),
        project_id: reference.project_id.clone(),
        url: issue.url.as_str().into(),
        source: "manual".into(),
        linked_at: Timestamp::now(),
        display_key: issue.display_key.as_str().into(),
        title: issue.title.clone(),
    })
}

/// Threads linked to the issue: the live ones, then those only the server still knows.
fn linked(app: &App, key: &DetailKey) -> Vec<(ThreadRef, String)> {
    let Some(held) = held(app, key) else { return Vec::new() };
    let Some(detail) = &held.detail else { return Vec::new() };
    let store = app.try_get::<Store>();
    let mut found: Vec<(ThreadRef, String)> = Vec::new();
    for (environment, thread) in store.into_iter().flat_map(|store| store.threads()) {
        if *environment == key.0 && thread.issues.iter().any(|link| is_same(link, &detail.issue)) {
            let at = ThreadRef { environment: environment.clone(), thread: thread.id.clone() };
            found.push((at, thread.title.clone()));
        }
    }
    for thread in &held.threads {
        let at = ThreadRef { environment: key.0.clone(), thread: thread.id.clone() };
        let live = store.and_then(|store| store.thread(&at)).is_some_and(|it| !it.is_archived());
        // A live thread without the link was unlinked since the server was asked.
        if !live && found.iter().all(|(known, _)| *known != at) {
            found.push((at, thread.title.clone()));
        }
    }
    found
}

fn title_or_untitled(app: &App, title: &str) -> String {
    if title.trim().is_empty() { t(app, "Untitled thread", &[]) } else { title.to_owned() }
}

/// "Start thread", the linked threads, and the button that links one more.
pub fn buttons(app: &App, key: &DetailKey, thread: Option<&ThreadRef>) -> Vec<El> {
    let mut buttons = Vec::new();
    let projects = start_projects(app, key);
    if !projects.is_empty() {
        let label = t(app, "Start thread", &[]);
        let trigger = Button::new(label)
            .key("issue-start-thread")
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Xs)
            .lead(Icon::MessageSquarePlus)
            .tooltip(t(app, "Start a thread on this issue", &[]))
            .build(app);
        buttons.push(menu(app, "issue-start-thread", trigger, |menu| {
            let items = projects.iter().map(|project| {
                let (key, id) = (key.clone(), project.id.clone());
                MenuItem::new(project.title.clone())
                    .key(project.id.to_string())
                    .on_select(move |app, tx| start(app, tx, &key, &id))
            });
            menu.label(t(app, "Start in project", &[])).items(items)
        }));
    }

    let linked = linked(app, key);
    if !linked.is_empty() {
        let source =
            "{count, plural, one {Linked from {count} thread} other {Linked from {count} threads}}";
        let trigger = Button::new(linked.len().to_string())
            .key("issue-linked-threads")
            .kind(ButtonKind::Ghost)
            .size(ButtonSize::Xs)
            .lead(Icon::MessageSquare)
            .tooltip(t(app, source, &[("count", linked.len().into())]))
            .build(app);
        buttons.push(menu(app, "issue-linked-threads", trigger, |menu| {
            menu.items(linked.iter().map(|(at, title)| {
                let to = at.clone();
                MenuItem::new(title_or_untitled(app, title))
                    .key(at.thread.to_string())
                    .on_select(move |app, tx| app.emit(tx, Navigate(Route::Thread(to.clone()))))
            }))
        }));
    }

    let here = thread.is_some_and(|at| linked.iter().any(|(known, _)| known == at));
    let label = match thread {
        None => "Link to thread",
        Some(_) if here => "Unlink from this thread",
        Some(_) => "Link to this thread",
    };
    let (key, thread) = (key.clone(), thread.cloned());
    let link = Button::icon(if here { Icon::Link2Off } else { Icon::Link2 }, t(app, label, &[]))
        .key("issue-link")
        .kind(ButtonKind::Ghost)
        .size(ButtonSize::Xs)
        .disabled(issues(app).linking)
        .on_press(move |app, tx| match &thread {
            Some(thread) => change_link(app, tx, &key, thread, here),
            None => {
                issues_mut(app).fields.remove(DIALOG);
                open(app, tx, DIALOG);
            }
        })
        .build(app);
    buttons.push(link);
    buttons
}

fn change_link(app: &mut App, tx: &mut Tx, key: &DetailKey, thread: &ThreadRef, remove: bool) {
    let Some(link) = issue_link(app, key) else { return };
    issues_mut(app).linking = true;
    let title = if remove { "Could not unlink the issue" } else { "Could not link the issue" };
    let done = move |app: &mut App, tx: &mut Tx, answer: Result<(), RpcError>| {
        issues_mut(app).linking = false;
        tx.animated();
        match answer {
            Ok(()) => close(app, tx, DIALOG),
            Err(error) => failed(app, tx, title, &error),
        }
    };
    if remove {
        unlink_issue(app, tx, thread, &link, done);
    } else {
        link_issue(app, tx, thread, &link, done);
    }
}

fn failed(app: &mut App, tx: &mut Tx, title: &str, error: &RpcError) {
    let (title, why) = (t(app, title, &[]), reason(app, error));
    toast(app, tx, Toast::error(title).description(why));
}

/// Picks the thread to link when the issue is shown on its own.
pub fn dialog(app: &App, key: &DetailKey) {
    if !is_open(app, DIALOG) {
        return;
    }
    let Some(detail) = held(app, key).and_then(|held| held.detail.as_ref()) else { return };
    Dialog::new(DIALOG, t(app, "Link issue to a thread", &[])).width(448.0).build(app, |dialog| {
        let store = app.get::<Store>();
        let mut threads: Vec<_> =
            store.threads().filter(|(environment, _)| **environment == key.0).collect();
        threads.sort_by_key(|(_, thread)| std::cmp::Reverse(thread.updated_at));
        let choices = threads.into_iter().map(|(environment, thread)| Choice {
            id: thread.id.to_string(),
            label: title_or_untitled(app, &thread.title),
            detail: store.project(environment, &thread.project_id).map(|it| it.title.clone()),
            lead: None,
            on: thread.issues.iter().any(|link| is_same(link, &detail.issue)),
        });
        let picker = Picker {
            key: DIALOG.to_owned(),
            placeholder: t(app, "Search threads or projects...", &[]),
            choices: choices.collect(),
            loading: None,
            failed: None,
            empty: t(app, "No active threads found.", &[]),
            no_match: t(app, "No active threads found.", &[]),
            footnote: None,
        };
        let key = key.clone();
        let pick = move |app: &mut App, tx: &mut Tx, id: &str| {
            let thread = ThreadRef { environment: key.0.clone(), thread: id.into() };
            // Already linked ones are only marked.
            if linked(app, &key).iter().all(|(known, _)| *known != thread) {
                change_link(app, tx, &key, &thread, false);
            }
        };
        dialog.child(col().w_full().child(picker.build(app, pick, |_, _| {})))
    });
}

/// The project's model, else the server's, else what its latest thread ran on.
fn model(app: &App, environment: &EnvironmentId, project: &str) -> Option<ModelSelection> {
    let store = app.get::<Store>();
    let own = store.project(environment, project)?.default_model_selection.clone();
    let server = || {
        let chosen = &server::settings(app, environment).default_model_selection;
        serde_json::from_value(json!(chosen.as_ref()?)).ok()
    };
    let latest = || {
        let threads = store.threads_of(environment, project).into_iter();
        let threads = threads.max_by_key(|thread| thread.updated_at);
        threads.or_else(|| {
            let all = store.threads().filter(|(at, _)| *at == environment);
            all.map(|(_, thread)| thread).max_by_key(|thread| thread.updated_at)
        })
    };
    own.or_else(server).or_else(|| latest().map(|thread| thread.model_selection.clone()))
}

/// Opens a new thread in `project` with the issue in its composer. Nothing runs until it is sent.
fn start(app: &mut App, tx: &mut Tx, key: &DetailKey, project: &str) {
    let title = "Could not create the thread";
    let Some(link) = issue_link(app, key) else { return };
    let Some(model_selection) = model(app, &key.0, project) else {
        let (title, why) = (t(app, title, &[]), t(app, "Choose a default model first.", &[]));
        toast(app, tx, Toast::error(title).description(why));
        return;
    };
    let (name, url) = (format!("{}: {}", link.display_key, link.title), &link.url);
    let read = "Read the full issue with read_issue first, including its images and attachments.";
    let text = format!("Work on {name}\n{url}\n\n{read}");
    let id = t3_store::new_id();
    let new = NewThread {
        project: project.into(),
        title: name,
        model_selection,
        id: Some(id.clone()),
        ..NewThread::default()
    };
    let thread = ThreadRef { environment: key.0.clone(), thread: id };
    create_thread(app, tx, &key.0, new, move |app, tx, answer| {
        if let Err(error) = answer {
            return failed(app, tx, title, &error);
        }
        link_issue(app, tx, &thread, &link, |app, tx, answer| {
            if let Err(error) = answer {
                failed(app, tx, "Could not link the issue to its new thread", &error);
            }
        });
        app.emit(tx, Navigate(Route::Thread(thread.clone())));
        app.emit(tx, InsertText { thread, text });
    });
}
