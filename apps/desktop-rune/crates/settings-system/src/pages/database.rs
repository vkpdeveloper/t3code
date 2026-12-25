//! Space a server's database still holds after its history was cleaned up.

use std::collections::{HashMap, HashSet};

use rune::{El, Tx};
use serde::Deserialize;
use serde_json::json;
use t3_core::{App, EnvironmentId};
use t3_prefs::{t, tr};
use t3_rpc::{StreamEvent, Subscription};
use t3_settings_general::scope;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Confirm, SettingsRow, SettingsSection, Toast, confirm,
    copy_marked, font, is_copied, toast,
};

use super::{on_open, words};

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    database_bytes: f64,
    reclaimable_bytes: f64,
    incremental_vacuum_enabled: bool,
    compact_command: String,
    #[serde(default)]
    can_reclaim: bool,
    #[serde(default)]
    can_reclaim_incremental: bool,
    reclaim_failure: Option<String>,
}

impl Status {
    fn is_worth_it(&self) -> bool {
        self.reclaimable_bytes >= GIB
    }

    fn can_reclaim_itself(&self) -> bool {
        if self.incremental_vacuum_enabled {
            self.can_reclaim_incremental
        } else {
            self.can_reclaim
        }
    }

    /// How long the server is away: 30 seconds for each GiB it has to copy.
    fn minutes(&self) -> i64 {
        let live = (self.database_bytes - self.reclaimable_bytes) / GIB;
        ((live / 2.0).ceil() as i64).max(1)
    }
}

#[derive(Default)]
struct Databases {
    found: HashMap<EnvironmentId, Status>,
    follows: Vec<Subscription>,
    requested: HashSet<EnvironmentId>,
}

pub fn register(app: &mut App) {
    app.insert(Databases::default());
}

fn follow(app: &mut App, environments: &[EnvironmentId]) {
    let databases = app.get_mut::<Databases>();
    databases.found.clear();
    databases.follows.clear();
    for environment in environments {
        let owner = environment.clone();
        let on = move |app: &mut App, _: &mut Tx, event| {
            let StreamEvent::Values(mut values) = event else { return };
            let status = values.pop().and_then(|value| serde_json::from_value(value).ok());
            let databases = app.get_mut::<Databases>();
            match status {
                Some(status) => databases.found.insert(owner.clone(), status),
                None => databases.found.remove(&owner),
            };
        };
        let follow = app.subscribe(environment, "server.getDatabaseStorage", json!({}), on);
        app.get_mut::<Databases>().follows.extend(follow);
    }
}

/// Servers report their databases after the page is drawn, so this goes last.
pub fn section(app: &App, environments: Vec<EnvironmentId>) -> Option<El> {
    if environments.is_empty() {
        return None;
    }
    let key: String = environments.iter().map(|id| format!("{id},")).collect();
    let found = &app.get::<Databases>().found;
    let mut large: Vec<(&EnvironmentId, &Status)> =
        found.iter().filter(|(id, s)| environments.contains(id) && s.is_worth_it()).collect();
    large.sort_by(|a, b| b.1.reclaimable_bytes.total_cmp(&a.1.reclaimable_bytes));
    let open = {
        let environments = environments.clone();
        on_open(format!("databases:{key}"), move |app, _| follow(app, &environments))
    };
    if large.is_empty() {
        return Some(open);
    }
    let every = large.iter().all(|(_, status)| status.can_reclaim_itself());
    let about = match every {
        true => "These databases still hold space freed by history cleanup.",
        false => {
            "These databases still hold space freed by history cleanup. If a machine shows a command, run it there. It restarts the background service. Quit the desktop app first if it hosts the environment."
        }
    };
    let head = SettingsRow::new("storage-database", t(app, "Reclaim freed database space", &[]))
        .description(t(app, about, &[]))
        .build(app);
    let rows = large.into_iter().map(|(id, status)| row(app, id, status));
    let section = SettingsSection::new(t(app, "Database", &[])).row(head.child(open)).rows(rows);
    Some(section.build(app))
}

