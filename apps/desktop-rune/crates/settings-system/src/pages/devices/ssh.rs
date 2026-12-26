//! A machine reached over SSH: its form, and trying the connection from every server.

use std::collections::{HashMap, HashSet};

use rune::{El, TextEdit, Tx, col, row, text};
use serde::Deserialize;
use serde_json::json;
use t3_core::{App, EnvironmentId};
use t3_prefs::{t, t_in};
use t3_settings_general::scope;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Dialog, FieldSize, Icon, Toast, collapsible, font, icon, input,
    labelled, text_button, toast,
};

use super::model::{self, Availability, GONE, Host, Ssh};
use super::sources::{hosts, write};
use super::{Editing, beside, devices, devices_mut, note, offline, wrong};
use crate::pages::scoped::Scoped;
use crate::pages::words;

pub const DIALOG: &str = "device-host-editor";

pub struct Draft {
    host: Ssh,
    original: Option<Ssh>,
    /// Saves only to these servers, for a machine the servers disagree about.
    only: Option<Vec<EnvironmentId>>,
    label: TextEdit,
    target: TextEdit,
    identity: TextEdit,
    port: TextEdit,
    options: bool,
    /// What the person chose; until then the results open when one failed.
    results: Option<bool>,
}

#[derive(Clone)]
enum Check {
    Pending,
    Local,
    Connected(Vec<Availability>),
    Failed(String),
}

#[derive(Default)]
pub struct Checks {
    /// By what connects: another address or key needs another check.
    found: HashMap<String, Vec<(EnvironmentId, String, Check)>>,
    /// Machines whose result is announced when the last server answers.
    announced: HashSet<String>,
    /// Failures opened to read, by server.
    unfolded: HashSet<EnvironmentId>,
}

impl Draft {
    fn read(&self) -> Ssh {
        let given = |edit: &TextEdit| Some(edit.text.trim().to_owned()).filter(|it| !it.is_empty());
        Ssh {
            label: self.label.text.trim().to_owned(),
            target: self.target.text.trim().to_owned(),
            identity_file: given(&self.identity),
            port: self.port.text.trim().parse().ok(),
            ..self.host.clone()
        }
    }

    fn can_connect(&self) -> bool {
        let port = self.port.text.trim();
        let port_fits = port.is_empty() || port.parse::<u16>().is_ok_and(|port| port > 0);
        port_fits && self.read().has_target()
    }
}

fn draft(app: &App) -> Option<&Draft> {
    match &devices(app).editing {
        Some(Editing::Ssh(draft)) => Some(draft),
        _ => None,
    }
}

fn draft_mut(app: &mut App) -> Option<&mut Draft> {
    match &mut devices_mut(app).editing {
        Some(Editing::Ssh(draft)) => Some(draft),
        _ => None,
    }
}

pub fn open(app: &mut App, tx: &mut Tx, saved: Option<Ssh>, only: Option<Vec<EnvironmentId>>) {
    let host = saved.clone().unwrap_or_else(|| Ssh::new(t3_store::new_id().to_string()));
    let port = host.port.map(|port| port.to_string()).unwrap_or_default();
    let draft = Draft {
        label: TextEdit::new(&*host.label),
        target: TextEdit::new(&*host.target),
        identity: TextEdit::new(host.identity_file.as_deref().unwrap_or_default()),
        port: TextEdit::new(port),
        options: host.port.is_some() || host.identity_file.is_some(),
        results: None,
        host,
        original: saved,
        only,
    };
    devices_mut(app).editing = Some(Editing::Ssh(Box::new(draft)));
    t3_ui::open(app, tx, DIALOG);
}

/// The servers an edit reaches.
fn reached(app: &App, only: Option<&[EnvironmentId]>) -> Vec<EnvironmentId> {
    let mut all = Scoped::new(app).environments();
    all.retain(|id| only.is_none_or(|only| only.contains(id)));
    all
}

fn is_gone(app: &App, draft: &Draft) -> bool {
    let Some(original) = &draft.original else { return false };
    let lists = reached(app, draft.only.as_deref());
    let lists: Vec<Vec<Ssh>> = lists.iter().map(|id| hosts(app, id)).collect();
    model::is_gone(&lists, original)
}

