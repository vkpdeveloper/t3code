//! What the machine agent can do about a problem, worded for a button and its confirmation.

use serde_json::{Value, json};
use t3_core::App;
use t3_prefs::{t, t_in};

use crate::health::{Cause, Problem};
use crate::model::*;
use crate::state::Entry;
use crate::words::{self, short_path, unit_name};

const MIN_FREED: u64 = 100 << 20;
const MOST_DISK_FIXES: usize = 3;
const DAY: i64 = 24 * 60 * 60_000;

#[derive(Clone, Debug)]
pub struct Fix {
    pub key: String,
    pub label: String,
    /// What it acts on, and how much that frees.
    pub subject: String,
    pub amount: Option<String>,
    pub title: String,
    pub description: Option<String>,
    /// Payloads for `machines.action`, run in turn.
    pub actions: Vec<Value>,
    /// The agent measures the disk again afterwards.
    pub rescans: bool,
}

fn quits(app: &App) -> String {
    t!(app, "Asks it to quit. Unsaved work in it is lost.")
}

pub fn end_process(app: &App, group: &ProcessGroup) -> Fix {
    let count = group.processes.len();
    let actions = group.processes.iter().map(|process| {
        json!({ "type": "killProcess", "pid": process.pid, "startTimeMs": process.start_time_ms })
    });
    Fix {
        key: format!("process:{}", group.name),
        label: t_in(app, "button, ends a running process", "End", &[]),
        subject: group.name.clone(),
        amount: None,
        title: t!(app, "End {name}?", name = &group.name),
        description: Some(if group.count > 1 {
            t!(
                app,
                "Asks all {count} processes to quit. Unsaved work in them is lost.",
                count = count
            )
        } else {
            quits(app)
        }),
        actions: actions.collect(),
        rescans: false,
    }
}

/// Ends one process, the busiest or largest, since the rest of a group is rarely the cause.
fn end_worst_process(app: &App, group: &ProcessGroup) -> Fix {
    let mut description = if group.count > 1 {
        t!(
            app,
            "Ends the one that uses the most, of {count} {name} processes. Unsaved work in it is lost.",
            count = group.count,
            name = &group.name,
        )
    } else {
        quits(app)
    };
    // T3 Code's own server is one of these, and a process list carries only names.
    if matches!(group.name.as_str(), "node" | "MainThread") {
        description.push(' ');
        description += &t!(app, "If it is T3 Code itself, this machine disconnects.");
    }
    let worst = group.processes.first().copied();
    let only = ProcessGroup { processes: worst.into_iter().collect(), ..group.clone() };
    Fix { description: Some(description), ..end_process(app, &only) }
}

pub fn clean_build(app: &App, cache: &Cache) -> Fix {
    let name = words::cache(app, cache);
    Fix {
        key: format!("clean:{}", cache.path),
        label: t_in(app, "button, deletes a build folder", "Clean", &[]),
        amount: Some(words::bytes(app, cache.bytes)),
        title: t!(app, "Clean {name}?", name = &name),
        subject: name,
        description: Some(t!(app, "The next build there starts from scratch.")),
        actions: vec![json!({ "type": "cleanTarget", "path": cache.path })],
        rescans: true,
    }
}

pub fn delete_worktree(app: &App, worktree: &Worktree) -> Fix {
    let name = short_path(&worktree.path);
    Fix {
        key: format!("worktree:{}", worktree.path),
        label: t_in(app, "button, deletes a git worktree", "Delete", &[]),
        amount: Some(words::bytes(app, worktree.unique_bytes)),
        title: t!(app, "Delete {name}?", name = &name),
        subject: name,
        description: Some(t!(
            app,
            "Git keeps the branch and refuses if there are uncommitted changes."
        )),
        actions: vec![json!({ "type": "deleteWorktree", "path": worktree.path })],
        rescans: true,
    }
}

