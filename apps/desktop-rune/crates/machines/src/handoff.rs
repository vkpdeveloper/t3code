//! Moving a thread to a linked machine: where to, how it goes, and what is left here.

use std::collections::{HashMap, HashSet};

use rune::{Cx, El, Tx, col, el, row, text};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::intent::Navigate;
use t3_core::{App, EnvironmentId, Route, ThreadRef};
use t3_prefs::{server, t};
use t3_store::{Handoff, Id, Store, Thread};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Dialog, Icon, Select, SelectOption, Toast, busy, close, font,
    icon, machine_icon, motion, open, toast,
};

use crate::{clone, workspace};

const DIALOG: &str = "thread-handoff";

#[derive(Default)]
pub struct Moves {
    asking: Option<Asking>,
    /// Counts openings, so an answer to an earlier one is ignored.
    opened: u64,
    /// Failed moves put away here, until the server clears them.
    dismissed: HashSet<Id>,
    /// Threads with an answer on its way.
    waiting: HashSet<ThreadRef>,
}

/// The dialog.
struct Asking {
    thread: ThreadRef,
    /// None until the linked machines have answered.
    machines: Option<Result<Vec<Target>, String>>,
    machine: Option<Id>,
    /// The project picked on each machine.
    projects: HashMap<Id, Id>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Target {
    environment_id: Id,
    label: String,
    /// Why it cannot take the thread as it is.
    reason: Option<String>,
    #[serde(default)]
    project_selection_required: bool,
    project_choices: Option<Vec<Choice>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Choice {
    id: Id,
    title: String,
    workspace_root: String,
}

impl Target {
    fn can_take(&self) -> bool {
        self.reason.is_none() || self.project_selection_required
    }
}

/// The machine a move starts on: the picked one while it can take the thread, else the only one
/// that can.
fn chosen<'a>(targets: &'a [Target], picked: Option<&Id>) -> Option<&'a Target> {
    let mut able = targets.iter().filter(|it| it.can_take());
    if let Some(target) = able.clone().find(|it| Some(&it.environment_id) == picked) {
        return Some(target);
    }
    able.next().filter(|_| able.next().is_none())
}

pub fn register(app: &mut App) {
    app.insert(Moves::default());
    app.insert(clone::Clones::default());
    app.insert(workspace::Moving::default());
}

fn moves_mut(app: &mut App) -> &mut Moves {
    app.get_mut::<Moves>()
}

/// Whether the thread's server works with other machines.
fn offered(app: &App, environment: &str) -> bool {
    let allowed = server::config(app, environment).is_none_or(|config| {
        config.get("managedPolicy").is_none_or(|it| it["limits"]["linkedEnvironments"] != false)
    });
    app.environments.contains_key(environment)
        && server::capability(app, environment, "peerLinks")
        && allowed
}

/// Whether to offer moving a thread: nothing else is moving it already.
pub fn can_move(app: &App, at: &ThreadRef, thread: &Thread) -> bool {
    let free = thread.handoff.as_ref().is_none_or(|it| &*it.state == "failed");
    free && offered(app, &at.environment)
}

/// Asks which machine the thread goes on.
pub fn open_move(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let moves = moves_mut(app);
    moves.opened += 1;
    let opened = moves.opened;
    moves.asking = Some(Asking {
        thread: thread.clone(),
        machines: None,
        machine: None,
        projects: HashMap::new(),
    });
    open(app, tx, DIALOG);
    let payload = json!({ "threadId": thread.thread });
    app.call(&thread.environment, "threadHandoff.options", payload, move |app, tx, answer| {
        let moves = moves_mut(app);
        if moves.opened != opened {
            return;
        }
        if let Some(asking) = &mut moves.asking {
            let read = answer.map_err(|error| error.to_string()).and_then(|mut answer| {
                serde_json::from_value(answer["options"].take()).map_err(|error| error.to_string())
            });
            asking.machines = Some(read);
        }
        tx.animated();
    });
}

/// Projects on a machine: those it offered itself, then any others this app can see there.
fn choices(app: &App, target: &Target) -> Vec<Choice> {
    let mut choices = target.project_choices.clone().unwrap_or_default();
    for (at, project) in app.get::<Store>().projects() {
        let known = choices.iter().any(|choice| choice.id == project.id);
        if *at == target.environment_id && !known {
            choices.push(Choice {
                id: project.id.clone(),
                title: project.title.clone(),
                workspace_root: project.workspace_root.clone(),
            });
        }
    }
    choices
}