fn save(app: &mut App, tx: &mut Tx) {
    let Some(draft) = draft(app) else { return };
    let host = draft.read();
    if !can_save(app, draft) {
        return;
    }
    let original = draft.original.clone();
    let mut lists = Vec::new();
    for environment in reached(app, draft.only.as_deref()) {
        match model::update_ssh(hosts(app, &environment), &host, original.as_ref()) {
            Ok(list) => lists.push((environment, list)),
            Err(why) => return refused(app, tx, why),
        }
    }
    write(app, tx, lists, "Device host not saved everywhere");
}

pub fn remove(app: &mut App, tx: &mut Tx, host: &Ssh, holders: &[EnvironmentId]) {
    let mut lists = Vec::new();
    for environment in reached(app, Some(holders)) {
        match model::remove_ssh(hosts(app, &environment), host) {
            Ok(list) => lists.push((environment, list)),
            Err(why) => return refused(app, tx, why),
        }
    }
    write(app, tx, lists, "Device host not removed everywhere");
}

fn refused(app: &mut App, tx: &mut Tx, why: &str) {
    let title = t(app, "Device host not saved", &[]);
    let why = t(app, why, &[]);
    toast(app, tx, Toast::error(title).description(why));
}

fn can_save(app: &App, draft: &Draft) -> bool {
    let host = draft.read();
    let idle = devices(app).batch.is_none() && !is_testing(app, &host);
    idle && draft.can_connect() && !host.label.is_empty() && !is_gone(app, draft)
}

pub fn is_testing(app: &App, host: &Ssh) -> bool {
    let found = devices(app).checks.found.get(&host.connection());
    found.is_some_and(|all| all.iter().any(|(.., check)| matches!(check, Check::Pending)))
}

/// Every chosen server tries to reach the machine. `announce` tells the outcome in a toast.
pub fn test(app: &mut App, tx: &mut Tx, host: &Ssh, announce: bool) {
    if is_testing(app, host) {
        return;
    }
    let key = host.connection();
    let lost = t(app, "Environment disconnected", &[]);
    let connected = Scoped::new(app).environments();
    let mut found: Vec<_> = connected
        .iter()
        .map(|id| (id.clone(), scope::environment_label(app, id), Check::Pending))
        .collect();
    let gone = offline(app).into_iter();
    found.extend(gone.map(|(id, name)| (id, name, Check::Failed(lost.clone()))));
    let checks = &mut devices_mut(app).checks;
    checks.found.insert(key.clone(), found);
    checks.unfolded.clear();
    if announce {
        checks.announced.insert(key.clone());
    }
    tx.animated();
    // The server wants a name even while the field is empty.
    let mut asked = host.clone();
    if asked.label.is_empty() {
        asked.label.clone_from(&asked.target);
    }
    for environment in connected {
        let (key, from, name) = (key.clone(), environment.clone(), asked.label.clone());
        app.call(&environment, "device.testHost", json!(asked), move |app, tx, result| {
            let check = match result.map(Host::deserialize) {
                Ok(Ok(host)) if host.kind == "local" => Check::Local,
                Ok(Ok(host)) => Check::Connected(host.platforms),
                Ok(Err(error)) => Check::Failed(error.to_string()),
                Err(error) => Check::Failed(words::why(app, &error)),
            };
            let checks = &mut devices_mut(app).checks;
            let Some(all) = checks.found.get_mut(&key) else { return };
            if let Some(mine) = all.iter_mut().find(|(id, ..)| *id == from) {
                mine.2 = check;
            }
            let over = !all.iter().any(|(.., check)| matches!(check, Check::Pending));
            if over && checks.announced.remove(&key) {
                announce_result(app, tx, &key, &name);
            }
            tx.animated();
        });
    }
}

