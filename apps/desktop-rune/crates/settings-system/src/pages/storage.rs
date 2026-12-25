//! Clean-up of captures and logs, the run on demand, and what the last run did.

use std::collections::HashMap;

use rune::{El, col, row, text};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::server::{self, ServerSettings, WorktreeCleanup, WorktreeRules};
use t3_prefs::{now_ms, parse_time, t, tr};
use t3_rpc::{StreamEvent, Subscription};
use t3_settings_general::scope;
use t3_ui::{Button, ButtonKind, ButtonSize, SettingsRow, SettingsSection, Toast, font, toast};

use super::controls::folded;
use super::retention::{Opening, retention};
use super::scoped::Scoped;
use super::{database, on_open, words};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    kind: String,
    outcome: String,
    reason: String,
    path: Option<String>,
    project_path: Option<String>,
    thread_id: Option<String>,
    thread_title: Option<String>,
    bytes: Option<f64>,
    files: Option<i64>,
}

#[derive(Deserialize)]
pub struct Counts {
    removed: i64,
    kept: i64,
    failed: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    finished_at: String,
    entries: Vec<Entry>,
    counts: Counts,
    omitted_count: i64,
    #[serde(default)]
    bytes_freed: f64,
}

enum Last {
    Loading,
    Failed,
    Known(Option<Report>),
}

#[derive(Default)]
struct Storage {
    reports: HashMap<EnvironmentId, (Last, Option<Subscription>)>,
    running: usize,
}

pub fn register(app: &mut App) {
    app.insert(Storage::default());
    app.insert(Opening::default());
    database::register(app);
}

fn follow(app: &mut App, environments: &[EnvironmentId]) {
    app.get_mut::<Storage>().reports.clear();
    for environment in environments {
        let owner = environment.clone();
        let subscription = app.subscribe(
            environment,
            "server.getStorageCleanupReport",
            json!({}),
            move |app, _, event| {
                let Some((last, _)) = app.get_mut::<Storage>().reports.get_mut(&owner) else {
                    return;
                };
                match event {
                    StreamEvent::Values(mut values) => {
                        let Some(value) = values.pop() else { return };
                        *last = serde_json::from_value(value).map_or(Last::Failed, Last::Known);
                    }
                    StreamEvent::End(Err(_)) if matches!(last, Last::Loading) => {
                        *last = Last::Failed
                    }
                    StreamEvent::End(_) => {}
                }
            },
        );
        let reports = &mut app.get_mut::<Storage>().reports;
        reports.insert(environment.clone(), (Last::Loading, subscription));
    }
}

fn run(app: &mut App, environments: &[EnvironmentId]) {
    if app.get::<Storage>().running > 0 {
        return;
    }
    app.get_mut::<Storage>().running = environments.len();
    for environment in environments {
        let label = scope::environment_label(app, environment);
        app.call(environment, "server.runStorageCleanup", json!({}), move |app, tx, answer| {
            app.get_mut::<Storage>().running -= 1;
            let name = |app: &App, source| t(app, source, &[("label", label.clone().into())]);
            let (title, why) = match answer {
                Ok(report) => {
                    let failed = report["entries"].as_array().and_then(|entries| {
                        entries.iter().find(|entry| entry["outcome"] == "failed")
                    });
                    let Some(failed) = failed else { return };
                    let why = failed["reason"].as_str().unwrap_or_default().to_owned();
                    (name(app, "Cleanup failed on {label}"), why)
                }
                Err(error) => {
                    (name(app, "Could not run cleanup on {label}"), words::why(app, &error))
                }
            };
            toast(app, tx, Toast::error(title).description(why));
        });
    }
}

/// Whether any clean-up rule is on, for the server or one of its projects.
fn has_rules(settings: &ServerSettings) -> bool {
    let enabled = |rules: &WorktreeRules| {
        rules.worktree_after_days.is_some()
            || rules.worktree_settled_after_days.is_some()
            || rules.worktree_on_merge
            || rules.worktree_on_delete
            || rules.worktree_unchanged
    };
    let own = |project: &serde_json::Map<String, Value>| {
        let cleanup = project.get("worktreeCleanup").cloned();
        match cleanup.and_then(|value| serde_json::from_value(value).ok()) {
            Some(WorktreeCleanup::Custom { rules }) => enabled(&rules),
            _ => false,
        }
    };
    let cleanup = &settings.storage_cleanup;
    cleanup.browser_artifacts_after_days.is_some()
        || cleanup.logs_after_days.is_some()
        || enabled(&cleanup.worktrees)
        || settings.project_settings_overrides.values().any(own)
}

