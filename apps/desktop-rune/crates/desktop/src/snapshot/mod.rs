//! A global shortcut that takes a picture of the window you are in and puts it in the message you
//! are writing ("SnapShot" in settings).

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), path = "other.rs")]
mod system;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rune::Tx;
use t3_core::intent::{AttachFiles, Navigate};
use t3_core::{App, Route, ThreadRef};
use t3_prefs::client::{self, ClientSettingsChanged, SnapShotShortcut};
use t3_prefs::t;
use t3_prefs::types::KeyShortcut;
use t3_ui::{Toast, toast};

use crate::shortcut::{self, GlobalShortcut};
use crate::sound::{self, Sound};
use crate::window::Window;

const KEEP: Duration = Duration::from_secs(24 * 60 * 60);
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

type Target = fn(&App) -> Option<ThreadRef>;

#[derive(Default)]
struct SnapShot {
    running: bool,
    /// The last thread that was open.
    thread: Option<ThreadRef>,
    target: Option<Target>,
    shortcut: GlobalShortcut,
    capturing: bool,
}

/// A picture of a window, and what to call it.
struct Picture {
    png: Vec<u8>,
    name: String,
}

pub(crate) fn register(app: &mut App) {
    app.insert(SnapShot::default());
    app.on::<Navigate>(|app, _, _| {
        if let Route::Thread(thread) = app.route.clone() {
            app.get_mut::<SnapShot>().thread = Some(thread);
        }
    });
    app.on::<ClientSettingsChanged>(|app, _, change| {
        let (before, now) = (&change.before, client::settings(app));
        if before.snap_shot_enabled != now.snap_shot_enabled
            || before.snap_shot_shortcut != now.snap_shot_shortcut
        {
            listen(app);
        }
    });
}

/// Whether this system can take a picture of another app's window.
pub fn snapshot_available() -> bool {
    system::available()
}

/// Why the shortcut does not work, for the settings page.
pub fn snapshot_problem(app: &App) -> Option<&str> {
    app.get::<SnapShot>().shortcut.problem()
}

/// Where a picture goes. Without this it is the open thread, else the last one.
pub fn set_snapshot_target(app: &mut App, target: fn(&App) -> Option<ThreadRef>) {
    app.get_mut::<SnapShot>().target = Some(target);
}

/// The system takes shortcuts only once the app runs.
pub(crate) fn start(app: &mut App) {
    app.get_mut::<SnapShot>().running = true;
    listen(app);
}

fn listen(app: &mut App) {
    if !app.get::<SnapShot>().running {
        return;
    }
    let settings = client::settings(app);
    let on = settings.snap_shot_enabled && system::available();
    let keys = on.then(|| match &settings.snap_shot_shortcut {
        SnapShotShortcut::Keys(keys) => keys.clone(),
        // Rune hears single modifier keys only while its own window has focus, so this is refused.
        SnapShotShortcut::Modifiers(_) => KeyShortcut::default(),
    });
    let description = t(app, "Take a snapshot", &[]);
    fn find(app: &mut App) -> &mut GlobalShortcut {
        &mut app.get_mut::<SnapShot>().shortcut
    }
    shortcut::listen(app, find, "snapshot", description, keys.as_ref(), capture_window);
}

/// Takes a picture of the window in front, unless that is this app.
pub fn capture_window(app: &mut App, tx: &mut Tx) {
    if app.get::<SnapShot>().capturing || app.get::<Window>().focused {
        return;
    }
    let Some(handle) = app.handle.clone() else { return };
    app.get_mut::<SnapShot>().capturing = true;
    let work = move || {
        let saved = system::capture().and_then(|picture| save(&picture));
        handle.update(move |app: &mut App, tx: &mut Tx| {
            app.get_mut::<SnapShot>().capturing = false;
            match saved {
                Ok(path) => deliver(app, tx, path),
                Err(reason) => fail(app, tx, &reason),
            }
        });
    };
    if rune::task::spawn("snapshot", work).is_err() {
        app.get_mut::<SnapShot>().capturing = false;
        fail(app, tx, "Try the capture again.");
    }
}

fn fail(app: &mut App, tx: &mut Tx, reason: &str) {
    crate::raise(app);
    let title = t(app, "Snapshot failed", &[]);
    let reason = t(app, reason, &[]);
    toast(app, tx, Toast::error(title).key("snapshot").description(reason));
}

fn deliver(app: &mut App, tx: &mut Tx, path: PathBuf) {
    let settings = client::settings(app);
    if settings.snap_shot_play_sound {
        sound::play(app, Sound::SnapShot(settings.snap_shot_sound));
    }
    let state = app.get::<SnapShot>();
    let open = match &app.route {
        Route::Thread(thread) => Some(thread.clone()),
        _ => state.target.and_then(|target| target(app)),
    };
    let last = state.thread.clone();
    crate::raise(app);
    let thread = match (open, last) {
        (Some(open), _) => open,
        (None, Some(last)) => {
            app.emit(tx, Navigate(Route::Thread(last.clone())));
            last
        }
        (None, None) => return fail(app, tx, "Open a thread, then capture the window again."),
    };
    app.emit(tx, AttachFiles { thread, paths: vec![path] });
}

fn folder() -> PathBuf {
    t3_prefs::state_dir().join("rune-snapshots")
}

/// The picture as a file named after its window. Uploading reads it later, so old ones go a day on.
fn save(picture: &Picture) -> Result<PathBuf, String> {
    if !picture.png.starts_with(PNG) {
        return Err("Try the capture again.".into());
    }
    let dir = folder();
    let failed = |_| "The captured window could not be saved to the draft.".to_owned();
    private_folder(&dir).map_err(failed)?;
    clean(&dir);
    let taken = t3_store::Timestamp::now().0;
    let own = dir.join(taken.to_string());
    private_folder(&own).map_err(failed)?;
    let path = own.join(format!("{}.png", file_name(&picture.name)));
    fs::write(&path, &picture.png).map_err(failed)?;
    Ok(path)
}

fn private_folder(dir: &Path) -> std::io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

fn clean(dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let age = entry.metadata().and_then(|meta| meta.modified()).map(|time| time.elapsed());
        if matches!(age, Ok(Ok(age)) if age > KEEP) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// A window title as a file name every system takes.
fn file_name(title: &str) -> String {
    let safe = |c: char| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { ' ' } else { c };
    let words: String = title.chars().map(safe).collect();
    let name = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = name.trim_matches('.').chars().take(80).collect();
    let name = name.trim();
    if name.is_empty() { "Window".into() } else { name.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_becomes_a_file_name() {
        assert_eq!(file_name("main.rs - app/src: *edited*"), "main.rs - app src edited");
        assert_eq!(file_name("../.."), "Window");
        assert_eq!(file_name(" \u{7} "), "Window");
        assert_eq!(file_name(&"é".repeat(200)).chars().count(), 80);
    }
}
