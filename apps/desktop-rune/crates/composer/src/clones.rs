//! Projects whose repository is still being cloned: how far each is, over the composer of a thread
//! in it and as a message everywhere else, with a way to cancel it and to try again.

use std::collections::{HashMap, HashSet};

use rune::{El, Tx, col, row, text};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::intent::{Connected, Disconnected, Navigate};
use t3_core::{App, EnvironmentId, StreamEvent, Subscription, ThreadRef};
use t3_prefs::{t, t_in};
use t3_store::{Id, Store, delete_project};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, Toast, dismiss_toast, font, icon, is_toast_shown, toast,
};

use crate::{Composer, current};

#[derive(Default)]
struct Clones {
    follows: HashMap<EnvironmentId, Subscription>,
    all: HashMap<EnvironmentId, Vec<Cloning>>,
    /// What the message about each clone last said.
    told: HashMap<Key, Cloning>,
    /// Clones that were on screen in their own project, which need no message on top.
    seen: HashSet<Key>,
}

type Key = (EnvironmentId, Id);

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    Running,
    Done,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cloning {
    project_id: Id,
    destination_path: String,
    repository: Option<Repository>,
    phase: Phase,
    stage: String,
    percent: Option<u8>,
    detail: Option<String>,
    #[serde(default)]
    stalled: bool,
    error: Option<String>,
    started_at: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repository {
    name_with_owner: String,
}

impl Cloning {
    fn name(&self) -> &str {
        match &self.repository {
            Some(repository) => &repository.name_with_owner,
            None => {
                // On Unix a backslash is part of a name.
                let windows = self.destination_path.get(1..3).is_some_and(|it| it == ":\\")
                    || self.destination_path.starts_with("\\\\");
                let mut parts =
                    self.destination_path.split(|at| at == '/' || windows && at == '\\');
                parts.rfind(|part| !part.is_empty()).unwrap_or(&self.destination_path)
            }
        }
    }

    fn progress(&self, app: &App) -> String {
        let stage = match &*self.stage {
            "connecting" => t_in(app, "git clone stage", "Connecting", &[]),
            "counting" => t(app, "Counting objects", &[]),
            "receiving" => t(app, "Receiving objects", &[]),
            "resolving" => t(app, "Resolving deltas", &[]),
            "checkout" => t(app, "Checking out files", &[]),
            other => other.to_owned(),
        };
        // The detail carries the last speed, which is not true of a clone that stands still.
        let last = if self.stalled {
            Some(t_in(app, "git clone progress", "Stalled", &[]))
        } else {
            self.detail.clone().filter(|it| !it.is_empty())
        };
        let percent = self.percent.map(|it| format!("{it}%"));
        [Some(stage), percent, last].into_iter().flatten().collect::<Vec<_>>().join(" · ")
    }

    fn title(&self, app: &App) -> String {
        let words = match self.phase {
            Phase::Running => "Cloning {name}",
            Phase::Done => "Cloned {name}",
            Phase::Failed => "Failed to clone {name}",
            Phase::Cancelled => "Cancelled cloning {name}",
        };
        t(app, words, &[("name", self.name().into())])
    }
}

pub(crate) fn register(app: &mut App) {
    app.insert(Clones::default());
    app.on::<Connected>(|app, _, Connected(environment)| {
        let id = environment.clone();
        let follow =
            app.subscribe(environment, "subscribeProjectClones", json!({}), move |app, tx, it| {
                heard(app, tx, &id, it);
            });
        if let Some(follow) = follow {
            app.get_mut::<Clones>().follows.insert(environment.clone(), follow);
        }
    });
    app.on::<Disconnected>(|app, tx, Disconnected(environment)| {
        app.get_mut::<Clones>().follows.remove(environment);
        changed(app, tx, environment, Vec::new());
    });
    app.on::<Navigate>(|app, tx, _| tell(app, tx));
}

fn heard(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, event: StreamEvent) {
    // Each value is the whole list. A server without clones ends the stream.
    let StreamEvent::Values(mut values) = event else { return };
    let Some(Value::Array(list)) = values.pop() else { return };
    let list = list.into_iter().filter_map(|it| Cloning::deserialize(it).ok()).collect();
    changed(app, tx, environment, list);
}

fn changed(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, list: Vec<Cloning>) {
    let before = app.get_mut::<Clones>().all.insert(environment.clone(), list.clone());
    let before = before.unwrap_or_default();
    for clone in list.iter().filter(|it| it.phase == Phase::Done) {
        let was = before.iter().find(|it| it.project_id == clone.project_id);
        if was.is_some_and(|it| it.phase != Phase::Done) {
            t3_branch::cloned(app, environment, &clone.project_id);
        }
    }
    tell(app, tx);
    tx.animated();
}

/// The clone a thread waits for.
fn waiting<'a>(app: &'a App, thread: &ThreadRef) -> Option<&'a Cloning> {
    let project = project_of(app, thread)?;
    let mut all = app.get::<Clones>().all.get(&thread.environment)?.iter();
    all.find(|it| it.project_id == *project && it.phase != Phase::Done)
}