/// The only project there with the same repository, for a machine that offered none itself.
fn same_repository(app: &App, thread: &ThreadRef, target: &Target) -> Option<Id> {
    if target.project_choices.is_some() {
        return None;
    }
    let store = app.get::<Store>();
    let project = store.project(&thread.environment, &store.thread(thread)?.project_id)?;
    let key = &project.repository_identity.as_ref()?.canonical_key;
    let mut same = store.projects().filter(|(at, project)| {
        **at == target.environment_id
            && project.repository_identity.as_ref().is_some_and(|it| it.canonical_key == *key)
    });
    let found = same.next()?.1.id.clone();
    same.next().is_none().then_some(found)
}

pub fn dialog(app: &App) {
    let c = &app.colors;
    let description = "The thread moves with its conversation and its code, including commits you have not pushed and uncommitted changes. This copy becomes read-only.";
    let dialog = Dialog::new(DIALOG, t!(app, "Continue on another machine"))
        .description(t(app, description, &[]))
        .width(512.0);
    dialog.build(app, |dialog| {
        let Some(asking) = &app.get::<Moves>().asking else { return dialog };
        let quiet = |words: String| text(words).font(font::BODY).color(c.text_muted).wrap();
        let empty = Vec::new();
        let (body, targets) = match &asking.machines {
            None => (busy(app, t!(app, "Asking linked machines…")), &empty),
            Some(Err(why)) => (quiet(why.clone()).color(c.error).role("alert"), &empty),
            Some(Ok(targets)) if targets.is_empty() => {
                let link = Button::new(t!(app, "Link one in Settings"))
                    .key("handoff-link")
                    .kind(ButtonKind::Outline)
                    .size(ButtonSize::Sm)
                    .on_press(|app, tx| {
                        close(app, tx, DIALOG);
                        app.emit(tx, Navigate(Route::Settings("connections")));
                    });
                let none = quiet(t!(app, "This machine has no linked machines."));
                (col().w_full().gap(12.0).items_start().child(none).child(link.build(app)), &empty)
            }
            Some(Ok(targets)) => (machines(app, asking, targets), targets),
        };
        let target = chosen(targets, asking.machine.as_ref());
        let asks = target.filter(|it| it.project_selection_required);
        let choices = asks.map(|target| choices(app, target)).unwrap_or_default();
        let project = asks.and_then(|target| {
            let picked = asking.projects.get(&target.environment_id).cloned();
            picked.or_else(|| same_repository(app, &asking.thread, target))
        });
        let project = project.filter(|id| choices.iter().any(|choice| choice.id == *id));
        let picker = asks.filter(|_| !choices.is_empty()).map(|target| {
            let at = target.environment_id.clone();
            let label = t!(app, "Choose a project");
            let options = choices.iter().map(|choice| {
                let label = format!("{} \u{b7} {}", choice.title, choice.workspace_root);
                SelectOption::new(&*choice.id, label)
            });
            let select = Select::new("handoff-project", label.clone())
                .items(options)
                .placeholder(label)
                .fill_width()
                .on_change(move |app, project, tx| {
                    if let Some(asking) = &mut moves_mut(app).asking {
                        asking.projects.insert(at.clone(), project.into());
                    }
                    tx.animated();
                });
            match &project {
                Some(project) => select.current(&**project).build(app),
                None => select.build(app),
            }
        });
        let adds = project.is_none()
            && asks.is_some_and(|it| clone::can_clone(app, &asking.thread, &it.environment_id));
        let label = match target {
            _ if adds => t!(app, "Add project and move"),
            Some(target) => t!(app, "Move to {machine}", machine = target.label.as_str()),
            None => t!(app, "Move thread"),
        };
        let ready = target.is_some() && (asks.is_none() || project.is_some() || adds);
        let (thread, target) = (asking.thread.clone(), target.cloned());
        let start = Button::new(label).key("handoff-start").primary().disabled(!ready).on_press(
            move |app, tx| {
                let Some(Target { environment_id: to, label, .. }) = &target else { return };
                if adds {
                    // Left open, it would take a press on the next dialog as one outside itself.
                    close(app, tx, DIALOG);
                    clone::start(app, tx, &thread, to, label);
                } else {
                    start(app, tx, &thread, to, label, project.as_ref());
                }
            },
        );
        dialog
            .child(col().w_full().gap(16.0).child(body).children(picker))
            .cancel(t!(app, "Cancel"))
            .action(start)
    });
}

