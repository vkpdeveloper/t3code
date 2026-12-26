//! Where the window opens, its title bar, zoom and title.

use std::cell::Cell;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rune::{Cx, El, Taskbar, Titlebar, Tx, WindowHandle, WindowPlacement, el};
use serde::{Deserialize, Serialize};
use t3_core::intent::Navigate;
use t3_core::{App, Route, Slot};
use t3_prefs::{client, ui_state};
use t3_store::{ShellChanged, Store};

pub const NAME: &str = "T3 Code";

/// Whether the user is in one of the app's windows.
pub fn is_focused(app: &App) -> bool {
    app.get::<Window>().focused
}

/// The count on the app's icon.
pub fn set_taskbar(app: &App, badge: Taskbar) {
    if let Some(window) = &app.get::<Window>().handle {
        window.set_taskbar(badge);
    }
}

/// As tall as the sidebar's first line and the thread header, which draw into it.
pub(crate) const TITLEBAR: f32 = 52.0;
const ZOOM: &str = "desktop.zoom";
const ZOOM_LIMIT: f32 = 6.0;
/// The interface font size at which nothing is scaled.
const PLAIN_SIZE: f32 = 16.0;
const SAVE_DELAY: Duration = Duration::from_millis(500);

/// Its own file, because it is read before any setting is loaded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Saved {
    /// Physical pixels, with the scale they were measured at.
    position: (i32, i32),
    size: (u32, u32),
    scale: f64,
    maximized: bool,
}

impl Saved {
    /// A maximized window comes back to the size it had before.
    fn of(placement: &WindowPlacement) -> Option<Self> {
        let (position, size) =
            placement.restore.unwrap_or((placement.position, placement.content_size));
        (size.0 > 0 && size.1 > 0 && !placement.minimized && !placement.full_screen).then_some(
            Self { position, size, scale: placement.scale, maximized: placement.maximized },
        )
    }

    fn placement(self) -> Option<WindowPlacement> {
        let whole = self.size.0 > 0 && self.size.1 > 0 && self.scale > 0.0;
        whole.then(|| WindowPlacement {
            position: self.position,
            content_size: self.size,
            scale: self.scale,
            maximized: self.maximized,
            ..WindowPlacement::default()
        })
    }
}

fn file(dir: &Path) -> PathBuf {
    dir.join("rune-window.json")
}

fn read(dir: &Path) -> Option<Saved> {
    serde_json::from_slice(&std::fs::read(file(dir)).ok()?).ok()
}

fn write(dir: &Path, saved: Saved) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    // Whole or not at all, so a crash cannot leave half a file.
    let next = dir.join("rune-window.json.next");
    std::fs::write(&next, serde_json::to_vec(&saved)?)?;
    std::fs::rename(next, file(dir))
}

pub(crate) struct Window {
    pub handle: Option<WindowHandle>,
    pub focused: bool,
    saved: Option<Saved>,
    /// Goes up with each move, so only the last one of a drag is written.
    moves: u64,
    /// Wayland never tells where a window is, so its size is taken from the view.
    seen_size: Cell<(f32, f32)>,
    title: String,
    zoom: f32,
}

pub(crate) fn titlebar(zoom: f32) -> Titlebar {
    let height = TITLEBAR * zoom;
    Titlebar::new(height).traffic_lights(16.0, height / 2.0 - 7.0).own_frame(true)
}

pub(crate) fn configure(app: rune::App<App>) -> rune::App<App> {
    let app = app.titlebar(titlebar(1.0));
    if rune::is_headless() {
        return app;
    }
    let handle = app.handle();
    let app = app
        .on_window(move |window: &WindowHandle| {
            let window = window.clone();
            handle.update_if(move |app: &mut App, _| {
                app.get_mut::<Window>().handle = Some(window);
                crate::snapshot::start(app);
                crate::menu::install(app);
                false
            });
        })
        .on_placement(|app: &mut App, placement, _| {
            moved(app, &placement);
            false
        });
    match read(&t3_prefs::state_dir()).and_then(Saved::placement) {
        Some(placement) => app.window_placement(placement),
        None => app.centered(),
    }
}

fn moved(app: &mut App, placement: &WindowPlacement) {
    let Some(saved) = Saved::of(placement) else { return };
    let window = app.get_mut::<Window>();
    if window.saved == Some(saved) {
        return;
    }
    window.saved = Some(saved);
    window.moves += 1;
    let moves = window.moves;
    let Some(handle) = app.handle.clone() else { return };
    // If no thread can wait, quitting still saves it.
    let _ = rune::task::spawn_after("window-state", SAVE_DELAY, move || {
        handle.update_if(move |app: &mut App, _| {
            if app.get::<Window>().moves == moves {
                let _ = rune::task::spawn("window-state-write", move || {
                    let _ = write(&t3_prefs::state_dir(), saved);
                });
            }
            false
        });
    });
}

