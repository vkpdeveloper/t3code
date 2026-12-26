//! Which connected machines can have bots, and what keeps the others from it.

use rune::{El, Tx, col, row, text};
use t3_core::{App, EnvironmentId};
use t3_prefs::{Arg, server, t};
use t3_ui::{Button, ButtonKind, ButtonSize, font};

use crate::copy;

/// Connected machines with bots on, this one first.
pub fn ready(app: &App) -> Vec<EnvironmentId> {
    let primary = server::primary_environment(app);
    let on = app.environments.keys().filter(|it| server::settings(app, it).bots_enabled);
    let mut ready: Vec<_> = on.cloned().collect();
    ready.sort_by_key(|it| (Some(it) != primary.as_ref(), copy::machine_name(app, it)));
    ready
}

/// Whether a machine could have bots but has them off.
pub fn is_off(app: &App, environment: &str) -> bool {
    server::has_setting(app, environment, "botsEnabled")
        && !server::settings(app, environment).bots_enabled
}

/// Machines with bots off, each with the way to turn them on.
pub fn not_ready(app: &App) -> Option<El> {
    let mut off: Vec<_> = app.environments.iter().filter(|(id, _)| is_off(app, id)).collect();
    off.sort_by_key(|(_, it)| &it.label);
    if off.is_empty() {
        return None;
    }
    let rows = off.into_iter().map(|(id, it)| {
        let words = t(app, "{machine}: Bots is off", &[("machine", Arg::from(&*it.label))]);
        let id = id.clone();
        let on = Button::new(t(app, "Turn on Bots", &[]))
            .key(format!("bots-on-{id}"))
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Xs)
            .on_press(move |app: &mut App, tx: &mut Tx| {
                server::update(app, tx, &id, |settings| settings.bots_enabled = true);
            });
        row()
            .w_full()
            .gap(8.0)
            .items_center()
            .child(
                text(words)
                    .font(font::SMALL)
                    .color(app.colors.text_muted)
                    .truncate()
                    .grow(1.0)
                    .shrink(),
            )
            .child(on.build(app))
    });
    Some(col().w_full().gap(4.0).children(rows))
}
