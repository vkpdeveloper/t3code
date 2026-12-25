//! What a machine is and how it is reached, each fact only when it is known.

use rune::{El, GridTrack, el, text};
use t3_core::App;
use t3_prefs::{t, t_in, tr};
use t3_ui::font;

use crate::state::Entry;
use crate::words::uptime;

pub fn list(app: &App, entry: &Entry) -> Option<El> {
    let c = &app.colors;
    let facts = facts(app, entry);
    if facts.is_empty() {
        return None;
    }
    let cells = facts.into_iter().flat_map(|(name, value)| {
        [
            text(name).font(font::SMALL).color(c.text_muted),
            text(value).font(font::SMALL).color(c.text).wrap_anywhere().min_w(0.0),
        ]
    });
    let list = el()
        .w_full()
        .pt(16.0)
        .grid_columns(&[GridTrack::auto(), GridTrack::fr(1.0)])
        .gaps(6.0, 24.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], c.hairline)
        .children(cells);
    Some(list)
}

fn facts(app: &App, entry: &Entry) -> Vec<(String, String)> {
    let card = entry.card.as_deref();
    let snapshot = entry.snapshot();
    let up = snapshot.map(|it| it.uptime_seconds).filter(|seconds| *seconds > 0);
    let latency = card.and_then(|card| card.latency_ms);
    let tailscale = card.and_then(|card| card.tailscale.as_ref());
    let updates = card.and_then(|card| card.slow.as_ref()?.pending_updates);
    let fans = snapshot.and_then(|it| it.fans_rpm.as_ref()).filter(|fans| !fans.is_empty());
    let fans = fans.map(|fans| {
        let speeds: Vec<String> = fans.iter().map(|rpm| tr(app).count(*rpm)).collect();
        t!(app, "{speed} rpm", speed = speeds.join(", "))
    });
    let battery = snapshot.and_then(|it| it.battery.as_ref()).and_then(|battery| {
        joined([
            battery.health_percent.map(|it| t!(app, "Health: {percent}%", percent = it)),
            battery.charge_limit_percent.map(|it| t!(app, "Charges to {percent}%", percent = it)),
        ])
    });
    let versions = card.and_then(|card| {
        joined([
            card.t3_version.as_ref().map(|it| t!(app, "T3 Code {version}", version = it)),
            card.agent_version.as_ref().map(|it| t!(app, "Agent {version}", version = it)),
            card.kernel.as_ref().map(|it| t!(app, "Kernel {version}", version = it)),
        ])
    });
    let named = |context, name| t_in(app, context, name, &[]);
    let load = |name| named("machine load row label", name);
    let facts = [
        (t!(app, "System"), card.and_then(|card| card.os_name.clone())),
        (
            named("how long a computer has been running", "Uptime"),
            up.map(|seconds| uptime(app, seconds)),
        ),
        (named("the environment a machine is reached through", "Via"), entry.via.clone()),
        (
            named("network round trip time", "Latency"),
            latency.map(|it| t!(app, "{milliseconds} ms", milliseconds = it)),
        ),
        (
            t!(app, "Tailscale"),
            tailscale.map(|it| match &it.relay {
                _ if it.direct => t!(app, "Direct"),
                None => t!(app, "Relayed"),
                Some(region) => t!(app, "Relayed via {region}", region = region),
            }),
        ),
        (load("Fans"), fans),
        (load("Battery"), battery),
        (
            named("software updates", "Updates"),
            updates.filter(|it| *it > 0).map(|it| t!(app, "{count} available", count = it)),
        ),
        (t!(app, "Versions"), versions),
    ];
    facts.into_iter().filter_map(|(name, value)| Some((name, value?))).collect()
}

fn joined<const N: usize>(parts: [Option<String>; N]) -> Option<String> {
    let parts: Vec<String> = parts.into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}
