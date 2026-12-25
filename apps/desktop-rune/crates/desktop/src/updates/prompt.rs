//! The questions around an update.

use rune::{Cx, El, Tx, el};
use t3_core::{App, Slot};
use t3_prefs::t;
use t3_ui::{Button, Dialog, close, open};

use super::{UpdateStatus, check, download, install, look, updates};

const KEY: &str = "app-update";

#[derive(Clone, Copy, PartialEq)]
enum Prompt {
    Off,
    UpToDate,
    Available,
    Downloading,
    Ready,
    Manual,
    Failed,
}

struct Asked(Prompt);

pub(super) fn register(app: &mut App) {
    app.insert(Asked(Prompt::UpToDate));
    app.fill(Slot::Overlay("app-update"), dialog);
}

fn ask(app: &mut App, tx: &mut Tx, prompt: Prompt) {
    app.insert(Asked(prompt));
    open(app, tx, KEY);
}

pub(super) fn ask_to_restart(app: &mut App, tx: &mut Tx) {
    ask(app, tx, Prompt::Ready);
}

/// The question that fits how far the update is.
fn ask_now(app: &mut App, tx: &mut Tx) {
    use UpdateStatus::*;
    let prompt = match updates(app).status {
        Off => Prompt::Off,
        Idle | Checking | UpToDate => Prompt::UpToDate,
        Available => Prompt::Available,
        Manual => Prompt::Manual,
        Downloading => Prompt::Downloading,
        Ready | Installing => Prompt::Ready,
        Failed => Prompt::Failed,
    };
    ask(app, tx, prompt);
}

/// "Check for Updates..." always answers, even when there is nothing new.
pub(crate) fn check_from_menu(app: &mut App, tx: &mut Tx) {
    use UpdateStatus::*;
    match updates(app).status {
        Idle | UpToDate | Failed | Available | Manual => look(app, tx, false, ask_now),
        // The check that is already running shows its answer in the sidebar.
        Checking => {}
        Off | Downloading | Ready | Installing => ask_now(app, tx),
    }
}

/// The sidebar button.
pub(super) fn press(app: &mut App, tx: &mut Tx) {
    match updates(app).status {
        UpdateStatus::Available => download(app, tx),
        UpdateStatus::Ready | UpdateStatus::Manual => ask_now(app, tx),
        _ => check(app, tx),
    }
}

fn dialog(app: &App, _: &mut Cx<App>) -> El {
    let prompt = app.get::<Asked>().0;
    let state = updates(app);
    let version = state.version.clone().unwrap_or_default();
    let said = |text: &str| {
        let args =
            [("version", version.clone().into()), ("current", state.current.to_owned().into())];
        t(app, text, &args)
    };
    let title = said(match prompt {
        Prompt::Off => "Updates unavailable",
        Prompt::UpToDate => "You're up to date!",
        Prompt::Available => "Update available",
        Prompt::Downloading => "Update downloading",
        Prompt::Ready => "Update ready",
        Prompt::Manual => "Manual update required",
        Prompt::Failed => "Update check failed",
    });
    let reason = || state.message.clone();
    let lines = match prompt {
        Prompt::Off => vec![reason()],
        Prompt::UpToDate => {
            vec![Some(said("T3 Code {current} is currently the newest version available."))]
        }
        Prompt::Available => vec![
            Some(said("T3 Code {version} is available.")),
            Some(said("You're running T3 Code {current}.")),
        ],
        Prompt::Downloading => vec![Some(said("T3 Code {version} is downloading."))],
        Prompt::Ready => vec![
            Some(said("T3 Code {version} is ready to install.")),
            reason().or_else(|| {
                Some(said(
                    "T3 Code will restart to install it. Any running tasks will be interrupted.",
                ))
            }),
        ],
        Prompt::Manual => vec![
            Some(said("T3 Code {version} is available.")),
            Some(said(
                "This copy can\u{2019}t install updates. Run the AppImage directly or install the .deb on Ubuntu or Debian.",
            )),
        ],
        Prompt::Failed => vec![Some(said("Could not check for updates.")), reason()],
    };
    let text = lines.into_iter().flatten().collect::<Vec<_>>().join(" ");
    let action = match prompt {
        Prompt::Available => Some(("Download", download as fn(&mut App, &mut Tx))),
        Prompt::Ready => Some(("Restart", install as _)),
        Prompt::Manual => Some(("Open downloads", open_downloads as _)),
        _ => None,
    };
    Dialog::new(KEY, title).description(text).alert().build(app, |dialog| match action {
        None => dialog.action(Button::new(said("OK")).primary().on_press(
            |app: &mut App, tx: &mut Tx| {
                close(app, tx, KEY);
            },
        )),
        Some((label, run)) => dialog.cancel(said("Later")).action(
            Button::new(said(label)).primary().on_press(move |app: &mut App, tx: &mut Tx| {
                close(app, tx, KEY);
                run(app, tx);
            }),
        ),
    });
    el().absolute(0.0, 0.0).size(0.0, 0.0)
}

fn open_downloads(app: &mut App, tx: &mut Tx) {
    if let Some(source) = &updates(app).source {
        // A system without a browser has nothing better to offer.
        let _ = tx.open_url(&source.page());
    }
}
