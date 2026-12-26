//! The panel on the right of a thread: its tabs, size and place in the window. Other crates draw
//! what is inside a tab. Open one with [`t3_core::intent::OpenPanel`].

mod add;
mod drag;
mod frame;
mod linked;
mod state;
mod subagents;
mod tabs;
mod thread_pane;
mod titles;

use std::collections::HashMap;

use rune::{Cx, Spring, Tx};
use t3_composer::current;
use t3_core::intent::{Navigate, OpenPanel};
use t3_core::{App, ChatPane, Slot, ThreadRef};
use t3_prefs::{keys, ui_state};

use state::{Surface, Tabs};

const THREADS: &str = "rightPanel.thread.";
const WIDTH: &str = "rightPanel.width";

struct RightPanel {
    /// By `environment:thread`. Threads without tabs or an open panel are left out.
    threads: HashMap<String, Tabs>,
    /// As the person left it; a narrow window shows less without changing it.
    width: f32,
}

/// The panel as one window has it on screen.
#[derive(Default)]
struct Shown {
    deleting: std::collections::HashSet<ThreadRef>,
    /// Tabs picked with a shift click, to close or move together.
    selected: Vec<String>,
    dragging: Option<tabs::Dragging>,
    rename: Option<rune::TextEdit>,
    strip: tabs::Strip,
    widths: frame::Widths,
    /// The row of the empty panel's list that Enter opens.
    highlight: Option<char>,
}

pub fn register(app: &mut App) {
    let saved: Vec<String> = ui_state::keys(app, THREADS).map(str::to_owned).collect();
    let threads = saved.into_iter().filter_map(|key| {
        let tabs = ui_state::get(app, &key)?;
        Some((key[THREADS.len()..].to_owned(), tabs))
    });
    let threads = threads.collect();
    let width = ui_state::get(app, WIDTH).unwrap_or(frame::DEFAULT_WIDTH);
    app.insert(RightPanel { threads, width });
    app.insert_per_window::<Shown>();
    app.fill(Slot::RightPanel, frame::docked);
    app.fill(Slot::Overlay("right-panel"), frame::sheet);
    app.on::<OpenPanel>(|app, tx, open| {
        let (owner, surface) = destination(app, &open.thread, (&open.panel).into());
        show(app, tx, &owner, surface);
    });
    app.on::<t3_files::PreviewFile>(|app, tx, file| {
        let surface = Surface::File { path: file.path.clone() };
        let (owner, surface) = destination(app, &file.thread, surface);
        if t3_file_preview::is_pending(app, &file.thread, &file.path) {
            show(app, tx, &owner, surface);
        } else {
            update(app, tx, &owner, |tabs| tabs.preview(surface));
        }
    });
    app.on::<t3_file_preview::Editing>(|app, tx, editing| {
        let thread = &editing.0;
        let owner = panel_owner(app, thread).clone();
        let Some(tabs) = tabs(app, &owner) else { return };
        let Some(preview) = tabs.preview.as_deref().and_then(|id| tabs.surface(id)) else { return };
        if preview.source().as_ref().unwrap_or(&owner) == thread
            && let Some(path) = preview.file()
            && t3_file_preview::is_pending(app, thread, path)
        {
            update(app, tx, &owner, |tabs| tabs.preview = None);
        }
    });
    app.on::<t3_branch::DraftMoved>(|app, tx, moved| {
        // The draft keeps its id, but a relative path now names a different file.
        update(app, tx, &moved.from, |tabs| {
            if matches!(tabs.active(), Some(Surface::File { .. })) {
                let open = tabs.open;
                tabs.show(Surface::Files);
                tabs.open = open;
            }
            tabs.preview = None;
            tabs.surfaces.retain(|tab| !matches!(tab, Surface::File { .. }));
        });
        if moved.from != moved.to
            && tabs(app, &moved.from).is_some_and(|tabs| tabs.is_showing(&Surface::Files))
        {
            update(app, tx, &moved.from, Tabs::hide);
            show(app, tx, &moved.to, Surface::Files);
        }
    });
    app.on_per_window::<Navigate>(|app, _, _| {
        let shown = app.get_mut::<Shown>();
        shown.selected.clear();
        shown.highlight = None;
        shown.dragging = None;
        shown.rename = None;
    });

    app.command("rightPanel.toggle", |app, tx| {
        if let Some(thread) = current(app) {
            toggle(app, tx, &thread);
        }
    });
    app.command("rightPanel.toggleMaximized", |app, tx| {
        if let Some(thread) = current(app) {
            update(app, tx, &thread, Tabs::toggle_maximized);
        }
    });
    app.command("rightPanel.new", |app, tx| {
        if current(app).is_some_and(|thread| is_open(app, &thread)) {
            add::open_menu(app, tx);
        }
    });
    app.command("rightPanel.close", |app, tx| {
        // Holding the key would otherwise empty the panel.
        if let Some(thread) = current(app).filter(|_| !tx.key_repeat()) {
            tabs::close_picked(app, tx, &thread);
        }
    });
    app.command("diff.toggle", |app, tx| toggle_surface(app, tx, Surface::Diff));
    app.command("preview.toggle", |app, tx| toggle_surface(app, tx, Surface::Browser));

    keys::when(app, "rightPanelOpen", |app, _| {
        current(app).is_some_and(|thread| is_open(app, &thread))
    });
    keys::only_when(app, "rightPanel.close", |app, _| {
        current(app)
            .and_then(|thread| tabs(app, &thread))
            .is_some_and(|tabs| tabs.open && tabs.active().is_some())
    });
    keys::only_when(app, "diff.toggle", |app, _| {
        current(app).is_some_and(|thread| tabs::has_project(app, &thread))
    });
    for command in ["rightPanel.toggle", "rightPanel.toggleMaximized", "preview.toggle"] {
        keys::only_when(app, command, |app, _| current(app).is_some());
    }
}

