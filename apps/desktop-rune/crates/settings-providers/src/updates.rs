//! Checking providers again and installing newer versions of them.

use std::collections::{HashMap, HashSet};

use rune::{El, Tx, col, el, row, text};
use rune_kit::Placement;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::server::{self, ServerProvider};
use t3_prefs::{now_ms, parse_time, t, tr};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, Popover, Toast, copy_button, font, icon, toast};

use crate::instances::{Target, driver_label};
use crate::status::{Advisory, UpdateState, advisory, update_state};

#[derive(Default)]
pub struct Updates {
    /// Asked for, not answered yet.
    running: HashSet<Target>,
    refreshing: HashSet<EnvironmentId>,
    /// When a person last asked for a check that the server answered.
    refreshed: HashMap<EnvironmentId, i64>,
    all: Option<Batch>,
}

/// One press on "Update all".
struct Batch {
    waiting: usize,
    updated: HashSet<String>,
    notes: Vec<String>,
    failures: Vec<String>,
}

pub fn refresh(app: &mut App, env: &EnvironmentId) {
    if !app.get_mut::<Updates>().refreshing.insert(env.clone()) {
        return;
    }
    let asked = env.clone();
    let payload = json!({ "refreshModels": true, "reloadSecrets": true });
    app.call(env, "server.refreshProviders", payload, move |app, tx, reply| {
        let updates = app.get_mut::<Updates>();
        updates.refreshing.remove(&asked);
        if let Err(error) = reply {
            toast(
                app,
                tx,
                Toast::error(t!(app, "Could not refresh providers")).description(error.to_string()),
            );
        } else {
            updates.refreshed.insert(asked, now_ms());
        }
    });
}

pub fn forget(app: &mut App, env: &EnvironmentId) {
    let updates = app.get_mut::<Updates>();
    updates.refreshing.remove(env);
    updates.running.retain(|target| target.env != *env);
}

/// When the providers of an environment were last looked at.
pub fn checked_at(app: &App, env: &str) -> Option<i64> {
    let reported = server::providers(app, env).iter().filter_map(|p| parse_time(&p.checked_at));
    reported.chain(app.get::<Updates>().refreshed.get(env).copied()).max()
}

pub fn refresh_button(app: &App, env: &EnvironmentId) -> El {
    let refreshing = app.get::<Updates>().refreshing.contains(env);
    let tip = t!(app, "Refresh provider status");
    let label = if refreshing {
        t!(app, "Checking…")
    } else if let Some(at) = checked_at(app, env) {
        t!(app, "Checked {time}", time = tr(app).ago(at, now_ms()))
    } else {
        tip.clone()
    };
    let to = env.clone();
    Button::new(label)
        .key("providers-refresh")
        .size(ButtonSize::Xs)
        .kind(ButtonKind::GhostMuted)
        .lead(Icon::RefreshCw)
        .tooltip(tip)
        .disabled(refreshing)
        .on_press(move |app, _| refresh(app, &to))
        .build(app)
}

pub fn is_running(app: &App, target: &Target, provider: &ServerProvider) -> bool {
    app.get::<Updates>().running.contains(target)
        || matches!(update_state(provider), UpdateState::Running(_))
}

/// What to say while an update runs.
pub fn progress(app: &App, target: &Target, provider: &ServerProvider) -> Option<String> {
    let starting = || t!(app, "Starting update");
    match update_state(provider) {
        UpdateState::Running(message) => Some(message.unwrap_or_else(starting)),
        _ => app.get::<Updates>().running.contains(target).then(starting),
    }
}

fn run(app: &mut App, target: &Target, driver: &str, version: Option<&str>) {
    if !app.get_mut::<Updates>().running.insert(target.clone()) {
        return;
    }
    let (to, name) = (target.clone(), driver_label(driver).to_owned());
    ask(app, target, driver, version, move |app, tx, reply| {
        app.get_mut::<Updates>().running.remove(&to);
        if let Err(why) = reply {
            let title = t!(app, "Could not update {provider}", provider = name);
            toast(app, tx, Toast::error(title).description(why.to_string()));
        }
    });
}

