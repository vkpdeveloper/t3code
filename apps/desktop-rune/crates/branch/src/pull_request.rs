//! Checking out a pull request, in the project folder or in a worktree of its own.

use std::time::Duration;

use rune::{El, TextEdit, Tx, col, row, text};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::{App, Route, ThreadRef, intent};
use t3_prefs::{t, t_in};
use t3_store::new_id;
use t3_ui::{Button, Dialog, FieldSize, Toast, font, input, labelled, toast};

use crate::draft::{Machine, Mode, PullRequestCheckout, begin_draft, edit};
use crate::place::Place;
use crate::{Branches, actions, checkout, logic};

const DIALOG: &str = "branch-pull-request";

/// The open dialog.
pub(crate) struct Checkout {
    thread: ThreadRef,
    input: TextEdit,
    /// Nothing typed yet is no mistake.
    edited: bool,
    /// The latest lookup. Answers to earlier ones are dropped.
    lookup: u64,
    found: Lookup,
    preparing: Option<Mode>,
    failed: Option<String>,
}

enum Lookup {
    Nothing,
    Waiting,
    Found(PullRequest),
    Failed(String),
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullRequest {
    number: u64,
    title: String,
    url: String,
    base_branch: String,
    head_branch: String,
    state: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Prepared {
    pull_request: PullRequest,
    branch: String,
    worktree_path: Option<String>,
    is_on_pull_request_head: Option<bool>,
}

/// What the project's host calls a pull request, as the messages' `term`, and the host's name.
fn host<'a>(app: &'a App, place: &Place) -> (&'static str, &'a str) {
    let status = checkout::status(app, place.environment(), place.root());
    match status.and_then(|status| status.host.as_ref()) {
        Some((kind, name)) => match kind.as_str() {
            "gitlab" => ("mr", name),
            "unknown" => ("cr", name),
            _ => ("other", name),
        },
        None => ("other", ""),
    }
}

/// Fills in a message whose words depend on the host.
fn termed(app: &App, place: &Place, message: &str) -> String {
    let (term, provider) = host(app, place);
    let provider = if provider.is_empty() { "GitHub" } else { provider };
    t(app, message, &[("term", term.into()), ("provider", provider.into())])
}

pub(crate) fn checkout_label(app: &App, place: &Place) -> String {
    let message =
        "Checkout {term, select, mr {merge request} cr {change request} other {pull request}}";
    termed(app, place, message)
}

/// Opens the dialog that checks out a pull request for `thread`, or for a new thread of its
/// project once `thread` has started. `reference` is a URL, a number or empty.
pub fn open_pull_request_checkout(app: &mut App, tx: &mut Tx, thread: &ThreadRef, reference: &str) {
    let mut input = TextEdit::new(reference);
    input.set_selection(0, reference.len());
    app.get_mut::<Branches>().dialog = Some(Checkout {
        thread: thread.clone(),
        input,
        edited: false,
        lookup: 0,
        found: Lookup::Nothing,
        preparing: None,
        failed: None,
    });
    t3_ui::open(app, tx, DIALOG);
    look_up(app, Duration::ZERO);
}

fn state(app: &mut App) -> Option<&mut Checkout> {
    app.get_mut::<Branches>().dialog.as_mut()
}

/// Finds the pull request the field names, once the typing pauses.
fn look_up(app: &mut App, pause: Duration) {
    let ticket = app.get_mut::<Branches>().ticket();
    let Some(dialog) = state(app) else { return };
    dialog.lookup = ticket;
    dialog.failed = None;
    let Some(reference) = logic::pull_request_reference(&dialog.input.text) else {
        dialog.found = Lookup::Nothing;
        return;
    };
    dialog.found = Lookup::Waiting;
    let thread = dialog.thread.clone();
    t3_ui::after(app, pause, move |app, tx| {
        if state(app).is_none_or(|dialog| dialog.lookup != ticket) {
            return;
        }
        let Some(place) = Place::of(app, &thread) else { return };
        let payload = json!({ "cwd": place.root(), "reference": reference });
        let environment = &thread.environment;
        actions::request(
            app,
            tx,
            environment,
            "git.resolvePullRequest",
            payload,
            move |app, tx, reply| {
                let found = match reply {
                    Ok(reply) => match reply.get("pullRequest").map(PullRequest::deserialize) {
                        Some(Ok(found)) => Lookup::Found(found),
                        _ => Lookup::Nothing,
                    },
                    Err(error) => Lookup::Failed(logic::failure(&error)),
                };
                if let Some(dialog) = state(app).filter(|dialog| dialog.lookup == ticket) {
                    dialog.found = found;
                    tx.animated();
                }
            },
        );
    });
}

fn prepare(app: &mut App, tx: &mut Tx, mode: Mode) {
    let Some(dialog) = state(app) else { return };
    let Some(reference) = logic::pull_request_reference(&dialog.input.text) else {
        dialog.edited = true;
        return;
    };
    if dialog.preparing.is_some() || !matches!(dialog.found, Lookup::Found(_)) {
        return;
    }
    dialog.preparing = Some(mode);
    dialog.failed = None;
    let thread = dialog.thread.clone();
    let Some(place) = Place::of(app, &thread) else { return };
    // A started thread keeps its folder, so the pull request gets a thread of its own.
    let target = if place.started {
        ThreadRef { environment: thread.environment.clone(), thread: new_id() }
    } else {
        thread.clone()
    };
    let mut payload = json!({
        "cwd": place.root(),
        "reference": reference,
        "mode": if mode == Mode::Worktree { "worktree" } else { "local" },
    });
    if mode == Mode::Worktree {
        payload["threadId"] = json!(target.thread);
    }
    let environment = thread.environment.clone();
    let method = "git.preparePullRequestThread";
    actions::request(app, tx, &environment, method, payload, move |app, tx, reply| {
        prepared(app, tx, &thread, &target, reply.map_err(|error| logic::failure(&error)));
        tx.animated();
    });
}

fn prepared(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    target: &ThreadRef,
    reply: Result<Value, String>,
) {
    let read = reply.and_then(|reply| Prepared::deserialize(reply).map_err(|_| String::new()));
    let done = match read {
        Ok(done) => done,
        Err(why) => {
            let message = "Failed to prepare {term, select, mr {merge request} cr {change request} other {pull request}} thread.";
            let why = match Place::of(app, thread) {
                Some(place) if why.trim().is_empty() => termed(app, &place, message),
                _ => why,
            };
            if let Some(dialog) = state(app) {
                dialog.preparing = None;
                dialog.failed = Some(why);
            }
            return;
        }
    };
    let Some(place) = Place::of(app, thread) else { return };
    let (project, root) = (place.project.id.clone(), place.root().to_owned());
    let warning = (done.is_on_pull_request_head == Some(false)).then(|| {
        let message = "This checkout could not be confirmed at the {term, select, mr {merge request} cr {change request} other {pull request}}'s latest commit, so its code may differ. Local commits or uncommitted work keep a checkout where it is.";
        let title = t(app, "Checked out, but not confirmed on the latest commit", &[]);
        Toast::warning(title).description(termed(app, &place, message))
    });
    begin_draft(app, tx, target, project);
    edit(app, target, |draft| {
        draft.mode = if done.worktree_path.is_some() { Mode::Worktree } else { Mode::Local };
        draft.pull_request =
            Some(PullRequestCheckout { url: done.pull_request.url, branch: done.branch.clone() });
        draft.branch = Some(done.branch);
        draft.worktree_path = done.worktree_path;
        draft.machine = Machine::Picked;
        draft.explicit = true;
    });
    checkout::reload(app, &target.environment, &root);
    t3_ui::close(app, tx, DIALOG);
    if target != thread {
        app.emit(tx, intent::Navigate(Route::Thread(target.clone())));
    }
    if let Some(warning) = warning {
        toast(app, tx, warning);
    }
    actions::focus_composer(app, tx, target);
}

pub(crate) fn dialog(app: &App, place: &Place) {
    let Some(open) = app.get::<Branches>().dialog.as_ref() else { return };
    if open.thread != *place.thread {
        return;
    }
    Dialog::new(DIALOG, checkout_label(app, place))
        .description(termed(
            app,
            place,
            "Resolve a {provider} {term, select, mr {merge request} cr {change request} other {pull request}}, then create the draft thread in the main repo or in a dedicated worktree.",
        ))
        .width(576.0)
        .locked(open.preparing.is_some())
        .build(app, |dialog| {
            let ready = matches!(open.found, Lookup::Found(_)) && open.preparing.is_none();
            let words = |mode, idle: String, busy| {
                if open.preparing == Some(mode) { t(app, busy, &[]) } else { idle }
            };
            let local = t_in(app, "checkout in the main repo", "Local", &[]);
            let worktree = t_in(app, "checkout in a new git worktree", "Worktree", &[]);
            dialog
                .child(body(app, place, open))
                .cancel(t(app, "Cancel", &[]))
                .action(
                    Button::new(words(Mode::Local, local, "Preparing local..."))
                        .key("branch-pull-request-local")
                        .disabled(!ready)
                        .on_press(|app, tx| prepare(app, tx, Mode::Local)),
                )
                .action(
                    Button::new(words(Mode::Worktree, worktree, "Preparing worktree..."))
                        .key("branch-pull-request-worktree")
                        .primary()
                        .disabled(!ready)
                        .on_press(|app, tx| prepare(app, tx, Mode::Worktree)),
                )
        });
}

fn body(app: &App, place: &Place, open: &Checkout) -> El {
    let c = &app.colors;
    let context = "field label, capitalized by CSS";
    let term = [("term", host(app, place).0.into())];
    let name = "{term, select, mr {merge request} cr {change request} other {pull request}}";
    let name = capitalized(t_in(app, context, name, &term));
    let hint =
        "{term, select, mr {MR} cr {change request} other {PR}} URL, checkout command, or #42";
    let field = input(&open.input, name.clone(), FieldSize::Md)
        .placeholder(termed(app, place, hint))
        .disabled(open.preparing.is_some())
        .autofocus()
        .on_edit(|app: &mut App| &mut state(app).expect("the dialog is open").input)
        .on_change(|app: &mut App, _: &mut Tx| {
            if let Some(dialog) = state(app) {
                dialog.edited = true;
            }
            look_up(app, Duration::from_millis(450));
        })
        .on_submit(|app: &mut App, tx: &mut Tx| prepare(app, tx, Mode::Worktree))
        .build(&app.kit);
    let typed = !open.input.text.trim().is_empty();
    let problem = match (&open.failed, &open.found) {
        (Some(why), _) | (None, Lookup::Failed(why)) => Some(why.clone()),
        (None, Lookup::Nothing) if open.edited && typed => Some(termed(
            app,
            place,
            "Use a {term, select, mr {merge request} cr {change request} other {pull request}} URL, checkout command, 123, or #123.",
        )),
        (None, Lookup::Nothing) if open.edited => Some(termed(
            app,
            place,
            "Paste a {term, select, mr {merge request} cr {change request} other {pull request}} URL, checkout command, or enter 123 / #123.",
        )),
        _ => None,
    };
    let card = match &open.found {
        Lookup::Found(found) => Some(card(app, found)),
        Lookup::Waiting => {
            let message = "Resolving {term, select, mr {merge request} cr {change request} other {pull request}}...";
            Some(t3_ui::busy(app, termed(app, place, message)))
        }
        _ => None,
    };
    let problem = problem
        .map(|why| text(why).font(font::SMALL).color(c.error).wrap().w_full().key("problem"));
    col()
        .w_full()
        .gap(16.0)
        .child(labelled(app, name, field, None))
        .children(card)
        .children(problem)
}

fn card(app: &App, found: &PullRequest) -> El {
    let c = &app.colors;
    let (_, ink) = t3_ui::pull_request_mark(app, &found.state);
    let message = "{state, select, open {open} closed {closed} merged {merged} other {{state}}}";
    let context = "pull request state, capitalized by CSS";
    let state = t_in(app, context, message, &[("state", found.state.as_str().into())]);
    let line = t!(
        app,
        "#{number} · {head} to {base}",
        number = found.number,
        head = &found.head_branch,
        base = &found.base_branch
    );
    row()
        .key("pull-request")
        .w_full()
        .padding(12.0)
        .gap(12.0)
        .items_start()
        .radius(8.0)
        .fill(c.text.alpha(0.05))
        .child(
            col()
                .min_w(0.0)
                .shrink()
                .grow(1.0)
                .child(text(found.title.clone()).font(font::BODY_MEDIUM).color(c.text).truncate())
                .child(text(line).font(font::SMALL).color(c.text_muted).truncate()),
        )
        .child(text(capitalized(state)).font(font::SMALL).color(ink))
}

fn capitalized(words: String) -> String {
    let mut letters = words.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => words,
    }
}