/// Whether the thread's panel is open, docked or as a sheet.
pub fn is_open(app: &App, thread: &ThreadRef) -> bool {
    tabs(app, thread).is_some_and(|tabs| tabs.open)
}

/// Whether the thread's panel is open beside or over the conversation, not as a sheet.
pub fn is_docked(app: &App, cx: &Cx<App>, thread: &ThreadRef) -> bool {
    tabs(app, thread).is_some_and(|tabs| tabs.open && !frame::is_sheet(cx, tabs))
}

/// Whether the panel covers the conversation.
pub fn is_maximized(app: &App, thread: &ThreadRef) -> bool {
    tabs(app, thread).is_some_and(|tabs| tabs.open && tabs.maximized)
}

/// Opens or closes the thread's panel. Its tabs stay.
pub fn toggle(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    update(app, tx, thread, Tabs::toggle);
}

fn storage_key(thread: &ThreadRef) -> String {
    format!("{}:{}", thread.environment, thread.thread)
}

fn tabs<'a>(app: &'a App, thread: &ThreadRef) -> Option<&'a Tabs> {
    app.get::<RightPanel>().threads.get(&storage_key(thread))
}

fn panel_owner<'a>(app: &'a App, source: &'a ThreadRef) -> &'a ThreadRef {
    let Some(main) = ChatPane::Main.thread(app) else { return source };
    // Follow links from the side chat and from a tab that has since replaced it.
    if ChatPane::Side.thread(app) == Some(source)
        || tabs(app, main)
            .filter(|tabs| tabs.open)
            .and_then(Tabs::active)
            .and_then(Surface::source)
            .as_ref()
            == Some(source)
    {
        main
    } else {
        source
    }
}

fn destination(app: &App, source: &ThreadRef, surface: Surface) -> (ThreadRef, Surface) {
    if matches!(surface, Surface::WorkflowRun { .. })
        && let Some(owner) = current(app)
    {
        return (owner, surface);
    }
    let owner = panel_owner(app, source);
    let surface = if owner == source { surface } else { surface.in_chat(source) };
    (owner.clone(), surface)
}

fn show(app: &mut App, tx: &mut Tx, thread: &ThreadRef, surface: Surface) {
    // A thread beside itself would only repeat what is already on screen.
    if surface.child().as_ref() != Some(thread) {
        update(app, tx, thread, |tabs| tabs.show(surface));
    }
}

fn toggle_surface(app: &mut App, tx: &mut Tx, surface: Surface) {
    if let Some(thread) = current(app)
        && (surface != Surface::Diff || tabs::has_project(app, &thread))
    {
        update(app, tx, &thread, |tabs| tabs.toggle_surface(surface));
    }
}

/// Every change to a thread's tabs goes through here, so it is saved and seen.
fn update(app: &mut App, tx: &mut Tx, thread: &ThreadRef, change: impl FnOnce(&mut Tabs)) {
    let key = storage_key(thread);
    let before = app.get::<RightPanel>().threads.get(&key).cloned().unwrap_or_default();
    let mut after = before.clone();
    change(&mut after);
    if after == before {
        return;
    }
    if current(app).as_ref() == Some(thread) {
        let shown = app.get_mut::<Shown>();
        if after.active != before.active || !after.open {
            shown.selected.clear();
        } else {
            shown.selected.retain(|id| after.surface(id).is_some());
        }
        if !after.open || !after.surfaces.contains(&Surface::Device) {
            shown.rename = None;
        }
    }
    if let Some(active) = after.active.as_ref().filter(|_| after.active != before.active) {
        tx.scroll_into_view_in(tabs::STRIP, tabs::tab_key(active));
    }
    let empty = after.open && after.active().is_none();
    let toggled = after.open != before.open;
    let saved = format!("{THREADS}{key}");
    for closed in before.surfaces.iter().filter(|surface| !after.surfaces.contains(surface)) {
        if let Some(path) = closed.file() {
            t3_file_preview::flush(app, closed.source().as_ref().unwrap_or(thread), path);
        }
    }
    if after.is_blank() {
        app.get_mut::<RightPanel>().threads.remove(&key);
        ui_state::remove(app, &saved);
    } else {
        ui_state::set(app, &saved, &after);
        app.get_mut::<RightPanel>().threads.insert(key, after);
    }
    tx.animated();
    if toggled {
        // The conversation takes its new width at once. Its rows would overlap on the way there.
        tx.motion(Spring::NONE);
    }
    if empty {
        tx.focus_when_shown(add::LAUNCHER, false);
    }
}
