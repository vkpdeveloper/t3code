//! Finds, downloads and installs new versions of this app. It looks on its own, and downloads or
//! installs only when asked.

#[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
mod bundle;
#[cfg(target_os = "macos")]
pub(crate) use bundle::before_launch;
mod feed;
mod install;
mod prompt;

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use rune::{QuitReason, Tx};
use serde_json::{Map, Value};
use t3_core::App;
use t3_prefs::t;
use t3_sidebar_chrome::{AppUpdate, UpdateStage};
use t3_store::Timestamp;

pub use feed::Track;
use feed::{Policy, Release, Source};
use install::{Download, Kind, Next};
pub(crate) use prompt::check_from_menu;

const FIRST_CHECK: Duration = Duration::from_secs(15);
const EVERY: Duration = Duration::from_secs(60 * 60);
const RETRY: Duration = Duration::from_secs(2 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateStatus {
    /// This build does not update. [`Updates::message`] says why.
    Off,
    Idle,
    Checking,
    UpToDate,
    Available,
    /// There is a newer version, but this copy has to be replaced by hand.
    Manual,
    Downloading,
    Ready,
    Installing,
    Failed,
}

/// Read it with [`updates`]. [`UpdateChanged`] is emitted after each change.
pub struct Updates {
    pub status: UpdateStatus,
    pub track: Track,
    pub current: &'static str,
    /// The version on offer or downloaded.
    pub version: Option<String>,
    /// As the release's author wrote them, in Markdown or HTML.
    pub notes: Option<String>,
    pub percent: u8,
    pub checked_at: Option<Timestamp>,
    /// Why it is off, or what went wrong last.
    pub message: Option<String>,
    /// Why a copy that could update itself cannot do so where it is.
    refusal: Option<&'static str>,
    /// macOS will take the next version for an app it has not met.
    is_unknown_to_system: bool,
    kind: Kind,
    source: Option<Source>,
    nightly_allowed: bool,
    release: Option<Release>,
    download: Option<Download>,
    /// Checks for another track, or from before the last one, are ignored.
    turn: u64,
}

pub struct UpdateChanged;

/// For a copy that cannot replace itself.
const HOW_TO_UPDATE: &str = if cfg!(target_os = "macos") {
    "This copy can\u{2019}t install updates. Download the new version and move it to your Applications folder."
} else {
    "This copy can\u{2019}t install updates. Run the AppImage directly or install the .deb on Ubuntu or Debian."
};

impl Updates {
    /// What the person does about a [`UpdateStatus::Manual`] update.
    pub fn how_to_update(&self) -> &'static str {
        self.refusal.unwrap_or(HOW_TO_UPDATE)
    }

    /// What to expect after the restart, when that is more than the restart.
    pub fn after_restart(&self) -> Option<&'static str> {
        self.is_unknown_to_system.then_some(
            "macOS may then ask for your password, and ask again for permissions such as screen recording.",
        )
    }
}

pub fn updates(app: &App) -> &Updates {
    app.get::<Updates>()
}

pub(crate) fn register(app: &mut App) {
    let (track, chosen) = saved_track();
    let current = t3_server_updates::app_version();
    let policy = feed::policy();
    let packaged = feed::resources()
        .and_then(|dir| std::fs::read_to_string(dir.join("app-update.yml")).ok())
        .as_deref()
        .and_then(Source::parse);
    let mut updates = Updates {
        status: UpdateStatus::Idle,
        // Without a choice, an install follows the track it was built for.
        track: if chosen { track } else { Track::of(current) },
        current,
        version: None,
        notes: None,
        percent: 0,
        checked_at: None,
        message: None,
        refusal: None,
        is_unknown_to_system: false,
        kind: Kind::find(),
        source: packaged,
        nightly_allowed: true,
        release: None,
        download: None,
        turn: 0,
    };
    #[cfg(target_os = "macos")]
    if updates.kind == Kind::Mac {
        updates.refusal = bundle::Bundle::own().and_then(|bundle| bundle.refusal());
        if updates.refusal.is_some() {
            updates.kind = Kind::Manual;
        }
    }
    let mut off = None;
    match policy {
        Policy::Open => {}
        Policy::Off(message) => off = Some(message),
        Policy::Limited { source, nightly, message } => {
            updates.nightly_allowed = nightly;
            if let Some(url) = source {
                updates.source = updates.source.take().map(|packaged| packaged.at(&url));
            }
            if !nightly && updates.track == Track::Nightly {
                off = Some(format!(
                    "{message} Switch to the stable channel to keep getting updates."
                ));
            }
        }
    }
    let off = off.or_else(|| own_reason(&updates).map(str::to_owned));
    if let Some(message) = off {
        updates.status = UpdateStatus::Off;
        updates.message = Some(message);
    }
    app.insert(updates);
    prompt::register(app);
    show(app);
    #[cfg(target_os = "macos")]
    settle(app);
    if can_check(app) {
        later(app, FIRST_CHECK);
    }
}