fn announce_result(app: &mut App, tx: &mut Tx, key: &str, name: &str) {
    let Some(all) = devices(app).checks.found.get(key) else { return };
    let failed: Vec<String> = all
        .iter()
        .filter_map(|(_, server, check)| match check {
            Check::Failed(why) => Some(format!("{server}: {why}")),
            _ => None,
        })
        .collect();
    let said = if failed.is_empty() {
        let title = t(app, "{host}: connection checks passed", &[("host", name.into())]);
        let about = "Connected or already available locally on each selected environment.";
        Toast::success(title).description(t(app, about, &[]))
    } else {
        let args =
            [("host", name.into()), ("count", failed.len().into()), ("total", all.len().into())];
        let title = t(app, "{host}: {count} of {total} environments failed", &args);
        Toast::error(title).description(failed.join("\n"))
    };
    toast(app, tx, said);
}

pub fn dialog(app: &App) {
    let Some(draft) = draft(app) else { return };
    let busy = devices(app).batch.is_some();
    let new = draft.original.is_none();
    let title = if new { "Add device host" } else { "Edit device host" };
    let from = Scoped::new(app).environments();
    let from = match &from[..] {
        [one] => {
            let name = scope::environment_label(app, one);
            t(app, "Connect from {environment}.", &[("environment", name.into())])
        }
        several => t(
            app,
            "{count, plural, other {Connect from {count} selected environments.}}",
            &[("count", several.len().into())],
        ),
    };
    let about = format!("{from} {}", t(app, "Hosts on the same machine are skipped.", &[]));
    let field =
        |label: &str, edit: &TextEdit, hint: String, pick: fn(&mut Draft) -> &mut TextEdit| {
            let label = t(app, label, &[]);
            let field = input(edit, label.clone(), FieldSize::Md)
                .placeholder(hint)
                .disabled(busy)
                .on_edit_opt(move |app: &mut App| draft_mut(app).map(pick))
                .on_submit(save);
            (label, field)
        };
    let (label, name) = field("Name", &draft.label, "Mac mini".into(), |draft| &mut draft.label);
    let name = labelled(app, label, name.autofocus().build(&app.kit), None);
    let hint = t(app, "user@host or SSH alias", &[]);
    let (label, target) = field("SSH target", &draft.target, hint, |draft| &mut draft.target);
    let target = labelled(app, label, target.build(&app.kit), None);

    let hint = t(app, "SSH config default", &[]);
    let (label, file) = field("Identity file", &draft.identity, hint, |it| &mut it.identity);
    let file = labelled(app, label, file.build(&app.kit), None);
    let hint = t_in(app, "uses the default SSH port", "Default", &[]);
    let (label, port) = field("Port", &draft.port, hint, |draft| &mut draft.port);
    let port = labelled(app, label, port.build(&app.kit), None);
    let options = col()
        .w_full()
        .gap(8.0)
        .pt(8.0)
        .child(beside([file, port]))
        .child(note(app, "Optional. Resolved separately on each environment."));
    let label = t(app, "SSH options", &[]);
    let options =
        collapsible(app, "device-ssh-options", &label, draft.options, None, options, |app, _| {
            if let Some(draft) = draft_mut(app) {
                draft.options = !draft.options;
            }
        });

    let gone = is_gone(app, draft).then(|| wrong(app, t(app, GONE, &[])));
    let save_button = Button::new(t(app, "Save host", &[]))
        .key("device-host-save")
        .primary()
        .busy(busy)
        .disabled(!can_save(app, draft))
        .on_press(save);
    Dialog::new(DIALOG, t(app, title, &[]))
        .description(about)
        .width(480.0)
        .locked(busy)
        .on_close(|app, _| devices_mut(app).editing = None)
        .build(app, |dialog| {
            dialog
                .child(
                    col()
                        .w_full()
                        .gap(16.0)
                        .child(name)
                        .child(target)
                        .child(options)
                        .child(results(app, draft, busy))
                        .children(gone),
                )
                .cancel(t(app, "Cancel", &[]))
                .action(save_button)
        });
}

