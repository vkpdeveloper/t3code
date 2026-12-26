//! Pages over the whole window: an agent's page in a dialog where it can be zoomed, and a tool
//! app that asked for the room.

use rune::{ChromeInsets, Cx, El, Transition, Tx, col, el, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_ui::{Button, ButtonSize, Dialog, Icon, font, motion};
use t3_web_view::app_shortcuts;

use crate::html::note;
use crate::html_page::HtmlPage;
use crate::pages::{self, Pages, Stage, What};
use crate::tool_app;

pub(crate) const DIALOG: &str = "html-page";
/// The dialog's width in the web app.
const WIDTH: f32 = 1176.0;
const ZOOMS: [f32; 2] = [0.5, 2.0];
const ZOOM_STEP: f32 = 0.25;

/// What a window has over its chat.
#[derive(Default)]
pub struct Full {
    page: Option<Shown>,
    /// The key of the tool app. It is the one from the chat, so it keeps what was done in it.
    tool: Option<String>,
}

struct Shown {
    thread: ThreadRef,
    page: HtmlPage,
    zoom: f32,
}

pub fn open_page(app: &mut App, tx: &mut Tx, thread: ThreadRef, page: HtmlPage) {
    app.get_mut::<Full>().page = Some(Shown { thread, page, zoom: 1.0 });
    t3_ui::open(app, tx, DIALOG);
}

pub fn open_tool(app: &mut App, tx: &mut Tx, key: &str) {
    app.get_mut::<Full>().tool = Some(key.to_owned());
    tool_app::context_changed(app, key);
    tx.animated();
}

/// Whether the tool app has the whole window.
pub fn shows(app: &App, key: &str) -> bool {
    app.get::<Full>().tool.as_deref() == Some(key)
}

/// Puts the tool app back into the chat. Returns whether it was over it.
pub fn close_tool(app: &mut App, tx: &mut Tx, key: &str) -> bool {
    if !shows(app, key) {
        return false;
    }
    app.get_mut::<Full>().tool = None;
    tool_app::context_changed(app, key);
    // The chat may have moved on meanwhile.
    if !app.get::<Pages>().page(key).is_some_and(|page| page.on_screen) {
        pages::leave(app, tx, key);
    }
    tx.animated();
    true
}

/// Escape in a page, which closes what the page is in.
pub fn close(app: &mut App, tx: &mut Tx, key: &str) {
    let is_page = app
        .get::<Pages>()
        .page(key)
        .is_some_and(|page| matches!(page.what, What::Html { full: true, .. }));
    if is_page {
        t3_ui::close(app, tx, DIALOG);
    } else {
        close_tool(app, tx, key);
    }
}

/// Makes way for a question in the thread.
pub fn step_aside(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let Some(key) = app.get::<Full>().tool.clone() else { return };
    if app.get::<Pages>().page(&key).is_some_and(|page| page.what.thread() == thread) {
        close_tool(app, tx, &key);
    }
}

/// Another page opened in the window.
pub fn close_all(app: &mut App, tx: &mut Tx) {
    if let Some(key) = app.get::<Full>().tool.clone() {
        close_tool(app, tx, &key);
    }
    if t3_ui::is_open(app, DIALOG) {
        t3_ui::close(app, tx, DIALOG);
    }
}

pub fn overlay(app: &App, cx: &mut Cx<App>) -> El {
    if let Some(shown) = &app.get::<Full>().page {
        Dialog::new(DIALOG, &shown.page.title).width(WIDTH).flush().build(app, |dialog| {
            dialog.child(page(app, cx, shown)).footer_lead(zoom(app, shown.zoom))
        });
    }
    let layer = el().key("chat-pages").absolute(0.0, 0.0).w_full().h_full();
    let key = app.get::<Full>().tool.as_deref();
    match key.and_then(|key| tool(app, cx, key)) {
        Some(tool) => layer.child(tool),
        None => layer.inert(),
    }
}

/// The page again, in a view of its own, so the one in the chat stays as it is.
fn page(app: &App, cx: &Cx<App>, shown: &Shown) -> El {
    let key = format!("{}:full", pages::key(app, &shown.thread, &shown.page.attachment));
    let what = What::Html { thread: shown.thread.clone(), page: shown.page.clone(), full: true };
    let width = cx.layout_size(&key).map_or(WIDTH, |[width, _]| width) / shown.zoom;
    let running = app.get::<Pages>().page(&key);
    let known = running.and_then(|page| page.height);
    let frame = el()
        .key(key.clone())
        .w_full()
        .on_mount({
            let (key, what) = (key.clone(), what.clone());
            move |app: &mut App, tx: &mut Tx| pages::enter(app, tx, &key, what.clone(), true)
        })
        .on_unmount({
            let key = key.clone();
            move |app: &mut App, tx: &mut Tx| pages::stop(app, tx, &key)
        });
    if let Some(document) = running.and_then(|page| page.document.as_ref()) {
        let host = document.draw(app, (width - 48.0).max(1.0), shown.zoom);
        let area = frame.px(24.0).pb(20.0).child(host);
        return t3_timeline_user::select::area(app, area, &shown.thread, ":full", Some(DIALOG));
    }
    let frame = frame.h(shown.page.height_at(width, known) * shown.zoom);
    let Some(running) = running else { return frame };
    match &running.view {
        Some(view) => {
            view.set_zoom(shown.zoom);
            let host = el().key(format!("{key}:page")).w_full().h_full();
            let host = view.place(host, app.colors.is_dark(), app_shortcuts(app));
            frame.child(host.opacity(if running.loaded { 1.0 } else { 0.0 }))
        }
        None if running.stage == Stage::Failed => {
            let title = shown.page.title.clone();
            let words = t(app, "Unable to load {title}", &[("title", title.into())]);
            let again = Button::new(t(app, "Try again", &[]))
                .key(format!("{key}:again"))
                .size(ButtonSize::Sm)
                .on_press(move |app, tx| pages::start(app, tx, &key, what.clone(), true))
                .build(app);
            frame.child(
                col().w_full().padding(24.0).pt(4.0).child(el().w_full().h(120.0).child(note(
                    app,
                    &words,
                    Some(again),
                ))),
            )
        }
        None => frame,
    }
}

fn zoom(app: &App, now: f32) -> El {
    let by = |step: f32| {
        move |app: &mut App, tx: &mut Tx| {
            if let Some(shown) = &mut app.get_mut::<Full>().page {
                shown.zoom = (shown.zoom + step).clamp(ZOOMS[0], ZOOMS[1]);
            }
            tx.instant();
        }
    };
    let step = |key: &str, glyph, label: &str, step: f32, end: f32| {
        Button::icon(glyph, t(app, label, &[]))
            .key(key)
            .size(ButtonSize::Sm)
            .disabled(now == end)
            .on_press(by(step))
            .build(app)
    };
    let reset = Button::new(format!("{}%", (now * 100.0).round()))
        .key("zoom-reset")
        .size(ButtonSize::Sm)
        .tooltip(t(app, "Reset zoom", &[]))
        .on_press(by(1.0 - now))
        .build(app);
    row()
        .gap(4.0)
        .items_center()
        .child(step("zoom-out", Icon::Minus, "Zoom out", -ZOOM_STEP, ZOOMS[0]))
        .child(reset)
        .child(step("zoom-in", Icon::Plus, "Zoom in", ZOOM_STEP, ZOOMS[1]))
}

fn tool(app: &App, cx: &Cx<App>, key: &str) -> Option<El> {
    let page = app.get::<Pages>().page(key)?;
    let (What::Tool(shown), Some(view)) = (&page.what, &page.view) else { return None };
    let exit = {
        let key = key.to_owned();
        move |app: &mut App, tx: &mut Tx| {
            close_tool(app, tx, &key);
        }
    };
    let app_box =
        el().key("app").w_full().grow(1.0).min_h(0.0).child(tool_app::place(app, cx, key, view));
    let window = col()
        .key("app-window")
        .w_full()
        .h_full()
        .fill(app.colors.canvas)
        .role("dialog")
        .label(shown.title(app))
        .transition(Transition::opacity().springs(motion::OVERLAY))
        .modal_tx(false, exit.clone())
        .child(header(app, cx.chrome_insets(), &shown.reference.server, exit))
        .child(t3_ui::separator(app))
        .child(app_box);
    Some(window)
}

fn header(
    app: &App,
    window: ChromeInsets,
    server: &str,
    exit: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    let name = text(server.to_owned()).font(font::BODY).color(app.colors.text).truncate().shrink();
    let exit = Button::icon(Icon::Minimize2, t(app, "Exit full screen", &[]))
        .key("exit")
        .size(ButtonSize::Sm)
        .on_press(exit)
        .build(app);
    row()
        .key("header")
        .w_full()
        .h(window.height.max(40.0))
        // Beside the window's own buttons, never under them.
        .pl(12.0 + window.leading)
        .pr(12.0 + window.trailing)
        .gap(8.0)
        .items_center()
        .justify_between()
        .child(name)
        .child(exit)
}
