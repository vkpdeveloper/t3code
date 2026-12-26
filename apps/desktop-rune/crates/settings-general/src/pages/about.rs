//! This app: its version and updates, the phone apps, and the legal pages.

use rune::{Cx, El, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, Route};
use t3_desktop::{self as desktop, Track, UpdateStatus, Updates};
use t3_prefs::{server, t, t_in};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, SettingsRow, Toast, copy_button, font, link, open_link,
    toast,
};

use super::{page, telemetry_view};
use crate::rows::{choice, named, section};

pub const PRIVACY_POLICY: &str = "https://t3.codes/privacy-policy";
const IOS: &str = "https://apps.apple.com/us/app/t3-code-remote-claude-more/id6787819824";
const ANDROID: &str = "https://play.google.com/store/apps/details?id=com.t3tools.t3code";
const DOWNLOADS: &str = "https://t3.codes/download";
const NIGHTLY_DOWNLOADS: &str = "https://t3.codes/download?channel=nightly";

pub fn register(app: &mut App) {
    // A press on the version row's button says when a check fails; background checks stay quiet.
    app.on::<desktop::UpdateChanged>(|app, tx, _| {
        let Some(updates) = app.try_get::<Updates>() else { return };
        if !app.shows(&Route::Settings("about")) || updates.status != UpdateStatus::Failed {
            return;
        }
        let failed = Toast::error(t(app, "Could not check for updates", &[])).key("update-check");
        let failed = match &updates.message {
            Some(reason) => failed.description(reason),
            None => failed,
        };
        toast(app, tx, failed);
    });
}

pub fn view(app: &App, _cx: &mut Cx<App>) -> El {
    page([section(app, "App", this_app(app)), section(app, "Legal", legal(app))])
}

fn button(key: &str, label: String) -> Button {
    Button::new(label).key(key).kind(ButtonKind::Outline).size(ButtonSize::Sm)
}

fn this_app(app: &App) -> Vec<El> {
    let mut rows: Vec<El> = organization(app).into_iter().collect();
    if let Some(updates) = app.try_get::<Updates>() {
        rows.extend([version(app, updates), track(app, updates)]);
    }
    let phones = row()
        .gap(8.0)
        .child(
            button("ios-app", t(app, "iPhone and iPad", &[]))
                .on_press(|app, tx| open_link(app, tx, IOS))
                .build(app),
        )
        .child(
            button("android-app", "Android".into())
                .on_press(|app, tx| open_link(app, tx, ANDROID))
                .build(app),
        );
    rows.push(
        named(app, "mobile-app")
            .description(t(app, "Connect to your server from your phone or tablet.", &[]))
            .control(phones)
            .build(app),
    );
    if server::primary_environment(app).is_some() {
        let open = button("welcome-open", t_in(app, "verb, opens a page", "Open", &[]))
            .on_press(|app, tx| app.emit(tx, Navigate(Route::Page("welcome"))));
        rows.push(
            named(app, "welcome-page")
                .description(t(
                    app,
                    "See your agents, import projects, and set up your phone.",
                    &[],
                ))
                .control(open.build(app))
                .build(app),
        );
    }
    rows
}

fn organization(app: &App) -> Option<El> {
    let policy = server::config(app, &server::primary_environment(app)?)?.get("managedPolicy")?;
    let organization = policy["organization"].as_str()?;
    let about = "This environment is managed by {organization}. Some settings and features follow its policy.";
    let row = SettingsRow::new("organization", t(app, "Organization", &[])).description(t(
        app,
        about,
        &[("organization", organization.into())],
    ));
    let row = match policy["supportUrl"].as_str().map(str::to_owned) {
        Some(url) => row.control(
            button("organization-help", t(app, "Get help", &[]))
                .on_press(move |app, tx| open_link(app, tx, &url))
                .build(app),
        ),
        None => row,
    };
    Some(row.build(app))
}