fn project_of<'a>(app: &'a App, thread: &ThreadRef) -> Option<&'a Id> {
    let mut homes = app.get::<Composer>().homes.iter();
    let home = homes.find(|home| home.thread_ref() == *thread).map(|home| &home.project);
    home.or_else(|| Some(&app.get::<Store>().thread(thread)?.project_id))
}

/// Why nothing can be sent to a thread yet.
pub(crate) fn blocks(app: &App, thread: &ThreadRef) -> Option<String> {
    let words = match waiting(app, thread)?.phase {
        Phase::Running => "Cloning repository",
        _ => "Repository not cloned",
    };
    Some(t(app, words, &[]))
}

fn toast_key((environment, project): &Key) -> String {
    format!("clone-{environment}-{project}")
}

/// Brings the messages in line with the clones and with what is on screen.
fn tell(app: &mut App, tx: &mut Tx) {
    let on_screen = current(app)
        .and_then(|thread| Some((thread.environment.clone(), project_of(app, &thread)?.clone())));
    let state = app.get::<Clones>();
    let all: Vec<(Key, Cloning)> = state
        .all
        .iter()
        .flat_map(|(at, list)| list.iter().map(|it| ((at.clone(), it.project_id.clone()), it)))
        .map(|(key, clone)| (key, clone.clone()))
        .collect();
    let gone: Vec<Key> =
        state.told.keys().filter(|key| !all.iter().any(|it| it.0 == **key)).cloned().collect();
    for key in gone {
        let last = app.get_mut::<Clones>().told.remove(&key);
        // "Cloned" may outlive the server's memory of it.
        if last.is_some_and(|it| it.phase != Phase::Done) {
            dismiss_toast(app, tx, &toast_key(&key));
        }
    }
    for (key, clone) in all {
        let state = app.get_mut::<Clones>();
        let shown = on_screen.as_ref() == Some(&key);
        if shown {
            state.seen.insert(key.clone());
        }
        let last = state.told.get(&key).cloned();
        let quiet =
            state.seen.contains(&key) && matches!(clone.phase, Phase::Running | Phase::Done);
        if shown || quiet {
            if last.is_some() {
                state.told.remove(&key);
                dismiss_toast(app, tx, &toast_key(&key));
            }
            continue;
        }
        let same = last.as_ref().filter(|it| it.started_at == clone.started_at);
        if same == Some(&clone) || same.is_none() && clone.phase == Phase::Done {
            continue;
        }
        // Closed by the person: only a failure is worth coming back for.
        let closed = same.is_some() && !is_toast_shown(app, &toast_key(&key));
        let failed =
            same.is_some_and(|it| it.phase == Phase::Running) && clone.phase == Phase::Failed;
        app.get_mut::<Clones>().told.insert(key.clone(), clone.clone());
        if !closed || failed {
            let message = message(app, &key, &clone);
            toast(app, tx, message);
        }
    }
}

