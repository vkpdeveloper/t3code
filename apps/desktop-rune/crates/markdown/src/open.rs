//! What happens when something in a message is clicked.

use rune::{Cx, El, Tx, el};
use rune_kit::{ImageZoom, Preview};
use serde_json::json;
use t3_core::intent::{Navigate, OpenPanel, Panel};
use t3_core::{App, Route, ThreadRef};
use t3_prefs::client::BrowserLinkTarget;
use t3_prefs::client::settings;
use t3_prefs::t;
use t3_ui::{Icon, Menu, MenuItem, Toast};

use crate::links::{self, Change, Target};
use crate::media;
use crate::paths::{self, FileLink};
use crate::state::{LinkMenu, Shows, State, Viewer};
use crate::style;

const LINK_MENU: &str = "markdown-link";
/// How wide an enlarged diagram may spread before it is laid out in more rows.
const DIAGRAM_WIDTH: f32 = 1200.0;
const DIAGRAM_EDGE: f32 = 24.0;
/// What the preview keeps free above and below, for its bar.
const VIEWER_BAND: f32 = 44.0;

/// The folder a thread works in.
pub fn root(app: &App, thread: Option<&ThreadRef>) -> Option<String> {
    let thread = thread?;
    let store = app.try_get::<t3_store::Store>()?;
    let shown = store.thread(thread)?;
    shown.worktree_path.as_ref().map(|path| path.to_string()).or_else(|| {
        let project = store.project(&thread.environment, &shown.project_id)?;
        Some(project.workspace_root.to_string())
    })
}

pub fn follow(app: &mut App, tx: &mut Tx, key: &str, thread: Option<&ThreadRef>, href: &str) {
    match links::target(href) {
        Target::File(file) | Target::NamedFile(file) => {
            let Some(thread) = thread else { return };
            let root = root(app, Some(thread));
            let path = paths::relative_to(&file.path, root.as_deref()).to_owned();
            show(app, tx, thread, Panel::File { path, line: file.line });
        }
        Target::Thread(thread) => app.emit(tx, Navigate(Route::Thread(thread))),
        Target::Image(source) => enlarge(app, thread, &source, ""),
        Target::Fragment(name) => tx.scroll_into_view(place(key, &name)),
        Target::Web(url) => web(app, tx, thread, &url),
    }
}

fn web(app: &mut App, tx: &mut Tx, thread: Option<&ThreadRef>, url: &str) {
    let Some(thread) = thread else { return t3_ui::open_link(app, tx, url) };
    let environment = thread.environment.clone();
    let change = links::change(url).filter(|_| settings(app).pull_request_links_open_in_app);
    match change {
        Some(Change::PullRequest) => {
            show(app, tx, thread, Panel::PullRequest { environment, url: url.to_owned() });
        }
        Some(Change::Issue) => {
            show(app, tx, thread, Panel::Issue { environment, url: url.to_owned() });
        }
        None if in_app(url) && settings(app).browser_link_target == BrowserLinkTarget::App => {
            show(app, tx, thread, Panel::Browser { url: Some(url.to_owned()) });
        }
        None => t3_ui::open_link(app, tx, url),
    }
}

fn in_app(url: &str) -> bool {
    links::web_host(url).is_some()
}

fn show(app: &mut App, tx: &mut Tx, thread: &ThreadRef, panel: Panel) {
    app.emit(tx, OpenPanel { thread: thread.clone(), panel });
}

/// The key of a heading or footnote a link in message `key` can point at.
pub fn place(key: &str, name: &str) -> String {
    format!("{key}#{}", name.to_lowercase())
}

pub fn enlarge(app: &mut App, thread: Option<&ThreadRef>, source: &str, alt: &str) {
    let state = app.get_mut::<State>();
    let Some(image) = state.media.get(&media::picture_key(source, thread)) else { return };
    let shows = Shows::Picture(image);
    state.viewer = Some(Viewer { zoom: ImageZoom::new(), label: alt.to_owned(), shows });
}

pub fn enlarge_diagram(app: &mut App, source: String) {
    let label = t!(app, "Mermaid diagram");
    let shows = Shows::Diagram(source);
    app.get_mut::<State>().viewer = Some(Viewer { zoom: ImageZoom::new(), label, shows });
}

pub fn link_menu(
    app: &mut App,
    tx: &mut Tx,
    thread: Option<&ThreadRef>,
    href: &str,
    point: [f32; 2],
) {
    if matches!(links::target(href), Target::Fragment(_) | Target::Image(_) | Target::Thread(_)) {
        return;
    }
    app.get_mut::<State>().menu = Some(LinkMenu { href: href.to_owned(), thread: thread.cloned() });
    t3_ui::open_menu_at(app, tx, LINK_MENU, point);
}

fn fill(app: &App, open: &LinkMenu, menu: Menu) -> Menu {
    let thread = open.thread.clone();
    match links::target(&open.href) {
        Target::File(file) | Target::NamedFile(file) => file_items(app, thread, file, menu),
        Target::Web(url) => web_items(app, thread, url, menu),
        _ => menu,
    }
}

