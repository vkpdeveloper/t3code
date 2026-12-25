//! Changes to MCP servers that a row makes by itself.

use rune::Tx;
use serde_json::{Value, json};
use t3_core::App;
use t3_prefs::server;
use t3_ui::{Confirm, Toast, confirm, toast};

use super::logic::{Removal, saved_config};
use super::state;
use crate::common::{failed, save_settings, t};

fn finish(
    app: &mut App,
    tx: &mut Tx,
    row: &(Option<String>, String),
    done: Result<(), String>,
    ok: &str,
    bad: &str,
) {
    state(app).busy.remove(row);
    let name = [("server", row.1.as_str())];
    match done {
        Ok(()) => {
            let title = t(app, ok, &name);
            toast(app, tx, Toast::success(title));
        }
        Err(why) => {
            let title = t(app, bad, &name);
            failed(app, tx, title, why);
        }
    }
}

fn input(project: Option<&str>, server: &str) -> Value {
    match project {
        Some(project) => json!({"server": server, "projectId": project}),
        None => json!({"server": server}),
    }
}

pub fn sign_out(app: &mut App, environment: &str, project: Option<String>, name: String) {
    let input = input(project.as_deref(), &name);
    let row = (project, name);
    state(app).busy.insert(row.clone());
    app.call(environment, "mcpGateway.signOut", input, move |app, tx, answer| {
        let done = answer.map(drop).map_err(|why| why.to_string());
        let bad = "Couldn't sign out of {server}";
        finish(app, tx, &row, done, "Signed out of {server}", bad);
        super::ask_servers(app, tx);
    });
}

pub fn turn_on(app: &mut App, tx: &mut Tx, environment: &str, project: Option<&str>, name: &str) {
    let settings = server::settings(app, environment);
    let Some(mut config) = saved_config(settings, project, name).cloned() else { return };
    config["enabled"] = json!(true);
    let patch = match project {
        Some(project) => json!({"setProjectMcpServer":
            {"projectId": project, "name": name, "server": config}}),
        None => json!({"mcpServers": {name: config}}),
    };
    if let Value::Object(patch) = patch {
        server::patch(app, tx, environment, patch);
    }
}

/// Lets agents load a server from their own configs again.
pub fn turn_agent_server_on(app: &mut App, tx: &mut Tx, environment: &str, name: &str) {
    set_agent_server(app, tx, environment, name, false);
}

/// Keeps a server out of the sessions T3 Code starts. The agent's own config stays as it is.
pub fn turn_agent_server_off(app: &mut App, tx: &mut Tx, environment: &str, name: &str) {
    set_agent_server(app, tx, environment, name, true);
}

fn set_agent_server(app: &mut App, tx: &mut Tx, environment: &str, name: &str, off: bool) {
    if server::capability(app, environment, "agentMcpServerUpdates") {
        let change = json!({"name": name, "off": off});
        let patch = [("setAgentMcpServerOff".to_owned(), change)].into_iter().collect();
        server::patch(app, tx, environment, patch);
    } else {
        server::update(app, tx, environment, |settings| {
            settings.disabled_agent_mcp_servers.retain(|other| other != name);
            if off {
                settings.disabled_agent_mcp_servers.push(name.to_owned());
            }
        });
    }
}

pub fn ask_to_remove(
    app: &mut App,
    tx: &mut Tx,
    environment: &str,
    project: Option<String>,
    name: &str,
    from: Removal,
) {
    let body = match from {
        Removal::Http => "T3 Code signs out unless another configuration uses this sign-in.",
        Removal::Agent => {
            "Agents in T3 Code will stop loading this server. The original config stays in place. You can turn it back on under Found in your agents."
        }
        Removal::Command | Removal::Unknown => "Agents stop getting it from T3 Code.",
    };
    let mut body = t(app, body, &[]);
    if let Some(project) = &project {
        let store = app.get::<t3_store::Store>();
        let root = store.project(environment, project).map(|p| p.workspace_root.to_string());
        body = format!("{}\n{body}", root.as_deref().unwrap_or(project));
    }
    let title = t(app, "Remove {server}?", &[("server", name)]);
    let (environment, name) = (environment.to_owned(), name.to_owned());
    let question = Confirm::new(title)
        .body(body)
        .action(t(app, "Remove", &[]))
        .cancel_label(t(app, "Cancel", &[]))
        .danger()
        .on_confirm(move |app, _| {
            remove(app, &environment, project.clone(), name.clone(), from.clone());
        });
    confirm(app, tx, question);
}

/// A server at an address is signed out of first: without its settings nothing could reach that
/// sign-in again. When that fails the server stays.
fn remove(app: &mut App, environment: &str, project: Option<String>, name: String, from: Removal) {
    let patch = match (&from, &project) {
        (Removal::Agent, _) => json!({"setAgentMcpServerOff": {"name": name, "off": true}}),
        (_, Some(project)) => {
            json!({"removeProjectMcpServer": {"projectId": project, "name": name}})
        }
        (_, None) => json!({"mcpServers": {name.clone(): null}}),
    };
    let row = (project, name);
    state(app).busy.insert(row.clone());
    const DONE: &str = "Removed {server}";
    const FAILED: &str = "Couldn't remove {server}";
    let save = {
        let (environment, row) = (environment.to_owned(), row.clone());
        move |app: &mut App| {
            save_settings(app, &environment, patch, Vec::new(), move |app, tx, done| {
                finish(app, tx, &row, done, DONE, FAILED);
            });
        }
    };
    if from != Removal::Http {
        return save(app);
    }
    let input = json!({"server": row.1, "removingFrom": row.0});
    app.call(environment, "mcpGateway.signOut", input, move |app, tx, answer| match answer {
        Ok(_) => save(app),
        Err(why) => finish(app, tx, &row, Err(why.to_string()), DONE, FAILED),
    });
}