pub fn restart_service(app: &App, unit: &str) -> Fix {
    let name = unit_name(unit);
    Fix {
        key: format!("service:{unit}"),
        label: t_in(app, "button, restarts a background service", "Restart", &[]),
        subject: name.to_owned(),
        amount: None,
        title: t!(app, "Restart {name}?", name = name),
        description: None,
        actions: vec![json!({ "type": "restartService", "unit": unit })],
        rescans: false,
    }
}

/// The agent refuses to end itself. Linux cuts process names to 15 characters.
pub fn is_agent(process: &str) -> bool {
    process.starts_with("t3-machine-agen")
}

/// Ending one of these takes down T3 Code, the desktop or the machine, so no problem suggests it.
fn is_essential(process: &str) -> bool {
    const PREFIXES: [&str; 13] = [
        "t3",
        "kernel_task",
        "kworker",
        "launchd",
        "systemd",
        "windowserver",
        "loginwindow",
        "finder",
        "gnome-shell",
        "sshd",
        "dockerd",
        "containerd",
        "init",
    ];
    let name = process.to_lowercase();
    PREFIXES
        .iter()
        .any(|prefix| if *prefix == "init" { name == "init" } else { name.starts_with(prefix) })
}

/// The agent's own actions that help with this problem.
pub fn for_problem(app: &App, problem: &Problem, entry: &Entry) -> Vec<Fix> {
    let Some(snapshot) = entry.snapshot() else { return Vec::new() };
    let worst = |groups: &[ProcessGroup]| {
        let culprit = problem.culprit().filter(|it| !is_essential(&it.name))?;
        let group = groups.iter().find(|group| group.name == culprit.name)?;
        Some(end_worst_process(app, group))
    };
    match &problem.cause {
        Cause::Cpu { .. } => worst(&snapshot.top_by_cpu).into_iter().collect(),
        Cause::Memory { .. } => worst(&snapshot.top_by_memory).into_iter().collect(),
        Cause::Services(services) => {
            let ours = services.iter().filter(|service| service.restartable);
            ours.map(|service| restart_service(app, &service.unit)).collect()
        }
        Cause::Disk { mount, .. } => {
            let (builds, worktrees) = frees_space(entry, snapshot, mount);
            // Builds first: they come back on the next build.
            let builds = builds.into_iter().map(|cache| clean_build(app, cache));
            let worktrees = worktrees.into_iter().map(|worktree| delete_worktree(app, worktree));
            builds.chain(worktrees).take(MOST_DISK_FIXES).collect()
        }
        _ => Vec::new(),
    }
}

/// Builds and unused worktrees on the volume that are worth deleting, largest first.
pub(crate) fn frees_space<'a>(
    entry: &'a Entry,
    snapshot: &Snapshot,
    full: &str,
) -> (Vec<&'a Cache>, Vec<&'a Worktree>) {
    let is_on_it = |path: &str| {
        let holds = |mount: &&str| {
            path.strip_prefix(mount.trim_end_matches('/')).is_some_and(|rest| rest.starts_with('/'))
        };
        let mounts = snapshot.disks.iter().map(|disk| disk.mount.as_str());
        mounts.filter(holds).max_by_key(|mount| mount.len()) == Some(full)
    };
    let Some(slow) = entry.card.as_ref().and_then(|card| card.slow.as_ref()) else {
        return Default::default();
    };
    let caches = slow.caches.iter().flatten();
    let mut builds: Vec<&Cache> = caches
        .filter(|it| it.kind == CacheKind::CargoTarget && it.bytes >= MIN_FREED)
        .filter(|it| is_on_it(&it.path))
        .collect();
    builds.sort_by_key(|cache| std::cmp::Reverse(cache.bytes));
    // A worktree that changed today is probably still in use.
    let is_unused = |it: &&Worktree| snapshot.sampled_at - it.modified_at > DAY;
    let worktrees = slow.worktrees.iter().flatten();
    let mut worktrees: Vec<&Worktree> = worktrees
        .filter(|it| it.unique_bytes >= MIN_FREED && is_on_it(&it.path))
        .filter(is_unused)
        .collect();
    worktrees.sort_by_key(|worktree| std::cmp::Reverse(worktree.unique_bytes));
    (builds, worktrees)
}
