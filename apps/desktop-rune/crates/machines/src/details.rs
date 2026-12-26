//! One machine in full: what is wrong and what to do about it, then its load, history and contents.

use std::collections::VecDeque;

use rune::{El, Tx, col, el, row, text};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, Route, intent::Navigate};
use t3_prefs::{now_ms, t, t_in, tr};
use t3_ui::{Button, ButtonKind, ButtonSize, Dialog, Icon, close, font, is_open, open};

use crate::fixes::{self, Fix};
use crate::health::{Level, Severity};
use crate::live::{Machine, Machines};
use crate::look::{level_color, level_icon, list_item, severity_color};
use crate::model::{CacheKind, Card, ProcessGroup, Scope, Slow};
use crate::state::{Entry, EntryKind};
use crate::{facts, load, words};

const DIALOG: &str = "machine-details";
const CONFIRM: &str = "machine-fix";

/// The machine whose details are open.
pub struct Details {
    key: String,
    /// Counts openings, so an answer to an earlier one is ignored.
    opened: u64,
    /// When the disk was last measured at the moment a new measure was asked for, on the machine's
    /// clock. While it is still the last one, the machine is measuring.
    scan_from: Option<Option<i64>>,
    fix: Option<Fix>,
    running: bool,
    error: Option<String>,
}

fn slow(entry: &Entry) -> Option<&Slow> {
    entry.snapshot().and(entry.card.as_ref()?.slow.as_ref())
}

fn scanned_at(entry: &Entry) -> Option<i64> {
    slow(entry)?.worktrees_scanned_at
}

/// The card that takes actions. A machine relayed through another server takes them only there,
/// and only an agent acts.
fn acting(entry: &Entry) -> Option<&Card> {
    let card = entry.card.as_deref().filter(|card| card.agent_version.is_some());
    card.filter(|_| entry.via.is_none() && entry.snapshot().is_some())
}

pub fn show(app: &mut App, tx: &mut Tx, key: &str) {
    let machines = app.get_mut::<Machines>();
    let opened = machines.details.as_ref().map_or(0, |details| details.opened) + 1;
    machines.details = Some(Details {
        key: key.to_owned(),
        opened,
        scan_from: None,
        fix: None,
        running: false,
        error: None,
    });
    open(app, tx, DIALOG);
    // The agent's own measures are hours apart.
    scan(app, tx);
}

/// Closes the details when their machine leaves the list.
pub fn follow_machine(app: &mut App, tx: &mut Tx) {
    let machines = app.get::<Machines>();
    let gone = machines.details.as_ref().is_some_and(|it| machines.machine(&it.key).is_none());
    if gone && is_open(app, DIALOG) {
        close(app, tx, CONFIRM);
        close(app, tx, DIALOG);
    }
}

fn scan(app: &mut App, tx: &mut Tx) {
    let machines = app.get::<Machines>();
    let Some(details) = &machines.details else { return };
    let Some(machine) = machines.machine(&details.key) else { return };
    let (entry, opened) = (&machine.entry, details.opened);
    let Some(card) = acting(entry) else { return };
    // Its last readings outlive a connection by a few seconds.
    if !app.environments.contains_key(&entry.environment) {
        return;
    }
    let payload = json!({ "id": card.id, "what": "worktrees" });
    let (environment, from) = (entry.environment.clone(), scanned_at(entry));
    if let Some(details) = &mut app.get_mut::<Machines>().details {
        details.scan_from = Some(from);
    }
    tx.animated();
    app.call(&environment, "machines.refresh", payload, move |app, _, result| {
        let details = app.get_mut::<Machines>().details.as_mut();
        if let Some(details) = details.filter(|it| it.opened == opened && result.is_err()) {
            details.scan_from = None;
        }
    });
}

fn ask(app: &mut App, tx: &mut Tx, fix: Fix) {
    if let Some(details) = &mut app.get_mut::<Machines>().details {
        details.fix = Some(fix);
        open(app, tx, CONFIRM);
    }
}

fn run(app: &mut App, tx: &mut Tx) {
    let machines = app.get::<Machines>();
    let Some(details) = machines.details.as_ref().filter(|it| !it.running) else { return };
    let Some(machine) = machines.machine(&details.key) else { return };
    let Some((card, fix)) = acting(&machine.entry).zip(details.fix.clone()) else {
        close(app, tx, CONFIRM);
        return;
    };
    let environment = machine.entry.environment.clone();
    let steps = Steps {
        is_connected: app.environments.contains_key(&environment),
        environment,
        id: card.id.clone(),
        opened: details.opened,
        left: fix.actions.into(),
        rescans: fix.rescans,
        succeeded: false,
        error: None,
    };
    if let Some(details) = &mut app.get_mut::<Machines>().details {
        details.running = true;
        details.error = None;
    }
    steps.next(app, tx);
}