fn results(app: &App, draft: &Draft, busy: bool) -> El {
    let c = &app.colors;
    let host = draft.read();
    let found = devices(app).checks.found.get(&host.connection());
    let testing = is_testing(app, &host);
    let is_failed = |check: &Check| matches!(check, Check::Failed(_));
    let failed = found.map_or(0, |all| all.iter().filter(|(.., it)| is_failed(it)).count());
    let summary = match found {
        None => t(app, "Check access before saving", &[]),
        Some(_) if testing => t(app, "Checking environments…", &[]),
        Some(all) if failed > 0 => {
            let args = [("failed", failed.into()), ("total", all.len().into())];
            t(app, "{failed} of {total} failed", &args)
        }
        Some(_) => t(app, "Connection checks passed", &[]),
    };
    let several = found.is_some_and(|all| all.len() > 1);
    let open = !several || draft.results.unwrap_or(failed > 0);
    let said = if several {
        text_button(app, "device-checks-fold", summary, move |app, tx| {
            if let Some(draft) = draft_mut(app) {
                draft.results = Some(!open);
            }
            tx.animated();
        })
        .expanded(open)
    } else {
        text(summary).font(font::SMALL).color(c.text_muted).wrap()
    };
    let words = if testing { "Checking…" } else { "Test connection" };
    let try_it = Button::new(t(app, words, &[]))
        .key("device-host-test")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .disabled(busy || testing || !draft.can_connect())
        .on_press(|app, tx| {
            if let Some(host) = self::draft(app).map(Draft::read) {
                test(app, tx, &host, false);
            }
        });
    let line = row()
        .w_full()
        .gap(12.0)
        .items_center()
        .child(row().grow(1.0).w(0.0).role("status").child(said))
        .child(try_it.build(app));
    let mut card = t3_ui::settings_card(app).padding(12.0).gap(10.0).child(line);
    if let Some(all) = found.filter(|_| open) {
        for (id, name, check) in all {
            card = card.child(result(app, id, name, check));
        }
    }
    card
}

fn result(app: &App, id: &EnvironmentId, name: &str, check: &Check) -> El {
    let c = &app.colors;
    let (mark, ink, words) = match check {
        Check::Pending => (Icon::Ellipsis, c.text_faint, t(app, "Checking…", &[])),
        Check::Local => (Icon::Monitor, c.text_muted, t(app, "Already available locally", &[])),
        Check::Connected(_) => (Icon::Check, c.success, t(app, "Connected", &[])),
        Check::Failed(_) => (Icon::X, c.error, t_in(app, "connection check status", "Failed", &[])),
    };
    let state = row()
        .gap(4.0)
        .items_center()
        .child(icon(mark, 14.0).color(ink))
        .child(text(words).font(font::SMALL).color(ink));
    let line = row()
        .w_full()
        .gap(12.0)
        .items_center()
        .child(text(name).font(font::SMALL_MEDIUM).color(c.text).truncate().grow(1.0).w(0.0))
        .child(state);
    let below = match check {
        Check::Connected(platforms) => {
            let one = |it: &Availability| {
                let words =
                    if it.available { "{platform} available" } else { "{platform} unavailable" };
                let words = t(app, words, &[("platform", it.platform.label().into())]);
                let mark = if it.available { Icon::Check } else { Icon::Minus };
                let line = row()
                    .gap(4.0)
                    .items_center()
                    .child(icon(mark, 12.0).color(c.text_muted))
                    .child(text(words).font(font::SMALL).color(c.text_muted));
                match &it.reason {
                    Some(reason) => line.focusable(true).help(reason.clone()),
                    None => line,
                }
            };
            Some(row().gap(12.0).flex_wrap().children(platforms.iter().map(one)))
        }
        Check::Failed(why) => {
            let open = devices(app).checks.unfolded.contains(id);
            let of = id.clone();
            let show = text_button(
                app,
                format!("device-check-{id}"),
                t(app, "Show error", &[]),
                move |app, tx| {
                    let unfolded = &mut devices_mut(app).checks.unfolded;
                    if !unfolded.remove(&of) {
                        unfolded.insert(of.clone());
                    }
                    tx.animated();
                },
            );
            let why = open.then(|| {
                let words = text(why.clone()).font(font::SMALL).color(c.error);
                words.wrap().w_full().selectable(true)
            });
            Some(col().w_full().gap(4.0).items_start().child(show.expanded(open)).children(why))
        }
        _ => None,
    };
    col().w_full().gap(4.0).child(line).children(below)
}