fn ask(
    app: &App,
    target: &Target,
    driver: &str,
    version: Option<&str>,
    reply: impl FnOnce(&mut App, &mut Tx, Result<Value, t3_core::RpcError>) + Send + 'static,
) {
    let mut payload = json!({ "provider": driver, "instanceId": *target.id });
    if let Some(version) = version {
        payload["targetVersion"] = version.into();
    }
    app.call(&target.env, "server.updateProvider", payload, reply);
}

/// The button that installs what an advisory asks for.
pub fn action(
    app: &App,
    target: &Target,
    provider: &ServerProvider,
    advisory: &Advisory,
    place: &str,
) -> Option<El> {
    if !advisory.runnable {
        return None;
    }
    let running = is_running(app, target, provider);
    let label = if running { t!(app, "Updating") } else { advisory.action(app) };
    let (to, driver, version) = (target.clone(), provider.driver.clone(), advisory.target.clone());
    let mut button = Button::new(label)
        .key(target.key(&format!("update-{place}")))
        .size(ButtonSize::Sm)
        .disabled(running)
        .on_press(move |app, _| run(app, &to, &driver, version.as_deref()));
    if place == "popover" {
        button = button.primary().fill_width();
    }
    let c = &app.colors;
    let (line, color) = match update_state(provider) {
        _ if running => (progress(app, target, provider), c.text_muted),
        UpdateState::Problem(why) => (Some(why), c.error),
        _ => (None, c.text_muted),
    };
    let line = line.map(|line| text(line).font(font::SMALL).color(color).wrap().role("status"));
    Some(col().w_full().gap(6.0).items_start().child(button.build(app)).children(line))
}

/// The mark beside a version, with what is wrong and how to fix it behind it.
pub fn advisory_mark(
    app: &App,
    target: &Target,
    provider: &ServerProvider,
    enabled: bool,
    place: &str,
) -> Option<El> {
    let c = &app.colors;
    let advice = advisory(provider, enabled)?;
    let strong = advice.is_strong();
    let running = is_running(app, target, provider);
    let title = advice.title(app);
    let mark = match (running, strong) {
        (true, _) => Icon::LoaderCircle,
        (_, true) => Icon::TriangleAlert,
        _ => Icon::CircleArrowUp,
    };
    let trigger = row()
        .w(20.0)
        .h(20.0)
        .center()
        .radius(6.0)
        .hover_fill(c.hover())
        .focusable(true)
        .focus_ring(1.5, 0.0, c.focus)
        .role("button")
        .label(title.clone())
        .help(if running { t!(app, "Updating") } else { title.clone() })
        .child(icon(mark, 14.0).color(if strong && !running { c.attention } else { c.link }));
    let key = target.key(&format!("advisory-{place}"));
    let popover = Popover::new(key.clone())
        .label(title.clone())
        .placement(Placement::BottomEnd)
        .width(320.0)
        .build(app, trigger, || {
            let detail = text(advice.detail(app))
                .font(font::SMALL)
                .color(if strong { c.attention } else { c.text_muted })
                .wrap();
            let words = col()
                .w_full()
                .gap(2.0)
                .child(text(title.clone()).font(font::BODY_MEDIUM).color(c.text).wrap())
                .child(detail);
            let run = action(app, target, provider, &advice, "popover");
            let or = (run.is_some() && advice.command.is_some()).then(|| {
                let line = || el().h(1.0).grow(1.0).fill(c.hairline);
                let words = text(t!(app, "or, update manually using"));
                row()
                    .w_full()
                    .gap(8.0)
                    .items_center()
                    .child(line())
                    .child(words.font(font::TINY).color(c.text_muted))
                    .child(line())
            });
            let command = advice.command.clone().map(|command| {
                let shown = text(command.clone()).font(font::MONO).color(c.text).truncate();
                let key = format!("{key}-copy");
                let label = t!(app, "Copy command");
                row()
                    .w_full()
                    .h(30.0)
                    .pl(10.0)
                    .pr(3.0)
                    .gap(4.0)
                    .items_center()
                    .radius(7.0)
                    .border(1.0, c.hairline)
                    .fill(c.code_background)
                    .child(shown.grow(1.0).w(0.0))
                    .child(copy_button(app, &key, &label, ButtonSize::Xs, move |_| command.clone()))
            });
            col().w_full().gap(12.0).child(words).children(run).children(or).children(command)
        });
    Some(popover)
}