fn machines(app: &App, asking: &Asking, targets: &[Target]) -> El {
    let c = &app.colors;
    let chosen = chosen(targets, asking.machine.as_ref()).map(|it| &it.environment_id);
    let rows = targets.iter().map(|target| {
        let on = chosen == Some(&target.environment_id);
        let able = target.can_take();
        let pick = target.environment_id.clone();
        let name = row()
            .gap(6.0)
            .items_center()
            .child(machine_icon(app, kind(app, &target.environment_id), 14.0))
            .child(text(target.label.clone()).font(font::BODY_MEDIUM).color(c.text).truncate());
        let reason = target.reason.clone();
        let reason =
            reason.map(|why| text(why).font(font::SMALL).color(c.text_muted).wrap().w_full());
        let content = col().w_full().gap(2.0).child(name).children(reason);
        let key = format!("handoff-{}", target.environment_id);
        let line = radio_row(app, key, target.label.clone(), (on, able), content);
        if !able {
            return line;
        }
        line.on_press(move |app: &mut App, tx: &mut Tx| {
            if let Some(asking) = &mut moves_mut(app).asking {
                asking.machine = Some(pick.clone());
            }
            tx.animated();
        })
    });
    let label = t!(app, "Machine to continue on");
    col().w_full().gap(2.0).role("radiogroup").label(label).children(rows)
}

/// One choice in a dialog's list. The caller adds what a press does.
pub fn radio_row(
    app: &App,
    key: String,
    label: String,
    (on, able): (bool, bool),
    content: El,
) -> El {
    let c = &app.colors;
    let dot = || el().size(8.0, 8.0).radius(4.0).fill(c.accent).transition(motion::pop());
    let ring = row()
        .size(16.0, 16.0)
        .center()
        .items_center()
        .radius(8.0)
        .border(1.0, if on { c.accent } else { c.border })
        .children(on.then(dot));
    let line = row()
        .key(key)
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(10.0)
        .items_start()
        .radius(8.0)
        .role("radio")
        .label(label)
        .a11y_selected(on)
        .child(el().py(2.0).child(ring))
        .child(col().grow(1.0).w(0.0).child(content));
    if !able {
        return line.opacity(0.6);
    }
    line.hover_fill(c.hover()).focusable(true).press_on_return().focus_ring(1.5, -1.5, c.focus)
}

pub fn kind<'a>(app: &'a App, environment: &str) -> &'a str {
    let config = server::config(app, environment);
    let kind = config.and_then(|it| it.get("environment")?["platform"]["machine"].as_str());
    kind.unwrap_or("server")
}

/// The move outlasts the dialog: the thread's own notice shows how it goes.
pub fn start(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    to: &Id,
    machine: &str,
    project: Option<&Id>,
) {
    close(app, tx, DIALOG);
    let mut payload = json!({ "threadId": thread.thread, "environmentId": to });
    if let Some(project) = project {
        payload["projectId"] = json!(project);
    }
    let failed = t!(app, "Could not move the thread to {machine}", machine = machine);
    call(app, tx, thread, "threadHandoff.start", payload, failed);
}

fn call(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    method: &str,
    payload: Value,
    failed: String,
) {
    if !app.environments.contains_key(&thread.environment)
        || !moves_mut(app).waiting.insert(thread.clone())
    {
        return;
    }
    tx.animated();
    let at = thread.clone();
    app.call(&thread.environment, method, payload, move |app, tx, answer| {
        moves_mut(app).waiting.remove(&at);
        if let Err(error) = answer {
            toast(app, tx, Toast::error(failed).description(error.to_string()).thread(at));
        }
        tx.animated();
    });
}

/// Where a moved thread continues, once it has.
pub fn continues_at(handoff: &Handoff) -> Option<ThreadRef> {
    let thread = handoff.rest.get("threadId")?.as_str()?;
    let environment: EnvironmentId = handoff.environment_id.clone();
    (&*handoff.state == "departed").then(|| ThreadRef { environment, thread: thread.into() })
}