/// The first thing the program does, so an update that got here counts as started.
#[cfg(target_os = "macos")]
pub(crate) fn mark_started() {
    if let Some(bundle) = bundle::Bundle::own() {
        bundle.mark_started();
    }
}

/// Lets go of the old app once this one has worked for a moment.
#[cfg(target_os = "macos")]
fn settle(app: &App) {
    const WORKS: Duration = Duration::from_secs(3);
    t3_ui::after(app, WORKS, |app, tx| {
        let handle = app.handle.clone();
        let work = move || {
            let Some(bundle) = bundle::Bundle::own() else { return };
            let ended = bundle.settle();
            let is_unknown = bundle.is_unknown_to_system();
            let Some(handle) = handle else { return };
            handle.update(move |app: &mut App, tx: &mut Tx| {
                app.get_mut::<Updates>().is_unknown_to_system = is_unknown;
                if ended == bundle::Ended::PutBack {
                    let words = "The new version did not start, so this one was put back.";
                    let notice = t3_ui::Toast::error(t(app, "Update failed", &[]));
                    let words = t(app, words, &[]);
                    t3_ui::toast(app, tx, notice.description(words).persistent());
                }
            });
        };
        if rune::task::spawn("update-settle", work).is_err() {
            tx.animated();
        }
    });
}

fn own_reason(updates: &Updates) -> Option<&'static str> {
    if cfg!(debug_assertions) || rune::is_headless() {
        return Some("Automatic updates are only available in packaged production builds.");
    }
    if updates.source.is_none() {
        return Some("Automatic updates are not available because no update feed is configured.");
    }
    let flag = std::env::var("T3CODE_DISABLE_AUTO_UPDATE").unwrap_or_default();
    matches!(flag.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")
        .then_some("Automatic updates are disabled by the T3CODE_DISABLE_AUTO_UPDATE setting.")
}

fn can_check(app: &App) -> bool {
    use UpdateStatus::*;
    !matches!(updates(app).status, Off | Checking | Downloading | Installing)
}

/// Looks on its own after `wait`, then every hour.
fn later(app: &App, wait: Duration) {
    let Some(handle) = app.handle.clone() else { return };
    // Without a thread to wait on, the menu still checks when asked.
    let _ = rune::task::spawn_after("update-check", wait, move || {
        handle.update_if(|app: &mut App, tx: &mut Tx| {
            later(app, EVERY);
            let can = can_check(app);
            if can {
                look(app, tx, true, |_, _| {});
            }
            can
        });
    });
}

fn change(app: &mut App, tx: &mut Tx, status: UpdateStatus) {
    app.get_mut::<Updates>().status = status;
    show(app);
    app.emit(tx, UpdateChanged);
}

/// Looks for a newer version now.
pub fn check(app: &mut App, tx: &mut Tx) {
    if can_check(app) {
        look(app, tx, false, |_, _| {});
    }
}

fn look(app: &mut App, tx: &mut Tx, retry: bool, done: fn(&mut App, &mut Tx)) {
    let Some(handle) = app.handle.clone() else { return };
    let updates = app.get_mut::<Updates>();
    let Some(source) = updates.source.clone() else { return };
    updates.turn += 1;
    updates.message = None;
    let (turn, track) = (updates.turn, updates.track);
    change(app, tx, UpdateStatus::Checking);
    let work = move || {
        let found = source.newest(track);
        handle.update(move |app: &mut App, tx: &mut Tx| {
            if app.get::<Updates>().turn != turn {
                return;
            }
            let failed = found.is_err();
            found_release(app, tx, found);
            if failed && retry {
                retry_once(app, turn);
            }
            done(app, tx);
        });
    };
    if rune::task::spawn("update-check", work).is_err() {
        found_release(app, tx, Err("Could not check for updates.".into()));
    }
}

