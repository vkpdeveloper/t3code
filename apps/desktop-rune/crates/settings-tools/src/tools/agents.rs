//! Servers named in agents' own configs, and the tool approvals agents remember.

use rune::{El, row, text};
use serde_json::{Value, json};
use t3_core::App;
use t3_prefs::server;
use t3_store::Store;
use t3_ui::{
    Button, ButtonSize, CONTROL_WIDTH, FieldSize, Icon, Select, SettingsRow, SettingsSection,
    agent_icon, collapsible, count_badge, font, icon, open, settings_card, settings_line,
};

use super::form::{Draft, suggest_name};
use super::logic::{AgentServer, AgentSource, AgentState, agent_state};
use super::servers::{Line, address, edit_blocked};
use super::{Tools, actions, dialog, state};
use crate::common::{Load, explained, muted, narrow, noted, policy_lock, string, t};
use crate::scope;

const TABLE: &str = "agent-mcp-table";

pub fn section(app: &App, environment: &str) -> El {
    let tools = app.get::<Tools>();
    let section = SettingsSection::new(t(app, "Found in your agents", &[])).description(t(
        app,
        "Servers from your agents' own configs. Adding one copies it to T3 Code without changing their files.",
        &[],
    ));
    let line = |key: &str, title: &str| SettingsRow::new(key, t(app, title, &[]));
    let servers = match &tools.agents {
        Load::Ready(servers) => servers,
        Load::Loading => {
            let row = line("agents-reading", "Reading your agents' configs…").build(app);
            return section.row(row).build(app);
        }
        Load::Failed(why) => {
            let retry = Button::new(t(app, "Try again", &[]))
                .key("agents-retry")
                .size(ButtonSize::Sm)
                .on_press(|app, _| super::ask_agents(app));
            let row = line("agents-failed", "Couldn't read your agents' configs")
                .description(why)
                .control(retry.build(app));
            return section.row(row.build(app)).build(app);
        }
    };
    let settings = server::settings(app, environment);
    let mut drivers: Vec<&AgentSource> = Vec::new();
    for source in servers.iter().flat_map(|server| &server.sources) {
        if drivers.iter().all(|known| known.driver != source.driver) {
            drivers.push(source);
        }
    }
    let filter = Some(tools.agent_filter.as_str());
    let filter = filter.filter(|chosen| drivers.iter().any(|source| source.driver == *chosen));
    let mut shown: Vec<(AgentState, &AgentServer)> = servers
        .iter()
        .filter(|s| filter.is_none_or(|f| s.sources.iter().any(|source| source.driver == f)))
        .map(|server| (agent_state(server, settings), server))
        .collect();
    let rank = |state: AgentState| match state {
        AgentState::Off | AgentState::CanAdd => 0,
        AgentState::Added => 1,
        AgentState::Unsupported => 2,
    };
    shown.sort_by_key(|(state, server)| (rank(*state), server.name.to_lowercase()));
    // A server turned off here that no agent names any more can still be turned back on.
    let off = settings.disabled_agent_mcp_servers.iter();
    let unlisted: Vec<&String> =
        off.filter(|name| filter.is_none() && servers.iter().all(|s| s.name != **name)).collect();
    if shown.is_empty() && unlisted.is_empty() {
        let copilot =
            server::providers(app, environment).iter().any(|it| it.driver == "githubCopilot");
        let none = if copilot {
            "None of Claude, Codex, Grok Build, GitHub Copilot, Kiro, Antigravity or fx names one in its config."
        } else {
            "None of Claude, Codex, Grok Build, Kiro, Antigravity or fx names one in its config."
        };
        let row = line("agents-none", "No MCP servers found").description(t(app, none, &[]));
        return section.row(row.build(app)).build(app);
    }
    let stacked = narrow(TABLE, 672.0);
    let found =
        shown.into_iter().map(|(is, server)| found_row(app, environment, is, server, stacked));
    let gone = unlisted.into_iter().map(|name| {
        let line = Line {
            key: format!("agent-off-{name}"),
            name,
            command: false,
            dimmed: true,
            mark: None,
            address: None,
            note: None,
            actions: turn_on(app, environment, name),
        };
        line.build(app, stacked)
    });
    let mut table = rune::col().key(TABLE).w_full();
    for (index, line) in found.chain(gone).enumerate() {
        table = table.children((index > 0).then(|| settings_line(app))).child(line);
    }
    let mut section = section.row(table);
    if drivers.len() > 1 {
        let select = Select::new("agent-filter", t(app, "Show servers from", &[]))
            .size(FieldSize::Sm)
            .width(CONTROL_WIDTH)
            .option("", t(app, "All agents", &[]))
            .current(filter.unwrap_or_default())
            .on_change(|app, driver, _| state(app).agent_filter = driver.into());
        let select =
            drivers.iter().fold(select, |s, source| s.option(&source.driver, &source.agent));
        section = section.action(select.build(app));
    }
    section.build(app)
}

