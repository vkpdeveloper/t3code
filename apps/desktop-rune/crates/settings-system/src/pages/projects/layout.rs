//! The commands a repository's `t3.json` sets up worktrees with, and whether they may run.

use std::collections::HashMap;

use rune::{El, Tx, col, text};
use serde::Deserialize;
use serde_json::json;
use t3_core::{App, EnvironmentId};
use t3_prefs::{server, t};
use t3_settings_general::scope;
use t3_sidebar_chrome::Member;
use t3_store::Id;
use t3_ui::{
    Button, ButtonKind, ButtonSize, SettingsRow, SettingsSection, Tone, badge, font, outline_badge,
};

use super::{environment_label, failure};
use crate::pages::words;

#[derive(Clone, Deserialize)]
struct Command {
    kind: Kind,
    command: String,
    approved: bool,
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Create,
    Remove,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Remove => "remove",
        }
    }
}

#[derive(Default)]
struct Read {
    commands: Option<Vec<Command>>,
    error: Option<String>,
    /// Being read or saved.
    busy: bool,
}

/// By checkout.
#[derive(Default)]
struct Layouts(HashMap<String, Read>);

pub fn register(app: &mut App) {
    app.insert(Layouts::default());
}

pub fn load(app: &mut App, _: &mut Tx, members: &[Member]) {
    for member in members {
        read(app, &member.environment, member.project.id.clone(), member.key.to_string());
    }
}

fn read(app: &mut App, environment: &EnvironmentId, project: Id, key: String) {
    app.get_mut::<Layouts>().0.entry(key.clone()).or_default().busy = true;
    let payload = json!({ "projectId": project });
    app.call(environment, "workspace.layoutCommands", payload, move |app, _, answer| {
        let answer = answer.map_err(|error| words::why(app, &error));
        let read = app.get_mut::<Layouts>().0.entry(key).or_default();
        read.busy = false;
        read.error = None;
        match answer {
            Ok(answer) => {
                let commands = answer["commands"].as_array().into_iter().flatten();
                read.commands =
                    Some(commands.filter_map(|it| Command::deserialize(it).ok()).collect());
            }
            Err(error) => read.error = Some(error),
        }
    });
}

/// Sends the text on screen, so a file that changed since is not approved unseen.
fn approve(app: &mut App, member: &Member, command: &Command) {
    let key = member.key.to_string();
    app.get_mut::<Layouts>().0.entry(key.clone()).or_default().busy = true;
    let approved = !command.approved;
    let approval =
        json!({ "kind": command.kind.as_str(), "command": approved.then_some(&command.command) });
    let (environment, project) = (member.environment.clone(), member.project.id.clone());
    let payload = json!({ "projectId": project, "approvals": [approval] });
    let again = environment.clone();
    app.call(&environment, "workspace.approveLayoutCommands", payload, move |app, tx, answer| {
        if let Err(error) = answer {
            let title = if approved {
                "Could not approve the command"
            } else {
                "Could not revoke the approval"
            };
            let title = t(app, title, &[]);
            failure(app, tx, title, &error);
        }
        read(app, &again, project, key);
    });
}

pub fn sections(app: &App, members: &[Member]) -> Vec<El> {
    let many = members.len() > 1;
    members.iter().filter_map(|member| section(app, member, many)).collect()
}

fn section(app: &App, member: &Member, many: bool) -> Option<El> {
    let c = &app.colors;
    let read = app.get::<Layouts>().0.get(&*member.key)?;
    let section = SettingsSection::new(t(app, "Worktree layout", &[]));
    let Some(commands) = &read.commands else {
        let error = read.error.clone()?;
        let title = t(app, "Could not load the worktree layout commands", &[]);
        let again = member.clone();
        let retry = Button::new(t(app, "Retry", &[]))
            .key(format!("layout-retry:{}", member.key))
            .size(ButtonSize::Xs)
            .disabled(read.busy)
            .on_press(move |app, tx| load(app, tx, std::slice::from_ref(&again)));
        let row = SettingsRow::new(format!("layout:{}", member.key), title);
        let row = row.description(error).control(retry.build(app));
        return Some(section.row(row.build(app)).build(app));
    };
    if commands.is_empty() {
        return None;
    }
    let denied = denied(app, &member.environment);
    let about = "This project's t3.json sets up worktree threads with its own commands. They run \
                 on this environment's machine with your permissions, and only as approved here: a \
                 command whose text changes needs approval again.";
    let about = denied.clone().unwrap_or_else(|| t(app, about, &[]));
    let place = many.then(|| {
        let environment = environment_label(app, &member.environment);
        let place = format!("{environment} · {}", member.project.workspace_root);
        text(place).font(font::SMALL).color(c.text_faint).truncate()
    });
    let lead = col()
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(4.0)
        .child(text(about).font(font::SMALL).color(c.text_muted).wrap())
        .children(place);
    let error = read.error.clone().map(|error| {
        let words = text(error).font(font::SMALL).color(c.error).wrap().role("alert");
        col().w_full().px(16.0).py(12.0).child(words)
    });
    let one = |command| listed(app, member, command, denied.is_some(), read.busy);
    let section = section.row(lead).rows(commands.iter().map(one)).rows(error);
    Some(section.build(app))
}

fn listed(app: &App, member: &Member, command: &Command, denied: bool, busy: bool) -> El {
    let c = &app.colors;
    let (title, about) = match command.kind {
        Kind::Create => (
            "Create command",
            "Runs when a worktree thread starts, and when its folder is restored",
        ),
        Kind::Remove => ("Remove command", "Runs when a thread's worktree is removed"),
    };
    let mark = if denied {
        outline_badge(app, t(app, "Off", &[]))
    } else if command.approved {
        badge(app, t(app, "Approved", &[]), Tone::Success)
    } else {
        badge(app, t(app, "Needs approval", &[]), Tone::Warning)
    };
    let (word, look) = if command.approved {
        ("Revoke", ButtonKind::Ghost)
    } else {
        ("Approve", ButtonKind::Outline)
    };
    let off = busy || !scope::is_ready(app, &member.environment) || (!command.approved && denied);
    let (owner, own) = (member.clone(), command.clone());
    let button = Button::new(t(app, word, &[]))
        .key(format!("layout-{}:{}", command.kind.as_str(), member.key))
        .kind(look)
        .size(ButtonSize::Xs)
        .disabled(off)
        .on_press(move |app, _| approve(app, &owner, &own));
    let code = text(command.command.clone())
        .font(font::MONO)
        .color(c.text)
        .wrap()
        .selectable(true)
        .w_full();
    let code = col().w_full().px(10.0).py(8.0).radius(6.0).fill(c.row_highlight).child(code);
    let key = format!("layout-row-{}:{}", command.kind.as_str(), member.key);
    SettingsRow::new(key, t(app, title, &[]))
        .after_title(mark)
        .description(t(app, about, &[]))
        .control(button.build(app))
        .below(code)
        .build(app)
}

/// Why the organization's policy keeps these commands from running.
fn denied(app: &App, environment: &str) -> Option<String> {
    let policy = server::config(app, environment)?.get("managedPolicy")?;
    if policy["limits"]["worktreeLayoutCommands"] != false {
        return None;
    }
    let organization = policy["organization"].as_str()?.to_owned();
    let words = "{organization}'s policy does not allow project worktree layout commands.";
    Some(t(app, words, &[("organization", organization.into())]))
}
