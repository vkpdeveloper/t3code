//! The first page of a new install: an optional sign-in to T3 Connect, before the agents.

use rune::{Cx, El, ScrollSpec, col, row, text};
use t3_cloud::Status;
use t3_core::App;
use t3_prefs::{client, server, t, ui_state};
use t3_ui::{font, motion, text_button};

use crate::welcome::Welcome;
use crate::welcome_view::HEADLINE;

const SKIPPED: &str = "welcome.sign-in-skipped";
/// Room for three buttons, so "Skip for now" does not move when they arrive.
const BUTTONS: f32 = 136.0;

/// Whether the environment's managed policy turns `limit` off.
pub fn denies(app: &App, environment: &str, limit: &str) -> bool {
    server::config(app, environment)
        .and_then(|config| config.get("managedPolicy"))
        .is_some_and(|policy| policy["limits"][limit] == false)
}

/// Only a new install that could sign in and has not is asked, and only once.
pub fn is_asked(app: &App) -> bool {
    let welcome = app.get::<Welcome>();
    welcome.is_first_run
        && t3_cloud::is_configured(app)
        && matches!(t3_cloud::status(app), Status::Loading | Status::SignedOut)
        && !t3_cloud::has_no_sign_in(app)
        && client::settings(app).onboarding_completed_at.is_none()
        && !welcome.environment.as_ref().is_some_and(|home| denies(app, home, "connect"))
        && !ui_state::get(app, SKIPPED).unwrap_or(false)
}

pub fn page(app: &App, cx: &mut Cx<App>) -> El {
    let c = &app.colors;
    let title = text(t(app, "Welcome to T3 Code", &[]));
    let words = text(t(app, "Sign in below for the best experience", &[]));
    let buttons = t3_cloud::sign_in_buttons(app)
        .map(|buttons| buttons.key("sign-in-ways").transition(motion::swap()));
    let skip = text_button(app, "skip-sign-in", t(app, "Skip for now", &[]), |app, tx| {
        ui_state::set(app, SKIPPED, &true);
        tx.animated();
    });
    let column = col()
        .w_full()
        .max_w(392.0)
        .child(title.font(HEADLINE).color(c.text).wrap().role("heading"))
        .child(words.font(font::BODY).color(c.text_muted).wrap().mt(10.0))
        .child(col().w_full().mt(24.0).min_h(BUTTONS).children(buttons))
        .child(row().w_full().mt(20.0).justify_center().child(skip));
    let middle = col()
        .w_full()
        .min_h(cx.window_height())
        .padding(24.0)
        .items_center()
        .justify_center()
        .child(column);
    col()
        .key("welcome-sign-in")
        .w_full()
        .h_full()
        .fill(c.canvas)
        .scroll(ScrollSpec::default())
        .child(middle)
}
