//! What the server does by itself, and how often.

use std::rc::Rc;

use rune::{Cx, El, Tx, col, row};
use t3_core::App;
use t3_prefs::server::{ActivityOverrides, ActivityProfile, BackgroundActivity};
use t3_prefs::{t, t_in};
use t3_ui::{
    Button, ButtonKind, ButtonSize, CONTROL_WIDTH, Dialog, FieldSize, Icon, Select, SettingsRow,
    Toggle,
};
use t3_ui::{close, open};

use super::controls::Number;
use super::scoped::{Scoped, field};

const DIALOG: &str = "background-activity-dialog";
const PROFILES: [(ActivityProfile, &str, &str); 3] = [
    (
        ActivityProfile::Balanced,
        "Balanced",
        "Pauses probes for idle clients, locked hosts, or low power mode.",
    ),
    (
        ActivityProfile::Performance,
        "Performance",
        "Allows scoped background probes while any subscribed client remains connected.",
    ),
    (
        ActivityProfile::BatterySaver,
        "Battery saver",
        "Also pauses background probes when the host or client is on battery.",
    ),
];

/// Every value in effect. Intervals are in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Policy {
    git_fetch: u64,
    provider_health: u64,
    host_active: u64,
    host_idle: u64,
    when_locked: bool,
    when_host_low: bool,
    when_client_low: bool,
    when_battery: bool,
}

fn preset(profile: ActivityProfile) -> Policy {
    let balanced = Policy {
        git_fetch: 30_000,
        provider_health: 300_000,
        host_active: 30_000,
        host_idle: 300_000,
        when_locked: true,
        when_host_low: true,
        when_client_low: true,
        when_battery: false,
    };
    match profile {
        ActivityProfile::Performance => Policy {
            git_fetch: 15_000,
            provider_health: 60_000,
            host_idle: 120_000,
            when_host_low: false,
            when_client_low: false,
            ..balanced
        },
        ActivityProfile::BatterySaver => Policy {
            git_fetch: 0,
            provider_health: 900_000,
            host_active: 60_000,
            host_idle: 600_000,
            when_battery: true,
            ..balanced
        },
        _ => balanced,
    }
}

fn base(activity: &BackgroundActivity) -> ActivityProfile {
    match activity.profile {
        ActivityProfile::Custom => activity.base_profile.unwrap_or(ActivityProfile::Balanced),
        profile => profile,
    }
}

fn in_effect(activity: &BackgroundActivity) -> Policy {
    let preset = preset(base(activity));
    if activity.profile != ActivityProfile::Custom {
        return preset;
    }
    let own = &activity.overrides;
    Policy {
        git_fetch: own.automatic_git_fetch_interval.unwrap_or(preset.git_fetch),
        provider_health: own.provider_health_refresh_interval.unwrap_or(preset.provider_health),
        host_active: own.host_power_monitor_active_interval.unwrap_or(preset.host_active),
        host_idle: own.host_power_monitor_idle_interval.unwrap_or(preset.host_idle),
        when_locked: own.pause_when_host_locked.unwrap_or(preset.when_locked),
        when_host_low: own.pause_when_host_low_power.unwrap_or(preset.when_host_low),
        when_client_low: own.pause_when_client_low_power.unwrap_or(preset.when_client_low),
        when_battery: own.pause_when_on_battery.unwrap_or(preset.when_battery),
    }
}

/// `policy` over `profile`, naming only what differs from it.
fn custom(profile: ActivityProfile, policy: Policy) -> BackgroundActivity {
    let preset = preset(profile);
    if policy == preset {
        return BackgroundActivity { profile, ..BackgroundActivity::default() };
    }
    fn own<T: PartialEq>(value: T, preset: T) -> Option<T> {
        (value != preset).then_some(value)
    }
    BackgroundActivity {
        profile: ActivityProfile::Custom,
        base_profile: Some(profile),
        overrides: ActivityOverrides {
            automatic_git_fetch_interval: own(policy.git_fetch, preset.git_fetch),
            provider_health_refresh_interval: own(policy.provider_health, preset.provider_health),
            host_power_monitor_active_interval: own(policy.host_active, preset.host_active),
            host_power_monitor_idle_interval: own(policy.host_idle, preset.host_idle),
            pause_when_host_locked: own(policy.when_locked, preset.when_locked),
            pause_when_host_low_power: own(policy.when_host_low, preset.when_host_low),
            pause_when_client_low_power: own(policy.when_client_low, preset.when_client_low),
            pause_when_on_battery: own(policy.when_battery, preset.when_battery),
        },
        ..BackgroundActivity::default()
    }
}

