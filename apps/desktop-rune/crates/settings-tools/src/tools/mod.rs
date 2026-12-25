//! Settings, Tools: the MCP servers T3 Code gives every agent, their sign-ins, and the servers
//! agents load from their own configs.

mod actions;
mod agents;
mod attention;
mod dialog;
mod form;
mod in_chat;
mod logic;
mod servers;
mod sign_in;

use std::collections::HashSet;

use rune::{Cx, El, Tx};
use serde_json::{Map, Value, json};
use t3_core::{App, EnvironmentId, Route, Slot};
use t3_prefs::server;

use crate::common::{Load, list, page};
use crate::scope;
pub use actions::turn_agent_server_off;
use form::Draft;
pub use in_chat::{
    ask_tool_sign_ins, is_own_tool, is_tool_signed_in, sign_in_to_tool, signed_in_since,
    tool_summary,
};
use logic::{AgentServer, Gateway};
use sign_in::SignIn;

const PAGE: &str = "tools";

#[derive(Default)]
struct Tools {
    environment: Option<EnvironmentId>,
    servers: Load<Gateway>,
    /// The chosen project's own servers.
    project: Option<(String, Load<Gateway>)>,
    agents: Load<Vec<AgentServer>>,
    agent_filter: String,
    /// A list is being asked for again while the last one shows.
    checking: bool,
    /// Rows with a request under way: project, or nothing, and server.
    busy: HashSet<(Option<String>, String)>,
    /// What the lists were asked for with, so only changes to the servers ask again.
    asked_with: Option<(Map<String, Value>, Option<Value>)>,
    approvals_open: bool,
    draft: Option<Draft>,
    sign_in: Option<SignIn>,
    /// Counts sign-in attempts, so an answer that lands after a close changes nothing.
    attempt: u64,
    /// A server just added at an address, signed in to once its row offers it.
    sign_in_next: Option<String>,
}

pub fn register(app: &mut App) {
    app.insert(Tools::default());
    app.insert(in_chat::InChat::default());
    app.fill(Slot::Settings(PAGE), view);
    // A conversation can open it too.
    app.fill(Slot::Overlay("tool-sign-in"), sign_in::overlay);
    app.on::<scope::ScopeChanged>(|app, tx, _| {
        if app.shows(&Route::Settings(PAGE)) {
            load(app, tx);
        }
    });
    app.on::<server::ServerSettingsChanged>(|app, tx, changed| {
        let tools = app.get::<Tools>();
        let shown = tools.environment.as_ref() == Some(&changed.environment);
        if shown && app.shows(&Route::Settings(PAGE)) {
            if tools.asked_with != Some(servers_now(app, &changed.environment)) {
                ask_servers(app, tx);
            }
            dialog::follow_settings(app);
        }
    });
}

fn state(app: &mut App) -> &mut Tools {
    app.get_mut::<Tools>()
}

fn servers_now(app: &App, environment: &str) -> (Map<String, Value>, Option<Value>) {
    let settings = server::settings(app, environment);
    let project = scope::project(app).and_then(|id| settings.project_settings_overrides.get(&*id));
    let project = project.and_then(|overrides| overrides.get("mcpServers")).cloned();
    (settings.mcp_servers.clone(), project)
}

fn load(app: &mut App, tx: &mut Tx) {
    let environment = scope::environment(app);
    let tools = state(app);
    if tools.environment != environment {
        tools.environment.clone_from(&environment);
        tools.servers = Load::Loading;
        tools.agents = Load::Loading;
        tools.agent_filter.clear();
        tools.sign_in_next = None;
    }
    ask_servers(app, tx);
    ask_agents(app);
}

/// Fetches the servers and their sign-ins again, keeping what shows until the answer is in.
fn ask_servers(app: &mut App, _tx: &mut Tx) {
    let Some(environment) = app.get::<Tools>().environment.clone() else { return };
    let project = scope::project(app).map(|id| id.to_string());
    let asked = servers_now(app, &environment);
    let tools = state(app);
    tools.asked_with = Some(asked);
    tools.checking = true;
    if tools.project.as_ref().map(|(id, _)| id) != project.as_ref() {
        tools.project = project.clone().map(|id| (id, Load::Loading));
    }
    let sent = environment.clone();
    app.call(&environment, "mcpGateway.servers", json!({}), move |app, tx, answer| {
        let tools = state(app);
        if tools.environment.as_ref() == Some(&sent) {
            tools.checking = false;
            tools.servers.settle(answer.map(gateway));
            sign_in::start_next(app, tx);
        }
    });
    if let Some(project) = project {
        let input = json!({"projectId": project});
        app.call(&environment, "mcpGateway.servers", input, move |app, _, answer| {
            let Some((id, servers)) = &mut state(app).project else { return };
            if *id == project {
                // An older server ignores the project and lists its own, which show anyway.
                servers.settle(answer.map(|value| match value["projectId"].as_str() {
                    Some(answered) if answered == project => gateway(value),
                    _ => Gateway::default(),
                }));
            }
        });
    }
}

fn gateway(value: Value) -> Gateway {
    serde_json::from_value(value).unwrap_or_default()
}

fn ask_agents(app: &mut App) {
    let Some(environment) = app.get::<Tools>().environment.clone() else { return };
    let sent = environment.clone();
    app.call(&environment, "tools.agentMcpServers", json!({}), move |app, _, answer| {
        let tools = state(app);
        if tools.environment.as_ref() == Some(&sent) {
            let read = |server: &Value| serde_json::from_value(server.clone()).ok();
            let servers = answer.map(|v| list(&v, "servers").iter().filter_map(read).collect());
            tools.agents.settle(servers);
        }
    });
}

fn view(app: &App, _: &mut Cx<App>) -> El {
    let Some(environment) = scope::environment(app) else {
        return page("tools-page", [("mcp-servers", servers::disconnected(app))], load);
    };
    dialog::build(app, &environment);
    let sections = [
        ("attention", attention::section(app, &environment)),
        ("project", servers::project_section(app, &environment)),
        ("mcp-servers", Some(servers::section(app, &environment))),
        ("agents", Some(agents::section(app, &environment))),
        ("approvals", agents::approvals(app, &environment)),
    ];
    let sections = sections.into_iter().filter_map(|(key, section)| Some((key, section?)));
    page("tools-page", sections, load)
}