fn version(app: &App, updates: &Updates) -> El {
    use UpdateStatus::*;
    let say = |source: &str| t(app, source, &[]);
    let (label, press): (String, Option<t3_core::Command>) = match updates.status {
        Available => (say("Download"), Some(desktop::download_update)),
        Ready => (say("Install"), Some(desktop::install_update)),
        Checking => (say("Checking…"), None),
        Downloading => (say("Downloading…"), None),
        Installing => (say("Installing…"), None),
        UpToDate => (say("Up to Date"), Some(desktop::check_for_updates)),
        Idle | Failed | Manual => (say("Check for Updates"), Some(desktop::check_for_updates)),
        Off => (say("Check for Updates"), None),
    };
    let control =
        button("update-check", label).disabled(press.is_none()).on_press(move |app, tx| {
            if let Some(press) = press {
                press(app, tx);
            }
        });
    let description = match (updates.status, &updates.version, &updates.message) {
        (Manual, Some(version), _) => {
            let found =
                t(app, "Update {version} available", &[("version", version.as_str().into())]);
            let how = say(updates.how_to_update());
            format!("{found}. {how}")
        }
        (Available | Ready, _, Some(problem)) => say(problem),
        (Ready, ..) => updates.after_restart().map_or_else(|| say("Update available."), say),
        (Available, ..) => say("Update available."),
        (Off, _, Some(reason)) => say(reason),
        _ => say("Current version of the application."),
    };
    let current = updates.current;
    let number = row()
        .gap(4.0)
        .center_y()
        .child(text(current).font(font::MONO).color(app.colors.text_muted))
        .child(copy_button(
            app,
            "copy-version",
            &say("Copy version"),
            ButtonSize::Micro,
            move |_| current.to_owned(),
        ));
    let row = named(app, "app-version")
        .after_title(number)
        .description(description)
        .control(control.build(app));
    match updates.status {
        Manual => {
            let nightly = updates.track == Track::Nightly;
            let page = if nightly { NIGHTLY_DOWNLOADS } else { DOWNLOADS };
            row.status(link(app, &say("Open downloads"), page)).build(app)
        }
        _ => row.build(app),
    }
}

fn track(app: &App, updates: &Updates) -> El {
    let blocked = desktop::track_blocked(app, Track::Nightly);
    let tracks = [Track::Stable, Track::Nightly]
        .into_iter()
        .filter(|track| *track == updates.track || !desktop::track_blocked(app, *track))
        .map(|track| (track, t(app, track.label(), &[])))
        .collect();
    let busy = matches!(updates.status, UpdateStatus::Downloading | UpdateStatus::Installing);
    let control =
        choice(app, "update-track", tracks, Some(updates.track), busy, |app, track, tx| {
            desktop::set_track(app, tx, track);
        });
    let row = named(app, "update-track").control(control);
    if blocked {
        row.description(t(app, "Nightly builds are not available.", &[])).build(app)
    } else {
        row.build(app)
    }
}

fn legal(app: &App) -> [El; 2] {
    let policy = match telemetry_view::locked_off(app) {
        Some(off) => {
            t(app, "How we handle your data. {telemetryOff}", &[("telemetryOff", off.into())])
        }
        None => t(
            app,
            "How we handle your data, including the pseudonymous product usage data T3 Code collects.",
            &[],
        ),
    };
    let view = button("privacy-open", t(app, "View policy", &[]))
        .lead(Icon::ExternalLink)
        .on_press(|app, tx| open_link(app, tx, PRIVACY_POLICY));
    let licenses = button("licenses-open", t(app, "View licenses", &[]))
        .on_press(|app, tx| app.emit(tx, Navigate(Route::Settings("open-source-licenses"))));
    [
        named(app, "privacy-policy").description(policy).control(view.build(app)).build(app),
        named(app, "open-source-licenses")
            .description(t(
                app,
                "Notices for dependencies, assets, and optional tools used by T3 Code.",
                &[],
            ))
            .control(licenses.build(app))
            .build(app),
    ]
}