fn profile_name(app: &App, wanted: ActivityProfile) -> String {
    let found = PROFILES.iter().find(|(profile, ..)| *profile == wanted);
    t(app, found.map_or("Balanced", |(_, name, _)| name), &[])
}

pub fn view(app: &App, _: &mut Cx<App>, scoped: &Scoped) -> El {
    let title = t(app, "Background activity", &[]);
    let field = field!(background_activity);
    let shown = scoped.shown(app, field.get);
    let one = scoped.only_environment().is_some();
    let is_custom = shown.value.profile == ActivityProfile::Custom;
    let advanced = t_in(app, "background activity power profile", "Advanced", &[]);

    let mut select =
        Select::new("background-activity-select", t(app, "Background activity profile", &[]))
            .size(FieldSize::Sm)
            .width(CONTROL_WIDTH)
            .placeholder(t_in(app, "values differ across targets", "Mixed", &[]));
    for (profile, name, _) in PROFILES {
        select = select.option(profile.as_str(), t(app, name, &[]));
    }
    let last = if one { advanced } else { t(app, "Advanced (one environment)", &[]) };
    select = select.item(t3_ui::SelectOption::new("custom", last).disabled(!one));
    if !shown.mixed {
        select = select.current(shown.value.profile.as_str());
    }
    let change = scoped.clone();
    let select = select.on_change(move |app, id, tx| {
        if id == "custom" {
            open(app, tx, DIALOG);
        } else if let Some((profile, ..)) = PROFILES.iter().find(|(p, ..)| p.as_str() == id) {
            let activity =
                BackgroundActivity { profile: *profile, ..BackgroundActivity::default() };
            change.set(app, tx, field, activity);
        }
    });
    let configure = (is_custom && one).then(|| {
        Button::icon(Icon::Settings2, t(app, "Configure background activity", &[]))
            .key("background-activity-configure")
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Sm)
            .tooltip(t(app, "Configure background activity", &[]))
            .on_press(|app, tx| open(app, tx, DIALOG))
            .build(app)
    });
    let current = base(&shown.value);
    let about = if is_custom {
        let profile = profile_name(app, current);
        t(app, "Uses custom intervals. Shared policy: {profile}.", &[("profile", profile.into())])
    } else {
        let found = PROFILES.iter().find(|(profile, ..)| *profile == current);
        found.map_or_else(String::new, |(_, _, about)| t(app, about, &[]))
    };
    if one {
        dialog(app, scoped, &shown.value);
    }
    let control = row().gap(6.0).items_center().child(select.build(app)).children(configure);
    scoped
        .row(app, "background-activity", &title, "backgroundActivity", field)
        .description(about)
        .control(control)
        .build(app)
}