pub fn sections(app: &App, scoped: &Scoped) -> Vec<El> {
    if scoped.in_project() || scoped.targets.is_empty() {
        return Vec::new();
    }
    let environments = scoped.environments();
    let can = |capability: &str| -> Vec<EnvironmentId> {
        let able = |id: &&EnvironmentId| server::capability(app, id, capability);
        environments.iter().filter(able).cloned().collect()
    };
    let mut sections = Vec::new();
    if scoped.all_can(app, "storageCleanup") {
        sections.push(retained(app, scoped));
        let runnable = can("storageCleanupRun");
        if !runnable.is_empty() {
            sections.push(cleanup(app, runnable));
        }
    } else {
        let title = t(app, "Artifacts and logs", &[]);
        sections.push(SettingsSection::new(title).plain().row(unsupported(app)).build(app));
    }
    sections.extend(database::section(app, can("databaseStorage")));
    sections
}

pub fn unsupported(app: &App) -> El {
    let words = "Update the selected environments to use storage cleanup, or choose a machine that supports it.";
    t3_ui::notice(app, t3_ui::Tone::Neutral, t(app, words, &[]), None)
}

fn retained(app: &App, scoped: &Scoped) -> El {
    type Pick = fn(&mut ServerSettings) -> &mut Option<f64>;
    let rule = |key: &str, title: &str, about: &str, wire: &str, pick: Pick| {
        let title = t(app, title, &[]);
        let shown = scoped.shown(app, |settings| *pick(&mut settings.clone()));
        let change = scoped.clone();
        let control = retention(app, key, &title, shown.value, 1.0, move |app, days, tx| {
            change.update(app, tx, |settings| *pick(settings) = days);
        });
        let mixed =
            shown.mixed.then(|| words::faint(app, t(app, "Mixed across selected machines", &[])));
        let row = SettingsRow::new(key, title)
            .description(t(app, about, &[]))
            .locked(scoped.locked(app, wire))
            .control(control);
        match mixed {
            Some(mixed) => row.status(mixed).build(app),
            None => row.build(app),
        }
    };
    SettingsSection::new(t(app, "Artifacts and logs", &[]))
        .row(rule(
            "storage-artifacts",
            "Delete old browser artifacts",
            "Delete saved browser captures after this many days. Older capture links will no longer open.",
            "storageCleanup.browserArtifactsAfterDays",
            |settings| &mut settings.storage_cleanup.browser_artifacts_after_days,
        ))
        .row(rule(
            "storage-logs",
            "Delete old rotated logs",
            "Delete inactive rotated log files after this many days. Current logs are kept.",
            "storageCleanup.logsAfterDays",
            |settings| &mut settings.storage_cleanup.logs_after_days,
        ))
        .build(app)
}

fn cleanup(app: &App, environments: Vec<EnvironmentId>) -> El {
    let c = &app.colors;
    let storage = app.get::<Storage>();
    let rules = environments.iter().any(|id| has_rules(server::settings(app, id)));
    let several = environments.len() > 1;
    let mut about = col().w_full().gap(2.0);
    let mut reports = Vec::new();
    for id in &environments {
        let label = scope::environment_label(app, id);
        let line = match storage.reports.get(id).map(|(last, _)| last) {
            Some(Last::Known(Some(report))) => {
                reports.push((label.clone(), report));
                last_run(app, report)
            }
            Some(Last::Known(None)) => t(app, "Cleanup hasn't run yet.", &[]),
            Some(Last::Failed) => t(app, "Could not load the last run.", &[]),
            Some(Last::Loading) | None => t(app, "Loading last run…", &[]),
        };
        let line = if several { format!("{label}: {line}") } else { line };
        about = about.child(text(line).font(font::SMALL).color(c.text_muted).wrap());
    }
    if !rules {
        let turn_on = t(app, "Turn on a cleanup rule to use this.", &[]);
        about = col().child(text(turn_on).font(font::SMALL).color(c.text_muted).wrap());
    }
    let running = storage.running > 0;
    let targets = environments.clone();
    let delete = Button::new(t(app, if running { "Deleting…" } else { "Delete now" }, &[]))
        .key("storage-delete-now-button")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .disabled(running || !rules)
        .on_press(move |app, _| run(app, &targets));
    let row = SettingsRow::new("storage-delete-now", t(app, "Delete now", &[]))
        .status(about)
        .control(delete.build(app))
        .build(app);
    let key: String = environments.iter().map(|id| format!("{id},")).collect();
    let open = on_open(format!("storage:{key}"), move |app, _| follow(app, &environments));
    let mut section = SettingsSection::new(t(app, "Cleanup", &[])).row(row.child(open));
    if !reports.is_empty() {
        let counts: Vec<(String, String)> =
            reports.iter().map(|(label, report)| (label.clone(), counted(app, report))).collect();
        let summary = match &counts[..] {
            [(_, only)] if !several => only.clone(),
            [(_, first), ..] if several && counts.iter().all(|(_, other)| other == first) => {
                t(app, "{counts} on every machine", &[("counts", first.clone().into())])
            }
            _ => {
                let each = counts.iter().map(|(label, counts)| format!("{label}: {counts}"));
                each.collect::<Vec<_>>().join(" · ")
            }
        };
        let title = t(app, "Last run", &[]);
        section = section.row(folded(app, "storage-last-run", title, Some(summary), &[], || {
            let each = reports.iter().map(|(label, report)| results(app, label, report));
            col().w_full().pb(6.0).children(each)
        }));
    }
    section.build(app)
}