pub(crate) fn flush(app: &App) {
    if rune::is_headless() {
        return;
    }
    let window = app.get::<Window>();
    let saved = window.saved.or_else(|| {
        let (width, height) = window.seen_size.get();
        let display = window.handle.as_ref()?.display()?;
        let full = (display.size.0 as f64 / display.scale) as f32;
        // As wide as the screen, it was maximized. Keep the size from before.
        (width > 0.0 && width < full).then_some(Saved {
            size: (width.round() as u32, height.round() as u32),
            scale: 1.0,
            ..Saved::default()
        })
    });
    if let Some(saved) = saved {
        let _ = write(&t3_prefs::state_dir(), saved);
    }
}

pub(crate) fn register(app: &mut App) {
    let zoom = ui_state::get::<f32>(app, ZOOM).unwrap_or(0.0).clamp(-ZOOM_LIMIT, ZOOM_LIMIT);
    app.insert(Window {
        handle: None,
        focused: true,
        saved: None,
        moves: 0,
        seen_size: Cell::default(),
        title: NAME.into(),
        zoom,
    });
    app.fill(Slot::Overlay("window-zoom"), apply_zoom);
    app.on::<Navigate>(|app, tx, _| follow_title(app, tx));
    app.on::<ShellChanged>(|app, tx, _| follow_title(app, tx));
}

fn factor(level: f32) -> f32 {
    1.2_f32.powf(level)
}

/// How much larger the interface font size makes everything.
fn interface_scale(app: &App) -> f32 {
    client::settings(app).font_size_interface as f32 / PLAIN_SIZE
}

/// Draws nothing. Zoom is set again on every frame, so it lives in the view. The last one set wins,
/// so the interface size from the settings is part of this one.
fn apply_zoom(app: &App, cx: &mut Cx<App>) -> El {
    let window = app.get::<Window>();
    let k = factor(window.zoom) * interface_scale(app);
    if k != 1.0 {
        cx.zoom(k);
        cx.set_titlebar(titlebar(k));
    }
    let (width, height) = cx.window_size();
    if app.window().is_none() {
        window.seen_size.set((width * k, height * k));
    }
    el().absolute(0.0, 0.0).size(0.0, 0.0)
}

fn set_zoom(app: &mut App, level: f32) {
    let level = level.clamp(-ZOOM_LIMIT, ZOOM_LIMIT);
    app.get_mut::<Window>().zoom = level;
    ui_state::set(app, ZOOM, &level);
}

pub fn zoom_in(app: &mut App, _: &mut Tx) {
    set_zoom(app, app.get::<Window>().zoom + 0.5);
}

pub fn zoom_out(app: &mut App, _: &mut Tx) {
    set_zoom(app, app.get::<Window>().zoom - 0.5);
}

pub fn reset_zoom(app: &mut App, _: &mut Tx) {
    set_zoom(app, 0.0);
}

/// The window list and task switcher name the thread on screen.
fn follow_title(app: &mut App, tx: &mut Tx) {
    let title = match &app.route {
        Route::Thread(thread) => app.get::<Store>().thread(thread).map(|t| t.title.trim()),
        _ => None,
    };
    let title = title.filter(|title| !title.is_empty()).unwrap_or(NAME).to_owned();
    let window = app.get_mut::<Window>();
    if window.title != title {
        window.title.clone_from(&title);
        tx.set_title(title);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_maximized_window_keeps_its_earlier_size() {
        let placement = WindowPlacement {
            content_size: (2560, 1400),
            restore: Some(((40, 60), (1100, 780))),
            maximized: true,
            scale: 1.5,
            ..WindowPlacement::default()
        };
        let saved = Saved::of(&placement).unwrap();
        assert_eq!((saved.position, saved.size, saved.maximized), ((40, 60), (1100, 780), true));
        let again: Saved = serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!(again, saved);
    }

    #[test]
    fn a_damaged_file_opens_the_default_window() {
        assert_eq!(Saved::default().placement(), None);
        let odd: Saved = serde_json::from_str(r#"{"size":[0,700],"scale":1}"#).unwrap();
        assert_eq!(odd.placement(), None);
    }
}