/// A fix's actions, one after the other. A group's processes can exit on their own, so it only
/// failed when none of them succeeded.
struct Steps {
    environment: EnvironmentId,
    is_connected: bool,
    id: String,
    opened: u64,
    left: VecDeque<Value>,
    rescans: bool,
    succeeded: bool,
    error: Option<String>,
}

impl Steps {
    fn next(mut self, app: &mut App, tx: &mut Tx) {
        let action = self.left.pop_front().filter(|_| self.is_connected);
        let Some(action) = action else { return self.finish(app, tx) };
        let payload = json!({ "id": self.id, "action": action });
        let environment = self.environment.clone();
        app.call(&environment, "machines.action", payload, move |app, tx, result| {
            match result {
                Ok(_) => self.succeeded = true,
                Err(error) => self.error = self.error.or_else(|| Some(error.to_string())),
            }
            self.next(app, tx);
        });
    }

    fn finish(self, app: &mut App, tx: &mut Tx) {
        let failed = t!(app, "That did not work.");
        let machines = app.get_mut::<Machines>();
        let at = machines.details.as_ref().and_then(|it| machines.machine(&it.key));
        let at = at.map(|machine| scanned_at(&machine.entry));
        let details = machines.details.as_mut().filter(|it| it.opened == self.opened);
        let Some(details) = details else { return };
        details.running = false;
        if !self.succeeded {
            details.error = Some(self.error.filter(|it| !it.is_empty()).unwrap_or(failed));
        } else if self.rescans {
            // The agent measures again after a delete, so it shows as measuring until then.
            details.scan_from = at;
        }
        close(app, tx, CONFIRM);
    }
}

pub fn dialog(app: &App, window_width: f32) {
    let machines = app.get::<Machines>();
    let Some(details) = &machines.details else { return };
    let Some(machine) = machines.machine(&details.key) else { return };
    Dialog::new(DIALOG, machine.entry.label.clone())
        .width(576.0)
        .build(app, |dialog| dialog.child(View { app, machine, details, window_width }.content()));
    if is_open(app, DIALOG) {
        t3_settings_connections::link_dialog(app);
    }
    let Some(fix) = &details.fix else { return };
    let mut question =
        Dialog::new(CONFIRM, fix.title.clone()).alert().locked(details.running).width(420.0);
    if let Some(description) = &fix.description {
        question = question.description(description.clone());
    }
    question.build(app, |dialog| {
        dialog.cancel(t!(app, "Cancel")).action(
            Button::new(fix.label.clone())
                .key("machine-fix-run")
                .kind(ButtonKind::Danger)
                .disabled(details.running)
                .autofocus()
                .on_press(run),
        )
    });
}

struct View<'a> {
    app: &'a App,
    machine: &'a Machine,
    details: &'a Details,
    window_width: f32,
}

/// A row of a section. `action` is None where rows have no buttons at all, and holds None for a
/// row without one beside others that have one.
struct Row {
    key: String,
    name: String,
    tooltip: String,
    detail: Option<String>,
    value: String,
    severity: Option<Severity>,
    action: Option<Option<El>>,
}