fn message(app: &App, key: &Key, clone: &Cloning) -> Toast {
    let title = clone.title(app);
    let of = key.clone();
    let place = clone.destination_path.clone();
    let toast = match clone.phase {
        Phase::Running => {
            return Toast::loading(title)
                .key(toast_key(key))
                .description(clone.progress(app))
                .action(t(app, "Cancel", &[]), move |app, tx| cancel(app, tx, &of));
        }
        Phase::Done => {
            return Toast::success(title).key(toast_key(key)).description(place).action(
                t(app, "Open project", &[]),
                move |app, tx| {
                    crate::new_thread(app, tx, &of.0, &of.1);
                },
            );
        }
        Phase::Failed => Toast::error(title).description(why(app, clone)),
        Phase::Cancelled => Toast::info(title).description(place),
    };
    let removed = key.clone();
    toast
        .key(toast_key(key))
        .persistent()
        .action(t(app, "Remove project", &[]), move |app, tx| remove(app, tx, &removed))
        .action(t(app, "Retry", &[]), move |app, tx| retry(app, tx, &of))
}

fn why(app: &App, clone: &Cloning) -> String {
    clone.error.clone().unwrap_or_else(|| t(app, "The clone failed.", &[]))
}

fn cancel(app: &mut App, tx: &mut Tx, key: &Key) {
    act(app, tx, key, "projectClone.cancel", "Failed to cancel clone");
}

fn retry(app: &mut App, tx: &mut Tx, key: &Key) {
    app.get_mut::<Clones>().seen.remove(key);
    act(app, tx, key, "projectClone.retry", "Failed to retry clone");
}

fn act(app: &mut App, tx: &mut Tx, key: &Key, method: &str, failed: &'static str) {
    let (environment, project) = key;
    app.call(environment, method, json!({ "projectId": project }), move |app, tx, answer| {
        if let Err(error) = answer {
            let title = t(app, failed, &[]);
            toast(app, tx, Toast::error(title).description(error.to_string()));
        }
    });
    tx.animated();
}

/// Not forced, so a project that has threads by now is kept.
fn remove(app: &mut App, tx: &mut Tx, (environment, project): &Key) {
    delete_project(app, tx, environment, project, None, |app, tx, result| {
        if let Err(error) = result {
            let title = t(app, "Failed to remove project", &[]);
            toast(app, tx, Toast::error(title).description(error.to_string()));
        }
    });
}

/// How the clone of this thread's project goes.
pub(crate) fn banner(app: &App, thread: &ThreadRef) -> Option<El> {
    let clone = waiting(app, thread)?;
    let c = &app.colors;
    let key = (thread.environment.clone(), clone.project_id.clone());
    let button = |id: &str, label: &str, run: fn(&mut App, &mut Tx, &Key)| {
        let key = key.clone();
        Button::new(t(app, label, &[]))
            .key(id.to_owned())
            .kind(ButtonKind::Ghost)
            .size(ButtonSize::Sm)
            .on_press(move |app, tx| run(app, tx, &key))
            .build(app)
    };
    let (detail, buttons) = match clone.phase {
        Phase::Running | Phase::Done => {
            (clone.progress(app), vec![button("cancel", "Cancel", cancel)])
        }
        phase => {
            let detail = match phase {
                Phase::Cancelled => t(app, "Retry to bring in the repository.", &[]),
                _ => why(app, clone),
            };
            let remove = button("remove", "Remove project", remove);
            (detail, vec![remove, button("retry", "Retry", retry)])
        }
    };
    let failed = clone.phase == Phase::Failed;
    let banner = row()
        .key("clone")
        .w_full()
        .pl(16.0)
        .pr(8.0)
        .py(8.0)
        .gap(8.0)
        .items_center()
        .child(icon(Icon::Download, 16.0).color(if failed { c.error } else { c.text_muted }))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(text(clone.title(app)).font(font::ROW).color(c.text).truncate())
                .child(text(detail).font(font::SMALL).color(c.text_muted).wrap()),
        )
        .children(buttons);
    Some(banner)
}