fn file_items(app: &App, thread: Option<ThreadRef>, file: FileLink, menu: Menu) -> Menu {
    let root = root(app, thread.as_ref());
    let relative = paths::relative_to(&file.path, root.as_deref()).to_owned();
    let full = match &root {
        Some(root) if !paths::is_absolute(&file.path) => paths::join(root, &file.path),
        _ => file.path,
    };
    let reveal = full.clone();
    let menu = match thread {
        Some(thread) if paths::is_absolute(&full) => menu
            .item(
                MenuItem::new(t!(app, "Reveal in file manager"))
                    .icon(Icon::FolderOpen)
                    .on_select(move |app, _| reveal_file(app, &thread, &reveal)),
            )
            .separator(),
        _ => menu,
    };
    let copy = |label: String, path: String| {
        MenuItem::new(label).icon(Icon::Copy).on_select(move |_, tx| t3_ui::copy(tx, path.clone()))
    };
    menu.item(copy(t!(app, "Copy relative path"), relative))
        .item(copy(t!(app, "Copy full path"), full))
}

fn reveal_file(app: &App, thread: &ThreadRef, path: &str) {
    let how = json!({ "cwd": path, "editor": "file-manager", "position": {}, "reveal": true });
    let failed = t!(app, "Unable to reveal file");
    app.call(&thread.environment, "shell.openInEditor", how, move |app, tx, reply| match reply {
        Ok(_) => tx.live_only(),
        Err(error) => {
            t3_ui::toast(app, tx, Toast::error(failed).description(error.to_string()));
        }
    });
}

fn web_items(app: &App, thread: Option<ThreadRef>, url: String, menu: Menu) -> Menu {
    let menu = match thread.filter(|_| in_app(&url)) {
        Some(thread) => {
            let url = url.clone();
            menu.item(
                MenuItem::new(t!(app, "Open in integrated browser")).icon(Icon::Globe).on_select(
                    move |app, tx| {
                        show(app, tx, &thread, Panel::Browser { url: Some(url.clone()) });
                    },
                ),
            )
        }
        None => menu,
    };
    let outside = url.clone();
    menu.item(
        MenuItem::new(t!(app, "Open in system browser"))
            .icon(Icon::ExternalLink)
            .on_select(move |app, tx| t3_ui::open_link(app, tx, &outside)),
    )
    .item(
        MenuItem::new(t!(app, "Copy Link"))
            .icon(Icon::Copy)
            .on_select(move |_, tx| t3_ui::copy(tx, url.clone())),
    )
}

/// Menus and the enlarged picture, which any message can open.
pub fn overlay(app: &App, cx: &mut Cx<App>) -> El {
    let state = app.get::<State>();
    let mut layer = el().absolute(0.0, 0.0);
    if let Some(open) = &state.menu {
        layer =
            layer.child(t3_ui::context_menu(app, LINK_MENU, el(), |menu| fill(app, open, menu)));
    }
    if let Some(open) = &state.table {
        layer = layer.child(crate::table::menu(app, cx, open));
    }
    if let Some(viewer) = &state.viewer
        && let Some(preview) = preview(app, cx, viewer)
    {
        app.popups(|popups| popups.push(preview));
    }
    layer
}

fn zoom(app: &mut App) -> &mut ImageZoom {
    let state = app.get_mut::<State>();
    match &mut state.viewer {
        Some(viewer) => &mut viewer.zoom,
        None => &mut state.spare,
    }
}

fn preview(app: &App, cx: &mut Cx<App>, viewer: &Viewer) -> Option<El> {
    let (size, content) = match &viewer.shows {
        Shows::Picture(image) => {
            let [w, h] = image.size()?;
            let picture = el().pixels(image.pixels());
            ([w as f32, h as f32], picture)
        }
        Shows::Diagram(source) => {
            let style = style::style(app, style::BODY, app.colors.text_prose);
            let drawing = rune_kit::mermaid::drawing(source, &style, DIAGRAM_WIDTH)?;
            let [w, h] = drawing.size;
            let size = [w + 2.0 * DIAGRAM_EDGE, h + 2.0 * DIAGRAM_EDGE];
            // The preview measures later in this call, too late to scale the drawing by.
            let window = viewer.zoom.measured_size().unwrap_or_default();
            let (_, fitted) = viewer.zoom.measure(window, size, VIEWER_BAND);
            let scale = fitted[0] / size[0] * viewer.zoom.scale();
            let edge = DIAGRAM_EDGE * scale;
            let inner = el().absolute(edge, edge).size(w, h).scale(scale).origin(0.0, 0.0);
            let card = el().fill(app.colors.code_background).border(1.0, app.colors.code_border);
            (size, card.child(inner.child(drawing.el)))
        }
    };
    if viewer.zoom.gliding()
        && let Some(handle) = &app.handle
    {
        handle.update(|app: &mut App, tx: &mut Tx| {
            zoom(app).poll(tx.clock(), tx);
        });
    }
    let preview = Preview::new(zoom, size, content)
        .on_close(|app: &mut App, _| app.get_mut::<State>().viewer = None)
        .label(if viewer.label.is_empty() {
            t!(app, "Image preview")
        } else {
            viewer.label.clone()
        })
        .labels(t!(app, "Zoom out"), t!(app, "Fit image"), t!(app, "Zoom in"), t!(app, "Close"))
        .bar_fill(app.colors.overlay)
        .build_auto(&viewer.zoom, &app.kit, cx.is_reduced_motion());
    // The preview fills whatever holds it, and the popup layer has no size of its own.
    let window = el().key("markdown-viewer").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    Some(window.fill(app.kit.c.scrim).transition(rune::Transition::opacity()).child(preview))
}
