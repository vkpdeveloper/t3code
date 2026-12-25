//! The skills and commands of a thread's agent in the folder it works in.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::json;
use t3_core::{App, EnvironmentId};
use t3_prefs::server::{self, Skill, SlashCommand};
use t3_store::Timestamp;

use crate::state::{Menus, refresh};
use crate::trigger::Kind;

const FRESH_MS: i64 = 5 * 60 * 1000;
const RETRY_MS: i64 = 10 * 1000;
const ATTEMPTS: u32 = 3;

/// Which agent, in which folder.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Place {
    pub environment: EnvironmentId,
    pub provider: String,
    pub cwd: String,
}

#[derive(Default)]
pub struct Scans(HashMap<Place, Scan>);

#[derive(Default)]
struct Scan {
    running: bool,
    asked_at: i64,
    failures: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub driver: String,
    pub skills: Vec<Skill>,
    pub commands: Vec<SlashCommand>,
    /// The folder's own have not arrived yet.
    pub scanning: bool,
}

/// What the server last found in one folder.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Snapshot {
    cwd: String,
    skills: Vec<Skill>,
    slash_commands: Vec<SlashCommand>,
    checked_at: String,
    slash_commands_pending: bool,
    fallback_cwd: Option<String>,
}

fn snapshot(app: &App, place: &Place) -> Option<Snapshot> {
    let provider = server::provider(app, &place.environment, &place.provider)?;
    let snapshots = provider.rest.get("workspaceSnapshots")?.as_array()?;
    let found = snapshots.iter().find(|snapshot| snapshot["cwd"] == *place.cwd)?;
    Snapshot::deserialize(found).ok()
}

pub fn read(app: &App, environment: &str, provider: &str, cwd: Option<&str>) -> Catalog {
    let Some(found) = server::provider(app, environment, provider) else {
        return Catalog::default();
    };
    let place = cwd.map(|cwd| Place {
        environment: environment.into(),
        provider: provider.to_owned(),
        cwd: cwd.to_owned(),
    });
    let scans = &app.get::<Menus>().scans.0;
    let running = place.as_ref().and_then(|place| scans.get(place)).is_some_and(|s| s.running);
    let snapshot = place.and_then(|place| snapshot(app, &place));
    let scanning = running && snapshot.is_none();
    let (mut skills, commands) = match snapshot {
        Some(found_here) if found_here.slash_commands_pending => {
            (found_here.skills, found.slash_commands.clone())
        }
        Some(found_here) => (found_here.skills, found_here.slash_commands),
        None => (found.skills.clone(), found.slash_commands.clone()),
    };
    let mut seen = std::collections::HashSet::new();
    skills.retain(|skill| {
        skill.enabled
            && skill.user_invocable != Some(false)
            && seen.insert(skill.name.trim().to_lowercase())
    });
    Catalog { driver: found.driver.clone(), skills, commands, scanning }
}

/// Asks the server to look through the folder when what it said last is old. The answer comes
/// through the providers this app already follows.
pub fn scan(app: &mut App, place: Place) {
    let now = Timestamp::now().0;
    let snapshot = snapshot(app, &place);
    let borrowed = snapshot.as_ref().is_some_and(|snapshot| snapshot.fallback_cwd.is_some());
    let fresh = snapshot.is_some_and(|snapshot| {
        Timestamp::parse(&snapshot.checked_at).is_some_and(|at| now - at.0 < FRESH_MS)
    });
    if (fresh && !borrowed) || !app.environments.contains_key(&place.environment) {
        return;
    }
    let scan = app.get_mut::<Menus>().scans.0.entry(place.clone()).or_default();
    if now - scan.asked_at >= FRESH_MS {
        scan.failures = 0;
    }
    if scan.running || scan.failures >= ATTEMPTS || now - scan.asked_at < RETRY_MS {
        return;
    }
    scan.running = true;
    scan.asked_at = now;
    let payload = json!({ "instanceId": place.provider, "cwd": place.cwd });
    let environment = place.environment.clone();
    app.call(&environment, "server.refreshProviders", payload, move |app, _, reply| {
        if let Some(scan) = app.get_mut::<Menus>().scans.0.get_mut(&place) {
            scan.running = false;
            scan.failures = if reply.is_ok() { 0 } else { scan.failures + 1 };
        }
        changed(app);
    });
}

pub fn changed(app: &mut App) {
    refresh(app, Kind::Command);
    refresh(app, Kind::Skill);
}

/// A lost connection answers nothing that was asked on it.
pub fn disconnected(app: &mut App, environment: &str) {
    app.get_mut::<Menus>().scans.0.retain(|place, _| &*place.environment != environment);
}