fn counted(app: &App, report: &Report) -> String {
    let Counts { removed, kept, failed } = report.counts;
    let source = match failed {
        0 => "{removed} removed, {kept} kept",
        _ => "{removed} removed, {kept} kept, {failed} failed",
    };
    t(app, source, &[("removed", removed.into()), ("kept", kept.into()), ("failed", failed.into())])
}

fn last_run(app: &App, report: &Report) -> String {
    let at = parse_time(&report.finished_at).unwrap_or_default();
    let failed = report.counts.failed;
    let source = match failed {
        0 => "Last run {when}. {bytes} recovered.",
        _ => {
            "{count, plural, one {Last run {when}. {bytes} recovered. {count} item couldn't be removed.} other {Last run {when}. {bytes} recovered. {count} items couldn't be removed.}}"
        }
    };
    let when = tr(app).ago(at, now_ms());
    let bytes = words::bytes(app, report.bytes_freed);
    t(app, source, &[("when", when.into()), ("bytes", bytes.into()), ("count", failed.into())])
}

fn results(app: &App, label: &str, report: &Report) -> El {
    let c = &app.colors;
    let note =
        |line: String| text(line).px(16.0).py(8.0).font(font::SMALL).color(c.text_muted).wrap();
    if report.entries.is_empty() && report.omitted_count == 0 {
        let none = "{environment}: Nothing needed cleanup.";
        return note(t(app, none, &[("environment", label.into())]));
    }
    let rows = report.entries.iter().enumerate().map(|(at, entry)| result(app, label, at, entry));
    let more = (report.omitted_count > 0).then(|| {
        let source = "{count, plural, one {{environment}: {count} more result.} other {{environment}: {count} more results.}}";
        let count = report.omitted_count.into();
        note(t(app, source, &[("count", count), ("environment", label.into())]))
    });
    col().w_full().children(rows).children(more)
}

fn result(app: &App, environment: &str, at: usize, entry: &Entry) -> El {
    let c = &app.colors;
    let path = entry.path.as_deref();
    let name = match entry.kind.as_str() {
        "worktree" => path
            .map(|path| match entry.thread_id {
                Some(_) => path.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or(path),
                None => path,
            })
            .map_or_else(|| t(app, "Worktrees", &[]), str::to_owned),
        "logs" => t(app, "Rotated logs", &[]),
        _ => t(app, "Browser artifacts", &[]),
    };
    let detail = |label: &str, value: &str, mono: bool| {
        let style = if mono { font::MONO } else { font::SMALL };
        row()
            .w_full()
            .gap(8.0)
            .child(text(t(app, label, &[])).font(font::SMALL).color(c.text_faint).w(56.0))
            .child(text(value).font(style).color(c.text_muted).wrap().shrink())
    };
    let words = col()
        .grow(1.0)
        .shrink()
        .gap(3.0)
        .child(text(name).font(font::BODY_MEDIUM).color(c.text).wrap())
        .child(
            text(entry.reason.clone())
                .font(font::SMALL)
                .color(if entry.outcome == "failed" { c.error } else { c.text_muted })
                .wrap(),
        )
        .child(detail("Machine", environment, false))
        .children(entry.project_path.as_deref().map(|path| detail("Project", path, true)))
        .children(path.map(|path| detail("Folder", path, true)))
        .children(entry.thread_title.as_deref().map(|title| detail("Thread", title, false)));
    let counts = entry.outcome == "removed" || entry.outcome == "kept" && entry.bytes.is_some();
    let size = counts.then(|| {
        let files = entry.files.filter(|_| entry.kind != "worktree").map(|files| {
            t(
                app,
                "{count, plural, one {{count} file} other {{count} files}}",
                &[("count", files.into())],
            )
        });
        let bytes = entry.bytes.map(|bytes| words::bytes(app, bytes));
        let parts: Vec<String> = files.into_iter().chain(bytes).collect();
        text(parts.join(" · ")).font(font::SMALL).color(c.text_muted).nowrap()
    });
    row()
        .key(format!("cleanup-{environment}-{at}"))
        .w_full()
        .px(16.0)
        .py(8.0)
        .gap(16.0)
        .child(words)
        .children(size)
}
