//! The servers T3 Code gives agents: the environment's, and the ones one project adds.

use rune::{El, Tx, col, el, row, text};
use serde_json::Value;
use t3_core::App;
use t3_prefs::server;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, MenuItem, SettingsRow, SettingsSection, context_menu,
    font, icon, open, settings_line,
};

use super::form::Draft;
use super::logic::{
    Gateway, GatewayServer, Group, NoteTone, gateway_off, grouped, has_headers, project_servers,
    removal_of, saved_config,
};
use super::sign_in::{self, Target};
use super::{Tools, actions, dialog, state};
use crate::common::{Load, explained, muted, narrow, noted, policy_lock, t};
use crate::scope;

/// Below this width a row stacks a server's address under its name.
const STACK_BELOW: f32 = 672.0;

/// Why the environment's own servers cannot be changed here.
pub fn edit_blocked(app: &App) -> Option<String> {
    scope::project(app).map(|_| {
        t(
            app,
            "These servers apply to the whole environment. Select All projects to change them.",
            &[],
        )
    })
}

pub fn disconnected(app: &App) -> El {
    let line = t(app, "Connect an environment to manage its MCP servers.", &[]);
    let row = row().w_full().padding(16.0).child(muted(app, line));
    SettingsSection::new(t(app, "MCP servers", &[])).row(row).build(app)
}

pub fn section(app: &App, environment: &str) -> El {
    let tools = app.get::<Tools>();
    let locked = policy_lock(app, environment, "mcpServers").or_else(|| edit_blocked(app));
    let add = Button::new(t(app, "Add server", &[]))
        .key("add-mcp-server")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .lead(Icon::Plus)
        .on_press(|app, tx| {
            state(app).draft = Some(Draft::add());
            open(app, tx, dialog::DIALOG);
        })
        .build(app);
    let mut section =
        SettingsSection::new(t(app, "MCP servers", &[])).action(explained(app, locked, add));
    if let Some(why) = edit_blocked(app) {
        section = section.row(banner(app, why));
    }
    let empty = "Add one here, or from the servers your agents use below.";
    rows(app, section, environment, None, &tools.servers, empty)
}

pub fn project_section(app: &App, environment: &str) -> Option<El> {
    let (id, servers) = app.get::<Tools>().project.as_ref()?;
    let own = project_servers(server::settings(app, environment), id);
    if own.is_empty() || servers.ready().is_some_and(|gateway| gateway.servers.is_empty()) {
        return None;
    }
    let section = SettingsSection::new(t(app, "This project's servers", &[])).description(t(
        app,
        "Only agents working in this project get these.",
        &[],
    ));
    Some(rows(app, section, environment, Some(id), servers, ""))
}

fn rows(
    app: &App,
    mut section: SettingsSection,
    environment: &str,
    project: Option<&str>,
    servers: &Load<Gateway>,
    empty: &str,
) -> El {
    let gateway = match servers {
        Load::Loading => {
            let line = t(app, "Checking your MCP servers…", &[]);
            return section.row(SettingsRow::new("mcp-checking", line).build(app)).build(app);
        }
        Load::Failed(why) => {
            let retry = Button::new(t(app, "Try again", &[]))
                .key("mcp-retry")
                .size(ButtonSize::Sm)
                .on_press(super::ask_servers);
            let row =
                SettingsRow::new("mcp-failed", t(app, "Couldn't check your MCP servers", &[]))
                    .description(why)
                    .control(retry.build(app));
            return section.row(row.build(app)).build(app);
        }
        Load::Ready(gateway) => gateway,
    };
    if gateway.servers.is_empty() {
        let row = SettingsRow::new("mcp-none", t(app, "No MCP servers", &[])).description(t(
            app,
            empty,
            &[],
        ));
        return section.row(row.build(app)).build(app);
    }
    if let Some(off) = gateway_off(gateway) {
        section = section.row(banner(app, t(app, off, &[])));
    }
    let groups = grouped(&gateway.servers);
    let titled = groups.len() > 1 || groups.iter().any(|(group, _)| *group != Group::Other);
    let key = format!("mcp-table-{}", project.unwrap_or_default());
    let stacked = narrow(&key, STACK_BELOW);
    let mut table = col().key(key).w_full();
    for (index, (group, servers)) in groups.iter().enumerate() {
        if index > 0 {
            table = table.child(settings_line(app));
        }
        if titled {
            let title = text(t(app, group.title(), &[]))
                .font(font::SMALL_MEDIUM)
                .color(app.colors.text_muted)
                .px(16.0)
                .pt(10.0)
                .pb(4.0);
            table = table.child(title);
        }
        for (index, server) in servers.iter().enumerate() {
            if index > 0 {
                table = table.child(settings_line(app));
            }
            table = table.child(server_row(app, environment, project, server, stacked));
        }
    }
    section.row(table).build(app)
}