fn found_row(
    app: &App,
    environment: &str,
    is: AgentState,
    server: &AgentServer,
    stacked: bool,
) -> El {
    let c = &app.colors;
    let summary = server.transport.as_ref().map(summary);
    let address = match summary {
        Some(summary) => address(app, &summary),
        None => muted(app, t(app, "SSE transport", &[])),
    };
    let action = match is {
        AgentState::Off => turn_on(app, environment, &server.name),
        AgentState::Added => row()
            .gap(4.0)
            .items_center()
            .help(t(app, "Already in T3 Code.", &[]))
            .child(icon(Icon::Check, 14.0).color(c.text_muted))
            .child(text(t(app, "Added", &[])).font(font::SMALL).color(c.text_muted)),
        AgentState::Unsupported => noted(
            app,
            c.attention,
            t(app, "Unsupported", &[]),
            t(app, "Uses SSE, which T3 Code doesn't support.", &[]),
        ),
        AgentState::CanAdd => {
            let locked = policy_lock(app, environment, "mcpServers").or_else(|| edit_blocked(app));
            let (environment, found) = (environment.to_owned(), server.clone());
            let add = Button::new(t(app, "Add", &[]))
                .key(format!("agent-add-{}", server.name))
                .size(ButtonSize::Sm)
                .tooltip(t(app, "Add {server} to T3 Code", &[("server", &server.name)]))
                .on_press(move |app, tx| {
                    let saved = &server::settings(app, &environment).mcp_servers;
                    let name = suggest_name(&found.name, |name| saved.contains_key(name));
                    state(app).draft = Some(Draft::import(&found, &name));
                    open(app, tx, dialog::DIALOG);
                });
            explained(app, locked, add.build(app))
        }
    };
    let line = Line {
        key: format!("agent-{}-{}", server.name, server.sources.first().map_or("", |s| &s.file)),
        name: &server.name,
        command: server.transport.as_ref().is_some_and(|t| t["type"] == "stdio"),
        dimmed: is != AgentState::CanAdd,
        mark: None,
        address: Some(address),
        note: Some(from(app, &server.sources)),
        actions: action,
    };
    line.build(app, stacked)
}

/// The agents that name a server, with their files on hover.
fn from(app: &App, sources: &[AgentSource]) -> El {
    let c = &app.colors;
    let mut names: Vec<String> = Vec::new();
    let mut drivers: Vec<&str> = Vec::new();
    for source in sources {
        let folder = source.project.as_deref().and_then(|path| path.rsplit(['/', '\\']).next());
        let name = match folder {
            Some(folder) => format!("{} \u{b7} {folder}", source.agent),
            None => source.agent.clone(),
        };
        if !names.contains(&name) {
            names.push(name);
        }
        if !drivers.contains(&source.driver.as_str()) {
            drivers.push(&source.driver);
        }
    }
    let files = sources.iter().map(|source| match &source.project {
        Some(project) => format!("{} \u{b7} {project} ({})", source.agent, source.file),
        None => format!("{} ({})", source.agent, source.file),
    });
    row()
        .gap(6.0)
        .items_center()
        .min_w(0.0)
        .help(files.collect::<Vec<_>>().join("\n"))
        .children(drivers.into_iter().map(|driver| agent_icon(app, driver, 14.0)))
        .child(text(names.join(", ")).font(font::SMALL).color(c.text_muted).truncate().shrink())
}

