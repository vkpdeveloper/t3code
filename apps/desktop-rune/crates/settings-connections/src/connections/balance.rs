//! Which machines new threads start on when load balancing chooses.

use rune::El;
use t3_core::{App, EnvironmentId};
use t3_prefs::{client, server, t, t_in};
use t3_ui::{Select, SettingsRow, SettingsSection, Toggle};

use crate::machine;

const NORMAL: u32 = 50;

pub fn section(app: &App) -> Option<El> {
    let mut machines: Vec<&EnvironmentId> = app.environments.keys().collect();
    if machines.len() < 2 {
        return None;
    }
    let primary = server::primary_environment(app);
    machines.sort_by_cached_key(|id| {
        let is_primary = primary.as_ref() == Some(*id);
        (!machine::is_pinned(app, id), !is_primary, machine::label(app, id).to_lowercase())
    });
    let on = client::settings(app).load_balancing_enabled;
    let title = t(app, "Automatically balance load", &[]);
    let switch = Toggle::new("load-balancing-switch", title.clone(), on)
        .on_change(|app, on, tx| {
            client::update(app, tx, |settings| settings.load_balancing_enabled = on);
        })
        .switch(app);
    let words = "New threads in shared projects start on the machine with the most free CPU and memory, weighted by each machine's preference.";
    let all =
        SettingsRow::new("load-balancing", title).description(t(app, words, &[])).control(switch);
    let rows = machines.into_iter().filter(|_| on).map(|id| preference(app, id));
    Some(
        SettingsSection::new(t(app, "Load balancing", &[]))
            .row(all.build(app))
            .rows(rows)
            .build(app),
    )
}

fn preference(app: &App, id: &EnvironmentId) -> El {
    let label = machine::label(app, id);
    let weight = client::settings(app).load_balancing_weights.get(&**id).copied();
    let current = match weight.unwrap_or(NORMAL) {
        0 => 0,
        NORMAL => NORMAL,
        1..NORMAL => 25,
        _ => 100,
    };
    let named = t(app, "{environment} load preference", &[("environment", label.into())]);
    let normal = t_in(app, "load balancing preference", "Normal", &[]);
    let machine = id.to_string();
    let select = Select::new(format!("load-preference-{id}"), named)
        .option("100", t(app, "Prefer", &[]))
        .option(NORMAL.to_string(), normal)
        .option("25", t(app, "Less often", &[]))
        .option("0", t(app, "Manual only", &[]))
        .current(current.to_string())
        .width(176.0)
        .on_change(move |app, weight, tx| {
            let Ok(weight) = weight.parse() else { return };
            client::update(app, tx, |settings| {
                settings.load_balancing_weights.insert(machine.clone(), weight);
            });
        });
    SettingsRow::new(format!("load-preference-row-{id}"), label)
        .control(select.build(app))
        .build(app)
}