/// One more try after a failed check, not one after every failure, so an outage stays quiet.
fn retry_once(app: &App, turn: u64) {
    let Some(handle) = app.handle.clone() else { return };
    let _ = rune::task::spawn_after("update-retry", RETRY, move || {
        handle.update_if(move |app: &mut App, tx: &mut Tx| {
            let again = updates(app).turn == turn && can_check(app);
            if again {
                look(app, tx, false, |_, _| {});
            }
            again
        });
    });
}

fn found_release(app: &mut App, tx: &mut Tx, found: Result<Release, String>) {
    let updates = app.get_mut::<Updates>();
    updates.checked_at = Some(Timestamp::now());
    let ready = updates.download.as_ref().map(|download| download.version.clone());
    let manual = updates.kind == Kind::Manual;
    let status = match found {
        // What is downloaded stays ready, whatever the server says now.
        Err(_) if ready.is_some() => UpdateStatus::Ready,
        Err(error) => {
            updates.message = Some(error);
            UpdateStatus::Failed
        }
        Ok(release) if release.is_offer(updates.track, updates.current, manual) => {
            let version = release.manifest.version.clone();
            let known = ready.as_ref() == Some(&version);
            updates.version = Some(version);
            updates.notes = release.manifest.release_notes.clone();
            updates.release = Some(release);
            if known {
                UpdateStatus::Ready
            } else if manual {
                UpdateStatus::Manual
            } else {
                updates.download = None;
                UpdateStatus::Available
            }
        }
        Ok(_) if ready.is_some() => UpdateStatus::Ready,
        Ok(_) if !manual && Track::of(updates.current) != updates.track => {
            let (build, saved) = (Track::of(updates.current).label(), updates.track.label());
            updates.message = Some(format!(
                "This {build} build can't update from the {saved} track on its own. Switch the update track back to {build}."
            ));
            UpdateStatus::Failed
        }
        Ok(_) => {
            (updates.version, updates.notes, updates.release) = (None, None, None);
            UpdateStatus::UpToDate
        }
    };
    change(app, tx, status);
}

/// Downloads the version on offer and verifies it. It installs with [`install`].
pub fn download(app: &mut App, tx: &mut Tx) {
    let Some(handle) = app.handle.clone() else { return };
    let updates = app.get_mut::<Updates>();
    if updates.status != UpdateStatus::Available {
        return;
    }
    let (Some(release), kind) = (updates.release.clone(), updates.kind) else { return };
    updates.percent = 0;
    updates.message = None;
    change(app, tx, UpdateStatus::Downloading);
    let work = move || {
        let mut shown = 0;
        let progress = |done: u64, total: u64| {
            let percent = (done.saturating_mul(10) / total.max(1) * 10) as u8;
            if percent > shown {
                shown = percent;
                handle.update(move |app: &mut App, tx: &mut Tx| {
                    app.get_mut::<Updates>().percent = percent;
                    change(app, tx, UpdateStatus::Downloading);
                });
            }
        };
        let result = install::download(&release, kind, progress);
        handle.update(move |app: &mut App, tx: &mut Tx| downloaded(app, tx, result));
    };
    if rune::task::spawn("update-download", work).is_err() {
        downloaded(app, tx, Err("Could not start the download.".into()));
    }
}

fn downloaded(app: &mut App, tx: &mut Tx, result: Result<Download, String>) {
    let updates = app.get_mut::<Updates>();
    let status = match result {
        Ok(download) => {
            updates.download = Some(download);
            UpdateStatus::Ready
        }
        Err(error) => {
            updates.message = Some(error);
            UpdateStatus::Available
        }
    };
    change(app, tx, status);
    if status == UpdateStatus::Ready {
        prompt::ask_to_restart(app, tx);
    }
}

/// Installs what [`download`] fetched and restarts. Ask first: running tasks stop.
pub fn install(app: &mut App, tx: &mut Tx) {
    let Some(handle) = app.handle.clone() else { return };
    let updates = app.get_mut::<Updates>();
    if updates.status != UpdateStatus::Ready {
        return;
    }
    let (Some(download), kind) = (updates.download.clone(), updates.kind) else { return };
    updates.message = None;
    change(app, tx, UpdateStatus::Installing);
    let work = move || {
        let intact = download.is_intact();
        let result = intact.then(|| install::install(&download, kind));
        handle.update(move |app: &mut App, tx: &mut Tx| match result {
            Some(Ok(Next::Relaunch)) => tx.request_relaunch_with_reason(QuitReason::Update),
            Some(Ok(Next::Quit)) => tx.request_quit_with_reason(QuitReason::Update),
            Some(Err(error)) => {
                app.get_mut::<Updates>().message = Some(error);
                change(app, tx, UpdateStatus::Ready);
            }
            None => {
                app.get_mut::<Updates>().download = None;
                change(app, tx, UpdateStatus::Available);
                self::download(app, tx);
            }
        });
    };
    if rune::task::spawn("update-install", work).is_err() {
        change(app, tx, UpdateStatus::Ready);
    }
}

