//! Running a script in a terminal of the thread, and knowing when it still runs.

use std::collections::HashMap;

use rune::Tx;
use serde_json::{Value, json};
use t3_core::intent::{Connected, Disconnected, OpenPanel, Panel};
use t3_core::{App, EnvironmentId, StreamEvent, Subscription, ThreadRef};
use t3_prefs::ui_state;
use t3_store::{Id, ProjectScript, new_id};
use t3_ui::{Toast, toast};

use super::{last_run_key, text_of};
use crate::{Header, folder, thread_and_project};

#[derive(Default)]
pub struct Terminals {
    servers: HashMap<EnvironmentId, Server>,
    /// The terminal each script was last run in.
    ran_in: HashMap<(ThreadRef, Id), String>,
}

struct Server {
    list: Vec<Terminal>,
    /// The first snapshot arrived, so a number not in the list is free.
    known: bool,
    _stream: Option<Subscription>,
}

#[derive(Clone, Debug, PartialEq)]
struct Terminal {
    thread: String,
    id: String,
    busy: bool,
}

impl Terminal {
    fn read(value: &Value) -> Self {
        Self {
            thread: text_of(value, "threadId").into(),
            id: text_of(value, "terminalId").into(),
            busy: value["hasRunningSubprocess"].as_bool().unwrap_or(false),
        }
    }
}

fn terminals(app: &mut App) -> &mut Terminals {
    &mut app.get_mut::<Header>().scripts.terminals
}

pub fn register(app: &mut App) {
    app.on::<Connected>(|app, _, Connected(environment)| {
        let id = environment.clone();
        let hear = move |app: &mut App, tx: &mut Tx, event| heard(app, tx, &id, event);
        let stream = app.subscribe(environment, "subscribeTerminalMetadata", json!({}), hear);
        let server = Server { list: Vec::new(), known: false, _stream: stream };
        terminals(app).servers.insert(environment.clone(), server);
    });
    app.on::<Disconnected>(|app, _, Disconnected(environment)| {
        terminals(app).servers.remove(environment);
    });
}

fn heard(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, event: StreamEvent) {
    let StreamEvent::Values(events) = event else { return };
    let Some(server) = terminals(app).servers.get_mut(environment) else { return };
    for event in &events {
        server.known = true;
        apply(&mut server.list, event);
    }
    tx.animated();
}

fn apply(list: &mut Vec<Terminal>, event: &Value) {
    let mut drop = |thread: &str, id: &str| list.retain(|it| it.thread != thread || it.id != id);
    match text_of(event, "type") {
        "snapshot" => {
            let all = event["terminals"].as_array().into_iter().flatten();
            *list = all.map(Terminal::read).collect();
        }
        "upsert" => {
            let terminal = Terminal::read(&event["terminal"]);
            drop(&terminal.thread, &terminal.id);
            list.push(terminal);
        }
        "remove" => drop(text_of(event, "threadId"), text_of(event, "terminalId")),
        _ => {}
    }
}

pub fn is_running(app: &App, thread: &ThreadRef, script: &Id) -> bool {
    let terminals = &app.get::<Header>().scripts.terminals;
    let id = terminals.ran_in.get(&(thread.clone(), script.clone()));
    let server = terminals.servers.get(&thread.environment);
    id.zip(server).is_some_and(|(id, server)| {
        server.list.iter().any(|it| it.busy && it.id == *id && *it.thread == *thread.thread)
    })
}

/// `term-3` and `terminal-3-<uuid>` are both number 3.
fn number(id: &str) -> Option<u32> {
    let rest = id.strip_prefix("terminal-").or_else(|| id.strip_prefix("term-"))?;
    rest.split('-').next()?.parse().ok()
}

