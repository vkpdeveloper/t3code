//! What a conversation asks about a tool that needs a sign-in, and what it can do about it.

use std::collections::HashMap;

use rune::Tx;
use serde_json::json;
use t3_core::{App, EnvironmentId, ThreadRef};
use t3_prefs::server;
use t3_store::Timestamp;

use super::logic::{Gateway, GatewayServer};
use super::sign_in::{self, Target};

#[derive(Default)]
pub(super) struct InChat {
    /// The servers T3 Code gives agents, by environment.
    gateways: HashMap<EnvironmentId, Gateway>,
    /// The environment's time of the last sign-in made here, by thread and server.
    signed_in: HashMap<(ThreadRef, String), Timestamp>,
}

/// Asks again which servers are signed in, as someone may have done it elsewhere.
pub fn ask_tool_sign_ins(app: &mut App, environment: &EnvironmentId) {
    if !app.environments.contains_key(environment) {
        return;
    }
    let asked = environment.clone();
    app.call(environment, "mcpGateway.servers", json!({}), move |app, tx, answer| {
        if let Ok(answer) = answer {
            app.get_mut::<InChat>().gateways.insert(asked, super::gateway(answer));
            tx.animated();
        }
    });
}

/// Whether a sign-in made here came after a notice that asked for one.
pub fn signed_in_since(app: &App, thread: &ThreadRef, server: &str, noticed: Timestamp) -> bool {
    let at = app.get::<InChat>().signed_in.get(&(thread.clone(), server.to_owned()));
    at.is_some_and(|at| *at >= noticed)
}

/// Whether T3 Code holds the sign-in of a server it gives to agents.
pub fn is_tool_signed_in(app: &App, environment: &str, server: &str) -> bool {
    listed(app, environment, server)
        .is_some_and(|(gateway, server)| gateway.enabled && server.sign_in == "signed-in")
}

/// Where a server is, as Settings, Tools shows it.
pub fn tool_summary<'a>(app: &'a App, environment: &str, server: &str) -> Option<&'a str> {
    listed(app, environment, server).map(|(_, it)| it.summary.as_str()).filter(|it| !it.is_empty())
}

fn listed<'a>(app: &'a App, env: &str, name: &str) -> Option<(&'a Gateway, &'a GatewayServer)> {
    let gateway = app.get::<InChat>().gateways.get(env)?;
    Some((gateway, gateway.servers.iter().find(|server| server.name == name)?))
}

/// Opens the sign-in for a server in one agent's session.
pub fn sign_in_to_tool(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    session: &str,
    server: &str,
) {
    let target = Target::Session { thread: thread.clone(), session: session.to_owned() };
    sign_in::begin(app, tx, thread.environment.clone(), server.to_owned(), target);
}

pub(super) fn signed_in(app: &mut App, thread: ThreadRef, server: String, at: Option<&str>) {
    let at = at.and_then(Timestamp::parse).unwrap_or_else(Timestamp::now);
    let environment = thread.environment.clone();
    app.get_mut::<InChat>().signed_in.insert((thread, server), at);
    ask_tool_sign_ins(app, &environment);
}

/// Whether T3 Code gives agents this server, for everyone or for a project. Agents load the
/// others from their own configs.
pub fn is_own_tool(app: &App, environment: &str, server: &str) -> bool {
    let settings = server::settings(app, environment);
    settings.mcp_servers.contains_key(server)
        || settings
            .project_settings_overrides
            .values()
            .filter_map(|project| project.get("mcpServers"))
            .any(|servers| !servers[server]["transport"].is_null())
}
