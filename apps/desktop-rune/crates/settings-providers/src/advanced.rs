//! What the server does with its providers by itself.

use rune::{El, Tx, el, row, text};
use t3_core::{App, EnvironmentId};
use t3_prefs::server::{
    self, ActivityOverrides, ActivityProfile, BackgroundActivity, IdleCompaction,
};
use t3_prefs::t;
use t3_ui::{
    Button, ButtonKind, ButtonSize, CONTROL_WIDTH, Icon, Select, SettingsRow, SettingsSection,
    font, icon, switch,
};

use crate::fields::saved_field;

const STEP: u64 = 30;

pub fn view(app: &App, env: &EnvironmentId) -> El {
    let rows = [
        server::has_setting(app, env, "autoUpdateProviders").then(|| updates(app, env)),
        server::has_setting(app, env, "backgroundActivity").then(|| checks(app, env)),
        server::has_setting(app, env, "idleCompaction").then(|| compaction(app, env)),
    ];
    if rows.iter().all(Option::is_none) {
        return el();
    }
    let rows = rows.into_iter().flatten();
    let section = SettingsSection::new(t!(app, "Advanced")).rows(rows).build(app);
    el().key("providers-advanced").w_full().child(section)
}

fn updates(app: &App, env: &EnvironmentId) -> El {
    let title = t!(app, "Automatically update provider CLIs");
    let words = "Install newer provider CLIs when no agent is working. Needs provider update \
                 checks; pinned or manually installed CLIs are left alone.";
    let on = server::settings(app, env).auto_update_providers;
    let to = env.clone();
    let on = switch(app, "provider-auto-update-switch", title.clone(), on, move |app, on, tx| {
        server::update(app, tx, &to, |settings| settings.auto_update_providers = on);
    });
    let row = SettingsRow::new("provider-auto-update", title).description(t!(app, words));
    row.control(on).build(app)
}

fn checks(app: &App, env: &EnvironmentId) -> El {
    let activity = &server::settings(app, env).background_activity;
    let seconds = interval(activity);
    let title = t!(app, "Provider health check interval in seconds");
    let to = env.clone();
    let field = saved_field(
        app,
        &format!("health-interval-{env}"),
        title,
        &seconds.to_string(),
        |input| input,
        move |app, tx, typed| {
            let seconds: u64 = typed.parse().map_err(|_| t!(app, "Enter a whole number."))?;
            set_interval(app, tx, &to, Some(seconds));
            Ok(())
        },
    );
    let step = |mark, key: &str, label: &str, next: u64| {
        let to = env.clone();
        Button::icon(mark, t!(app, label))
            .key(format!("health-interval-{key}"))
            .size(ButtonSize::Md)
            .kind(ButtonKind::Outline)
            .disabled(next == seconds)
            .on_press(move |app, tx| set_interval(app, tx, &to, Some(next)))
            .build(app)
    };
    let less = "Decrease provider health check interval";
    let more = "Increase provider health check interval";
    let unit = t!(app, "{count, plural, one {second} other {seconds}}", count = seconds);
    let control = row()
        .gap(6.0)
        .items_center()
        .child(step(Icon::Minus, "less", less, seconds.saturating_sub(STEP)))
        .child(el().w(72.0).child(field))
        .child(step(Icon::Plus, "more", more, seconds + STEP))
        .child(text(unit).font(font::SMALL).color(app.colors.text_muted));
    let note = "This interval is configured here, then the shared Background activity policy \
                decides whether provider probes may run when the timer fires. Custom intervals \
                appear as Advanced in Maintenance settings.";
    let note = el().help(t!(app, note)).child(icon(Icon::Info, 12.0).color(app.colors.text_faint));
    let words =
        "Refresh provider status, versions, and models in the background. Set to 0 to disable.";
    let row = SettingsRow::new("provider-health-check-interval", t!(app, "Health check interval"))
        .description(t!(app, words))
        .after_title(note)
        .control(control);
    if seconds == interval(&BackgroundActivity::default()) {
        return row.build(app);
    }
    let to = env.clone();
    row.on_reset(move |app, tx| set_interval(app, tx, &to, None)).build(app)
}

fn compaction(app: &App, env: &EnvironmentId) -> El {
    let words = "When to compact an idle Claude thread over 200,000 tokens: after you return, just \
                 before its prompt cache expires, or never. Each Claude provider can override this.";
    let title = t!(app, "Compact idle threads");
    let now = server::settings(app, env).idle_compaction;
    let to = env.clone();
    let choices = [
        ("onReturn", "When you return", IdleCompaction::OnReturn),
        (
            "beforeCacheExpires",
            "Before the cache expires (beta)",
            IdleCompaction::BeforeCacheExpires,
        ),
        ("off", "Never", IdleCompaction::Off),
    ];
    let current = choices.iter().find(|(.., mode)| *mode == now).map_or("onReturn", |it| it.0);
    let select = Select::new("compact-idle-threads-select", title.clone())
        .current(current)
        .width(CONTROL_WIDTH)
        .on_change(move |app, picked, tx| {
            let Some((.., mode)) = choices.iter().find(|(id, ..)| *id == picked) else { return };
            server::update(app, tx, &to, |settings| settings.idle_compaction = *mode);
        });
    let select =
        choices.iter().fold(select, |select, (id, label, _)| select.option(*id, t!(app, label)));
    let row = SettingsRow::new("compact-idle-threads", title)
        .description(t!(app, words))
        .control(select.build(app));
    if now == IdleCompaction::OnReturn {
        return row.build(app);
    }
    let to = env.clone();
    row.on_reset(move |app, tx| {
        server::update(app, tx, &to, |settings| {
            settings.idle_compaction = IdleCompaction::OnReturn
        });
    })
    .build(app)
}