fn banner(app: &App, line: String) -> El {
    row().w_full().px(16.0).py(8.0).child(muted(app, line).shrink())
}

fn server_row(
    app: &App,
    environment: &str,
    project: Option<&str>,
    server: &GatewayServer,
    stacked: bool,
) -> El {
    let c = &app.colors;
    let settings = server::settings(app, environment);
    let config = saved_config(settings, project, &server.name);
    let locked = policy_lock(app, environment, &format!("mcpServers.{}", server.name));
    let note = server.note(has_headers(config), project.is_some()).map(|note| {
        let dot = match note.tone {
            NoteTone::Ready | NoteTone::Muted => c.text_faint,
            NoteTone::Warning => c.attention,
            NoteTone::Error => c.error,
        };
        noted(app, dot, t(app, note.label, &[]), t(app, note.detail, &[]))
    });
    let mark = locked.clone().map(|reason| {
        row()
            .help(reason.clone())
            .label(reason)
            .child(icon(Icon::Building, 14.0).color(c.text_muted))
    });
    let blocked = locked.or_else(|| project.is_none().then(|| edit_blocked(app)).flatten());
    let sign_in = sign_in_control(app, environment, project, server);
    let edits = config.map(|config| {
        explained(app, blocked.clone(), edit_controls(app, environment, project, server, config))
    });
    let key = format!("mcp-{}-{}", project.unwrap_or_default(), server.name);
    let changes = config.is_some() && blocked.is_none();
    let line = Line {
        key: key.clone(),
        name: &server.name,
        command: config.is_some_and(|config| config["transport"]["type"] == "stdio"),
        dimmed: server.unavailable.as_deref() == Some("turned-off"),
        mark,
        address: Some(address(app, &server.summary)),
        note,
        actions: row().gap(6.0).items_center().children(sign_in).children(edits),
    }
    .build(app, stacked);
    if !changes {
        return line;
    }
    // Edit and remove only show under the pointer, so a right click has them too.
    let editable = is_editable(app, environment, project);
    context_menu(app, &format!("{key}-menu"), line, |menu| {
        let target = || (environment.to_owned(), project.map(str::to_owned), server.name.clone());
        let (at, owner, name) = target();
        let edit = MenuItem::new(t(app, "Edit", &[]))
            .icon(Icon::Pencil)
            .disabled(!editable)
            .on_select(move |app, tx| start_edit(app, tx, &at, owner.as_deref(), &name));
        let (at, owner, name) = target();
        let remove = MenuItem::new(t(app, "Remove", &[]))
            .icon(Icon::Trash2)
            .danger()
            .on_select(move |app, tx| ask_to_remove(app, tx, &at, owner.as_deref(), &name));
        menu.item(edit).item(remove)
    })
}

fn sign_in_control(
    app: &App,
    environment: &str,
    project: Option<&str>,
    server: &GatewayServer,
) -> Option<El> {
    let (name, owner) = (server.name.clone(), project.map(str::to_owned));
    let environment = environment.to_owned();
    let named = [("server", server.name.as_str())];
    let tools = app.get::<Tools>();
    let button = |label: &str| Button::new(t(app, label, &[])).size(ButtonSize::Sm);
    let button = if server.sign_in == "signed-in" {
        let busy = tools.busy.contains(&(owner.clone(), name.clone()));
        button(if busy { "Signing out…" } else { "Sign out" })
            .key("sign-out")
            .disabled(busy)
            .tooltip(t(app, "Sign out of {server}", &named))
            .on_press(move |app, _| {
                actions::sign_out(app, &environment, owner.clone(), name.clone());
            })
    } else if server.group() == Group::NeedsSignIn {
        let offers = server.offers_sign_in();
        let kind = if offers { ButtonKind::Primary } else { ButtonKind::Outline };
        button("Sign in")
            .key("sign-in")
            .kind(kind)
            .disabled(!offers)
            .tooltip(t(app, "Sign in to {server}", &named))
            .on_press(move |app, tx| {
                let target = Target::Gateway { project: owner.clone() };
                sign_in::begin(app, tx, environment.as_str().into(), name.clone(), target);
            })
    } else if server.sign_in == "unreachable" && server.unavailable.is_none() {
        button(if tools.checking { "Checking…" } else { "Check again" })
            .key("check")
            .disabled(tools.checking)
            .tooltip(t(app, "Check {server} again", &named))
            .on_press(super::ask_servers)
    } else {
        return None;
    };
    Some(button.build(app))
}

