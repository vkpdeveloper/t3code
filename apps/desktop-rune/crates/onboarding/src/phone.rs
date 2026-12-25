//! The phone app, and whether it could reach this computer through T3 Connect.

use std::time::Duration;

use rune::{El, Tx, col, row, text};
use t3_cloud::Status;
use t3_core::intent::Navigate;
use t3_core::{App, Route};
use t3_prefs::{server, t};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, disclosure_chevron, font, icon, motion};

use crate::account::denies;
use crate::welcome::Welcome;
use crate::welcome_view::{band, row_icon};

/// Opens the store that matches the phone.
const APP_URL: &str = "https://t3.codes/mobile";
/// How often an environment checks its own tunnel.
const RECHECK: Duration = Duration::from_secs(30);

/// Sharing is for the computer the app runs on, by somebody who may set it up.
fn is_offered(app: &App, home: &str) -> bool {
    t3_cloud::is_configured(app)
        && server::primary_environment(app).as_deref() == Some(home)
        && t3_cloud::can_link(app, home)
        && !denies(app, home, "remoteClients")
        && !denies(app, home, "connect")
}

/// Reads whether this computer is shared, which also tells whether it can be.
pub fn check(app: &mut App) {
    let Some(home) = app.get::<Welcome>().environment.clone() else { return };
    if t3_cloud::is_configured(app) && server::primary_environment(app).as_ref() == Some(&home) {
        t3_cloud::load_link(app, &home);
    }
}

fn check_later(app: &App) {
    t3_ui::after(app, RECHECK, |app, _| {
        let welcome = app.get_mut::<Welcome>();
        if welcome.phone_open {
            check(app);
            check_later(app);
        } else {
            welcome.phone_checks = false;
        }
    });
}

fn toggle(app: &mut App, tx: &mut Tx) {
    let welcome = app.get_mut::<Welcome>();
    welcome.phone_open = !welcome.phone_open;
    if welcome.phone_open && !std::mem::replace(&mut welcome.phone_checks, true) {
        check(app);
        check_later(app);
    }
    tx.animated();
}

pub fn section(app: &App, home: &str) -> Option<El> {
    if !is_offered(app, home) {
        return None;
    }
    let c = &app.colors;
    let welcome = app.get::<Welcome>();
    let open = welcome.phone_open;
    let button = Button::new(t(app, if open { "Hide" } else { "Set up" }, &[]))
        .key("phone-toggle")
        .kind(ButtonKind::Ghost)
        .size(ButtonSize::Xs)
        .trail_el(disclosure_chevron(app, open, 14.0))
        .on_press(toggle)
        .build(app);
    let label = text(t(app, "Use T3 Code on your phone", &[])).font(font::BODY_MEDIUM);
    let header = row()
        .w_full()
        .min_h(40.0)
        .gap(12.0)
        .items_center()
        .child(row_icon(icon(Icon::Smartphone, 16.0).color(c.text_muted)))
        .child(label.color(c.text).grow(1.0).min_w(0.0).truncate())
        .child(button.expanded(open));
    let scan = words(app, "Scan with your phone to get the app.");
    let steps = col().grow(1.0).min_w(0.0).gap(20.0).child(step(app, "1", vec![scan])).child(step(
        app,
        "2",
        reach(app, home),
    ));
    let code =
        welcome.phone_code.get_or_init(|| t3_ui::qr(APP_URL)).as_ref().map(|code| {
            t3_ui::qr_card(code, 124.0, t(app, "T3 Code app for iPhone and Android", &[]))
        });
    let body = row()
        .w_full()
        .gap(32.0)
        .pt(8.0)
        .pb(12.0)
        .pl(32.0)
        .items_center()
        .child(steps)
        .children(code);
    let rows = col().w_full().child(header).child(motion::expand("phone-steps", open, body));
    Some(band(app, t(app, "Phone", &[]), None, rows))
}

fn words(app: &App, words: &str) -> El {
    text(t(app, words, &[])).font(font::BODY).color(app.colors.text).wrap()
}

fn step(app: &App, number: &'static str, parts: Vec<El>) -> El {
    let number = text(number).font(font::BODY).color(app.colors.text_muted).w(12.0);
    row()
        .w_full()
        .gap(12.0)
        .items_start()
        .child(number)
        .child(col().grow(1.0).min_w(0.0).gap(8.0).items_start().children(parts))
}

/// What is left to do before the phone can reach this computer.
fn reach(app: &App, home: &str) -> Vec<El> {
    let action = |label: &str, press: fn(&mut App, &mut Tx)| {
        Button::new(t(app, label, &[]))
            .key("phone-connect")
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Xs)
            .on_press(press)
            .build(app)
    };
    let settings: fn(&mut App, &mut Tx) =
        |app, tx| app.emit(tx, Navigate(Route::Settings("access")));
    let account = match t3_cloud::status(app) {
        Status::SignedIn(account) => account,
        status => {
            let sign_in = match status {
                Status::LoadFailed(_) => action("Retry sign-in", t3_cloud::retry),
                _ => action("Sign in to T3 Connect", t3_cloud::open_sign_in),
            };
            let help = "Sign in to T3 Connect here, then in the app with the same account.";
            return vec![words(app, help), sign_in];
        }
    };
    let Some(link) = t3_cloud::link_state(app, home) else {
        if t3_cloud::link_error(app, home).is_none() {
            return vec![words(app, "Checking T3 Connect…")];
        }
        let failed = words(app, "Could not check T3 Connect.");
        return vec![failed, action("Check T3 Connect", settings)];
    };
    let shared =
        t3_cloud::has_active_tunnel(app, home) && link.cloud_user_id.as_ref() == Some(&account.id);
    if !shared {
        let help = "Signed in. Share this computer so the app can reach it.";
        return vec![words(app, help), action("Set up T3 Connect", settings)];
    }
    match link.reachability.as_ref().and_then(|reach| reach["status"].as_str()) {
        None => {
            let on =
                "T3 Connect is on for this computer. Sign in to the app with the same account.";
            vec![words(app, on)]
        }
        Some("reachable") => {
            let mark = icon(Icon::Check, 16.0).color(app.colors.success).mt(2.0);
            let help =
                "Your phone can reach this computer. Sign in to the app with the same account.";
            let help = words(app, help).grow(1.0).min_w(0.0);
            vec![row().w_full().gap(6.0).items_start().child(mark).child(help)]
        }
        Some(_) => {
            let help = "T3 Connect is on, but the app cannot reach this computer.";
            vec![words(app, help), action("Check T3 Connect", settings)]
        }
    }
}