/// What a thread's composer says about its move: waiting, under way, moved, or failed.
pub fn notice(app: &App, at: &ThreadRef) -> Option<El> {
    let thread = app.get::<Store>().thread(at)?;
    let waiting = app.get::<Moves>().waiting.contains(at);
    let button = |label: String| {
        Button::new(label)
            .key("handoff-act")
            .kind(ButtonKind::Ghost)
            .size(ButtonSize::Sm)
            .disabled(waiting)
    };
    let on = at.clone();
    let id = json!({ "threadId": at.thread });
    let Some(handoff) = &thread.handoff else {
        let origin = thread.link_origin.as_ref()?;
        let limited = origin.access.as_deref() != Some("full-access")
            && origin.adopted != Some(Value::Bool(true));
        if !limited || !thread.id.starts_with("thread:import:") {
            return None;
        }
        let words = "Its agent can change only what {origin} started here and cannot use this machine's links, until you make it a normal thread.";
        let words = t(app, words, &[("origin", origin.label.as_str().into())]);
        let adopt = button(t!(app, "Make it a normal thread")).on_press(move |app, tx| {
            let failed = t!(app, "Could not make it a normal thread");
            call(app, tx, &on, "threadHandoff.adopt", id.clone(), failed);
        });
        let title = t!(app, "This thread was moved here over a limited link");
        return Some(line(app, "adopt", false, title, Some(words), Some(adopt), None));
    };
    let machine = handoff.label.as_str();
    let state = &*handoff.state;
    Some(match state {
        "pending" => {
            let keep = button(t!(app, "Keep it here")).on_press(move |app, tx| {
                let failed = t!(app, "Could not cancel the move");
                call(app, tx, &on, "threadHandoff.cancel", id.clone(), failed);
            });
            let title = t!(app, "Moving to {machine} when this turn ends", machine = machine);
            let words = t!(app, "Sending a message keeps it here instead.");
            line(app, state, false, title, Some(words), Some(keep), None)
        }
        "departing" => {
            let title = t!(app, "Moving to {machine}…", machine = machine);
            line(app, state, false, title, None, None, None)
        }
        "departed" => {
            let there = continues_at(handoff)
                .filter(|there| app.environments.contains_key(&there.environment));
            let open = there.map(|there| {
                button(t!(app, "Open on {machine}", machine = machine))
                    .trail(Icon::ArrowUpRight)
                    .on_press(move |app, tx| app.emit(tx, Navigate(Route::Thread(there.clone()))))
            });
            let title = t!(app, "This thread continues on {machine}", machine = machine);
            let words = t!(app, "This copy is read-only.");
            line(app, state, false, title, Some(words), open, None)
        }
        "failed" if !app.get::<Moves>().dismissed.contains(&handoff.handoff_id) => {
            let title = t!(app, "Could not move to {machine}", machine = machine);
            let why = handoff.rest.get("lastError").and_then(Value::as_str).map(str::to_owned);
            let again = can_move(app, at, thread).then(|| {
                let on = on.clone();
                button(t!(app, "Try again")).on_press(move |app, tx| open_move(app, tx, &on))
            });
            let gone = handoff.handoff_id.clone();
            let dismiss = Button::icon(Icon::X, t!(app, "Dismiss"))
                .key("handoff-dismiss")
                .size(ButtonSize::Sm)
                .on_press(move |app, tx| {
                    moves_mut(app).dismissed.insert(gone.clone());
                    // Clearing it on the server closes it in every other window too.
                    let payload = json!({ "threadId": on.thread, "handoffId": gone });
                    if app.environments.contains_key(&on.environment) {
                        app.call(&on.environment, "threadHandoff.cancel", payload, |_, _, _| {});
                    }
                    tx.animated();
                });
            line(app, state, true, title, why, again, Some(dismiss))
        }
        _ => return None,
    })
}

fn line(
    app: &App,
    state: &str,
    failed: bool,
    title: String,
    words: Option<String>,
    act: Option<Button>,
    dismiss: Option<Button>,
) -> El {
    let c = &app.colors;
    let (glyph, ink) =
        if failed { (Icon::TriangleAlert, c.error) } else { (Icon::MonitorUp, c.text_muted) };
    let words = words.map(|it| text(it).font(font::SMALL).color(c.text_muted).wrap());
    row()
        .key(format!("handoff-{state}"))
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .radius(12.0)
        .fill(c.surface)
        .border(1.0, c.hairline)
        .role("status")
        .transition(motion::rise())
        .child(icon(glyph, 16.0).color(ink))
        .child(
            col()
                .grow(1.0)
                .w(0.0)
                .child(text(title).font(font::ROW).color(c.text).wrap())
                .children(words),
        )
        .children(act.map(|it| it.build(app)))
        .children(dismiss.map(|it| it.build(app)))
}

pub fn overlay(app: &App, _: &mut Cx<App>) -> El {
    dialog(app);
    clone::dialog(app);
    workspace::dialog(app);
    el()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(id: &str, reason: Option<&str>, asks: bool) -> Target {
        Target {
            environment_id: id.into(),
            label: id.into(),
            reason: reason.map(str::to_owned),
            project_selection_required: asks,
            project_choices: None,
        }
    }

    #[test]
    fn a_move_starts_on_the_picked_machine_or_the_only_one_that_can() {
        let of = |targets: &[Target], picked: Option<&str>| {
            chosen(targets, picked.map(Id::from).as_ref()).map(|it| it.label.clone())
        };
        let (a, b) = (target("a", None, false), target("b", Some("Pick a project"), true));
        let off = target("off", Some("Offline"), false);
        assert_eq!(of(&[a.clone(), off.clone()], None).as_deref(), Some("a"));
        assert_eq!(of(&[a.clone(), b.clone()], None), None);
        assert_eq!(of(&[a.clone(), b.clone()], Some("b")).as_deref(), Some("b"));
        assert_eq!(of(&[a, off.clone()], Some("off")).as_deref(), Some("a"));
        assert_eq!(of(&[off], None), None);
    }
}