fn dialog(app: &App, scoped: &Scoped, activity: &BackgroundActivity) {
    let policy = in_effect(activity);
    let profile = base(activity);
    let save = Rc::new({
        let scoped = scoped.clone();
        move |app: &mut App, tx: &mut Tx, profile: ActivityProfile, policy: Policy| {
            scoped.set(app, tx, field!(background_activity), custom(profile, policy));
        }
    });
    let interval = |key: &str,
                    title: &str,
                    about: &str,
                    value: u64,
                    min: f64,
                    step: f64,
                    put: fn(&mut Policy, u64)| {
        let title = t(app, title, &[]);
        let save = save.clone();
        let count = (value / 1000) as i64;
        let number = Number {
            key: key.to_owned(),
            label: title.clone(),
            value: count as f64,
            min,
            max: 604_800.0,
            step,
            unit: Some(t(
                app,
                "{count, plural, one {second} other {seconds}}",
                &[("count", count.into())],
            )),
            cancel: None,
            owned: false,
            change: Rc::new(move |app, seconds, tx| {
                let mut policy = policy;
                put(&mut policy, seconds as u64 * 1000);
                save(app, tx, profile, policy);
            }),
        };
        SettingsRow::new(format!("{key}-row"), title)
            .description(t(app, about, &[]))
            .control(number.build(app))
            .build(app)
    };
    let pause = |key: &str, label: &str, on: bool, put: fn(&mut Policy, bool)| {
        let label = t(app, label, &[]);
        let save = save.clone();
        let toggle = Toggle::new(format!("{key}-switch"), label.clone(), on)
            .hide_label()
            .on_change(move |app, on, tx| {
                let mut policy = policy;
                put(&mut policy, on);
                save(app, tx, profile, policy);
            })
            .switch(app);
        SettingsRow::new(format!("{key}-row"), label).control(toggle).build(app)
    };
    let title = t(app, "Background Activity", &[]);
    let about = "Tune the shared power policy and the background intervals that feed it.";
    Dialog::new(DIALOG, title).description(t(app, about, &[])).width(560.0).flush().build(app, |d| {
        let mut select = Select::new("background-shared-policy", t(app, "Shared background policy", &[]))
            .size(FieldSize::Sm)
            .width(CONTROL_WIDTH)
            .current(profile.as_str());
        for (profile, name, _) in PROFILES {
            select = select.option(profile.as_str(), t(app, name, &[]));
        }
        let share = save.clone();
        // Custom intervals stay as they are when only the shared policy under them changes.
        let own = activity.clone();
        let select = select.on_change(move |app, id, tx| {
            let found = PROFILES.iter().find(|(profile, ..)| profile.as_str() == id);
            if let Some((profile, ..)) = found {
                let next = BackgroundActivity { base_profile: Some(*profile), ..own.clone() };
                let next = if own.profile == ActivityProfile::Custom { in_effect(&next) } else { preset(*profile) };
                share(app, tx, *profile, next);
            }
        });
        let policy_row = SettingsRow::new("background-shared-row", t(app, "Shared policy", &[]))
            .description(t(app, "Controls whether background work may run after a subscribed interval fires.", &[]))
            .control(select.build(app))
            .build(app);
        let reset = {
            let scoped = scoped.clone();
            Button::new(t(app, "Reset all", &[])).key("background-reset").kind(ButtonKind::Outline).on_press(
                move |app, tx| {
                    scoped.set(app, tx, field!(background_activity), BackgroundActivity::default());
                },
            )
        };
        d.child(
            col()
                .w_full()
                .pb(8.0)
                .child(policy_row)
                .child(interval("git-fetch-interval", "Git fetch interval", "Refresh remote branch status in the background.", policy.git_fetch, 0.0, 5.0, |p, v| p.git_fetch = v))
                .child(interval("provider-health-interval", "Provider health interval", "Refresh provider availability, versions, and auth state. Model catalog updates follow Provider update checks.", policy.provider_health, 0.0, 30.0, |p, v| p.provider_health = v))
                .child(interval("host-power-interval", "Host power monitor", "Poll host power state while clients are active.", policy.host_active, 5.0, 5.0, |p, v| p.host_active = v))
                .child(interval("host-idle-interval", "Idle host monitor", "Poll host power state when no foreground client is active.", policy.host_idle, 5.0, 30.0, |p, v| p.host_idle = v))
                .child(pause("pause-host-locked", "Pause when host is locked", policy.when_locked, |p, v| p.when_locked = v))
                .child(pause("pause-host-low", "Pause on host low power", policy.when_host_low, |p, v| p.when_host_low = v))
                .child(pause("pause-client-low", "Pause on client low power", policy.when_client_low, |p, v| p.when_client_low = v))
                .child(pause("pause-battery", "Pause on battery", policy.when_battery, |p, v| p.when_battery = v)),
        )
        .action(reset)
        .action(Button::new(t(app, "Done", &[])).key("background-done").primary().on_press(|app, tx| close(app, tx, DIALOG)))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_policy_names_only_what_differs_from_its_profile() {
        let mut policy = preset(ActivityProfile::Performance);
        assert_eq!(
            custom(ActivityProfile::Performance, policy).profile,
            ActivityProfile::Performance
        );
        policy.git_fetch = 45_000;
        let activity = custom(ActivityProfile::Performance, policy);
        assert_eq!(activity.profile, ActivityProfile::Custom);
        assert_eq!(activity.overrides.automatic_git_fetch_interval, Some(45_000));
        assert_eq!(activity.overrides.pause_when_host_locked, None);
        assert_eq!(in_effect(&activity), policy);
    }
}
