//! Which projects here read the Plane project on screen, on every connected server. A project on
//! several machines is one row, and picking it links or unlinks it on each of them.

use std::collections::BTreeMap;
use std::sync::Arc;

use rune::{El, ScrollSpec, Tx, col, row, text};
use serde_json::Value;
use t3_core::{App, EnvironmentId};
use t3_prefs::{t, tr};
use t3_store::{Project, Store};
use t3_ui::{
    Button, ButtonKind, ButtonSize, FieldSize, Icon, Popover, font, icon, motion, search_input,
};

use crate::common::failed;
use crate::tasks::{Chosen, capable, change, read_server, state};
use crate::tracker::Connection;

struct Member {
    environment: EnvironmentId,
    /// The server has an account for this Plane project.
    connected: bool,
    /// A project reads one tracker account. Another one's binding is changed in settings.
    usable: bool,
    linked: bool,
    project: Arc<Project>,
    /// What the server takes to link it, or to unlink it when it is linked.
    toggle: Value,
}

struct Line {
    title: String,
    members: Vec<Member>,
}

impl Line {
    fn usable(&self) -> impl Iterator<Item = &Member> {
        self.members.iter().filter(|member| member.usable)
    }

    fn is_linked(&self) -> bool {
        self.usable().next().is_some() && self.usable().all(|member| member.linked)
    }
}

/// The projects by their lower-case title.
fn lines(app: &App, chosen: &Chosen) -> BTreeMap<String, Line> {
    let scope = &*chosen.scope.key;
    let workspace =
        |account: &Connection| account.workspace.as_deref().unwrap_or_default().to_lowercase();
    let mut lines = BTreeMap::new();
    for (id, _) in capable(app) {
        let list = state(app).servers.get(id).and_then(|server| server.list.as_ref());
        // Another server reads it with its own account of the same workspace.
        let account = if id == chosen.environment {
            Some(chosen.account)
        } else {
            list.and_then(|list| {
                list.plane().find(|account| {
                    workspace(account) == workspace(chosen.account)
                        && account.scopes.iter().any(|known| known.key == scope)
                })
            })
        };
        for (_, project) in app.get::<Store>().projects().filter(|(at, _)| *at == id) {
            let binding = list.and_then(|list| list.binding(&project.id));
            let linked = account.is_some_and(|account| account.bound(binding).contains(&scope));
            let member = Member {
                environment: id.clone(),
                connected: account.is_some(),
                usable: account
                    .is_some_and(|account| binding.is_none_or(|binding| account.owns(binding))),
                linked,
                project: project.clone(),
                toggle: account.map_or(Value::Null, |account| {
                    account.bind(&project.id, binding, scope, !linked)
                }),
            };
            let line = lines
                .entry(project.title.to_lowercase())
                .or_insert_with(|| Line { title: project.title.clone(), members: Vec::new() });
            line.members.push(member);
        }
    }
    lines
}

pub fn button(app: &App, chosen: &Chosen) -> El {
    let lines = lines(app, chosen);
    let count = lines.values().filter(|line| line.is_linked()).count();
    let label = if count == 0 {
        t(app, "Link a project", &[])
    } else {
        t(app, "{count} linked", &[("count", tr(app).count(count as i64).into())])
    };
    let trigger = Button::new(label)
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .lead(Icon::Link2)
        .chevron()
        .build(app);
    Popover::new("task-links")
        .label(t(app, "Linked projects", &[]))
        .padding(4.0)
        .width(288.0)
        .build(app, trigger, || list(app, &lines))
}

fn list(app: &App, lines: &BTreeMap<String, Line>) -> El {
    let c = &app.colors;
    let edit = &state(app).search;
    let needle = edit.text.trim().to_lowercase();
    let found: Vec<_> = lines.iter().filter(|(key, _)| key.contains(&needle)).collect();
    let search = search_input(edit, t(app, "Search projects", &[]), FieldSize::Sm)
        .on_edit(|app: &mut App| &mut change(app).search)
        .autofocus()
        .build(&app.kit)
        .key("task-link-search")
        .w_full();
    let none = found.is_empty().then(|| {
        let words = text(t(app, "No matches found.", &[])).font(font::ROW);
        row().w_full().py(16.0).justify_center().child(words.color(c.text_muted))
    });
    let rows = found.into_iter().map(|(key, line)| item(app, key, line));
    col()
        .w_full()
        .gap(4.0)
        .child(search)
        .children(none)
        .child(col().w_full().max_h(320.0).min_h(0.0).scroll(ScrollSpec::default()).children(rows))
}

fn item(app: &App, key: &str, line: &Line) -> El {
    let c = &app.colors;
    let link = !line.is_linked();
    let projects = line.members.iter().map(|member| (&member.environment, &*member.project));
    let name = text(line.title.clone()).font(font::ROW).color(c.text).truncate().shrink();
    let item = row()
        .key(format!("task-link {key}"))
        .w_full()
        .h(32.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(8.0)
        .role("checkbox")
        .label(line.title.clone())
        .checked(!link)
        .child(t3_images::group(app, &line.title, projects, 16.0))
        .child(row().grow(1.0).w(0.0).child(name));
    let item = if line.members.iter().all(|member| !member.connected) {
        let words = t(app, "not connected to Plane", &[]);
        item.child(text(words).font(font::SMALL).color(c.text_muted))
    } else if link {
        item
    } else {
        item.child(icon(Icon::Check, 14.0).color(c.accent).transition(motion::pop()))
    };
    if line.usable().next().is_none() {
        return item.opacity(0.5);
    }
    let binds = line.usable().filter(|member| member.linked != link);
    let binds: Vec<_> =
        binds.map(|member| (member.environment.clone(), member.toggle.clone())).collect();
    item.focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .hover_fill(c.hover())
        .on_press(move |app: &mut App, tx: &mut Tx| toggle(app, tx, &binds))
}

fn toggle(app: &mut App, tx: &mut Tx, binds: &[(EnvironmentId, Value)]) {
    // A bind is made from the bindings as last read, so one waits for the other to be read back.
    if state(app).linking > 0 {
        return;
    }
    change(app).linking = binds.len();
    for (environment, input) in binds {
        let from = environment.clone();
        app.call(
            environment,
            "issueTrackers.bindProject",
            input.clone(),
            move |app, tx, answer| {
                if let Err(error) = answer {
                    failed(app, tx, t(app, "The project could not be linked", &[]), &error);
                }
                read_server(app, &from, |app, _| change(app).linking -= 1);
            },
        );
    }
    tx.animated();
}