/// `None` goes back to the interval of the profile underneath.
fn set_interval(app: &mut App, tx: &mut Tx, env: &EnvironmentId, seconds: Option<u64>) {
    server::update(app, tx, env, |settings| {
        settings.background_activity = with_interval(&settings.background_activity, seconds);
    });
}

fn base(activity: &BackgroundActivity) -> ActivityProfile {
    match (activity.profile, activity.base_profile) {
        (ActivityProfile::Custom, Some(base)) if base != ActivityProfile::Custom => base,
        (ActivityProfile::Custom, _) => ActivityProfile::Balanced,
        (profile, _) => profile,
    }
}

/// Every value of a built-in profile, as `backgroundActivitySettings.ts` has them.
fn preset(profile: ActivityProfile) -> ActivityOverrides {
    let second = 1_000;
    let minute = 60 * second;
    let (fetch, health, active, idle, pauses) = match profile {
        ActivityProfile::Performance => {
            (15 * second, minute, 30 * second, 2 * minute, [true, false, false, false])
        }
        ActivityProfile::BatterySaver => (0, 15 * minute, minute, 10 * minute, [true; 4]),
        _ => (30 * second, 5 * minute, 30 * second, 5 * minute, [true, true, true, false]),
    };
    ActivityOverrides {
        automatic_git_fetch_interval: Some(fetch),
        provider_health_refresh_interval: Some(health),
        host_power_monitor_active_interval: Some(active),
        host_power_monitor_idle_interval: Some(idle),
        pause_when_host_locked: Some(pauses[0]),
        pause_when_host_low_power: Some(pauses[1]),
        pause_when_client_low_power: Some(pauses[2]),
        pause_when_on_battery: Some(pauses[3]),
    }
}

fn resolved(activity: &BackgroundActivity) -> ActivityOverrides {
    let base = preset(base(activity));
    if activity.profile != ActivityProfile::Custom {
        return base;
    }
    let own = &activity.overrides;
    ActivityOverrides {
        automatic_git_fetch_interval: own
            .automatic_git_fetch_interval
            .or(base.automatic_git_fetch_interval),
        provider_health_refresh_interval: own
            .provider_health_refresh_interval
            .or(base.provider_health_refresh_interval),
        host_power_monitor_active_interval: own
            .host_power_monitor_active_interval
            .or(base.host_power_monitor_active_interval),
        host_power_monitor_idle_interval: own
            .host_power_monitor_idle_interval
            .or(base.host_power_monitor_idle_interval),
        pause_when_host_locked: own.pause_when_host_locked.or(base.pause_when_host_locked),
        pause_when_host_low_power: own.pause_when_host_low_power.or(base.pause_when_host_low_power),
        pause_when_client_low_power: own
            .pause_when_client_low_power
            .or(base.pause_when_client_low_power),
        pause_when_on_battery: own.pause_when_on_battery.or(base.pause_when_on_battery),
    }
}

fn interval(activity: &BackgroundActivity) -> u64 {
    resolved(activity).provider_health_refresh_interval.unwrap_or_default().div_ceil(1_000)
}

fn with_interval(activity: &BackgroundActivity, seconds: Option<u64>) -> BackgroundActivity {
    let profile = base(activity);
    let own = preset(profile);
    let overrides = ActivityOverrides {
        provider_health_refresh_interval: seconds
            .map(|seconds| seconds * 1_000)
            .or(own.provider_health_refresh_interval),
        ..resolved(activity)
    };
    // Values that match the profile again are the profile, not a custom one.
    if overrides == own {
        return BackgroundActivity { profile, ..BackgroundActivity::default() };
    }
    BackgroundActivity {
        profile: ActivityProfile::Custom,
        base_profile: Some(profile),
        overrides,
        ..BackgroundActivity::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_interval_of_its_own_makes_the_profile_custom_and_back() {
        let saver =
            BackgroundActivity { profile: ActivityProfile::BatterySaver, ..Default::default() };
        assert_eq!(interval(&saver), 900);
        let own = with_interval(&saver, Some(60));
        assert_eq!((own.profile, own.base_profile), (ActivityProfile::Custom, Some(saver.profile)));
        assert_eq!(own.overrides.automatic_git_fetch_interval, Some(0));
        assert_eq!(interval(&own), 60);
        assert_eq!(with_interval(&own, None), saver);
    }
}