impl View<'_> {
    fn content(&self) -> El {
        let (app, entry) = (self.app, &self.machine.entry);
        let health = &self.machine.health;
        let error = self.details.error.as_ref().map(|error| {
            text(error.clone())
                .font(font::BODY)
                .color(app.colors.error)
                .wrap_anywhere()
                .role("alert")
        });
        let mut content = col().w_full().gap(20.0).children(error).child(self.verdict());
        if entry.kind == EntryKind::Environment {
            content = content.child(self.links());
        }
        if let Some(snapshot) = entry.snapshot() {
            let columns = if self.window_width >= 640.0 { 2 } else { 1 };
            let title = t_in(app, "section title, how busy a computer is", "Load", &[]);
            content = content.child(section(app, title, None, load::rows(app, snapshot, health)));
            if let Some(charts) = load::history(app, snapshot, health, &entry.history, columns) {
                let title = t_in(app, "section title, charts of recent load", "Last hour", &[]);
                content = content.child(section(app, title, None, charts));
            }
        }
        let empty = Slow::default();
        let slow = slow(entry).unwrap_or(&empty);
        content
            .children(self.processes())
            .children(self.services(slow))
            .children(self.containers(slow))
            .children(self.dev_servers(slow))
            .children(self.worktrees(slow))
            .children(self.caches(slow))
            .children(facts::list(app, entry))
    }

    fn links(&self) -> El {
        let (app, entry) = (self.app, &self.machine.entry);
        let machines = app.get::<Machines>();
        let id = &entry.environment;
        let outgoing = t3_settings_connections::machine_links(app, id);
        let label =
            |words| text(words).font(font::ROW).color(app.colors.text_muted).wrap_anywhere();
        let mut links = col().key("machine-links").w_full().gap(6.0).items_start();
        if let Some(section) = outgoing {
            links = links.child(section);
        } else {
            for name in machines.linked_to(id) {
                links = links.child(label(t!(
                    app,
                    "Agents here can work on {machine}",
                    machine = name
                )));
            }
        }
        for name in machines.linked_from(id) {
            links =
                links.child(label(t!(app, "Agents on {machine} can work here", machine = name)));
        }
        let manage = Button::new(t!(app, "Manage environments"))
            .key("machine-manage")
            .size(ButtonSize::Sm)
            .ghost()
            .trail(Icon::ChevronRight)
            .on_press(|app, tx| {
                close(app, tx, DIALOG);
                app.emit(tx, Navigate(Route::Settings("connections")));
            });
        links.child(manage.build(app))
    }

    /// The button that starts a fix, where this person may and the machine can. `place` tells apart
    /// the buttons of a fix that is offered more than once.
    fn button(&self, place: &str, fix: Fix, kind: ButtonKind) -> Option<El> {
        let app = self.app;
        let entry = &self.machine.entry;
        acting(entry)?;
        if !app.get::<Machines>().grants(&entry.environment).operate {
            return None;
        }
        let label = format!("{}, {}", fix.label, fix.subject);
        let button = Button::new(fix.label.clone())
            .key(format!("{place}-{}", fix.key))
            .size(ButtonSize::Compact)
            .kind(kind)
            .on_press(move |app, tx| ask(app, tx, fix.clone()))
            .build(app)
            .label(label);
        Some(button)
    }

    /// What is wrong and what can be done about it, or that nothing is.
    fn verdict(&self) -> El {
        let (app, health) = (self.app, &self.machine.health);
        let c = &app.colors;
        let line = |key: String,
                    index: usize,
                    level: Level,
                    title: String,
                    detail: Option<&str>| {
            let words = col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text(title)
                        .font(font::BODY_MEDIUM)
                        .color(level_color(app, level, c.text))
                        .wrap_anywhere(),
                )
                .children(detail.map(|detail| {
                    text(detail.to_owned()).font(font::SMALL).color(c.text_muted).wrap_anywhere()
                }));

            move |fixes: Vec<El>| {
                let line = row()
                    .w_full()
                    .gap(10.0)
                    .items_start()
                    .child(level_icon(app, level, 16.0).mt(2.0))
                    .child(words.children(fixes));
                let line = if index == 0 {
                    line
                } else {
                    line.pt(12.0).border_sides([1.0, 0.0, 0.0, 0.0], c.hairline)
                };
                list_item(line, index).key(key)
            }
        };
        let list = col().w_full().gap(12.0);
        if health.problems.is_empty() {
            let (title, detail) = match &health.silence {
                None => (words::level(app, health.level), None),
                Some(silence) => (words::silence(app, silence), words::silence_detail(silence)),
            };
            return list.child(line("calm".into(), 0, health.level, title, detail)(Vec::new()));
        }
        list.children(health.problems.iter().enumerate().map(|(index, problem)| {
            let fixes = fixes::for_problem(app, problem, &self.machine.entry);
            let fixes =
                fixes.into_iter().filter_map(|fix| self.fix_row(&problem.key(), fix)).collect();
            let title = words::problem(app, problem);
            let detail = words::problem_detail(app, problem);
            line(problem.key(), index, problem.severity.into(), title, detail.as_deref())(fixes)
        }))
    }

    fn fix_row(&self, place: &str, fix: Fix) -> Option<El> {
        let c = &self.app.colors;
        let (key, subject, amount) = (fix.key.clone(), fix.subject.clone(), fix.amount.clone());
        let button = self.button(place, fix, ButtonKind::Outline)?;
        let subject = text(subject).font(font::SMALL).color(c.text).wrap_anywhere();
        let row = row()
            .key(key)
            .w_full()
            .gap(12.0)
            .items_center()
            .child(subject.grow(1.0).shrink().min_w(0.0))
            .children(amount.map(|amount| text(amount).font(font::SMALL).color(c.text_muted)))
            .child(button);
        Some(row)
    }

    fn ghost(&self, fix: Fix) -> Option<El> {
        self.button("row", fix, ButtonKind::Ghost)
    }

    /// Every process the machine lists, once each, busiest first.
    fn processes(&self) -> Option<El> {
        let app = self.app;
        let snapshot = self.machine.entry.snapshot()?;
        let mut groups: Vec<&ProcessGroup> = Vec::new();
        for group in snapshot.top_by_cpu.iter().chain(&snapshot.top_by_memory) {
            if !groups.iter().any(|known| known.name == group.name) {
                groups.push(group);
            }
        }
        let severity = |name: &str| {
            let problems = &self.machine.health.problems;
            let blamed = problems.iter().find(|it| it.culprit().is_some_and(|it| it.name == name));
            blamed.map(|problem| problem.severity)
        };
        let rows = groups.into_iter().map(|group| {
            let cpu = (group.cpu_cores * 100.0).round() as i64;
            Row {
                key: group.name.clone(),
                name: if group.count > 1 {
                    format!("{} ×{}", group.name, group.count)
                } else {
                    group.name.clone()
                },
                tooltip: group.name.clone(),
                detail: None,
                value: format!("{cpu}% · {}", words::bytes(app, group.memory_bytes)),
                severity: severity(&group.name),
                action: Some(if fixes::is_agent(&group.name) {
                    None
                } else {
                    self.ghost(fixes::end_process(app, group))
                }),
            }
        });
        self.section(t!(app, "Processes"), rows.collect())
    }

    fn services(&self, slow: &Slow) -> Option<El> {
        let app = self.app;
        let services = slow.services.as_ref()?;
        let is_watched = |unit: &&String| services.watched.iter().any(|it| it.unit == **unit);
        let failed = services.failed_units.iter().filter(|unit| !is_watched(unit));
        let failed = failed.map(|unit| Row {
            key: format!("failed:{unit}"),
            name: words::unit_name(unit).to_owned(),
            tooltip: unit.clone(),
            detail: None,
            value: words::state(app, "failed"),
            severity: Some(Severity::Warning),
            action: Some(None),
        });
        let watched = services.watched.iter().map(|service| Row {
            key: format!("{:?}:{}", service.scope, service.unit),
            name: words::unit_name(&service.unit).to_owned(),
            tooltip: service.unit.clone(),
            detail: None,
            value: words::state(app, &service.state),
            severity: service.is_down().then_some(Severity::Warning),
            action: Some(if service.scope == Scope::User {
                self.ghost(fixes::restart_service(app, &service.unit))
            } else {
                None
            }),
        });
        self.section(t!(app, "Services"), failed.chain(watched).collect())
    }

    fn containers(&self, slow: &Slow) -> Option<El> {
        let app = self.app;
        let rows = slow.containers.iter().flatten().map(|container| Row {
            key: container.name.clone(),
            name: container.name.clone(),
            tooltip: container.name.clone(),
            detail: None,
            value: words::state(app, &container.state),
            severity: (container.state == "restarting").then_some(Severity::Warning),
            action: None,
        });
        self.section(t!(app, "Containers"), rows.collect())
    }

    fn dev_servers(&self, slow: &Slow) -> Option<El> {
        let rows = slow.dev_servers.iter().flatten().map(|server| Row {
            key: server.url.clone(),
            name: server.name.clone(),
            tooltip: server.name.clone(),
            detail: None,
            value: server.url.clone(),
            severity: None,
            action: None,
        });
        self.section(t!(self.app, "Dev servers"), rows.collect())
    }

    fn worktrees(&self, slow: &Slow) -> Option<El> {
        let app = self.app;
        let c = &app.colors;
        let worktrees = slow.worktrees.as_deref().unwrap_or_default();
        let can_scan = acting(&self.machine.entry).is_some();
        if !can_scan && worktrees.is_empty() {
            return None;
        }
        let scanned_at = slow.worktrees_scanned_at;
        let scanning = self.details.scan_from == Some(scanned_at);
        let ago = |at| tr(app).ago(at, now_ms());
        let status = if scanning {
            Some(t!(app, "Measuring…"))
        } else {
            scanned_at.map(|at| t!(app, "Measured {time}", time = ago(at)))
        };
        let again = can_scan.then(|| {
            Button::icon(Icon::RefreshCw, t!(app, "Measure again"))
                .key("measure-again")
                .size(ButtonSize::Xs)
                .ghost()
                .disabled(scanning)
                .on_press(scan)
                .build(app)
        });
        let aside = row()
            .gap(6.0)
            .items_center()
            .children(status.map(|it| text(it).font(font::SMALL).color(c.text_muted)))
            .children(again);
        let rows = worktrees.iter().map(|worktree| Row {
            key: worktree.path.clone(),
            name: words::short_path(&worktree.path),
            tooltip: worktree.path.clone(),
            detail: Some(t!(app, "Changed {time}", time = ago(worktree.modified_at))),
            value: words::bytes(app, worktree.unique_bytes),
            severity: None,
            action: Some(self.ghost(fixes::delete_worktree(app, worktree))),
        });
        let list = if worktrees.is_empty() {
            let nothing = if scanned_at.is_none() {
                t!(app, "Not measured yet")
            } else {
                t!(app, "No worktrees")
            };
            row()
                .w_full()
                .py(8.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], c.hairline)
                .child(text(nothing).font(font::SMALL).color(c.text_muted))
        } else {
            self.rows(rows.collect())
        };
        Some(section(app, t!(app, "Worktrees"), Some(aside), list))
    }

    fn caches(&self, slow: &Slow) -> Option<El> {
        let app = self.app;
        let rows = slow.caches.iter().flatten().map(|cache| Row {
            key: cache.path.clone(),
            name: words::cache(app, cache),
            tooltip: cache.path.clone(),
            detail: None,
            value: words::bytes(app, cache.bytes),
            severity: None,
            action: Some(if cache.kind == CacheKind::CargoTarget {
                self.ghost(fixes::clean_build(app, cache))
            } else {
                None
            }),
        });
        self.section(t!(app, "Caches"), rows.collect())
    }

    fn section(&self, title: String, rows: Vec<Row>) -> Option<El> {
        (!rows.is_empty()).then(|| section(self.app, title, None, self.rows(rows)))
    }

    fn rows(&self, rows: Vec<Row>) -> El {
        let c = &self.app.colors;
        // Rows without a button leave room for one only where another row has it.
        let has_buttons = rows.iter().any(|row| matches!(row.action, Some(Some(_))));
        let rows = rows.into_iter().map(|line| {
            let name = col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(
                    text(line.name).font(font::SMALL).color(c.text).truncate().help(line.tooltip),
                )
                .children(
                    line.detail.map(|detail| {
                        text(detail).font(font::SMALL).color(c.text_muted).truncate()
                    }),
                );
            let (style, color) = match line.severity {
                Some(severity) => (font::SMALL_MEDIUM, severity_color(self.app, severity)),
                None => (font::SMALL, c.text),
            };
            let value = row()
                .max_w_frac(0.6)
                .gap(6.0)
                .items_center()
                .justify_end()
                .children(line.severity.map(|it| level_icon(self.app, it.into(), 14.0)))
                .child(
                    text(line.value)
                        .font(style.features("'tnum' 1"))
                        .color(color)
                        .wrap_anywhere()
                        .shrink(),
                );
            let action = has_buttons
                .then(|| row().min_w(64.0).justify_end().children(line.action.flatten()));
            row()
                .key(line.key)
                .w_full()
                .min_h(32.0)
                .py(4.0)
                .gap(12.0)
                .items_center()
                .border_sides([1.0, 0.0, 0.0, 0.0], c.hairline)
                .child(name)
                .child(value)
                .children(action)
                .transition(t3_ui::motion::rise())
        });
        col().w_full().children(rows)
    }
}

fn section(app: &App, title: String, aside: Option<El>, content: El) -> El {
    col()
        .key(title.clone())
        .w_full()
        .gap(8.0)
        .child(
            row()
                .w_full()
                .min_h(28.0)
                .gap(8.0)
                .items_center()
                .child(text(title).font(font::BODY_MEDIUM).color(app.colors.text).role("heading"))
                .child(el().grow(1.0))
                .children(aside),
        )
        .child(content)
}
