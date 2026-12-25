//! The Usage page, and the limit meters shown elsewhere.

use t3_core::{App, Slot};
use t3_prefs::keys;

mod access;
mod breakdown;
mod chart;
mod credits;
mod header;
mod limits;
mod limits_view;
mod look;
mod merge;
mod meter;
mod meter_view;
mod model_dialog;
mod notices;
mod overview;
mod page;
mod pools;
mod price_table;
mod prices;
mod prices_view;
mod segment;
mod shares;
mod state;
#[cfg(test)]
mod tests;
mod window;
mod wire;

pub use meter_view::{limit_bars, limit_meter, open_limits};

pub fn register(app: &mut App) {
    state::register(app);
    app.fill(Slot::Page("usage"), page::view);
    app.fill(Slot::Overlay("usage-access"), |app, _| {
        access::dialog(app);
        rune::el()
    });
    keys::when(app, "usagePageOpen", |app, _| app.route == state::PAGE);
    app.command("usage.open", state::toggle_page);
    app.command("usage.cost", |app, tx| state::choose_metric(app, tx, state::Metric::Cost));
    app.command("usage.tokens", |app, tx| state::choose_metric(app, tx, state::Metric::Tokens));
    app.command("usage.limits", |app, tx| state::choose_metric(app, tx, state::Metric::Limits));
    app.command("usage.period.day", |app, tx| period(app, tx, 1));
    app.command("usage.period.week", |app, tx| period(app, tx, 7));
    app.command("usage.period.month", |app, tx| period(app, tx, 30));
    app.command("usage.period.quarter", |app, tx| period(app, tx, 90));
}

/// Limits are always current, so they have no period.
fn period(app: &mut App, tx: &mut rune::Tx, days: u32) {
    if !app.get::<state::Usage>().showing_limits() {
        state::choose_period(app, tx, days);
    }
}