fn edit_controls(
    app: &App,
    environment: &str,
    project: Option<&str>,
    server: &GatewayServer,
    config: &Value,
) -> El {
    let named = [("server", server.name.as_str())];
    let target = || (environment.to_owned(), project.map(str::to_owned), server.name.clone());
    let editable = is_editable(app, environment, project);
    let turn_on = (editable && config["enabled"] == false).then(|| {
        let (environment, project, name) = target();
        Button::new(t(app, "Turn on", &[]))
            .key(format!("turn-on-{}", server.name))
            .size(ButtonSize::Sm)
            .tooltip(t(app, "Turn {server} back on for agents in T3 Code", &named))
            .on_press(move |app, tx| {
                actions::turn_on(app, tx, &environment, project.as_deref(), &name);
            })
            .build(app)
    });
    let edit = editable.then(|| {
        let (environment, project, name) = target();
        Button::icon(Icon::Pencil, t(app, "Edit {server}", &named))
            .key(format!("edit-{}", server.name))
            .size(ButtonSize::Sm)
            .on_press(move |app, tx| start_edit(app, tx, &environment, project.as_deref(), &name))
            .build(app)
    });
    let (environment, project, name) = target();
    let busy = app.get::<Tools>().busy.contains(&(project.clone(), name.clone()));
    let remove = Button::icon(Icon::Trash2, t(app, "Remove {server} from T3 Code", &named))
        .key(format!("remove-{}", server.name))
        .size(ButtonSize::Sm)
        .disabled(busy)
        .on_press(move |app, tx| ask_to_remove(app, tx, &environment, project.as_deref(), &name))
        .build(app);
    let quiet = row().gap(6.0).group_opacity(0.0, 1.0).children(edit).child(remove);
    row().gap(6.0).items_center().children(turn_on).child(quiet)
}

fn is_editable(app: &App, environment: &str, project: Option<&str>) -> bool {
    project.is_none() || server::capability(app, environment, "projectMcpServerEdits")
}

fn start_edit(app: &mut App, tx: &mut Tx, environment: &str, project: Option<&str>, name: &str) {
    if let Some(draft) = Draft::edit(server::settings(app, environment), project, name) {
        state(app).draft = Some(draft);
        open(app, tx, dialog::DIALOG);
    }
}

fn ask_to_remove(app: &mut App, tx: &mut Tx, environment: &str, project: Option<&str>, name: &str) {
    let from = removal_of(server::settings(app, environment), project, name);
    actions::ask_to_remove(app, tx, environment, project.map(str::to_owned), name, from);
}

/// One server in either table: beside its address when there is room, above it when there is not.
pub struct Line<'a> {
    pub key: String,
    pub name: &'a str,
    pub command: bool,
    pub dimmed: bool,
    pub mark: Option<El>,
    pub address: Option<El>,
    pub note: Option<El>,
    pub actions: El,
}

impl Line<'_> {
    pub fn build(self, app: &App, stacked: bool) -> El {
        let c = &app.colors;
        let glyph = if self.command { Icon::Terminal } else { Icon::Globe };
        let ink = if self.dimmed { c.text_muted } else { c.text };
        let name = row()
            .gap(8.0)
            .items_center()
            .min_w(0.0)
            .child(icon(glyph, 16.0).color(if self.dimmed { c.text_faint } else { c.text_muted }))
            .child(text(self.name).font(font::BODY_MEDIUM).color(ink).truncate().shrink())
            .children(self.mark);
        let line = row()
            .key(self.key)
            .w_full()
            .min_h(42.0)
            .px(16.0)
            .py(if stacked { 8.0 } else { 6.0 })
            .gap(16.0)
            .items_center()
            .hover_group();
        if stacked {
            let words = col()
                .gap(2.0)
                .min_w(0.0)
                .grow(1.0)
                .shrink()
                .child(name)
                .children(self.address)
                .children(self.note);
            return line.child(words).child(self.actions);
        }
        let empty = || el().w(0.0);
        line.child(name.w(176.0))
            .child(row().min_w(0.0).grow(1.0).shrink().child(self.address.unwrap_or_else(empty)))
            .child(row().w(136.0).min_w(0.0).child(self.note.unwrap_or_else(empty)))
            .child(row().min_w(164.0).justify_end().child(self.actions))
    }
}

pub fn address(app: &App, summary: &str) -> El {
    text(summary)
        .font(font::MONO)
        .color(app.colors.text_muted)
        .truncate()
        .shrink()
        .help(summary.to_owned())
}