/// Why a track cannot be chosen here, or nothing.
pub fn track_blocked(app: &App, track: Track) -> bool {
    track == Track::Nightly && !updates(app).nightly_allowed
}

/// Follows another track and looks there. A download from the old one is dropped.
pub fn set_track(app: &mut App, tx: &mut Tx, track: Track) {
    use UpdateStatus::*;
    let updates = app.get::<Updates>();
    if updates.track == track
        || track_blocked(app, track)
        || matches!(updates.status, Downloading | Installing)
    {
        return;
    }
    // This waits for a small file, so the choice is safe before the check starts.
    if let Err(error) = save_track(track) {
        app.get_mut::<Updates>().message = Some(error.to_string());
        return app.emit(tx, UpdateChanged);
    }
    let updates = app.get_mut::<Updates>();
    updates.track = track;
    (updates.version, updates.notes, updates.release) = (None, None, None);
    if let Some(old) = updates.download.take() {
        let _ = std::fs::remove_file(old.path);
    }
    let reason = own_reason(updates);
    if updates.status == Off && (reason.is_some() || !updates.nightly_allowed) {
        return app.emit(tx, UpdateChanged);
    }
    look(app, tx, false, |_, _| {});
}

fn settings_file() -> PathBuf {
    t3_prefs::state_dir().join("desktop-settings.json")
}

fn read_settings() -> Map<String, Value> {
    let bytes = std::fs::read(settings_file()).unwrap_or_default();
    serde_json::from_slice(&bytes).unwrap_or_default()
}

/// The track, and whether the user picked it. The Electron app keeps it in the same place.
fn saved_track() -> (Track, bool) {
    let file = read_settings();
    let nightly = file.get("updateChannel").and_then(Value::as_str) == Some("nightly");
    let chosen = file.get("updateChannelConfiguredByUser").and_then(Value::as_bool);
    (if nightly { Track::Nightly } else { Track::Stable }, chosen == Some(true))
}

fn save_track(track: Track) -> io::Result<()> {
    let mut file = read_settings();
    let name = if track == Track::Nightly { "nightly" } else { "latest" };
    file.insert("updateChannel".into(), name.into());
    file.insert("updateChannelConfiguredByUser".into(), true.into());
    let path = settings_file();
    std::fs::create_dir_all(t3_prefs::state_dir())?;
    let next = path.with_extension("json.rune");
    std::fs::write(&next, serde_json::to_vec_pretty(&file)?)?;
    std::fs::rename(next, path)
}

/// What the button in the sidebar says and does.
fn show(app: &mut App) {
    use UpdateStatus::*;
    let updates = app.get::<Updates>();
    let version = updates.version.clone().unwrap_or_default();
    let versioned = |text: &str| t(app, text, &[("version", version.clone().into())]);
    let failed = updates.message.is_some();
    let (stage, tooltip) = match updates.status {
        Off | Idle | UpToDate => (UpdateStage::Idle, t(app, "Up to date", &[])),
        Manual => (UpdateStage::Available, t(app, "Manual update required", &[])),
        Checking => (UpdateStage::Checking, t(app, "Checking for updates", &[])),
        Available if failed => {
            (UpdateStage::Available, versioned("Download failed for {version}. Click to retry."))
        }
        Available => (UpdateStage::Available, versioned("Update {version} ready to download")),
        Downloading => (
            UpdateStage::Downloading(f32::from(updates.percent) / 100.0),
            t(
                app,
                "Downloading update ({percent}%)",
                &[("percent", u32::from(updates.percent).into())],
            ),
        ),
        Ready | Installing if failed => {
            (UpdateStage::Ready, versioned("Install failed for {version}. Click to retry."))
        }
        Ready | Installing => (
            UpdateStage::Ready,
            versioned("Update {version} downloaded. Click to restart and install."),
        ),
        Failed => (UpdateStage::Idle, updates.message.clone().unwrap_or_default()),
    };
    if updates.status == Off {
        // A build that cannot update has no button to offer.
        return;
    }
    app.insert(AppUpdate { stage, tooltip, press: prompt::press, warning: None });
}