fn amount(app: &App, status: &Status) -> String {
    format!("{} GiB", tr(app).decimal(status.reclaimable_bytes / GIB, 1))
}

fn row(app: &App, environment: &EnvironmentId, status: &Status) -> El {
    let label = scope::environment_label(app, environment);
    let amount = amount(app, status);
    let named = [("amount", amount.into()), ("environment", label.into())];
    let title = t(app, "{amount} on {environment}", &named);
    let row = SettingsRow::new(format!("database-{environment}"), title);
    let button = |label: &str| {
        Button::new(t(app, label, &[]))
            .key(format!("database-{environment}-button"))
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Xs)
    };
    if !status.can_reclaim_itself() {
        let key = format!("database-{environment}-command");
        let copied = is_copied(app, &key);
        let command = status.compact_command.clone();
        let shown = rune::text(&*command).font(font::MONO).color(app.colors.text_muted).wrap();
        let copy = button(if copied { "Copied" } else { "Copy command" })
            .on_press(move |app, tx| copy_marked(app, tx, &key, command.clone()));
        return row.status(shown).control(copy.build(app)).build(app);
    }
    let minutes = [("minutes", status.minutes().into())];
    let about = if let Some(reason) = &status.reclaim_failure {
        t(app, "The last attempt failed: {reason}", &[("reason", reason.as_str().into())])
    } else if status.incremental_vacuum_enabled {
        t(
            app,
            "Shrinks on its own over time. Reclaiming it now restarts T3 Code there. It will be offline for about {minutes} min.",
            &minutes,
        )
    } else {
        t(app, "Restarts T3 Code there. It will be offline for about {minutes} min.", &minutes)
    };
    // A failed attempt reports back after the restart, which ends the wait.
    let requested = app.get::<Databases>().requested.contains(environment);
    let restarting = requested && status.reclaim_failure.is_none();
    let (environment, status) = (environment.clone(), status.clone());
    let reclaim = button(if restarting { "Restarting…" } else { "Reclaim" })
        .disabled(restarting)
        .on_press(move |app, tx| ask(app, tx, &environment, &status));
    row.description(about).control(reclaim.build(app)).build(app)
}

fn ask(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, status: &Status) {
    let label = scope::environment_label(app, environment);
    let named = [
        ("amount", amount(app, status).into()),
        ("label", label.into()),
        ("minutes", status.minutes().into()),
    ];
    let body = "T3 Code on {label} stops, rebuilds its database, and starts again. It will be offline for about {minutes} min. Running agents stop when it restarts.";
    let question = Confirm::new(t(app, "Reclaim {amount} on {label}?", &named))
        .body(t(app, body, &named))
        .action(t(app, "Restart and reclaim", &[]))
        .cancel_label(t(app, "Cancel", &[]));
    let (environment, status) = (environment.clone(), status.clone());
    confirm(app, tx, question.on_confirm(move |app, _| reclaim(app, &environment, &status)));
}

fn reclaim(app: &mut App, environment: &EnvironmentId, status: &Status) {
    let databases = app.get_mut::<Databases>();
    databases.requested.insert(environment.clone());
    // What the last attempt said no longer counts.
    if let Some(found) = databases.found.get_mut(environment) {
        found.reclaim_failure = None;
    }
    let (owner, status) = (environment.clone(), status.clone());
    app.call(environment, "server.reclaimDatabaseSpace", json!({}), move |app, tx, answer| {
        let label = scope::environment_label(app, &owner);
        let named = [
            ("amount", amount(app, &status).into()),
            ("environment", label.into()),
            ("minutes", status.minutes().into()),
        ];
        let told = match answer {
            Ok(_) => {
                Toast::success(t(app, "Reclaiming {amount} on {environment}", &named)).description(
                    t(app, "T3 Code there restarts and is back in about {minutes} min.", &named),
                )
            }
            Err(error) => {
                app.get_mut::<Databases>().requested.remove(&owner);
                let title = t(app, "Could not reclaim space on {environment}", &named);
                Toast::error(title).description(words::why(app, &error))
            }
        };
        toast(app, tx, told);
    });
}