/// A server's command line or address.
fn summary(transport: &Value) -> String {
    if transport["type"] == "http" {
        return string(transport, "url");
    }
    let args = crate::common::list(transport, "args").iter().filter_map(Value::as_str);
    let command = transport["command"].as_str().into_iter();
    command.chain(args).collect::<Vec<_>>().join(" ")
}

fn turn_on(app: &App, environment: &str, name: &str) -> El {
    let locked =
        policy_lock(app, environment, "disabledAgentMcpServers").or_else(|| edit_blocked(app));
    let (environment, server) = (environment.to_owned(), name.to_owned());
    let button = Button::new(t(app, "Turn on", &[]))
        .key(format!("agent-on-{name}"))
        .size(ButtonSize::Sm)
        .tooltip(t(app, "Turn {server} back on for agents in T3 Code", &[("server", name)]))
        .on_press(move |app, tx| actions::turn_agent_server_on(app, tx, &environment, &server));
    explained(app, locked, button.build(app))
}

/// Tools Codex may use without asking, because someone chose "always allow".
pub fn approvals(app: &App, environment: &str) -> Option<El> {
    let settings = server::settings(app, environment);
    let project = scope::project(app);
    let remembered = settings.codex_mcp_tool_approvals.iter();
    let shown: Vec<&Value> = remembered
        .filter(|approval| {
            project.as_deref().is_none_or(|project| approval["projectId"] == project)
        })
        .collect();
    if shown.is_empty() {
        return None;
    }
    let revoke = |approvals: Vec<Value>| {
        let environment = environment.to_owned();
        move |app: &mut App, tx: &mut rune::Tx| {
            let list = json!(approvals);
            let patch = [("revokeCodexMcpToolApprovals".to_owned(), list)].into_iter().collect();
            server::patch(app, tx, &environment, patch);
        }
    };
    let store = app.get::<Store>();
    let rows = shown.iter().enumerate().map(|(index, approval)| {
        let (project, instance) = (string(approval, "projectId"), string(approval, "instanceId"));
        let tool = string(approval, "tool");
        let title = store.project(environment, &project).map(|p| p.title.to_string());
        let named = settings.provider_instances.get(&instance);
        let provider = named.and_then(|instance| instance.display_name.clone());
        let provider =
            provider.unwrap_or(if instance == "codex" { "Codex".into() } else { instance });
        let button = Button::new(t(app, "Revoke", &[]))
            .key(format!("revoke-{index}"))
            .size(ButtonSize::Sm)
            .tooltip(t(app, "Revoke approval for {tool}", &[("tool", &tool)]))
            .on_press(revoke(vec![(*approval).clone()]));
        SettingsRow::new(format!("approval-{index}"), tool)
            .description(format!("{} \u{b7} {provider}", title.unwrap_or(project)))
            .control(button.build(app))
            .build(app)
    });
    let everything = Button::new(t(app, "Reset all", &[]))
        .key("revoke-all")
        .size(ButtonSize::Sm)
        .ghost()
        .on_press(revoke(shown.iter().map(|approval| (*approval).clone()).collect()))
        .build(app);
    let everything = row().w_full().px(16.0).py(8.0).justify_end().child(everything);
    let mut body = settings_card(app);
    for (index, row) in rows.chain([everything]).enumerate() {
        body = body.children((index > 0).then(|| settings_line(app))).child(row);
    }
    Some(collapsible(
        app,
        "tool-approvals",
        &t(app, "T3 Code tools", &[]),
        app.get::<Tools>().approvals_open,
        Some(count_badge(app, shown.len())),
        body,
        |app, tx| {
            let tools = state(app);
            tools.approvals_open = !tools.approvals_open;
            tx.animated();
        },
    ))
}