/// An idle terminal of the thread to run in again, or a new one's id. A script that ends with the
/// thread needs its own, because its terminal is closed then.
fn pick(list: &[Terminal], thread: &str, known: bool, own: bool) -> String {
    let here = || list.iter().filter(|terminal| terminal.thread == thread);
    let idle = here().filter(|it| !it.busy && !own).filter_map(|it| Some((number(&it.id)?, it)));
    if let Some((_, terminal)) = idle.min_by_key(|(number, _)| *number) {
        return terminal.id.clone();
    }
    let taken = |wanted: &u32| here().any(|terminal| number(&terminal.id) == Some(*wanted));
    let free = (1..).find(|number| !taken(number)).unwrap_or(1);
    if known { format!("term-{free}") } else { format!("term-{free}-{}", new_id()) }
}

pub fn run(app: &mut App, tx: &mut Tx, thread: &ThreadRef, script: &ProjectScript) {
    let Some((found, project)) = thread_and_project(app, thread) else { return };
    let cwd = folder(found, project);
    let mut variables = json!({ "T3CODE_PROJECT_ROOT": project.workspace_root });
    if let Some(worktree) = &found.worktree_path {
        variables["T3CODE_WORKTREE_PATH"] = json!(worktree);
    }
    let (worktree, project) = (found.worktree_path.clone(), project.id.clone());
    let ends_with_thread = script.stop_on_settle == Some(true);

    let state = terminals(app);
    let server = state.servers.get(&thread.environment);
    let (list, known) = server.map_or((&[][..], false), |server| (&server.list[..], server.known));
    let terminal = pick(list, &thread.thread, known, ends_with_thread);
    state.ran_in.insert((thread.clone(), script.id.clone()), terminal.clone());
    ui_state::set(app, &last_run_key(&project), &script.id.to_string());
    tx.animated();

    let mut open = json!({
        "threadId": thread.thread,
        "terminalId": terminal,
        "cwd": cwd,
        "worktreePath": worktree,
        "cols": 120,
        "rows": 30,
        "env": variables,
    });
    if ends_with_thread {
        open["stopOnSettle"] = json!(true);
    }
    // The space keeps the command out of the shell's history.
    let typed = format!(" {}\r", script.command.replace("\r\n", "\r").replace('\n', "\r"));
    let write = json!({ "threadId": thread.thread, "terminalId": terminal, "data": typed });
    let (thread, script) = (thread.clone(), script.clone());
    app.call(&thread.environment.clone(), "terminal.open", open, move |app, tx, opened| {
        if let Err(error) = opened {
            return failed(app, tx, &script, error.to_string());
        }
        let panel = Panel::Terminal { terminal: Some(terminal.into()) };
        app.emit(tx, OpenPanel { thread: thread.clone(), panel });
        app.call(&thread.environment.clone(), "terminal.write", write, move |app, tx, written| {
            if let Err(error) = written {
                return failed(app, tx, &script, error.to_string());
            }
            let preview = script.preview_url.filter(|_| script.auto_open_preview == Some(true));
            if let Some(url) = preview {
                app.emit(tx, OpenPanel { thread, panel: Panel::Browser { url: Some(url) } });
            }
        });
    });
}

fn failed(app: &mut App, tx: &mut Tx, script: &ProjectScript, why: String) {
    let title = t3_prefs::t!(app, "Failed to run script \"{name}\".", name = script.name.clone());
    toast(app, tx, Toast::error(title).description(why));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upsert(thread: &str, id: &str, busy: bool) -> Value {
        let terminal =
            json!({ "threadId": thread, "terminalId": id, "hasRunningSubprocess": busy });
        json!({ "type": "upsert", "terminal": terminal })
    }

    #[test]
    fn a_script_takes_an_idle_terminal_or_the_next_number() {
        let mut list = Vec::new();
        apply(&mut list, &upsert("a", "term-1", true));
        apply(&mut list, &upsert("b", "term-2", false));
        assert_eq!(pick(&list, "a", true, false), "term-2");
        apply(&mut list, &upsert("a", "terminal-2-0af3", false));
        assert_eq!(pick(&list, "a", true, false), "terminal-2-0af3");
        assert_eq!(pick(&list, "a", true, true), "term-3");
        apply(&mut list, &json!({ "type": "remove", "threadId": "a", "terminalId": "term-1" }));
        assert_eq!(pick(&list, "a", true, true), "term-1");
        assert!(pick(&[], "a", false, false).starts_with("term-1-"));
    }
}