/// The providers of an environment that "Update all" can bring up to date, one per driver.
fn updatable(providers: &[ServerProvider]) -> Vec<&ServerProvider> {
    let text = |p: &ServerProvider, part: &str, key: &str| {
        Some(p.rest.get(part)?.get(key)?.as_str()?.to_owned())
    };
    let is_behind = |p: &&ServerProvider| {
        let latest = text(p, "compatibilityAdvisory", "latestVersionStatus");
        p.enabled
            && !matches!(latest.as_deref(), Some("broken" | "unsupported"))
            && text(p, "versionAdvisory", "status").as_deref() == Some("behind_latest")
            && text(p, "versionAdvisory", "latestVersion").is_some()
    };
    let can_update = |p: &&ServerProvider| {
        p.rest.get("versionAdvisory").and_then(|a| a.get("canUpdate")) == Some(&Value::Bool(true))
    };
    let behind: Vec<&ServerProvider> = providers.iter().filter(is_behind).collect();
    let mut chosen: Vec<&ServerProvider> = Vec::new();
    for &provider in &behind {
        match chosen.iter_mut().find(|other| other.driver == provider.driver) {
            // The instance named after its driver speaks for the others.
            Some(other) if provider.instance_id == provider.driver => *other = provider,
            Some(_) => {}
            None => chosen.push(provider),
        }
    }
    chosen.retain(|provider| {
        let same = || behind.iter().copied().filter(|other| other.driver == provider.driver);
        let commands: HashSet<_> =
            same().map(|p| text(p, "versionAdvisory", "updateCommand")).collect();
        // A driver installed in two ways needs two updates, so it is left to its own button.
        same().all(|p| can_update(&p))
            && commands.len() == 1
            && !matches!(update_state(provider), UpdateState::Running(_))
    });
    chosen
}

type Machine = (EnvironmentId, String, Vec<(Target, String)>);

fn machines(app: &App) -> Vec<Machine> {
    let mut machines: Vec<_> = app
        .environments
        .iter()
        .filter_map(|(id, environment)| {
            let found: Vec<(Target, String)> = updatable(server::providers(app, id))
                .into_iter()
                .map(|p| (Target::new(id, &p.instance_id), p.driver.clone()))
                .collect();
            (!found.is_empty()).then(|| (id.clone(), environment.label.clone(), found))
        })
        .collect();
    machines.sort_by(|a, b| a.1.cmp(&b.1));
    machines
}

pub fn update_all_button(app: &App) -> Option<El> {
    let running = app.get::<Updates>().all.is_some();
    let machines = machines(app);
    if machines.is_empty() && !running {
        return None;
    }
    let lines = machines.iter().map(|(_, label, found)| {
        let names: Vec<&str> = found.iter().map(|(_, driver)| driver_label(driver)).collect();
        format!("{label}: {}", names.join(", "))
    });
    let tip = lines.collect::<Vec<_>>().join("\n");
    let label = if running { t!(app, "Updating…") } else { t!(app, "Update all") };
    let button = Button::new(label)
        .key("providers-update-all")
        .size(ButtonSize::Xs)
        .kind(ButtonKind::GhostMuted)
        .disabled(running)
        .on_press(|app, _| update_all(app));
    Some(if tip.is_empty() { button } else { button.tooltip(tip) }.build(app))
}

