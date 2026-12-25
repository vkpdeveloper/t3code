//! An agent asking to continue its thread on another machine.

use std::collections::HashMap;

use rune::{El, Tx, col, row, text};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_store::{HandoffRequest, Id, Item, Store};
use t3_ui::{Button, ButtonKind, Icon, Select, SelectOption, font};

use crate::line::{self, Line, sheet};
use crate::state::{self, Cards, cards};

/// What a card knows about where its thread can go.
#[derive(Default)]
pub(crate) struct Move {
    /// None until the linked machines have answered.
    machines: Option<Vec<Machine>>,
    machine: Option<String>,
    /// The project picked on each machine.
    projects: HashMap<String, String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Machine {
    environment_id: Id,
    label: String,
    reason: Option<String>,
    #[serde(default)]
    project_selection_required: bool,
    #[serde(default)]
    project_choices: Vec<Choice>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Choice {
    id: Id,
    title: String,
    workspace_root: String,
}

impl Machine {
    fn can_take(&self) -> bool {
        self.reason.is_none() || self.project_selection_required
    }
}

pub(crate) fn card(app: &App, thread: &ThreadRef, item: &Item, request: &HandoffRequest) -> El {
    let inherited = item.thread_id != thread.thread;
    if &*request.handoff_status == "pending" && !inherited {
        return pending(app, thread, item, request);
    }
    let (glyph, outcome) = match (&*request.handoff_status, &request.accepted_label) {
        ("pending", _) => (Icon::Lock, t(app, "Waiting in the original thread", &[])),
        ("accepted", Some(machine)) => {
            (Icon::Check, t(app, "Accepted for {machine}", &[("machine", machine.into())]))
        }
        ("accepted", None) => (Icon::Check, t(app, "Accepted", &[])),
        ("declined", _) => (Icon::Minus, t(app, "Declined", &[])),
        _ => (Icon::Minus, t(app, "Closed", &[])),
    };
    let label = format!("{} \u{b7} {outcome}", t(app, "Move this thread", &[]));
    let words = line::words(app, label.clone());
    Line::new(format!("move-{}", item.id), line::mark(app, glyph), words, label).build(app)
}

fn pending(app: &App, thread: &ThreadRef, item: &Item, request: &HandoffRequest) -> El {
    let c = &app.colors;
    let key = format!("move-{}", item.id);
    let busy = state::is_busy(app, &key);
    let known = app.get::<Cards>().moves.get(&key);
    if known.is_none() {
        ask(app, thread, &key);
    }
    let machines = known.and_then(|known| known.machines.as_deref());
    let wanted =
        known.and_then(|known| known.machine.as_deref()).or(request.environment_id.as_deref());
    let mut able = machines.into_iter().flatten().filter(|machine| machine.can_take());
    let machine = able.find(|machine| Some(&*machine.environment_id) == wanted);

    let waiting = known.is_none_or(|known| known.machines.is_none())
        && !app.get::<Cards>().failed.contains_key(&key);
    let empty = if waiting { "Asking linked machines\u{2026}" } else { "Choose a machine" };
    let options = machines.into_iter().flatten().map(|machine| {
        let able = machine.can_take();
        let label = match &machine.reason {
            Some(reason) if !able => format!("{}: {reason}", machine.label),
            _ => machine.label.clone(),
        };
        SelectOption::new(&*machine.environment_id, label).disabled(!able)
    });
    let pick_key = key.clone();
    let mut picker = Select::new(format!("{key}-machine"), t(app, "Machine to continue on", &[]))
        .items(options)
        .placeholder(t(app, empty, &[]))
        .fill_width()
        .disabled(busy || machines.is_none_or(<[Machine]>::is_empty))
        .on_change(move |app, machine, tx| {
            if let Some(known) = cards(app).moves.get_mut(&pick_key) {
                known.machine = Some(machine.to_owned());
            }
            tx.animated();
        });
    if let Some(machine) = machine {
        picker = picker.current(&*machine.environment_id);
    }

    // The agent may have named the project along with the machine.
    let suggested = machine
        .filter(|machine| request.environment_id.as_ref() == Some(&machine.environment_id))
        .and(request.project_id.as_deref());
    let asks = machine.filter(|machine| suggested.is_none() && machine.project_selection_required);
    let choices = asks.map_or(Vec::new(), |machine| choices(app, machine));
    let picked = asks.and_then(|machine| known?.projects.get(&*machine.environment_id));
    let picked = picked.filter(|picked| choices.iter().any(|choice| *choice.id == ***picked));
    let ready = machine.is_some() && (asks.is_none() || picked.is_some());
    let no_project = asks.filter(|_| choices.is_empty()).map(|machine| {
        let why = machine.reason.clone();
        let why = why.unwrap_or_else(|| t(app, "No project is available on this machine.", &[]));
        text(why).font(font::SMALL).color(c.text_muted).wrap()
    });
    let project = asks.filter(|_| !choices.is_empty()).map(|machine| {
        let (key, at) = (key.clone(), machine.environment_id.to_string());
        let options = choices.iter().map(|choice| {
            let label = format!("{} \u{b7} {}", choice.title, choice.workspace_root);
            SelectOption::new(&*choice.id, label)
        });
        let label = t(app, "Choose a project", &[]);
        let mut select = Select::new(format!("{key}-project"), label.clone())
            .items(options)
            .placeholder(label)
            .fill_width()
            .disabled(busy)
            .on_change(move |app, project, tx| {
                if let Some(known) = cards(app).moves.get_mut(&key) {
                    known.projects.insert(at.clone(), project.to_owned());
                }
                tx.animated();
            });
        if let Some(picked) = picked {
            select = select.current(picked.clone());
        }
        select.build(app)
    });

    let mut start = json!({ "threadId": thread.thread, "turnItemId": item.id });
    if let Some(machine) = machine {
        start["environmentId"] = json!(machine.environment_id);
    }
    if let Some(project) = suggested.or(picked.map(String::as_str)) {
        start["projectId"] = json!(project);
    }
    let cancel = json!({ "threadId": thread.thread, "turnItemId": item.id });
    let button = |label: &str, kind, off: bool, method: &'static str, payload: Value| {
        let (thread, key) = (thread.clone(), key.clone());
        Button::new(t(app, label, &[]))
            .key(format!("{key}-{method}"))
            .kind(kind)
            .disabled(busy || off)
            .on_press(move |app, tx| answer(app, tx, &thread, &key, method, payload.clone()))
            .build(app)
    };
    let note = "It moves with its conversation and its code, uncommitted changes included. This copy becomes read-only.";
    let failed = app.get::<Cards>().failed.get(&key);
    let body = col()
        .w_full()
        .gap(12.0)
        .child(text(t(app, note, &[])).font(font::SMALL).color(c.text_muted).wrap())
        .child(picker.build(app))
        .children(project)
        .children(no_project)
        .children(
            failed
                .map(|why| text(why.clone()).font(font::SMALL).color(c.error).wrap().role("alert")),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .justify_end()
                .child(button("Not now", ButtonKind::Ghost, false, "threadHandoff.cancel", cancel))
                .child(button("Move", ButtonKind::Primary, !ready, "threadHandoff.start", start)),
        );
    let title = t(app, "Move this thread to another machine?", &[]);
    sheet(app, key.clone(), Icon::MonitorUp, &title, body)
}

/// Projects on a machine: those it offered itself, then any others this app can see there.
fn choices(app: &App, machine: &Machine) -> Vec<Choice> {
    let mut choices = machine.project_choices.clone();
    let there = app.get::<Store>().projects().filter(|(at, _)| **at == machine.environment_id);
    for (_, project) in there {
        if !choices.iter().any(|choice| choice.id == project.id) {
            choices.push(Choice {
                id: project.id.clone(),
                title: project.title.clone(),
                workspace_root: project.workspace_root.clone(),
            });
        }
    }
    choices
}

/// Asks which machines can take the thread, the first time its card is drawn.
fn ask(app: &App, thread: &ThreadRef, key: &str) {
    let Some(handle) = &app.handle else { return };
    let (thread, key) = (thread.clone(), key.to_owned());
    handle.update(move |app: &mut App, _| {
        let known = app.environments.contains_key(&thread.environment);
        if !known || cards(app).moves.contains_key(&key) {
            return;
        }
        cards(app).moves.insert(key.clone(), Move::default());
        let payload = json!({ "threadId": thread.thread });
        app.call(&thread.environment, "threadHandoff.options", payload, move |app, tx, result| {
            let read = result.map_err(|error| error.to_string()).and_then(|mut answer| {
                serde_json::from_value(answer["options"].take()).map_err(|error| error.to_string())
            });
            match read {
                Ok(machines) => {
                    let known = cards(app).moves.entry(key).or_default();
                    known.machines = Some(machines);
                }
                Err(why) => {
                    cards(app).failed.insert(key, why);
                }
            }
            tx.animated();
        });
    });
}

fn answer(app: &mut App, tx: &mut Tx, thread: &ThreadRef, key: &str, method: &str, payload: Value) {
    if !app.environments.contains_key(&thread.environment) || !state::begin(app, tx, key) {
        return;
    }
    let key = key.to_owned();
    app.call(&thread.environment, method, payload, move |app, tx, result| {
        state::end(app, tx, &key);
        if let Err(error) = result {
            let why = match error.to_string() {
                why if why.is_empty() => t(app, "The thread could not be moved.", &[]),
                why => why,
            };
            cards(app).failed.insert(key, why);
        }
    });
}