fn update_all(app: &mut App) {
    let machines = machines(app);
    let waiting = machines.iter().map(|(_, _, found)| found.len()).sum();
    if waiting == 0 || app.get::<Updates>().all.is_some() {
        return;
    }
    app.get_mut::<Updates>().all =
        Some(Batch { waiting, updated: HashSet::new(), notes: Vec::new(), failures: Vec::new() });
    for (_, machine, found) in machines {
        for (target, driver) in found {
            let (to, kind) = (target.clone(), driver.clone());
            let label = format!("{machine} · {}", driver_label(&driver));
            ask(app, &target, &driver, None, move |app, tx, reply| {
                let outcome = outcome(app, &to, reply);
                let Some(batch) = &mut app.get_mut::<Updates>().all else { return };
                batch.waiting -= 1;
                match outcome {
                    Ok(note) => {
                        batch.updated.insert(kind);
                        batch.notes.extend(note.map(|note| format!("{label}: {note}")));
                    }
                    Err(why) => batch.failures.push(format!("{label}: {why}")),
                }
                if batch.waiting == 0
                    && let Some(batch) = app.get_mut::<Updates>().all.take()
                {
                    report(app, tx, batch);
                }
            });
        }
    }
}

/// What came of one update: maybe a note about restarting, or why it failed.
fn outcome(
    app: &App,
    target: &Target,
    reply: Result<Value, t3_core::RpcError>,
) -> Result<Option<String>, String> {
    let reply = reply.map_err(|why| why.to_string())?;
    let providers = reply.get("providers").and_then(Value::as_array).into_iter().flatten();
    let mut providers = providers.filter(|provider| provider["instanceId"] == *target.id);
    let provider = providers.next().cloned();
    let state = provider.as_ref().map(|provider| &provider["updateState"]);
    if state.is_some_and(|state| state["status"] == "succeeded") {
        let provider = provider.and_then(|p| serde_json::from_value::<ServerProvider>(p).ok());
        return Ok(match provider.as_ref().map(update_state) {
            Some(UpdateState::NeedsRestart(note)) => Some(note),
            _ => None,
        });
    }
    let why = state.and_then(|state| state["message"].as_str()).map(str::to_owned);
    Err(why.unwrap_or_else(|| t!(app, "Provider update did not finish.")))
}

fn report(app: &mut App, tx: &mut Tx, batch: Batch) {
    let Batch { updated, notes, failures, .. } = batch;
    let count = updated.len();
    if failures.is_empty() {
        let (title, words) = if count == 1 {
            ("Provider updated", "New sessions will use the updated provider.")
        } else {
            (
                "{count, plural, one {{count} providers updated} other {{count} providers updated}}",
                "New sessions will use the updated providers.",
            )
        };
        let words = if notes.is_empty() { t!(app, words) } else { notes.join("\n") };
        let title = t!(app, title, count = count);
        toast(app, tx, Toast::success(title).description(words));
        return;
    }
    let total = failures.len() + count;
    let title = if failures.len() < total {
        let words = "{total, plural, one {{failed} of {total} provider update failed} other {{failed} of {total} provider updates failed}}";
        t!(app, words, total = total, failed = failures.len())
    } else if total == 1 {
        t!(app, "Provider update failed")
    } else {
        t!(app, "Provider updates failed")
    };
    let lines: Vec<String> = failures.into_iter().chain(notes).collect();
    toast(app, tx, Toast::error(title).description(lines.join("\n")));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(id: &str, driver: &str, command: &str) -> ServerProvider {
        serde_json::from_value(json!({
            "instanceId": id, "driver": driver, "enabled": true,
            "versionAdvisory": {
                "status": "behind_latest", "latestVersion": "2.0.0", "canUpdate": true,
                "updateCommand": command,
            },
        }))
        .unwrap()
    }

    #[test]
    fn update_all_takes_each_driver_once() {
        let providers = [
            provider("codex_work", "codex", "npm i -g codex"),
            provider("codex", "codex", "npm i -g codex"),
            provider("pi", "pi", "npm i -g pi"),
            provider("pi_2", "pi", "bun i -g pi"),
        ];
        let ids: Vec<&str> = updatable(&providers).iter().map(|p| p.instance_id.as_str()).collect();
        assert_eq!(ids, ["codex"], "pi is installed in two ways");
    }
}
