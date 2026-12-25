//! An attached file on its own over the window. Images can be drawn on from here.

use std::sync::Arc;

use rune::{
    ChromeInsets, Cx, El, Key as KeyName, KeyEvent, Pixels, ScrollSpec, Transition, Tx, col, el,
    row, text,
};
use rune_kit::headless;
use t3_core::{App, ThreadRef, motion};
use t3_prefs::t;
use t3_ui::{Button, ButtonSize, Icon, Toast, font, toast};

use crate::annotate::{self, Sketch};
use crate::image;
use crate::kind::size_label;
use crate::model::{Attachments, Item, Key, Kind, Source};

const DIALOG: &str = "attachment-viewer";
const BAR: f32 = 56.0;
/// A pasted log can be many megabytes, more than anyone reads here.
const TEXT_SHOWN: usize = 64 * 1024;

pub struct Viewer {
    pub thread: ThreadRef,
    pub key: Key,
    pub content: Content,
}

pub enum Content {
    /// The full picture is on its way; the thumbnail stands in.
    Loading,
    Unreadable,
    Image {
        pixels: Pixels,
        sketch: Option<Sketch>,
    },
    Text {
        shown: String,
        cut: bool,
    },
}

pub fn open(app: &mut App, tx: &mut Tx, thread: &ThreadRef, key: Key) {
    let Some(item) = app.get::<Attachments>().item(thread, key) else { return };
    let content = match (&item.source, item.kind) {
        (Source::Memory(bytes), Kind::Image) => {
            let bytes = bytes.clone();
            load(app, key, bytes);
            Content::Loading
        }
        (Source::Memory(bytes), Kind::File) => {
            let cut = bytes.len() > TEXT_SHOWN;
            let shown = String::from_utf8_lossy(&bytes[..bytes.len().min(TEXT_SHOWN)]);
            Content::Text { shown: shown.trim_end_matches('\u{fffd}').to_owned(), cut }
        }
        (Source::Disk(path), _) => {
            if let Err(error) = tx.open_path(path) {
                let title = t(app, "Could not open the file", &[]);
                toast(app, tx, Toast::error(title).description(error.to_string()));
            }
            return;
        }
        (Source::Server, _) => return,
    };
    app.get_mut::<Attachments>().viewer = Some(Viewer { thread: thread.clone(), key, content });
    tx.animated();
}

fn load(app: &App, key: Key, bytes: Arc<[u8]>) {
    let Some(handle) = app.handle.clone() else { return };
    let _ = rune::task::spawn("attachments-open", move || {
        let content = match image::decode_to_view(bytes) {
            Ok(picture) => Content::Image { pixels: picture.pixels(), sketch: None },
            Err(_) => Content::Unreadable,
        };
        handle.update(move |app: &mut App, tx: &mut Tx| {
            if let Some(viewer) = &mut app.get_mut::<Attachments>().viewer
                && viewer.key == key
                && matches!(viewer.content, Content::Loading)
            {
                viewer.content = content;
                tx.animated();
            }
        });
    });
}

pub fn close(app: &mut App, tx: &mut Tx) {
    app.get_mut::<Attachments>().viewer = None;
    tx.animated();
}

/// The drawing on the open image, with the image it is on.
pub fn drawing(app: &mut App) -> Option<(&Pixels, &mut Option<Sketch>)> {
    match &mut app.get_mut::<Attachments>().viewer.as_mut()?.content {
        Content::Image { pixels, sketch } => Some((pixels, sketch)),
        _ => None,
    }
}

/// Escape and pressing outside: one step back at a time.
fn dismiss(app: &mut App, tx: &mut Tx) {
    if annotate::step_back(app) {
        tx.animated();
    } else {
        close(app, tx);
    }
}

/// Shows the next or previous image of the same message, unless that would lose a drawing.
fn step(app: &mut App, tx: &mut Tx, forward: bool) {
    let state = app.get::<Attachments>();
    let Some(viewer) = &state.viewer else { return };
    if matches!(&viewer.content, Content::Image { sketch: Some(sketch), .. } if sketch.is_dirty()) {
        return;
    }
    let images = images(state, &viewer.thread);
    let Some(at) = images.iter().position(|key| *key == viewer.key) else { return };
    let next = if forward { at + 1 } else { at + images.len() - 1 } % images.len();
    let (thread, key) = (viewer.thread.clone(), images[next]);
    if next != at {
        open(app, tx, &thread, key);
    }
}

fn images(state: &Attachments, thread: &ThreadRef) -> Vec<Key> {
    let shown = |item: &&Item| item.kind == Kind::Image && item.thumb.is_some();
    state.items(thread).iter().filter(shown).map(|item| item.key).collect()
}

pub fn overlay(app: &App, cx: &mut Cx<App>) -> El {
    let state = app.get::<Attachments>();
    if let Some(viewer) = &state.viewer
        && let Some(item) = state.item(&viewer.thread, viewer.key)
    {
        let window = cx.window_size();
        let panel = match &viewer.content {
            Content::Text { shown, cut } => reader(app, item, shown, *cut, window),
            _ => picture(app, viewer, window, cx.chrome_insets()),
        };
        let dialog = headless::Dialog::new(DIALOG)
            .open(true)
            .label(item.name.clone())
            .role("dialog")
            .click_outside(true)
            .scrim(
                el().fill(app.colors.canvas.alpha(0.88))
                    .transition(Transition::opacity().springs(motion::OVERLAY)),
            )
            .layer_box(col().center().transition(motion::popup(0.5, 0.5)))
            .content(panel)
            .on_close_tx(|app: &mut App, tx: &mut Tx| dismiss(app, tx));
        app.popups(|layer| dialog.build(layer));
    }
    el().absolute(0.0, 0.0)
}

fn close_button(app: &App, label: &str) -> El {
    Button::icon(Icon::X, t(app, label, &[]))
        .key("close")
        .size(ButtonSize::Md)
        .on_press(|app, tx| dismiss(app, tx))
        .build(app)
}

/// The largest size with `natural`'s shape that fits the space, never blown up.
fn fit(natural: (u32, u32), space: (f32, f32)) -> (f32, f32) {
    let (w, h) = (natural.0 as f32, natural.1 as f32);
    let scale = (space.0 / w).min(space.1 / h).min(1.0);
    ((w * scale).max(1.0), (h * scale).max(1.0))
}

fn picture(app: &App, viewer: &Viewer, window: (f32, f32), chrome: ChromeInsets) -> El {
    let c = &app.colors;
    let state = app.get::<Attachments>();
    let images = images(state, &viewer.thread);
    let several = images.len() > 1;
    let side = if several { 56.0 } else { 24.0 };
    let space = ((window.0 - 2.0 * side).max(40.0), (window.1 - BAR - 24.0).max(40.0));
    let item = state.item(&viewer.thread, viewer.key);
    let (stage, sketch) = match &viewer.content {
        Content::Image { pixels, sketch } => {
            let size = fit(pixels.size(), space);
            let shown = el()
                .key("picture")
                .size(size.0, size.1)
                .radius(8.0)
                .border(1.0, c.hairline)
                .pixels(pixels)
                .role("img")
                .label(item.map_or("", |item| item.name.as_str()));
            match sketch {
                Some(sketch) => (
                    annotate::canvas(app, shown, sketch, pixels.size(), size),
                    Some((sketch, size.0)),
                ),
                // A press on the image is not a press beside it.
                None => (shown.on_press(|_: &mut App, _: &mut Tx| {}), None),
            }
        }
        Content::Unreadable => (
            text(t(app, "This image could not be loaded.", &[]))
                .font(font::BODY)
                .color(c.text_muted),
            None,
        ),
        _ => (el().key("picture"), None),
    };
    let bar = match sketch {
        Some((sketch, shown)) => annotate::toolbar(app, sketch, shown),
        None => title_bar(app, viewer, &images),
    };
    let arrow = |forward: bool| {
        let (icon, label) = if forward {
            (Icon::ChevronRight, "Next media")
        } else {
            (Icon::ChevronLeft, "Previous media")
        };
        let dirty = sketch.is_some_and(|(sketch, _)| sketch.is_dirty());
        Button::icon(icon, t(app, label, &[]))
            .key(if forward { "next" } else { "previous" })
            .size(ButtonSize::Lg)
            .disabled(dirty)
            .on_press(move |app, tx| step(app, tx, forward))
            .build(app)
    };
    let mut middle =
        row().key("stage").w_full().grow(1.0).min_h(0.0).pb(24.0).items_center().justify_center();
    if several {
        middle = middle
            .px(12.0)
            .child(arrow(false))
            .child(row().grow(1.0).min_w(0.0).justify_center().child(stage))
            .child(arrow(true));
    } else {
        middle = middle.child(stage);
    }
    let editing = sketch.map(|(_, shown)| shown);
    col()
        .key("viewer")
        .size(window.0, window.1)
        .focusable(true)
        .on_press(|app: &mut App, tx: &mut Tx| {
            if drawing(app).is_none_or(|(_, sketch)| sketch.is_none()) {
                close(app, tx);
            }
        })
        .on_key(move |app: &mut App, key: &KeyEvent, tx: &mut Tx| on_key(app, key, tx, editing))
        // Beside the window's own buttons, never under them.
        .child(row().w_full().pl(chrome.leading).pr(chrome.trailing).child(bar.min_w(0.0).shrink()))
        .child(middle)
}

fn on_key(app: &mut App, key: &KeyEvent, tx: &mut Tx, editing: Option<f32>) -> bool {
    if editing.is_some_and(|shown| annotate::on_key(app, key, tx, shown)) {
        return true;
    }
    match key.key {
        KeyName::Left => step(app, tx, false),
        KeyName::Right => step(app, tx, true),
        _ => return false,
    }
    true
}

fn title_bar(app: &App, viewer: &Viewer, images: &[Key]) -> El {
    let c = &app.colors;
    let item = app.get::<Attachments>().item(&viewer.thread, viewer.key);
    let place = images.iter().position(|key| *key == viewer.key).filter(|_| images.len() > 1);
    let place = place.map(|at| {
        text(format!("{}/{}", at + 1, images.len())).font(font::SMALL).color(c.text_muted)
    });
    let label = t(app, "Draw on image", &[]);
    let draw = Button::icon(Icon::Pencil, label.clone())
        .key("draw")
        .size(ButtonSize::Md)
        .tooltip(label)
        .disabled(!matches!(viewer.content, Content::Image { .. }))
        .on_press(annotate::start)
        .build(app);
    row()
        .key("bar")
        .w_full()
        .h(BAR)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .child(
            text(item.map_or("", |item| item.name.as_str()))
                .font(font::BODY_MEDIUM)
                .color(c.text)
                .truncate()
                .pl(8.0)
                .min_w(0.0)
                .shrink(),
        )
        .children(place)
        .child(el().grow(1.0))
        .child(draw)
        .child(close_button(app, "Close image preview"))
}

/// The start of pasted text.
fn reader(app: &App, item: &Item, shown: &str, cut: bool, window: (f32, f32)) -> El {
    let c = &app.colors;
    let head = row()
        .key("bar")
        .w_full()
        .h(BAR)
        .pl(20.0)
        .pr(12.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
        .child(
            text(&item.name).font(font::BODY_MEDIUM).color(c.text).truncate().min_w(0.0).shrink(),
        )
        .child(text(size_label(app, item.size)).font(font::SMALL).color(c.text_muted))
        .child(el().grow(1.0))
        .child(close_button(app, "Close"));
    let more = cut.then(|| {
        let shown = [("size", size_label(app, TEXT_SHOWN as u64).into())];
        text(t(app, "Only the first {size} is shown here.", &shown))
            .font(font::SMALL)
            .color(c.text_muted)
            .pt(12.0)
    });
    let body = col()
        .w_full()
        .px(20.0)
        .py(16.0)
        .child(text(shown).font(font::MONO).color(c.text_prose).selectable(true).wrap().w_full())
        .children(more);
    col()
        .key("reader")
        .w((window.0 - 48.0).clamp(240.0, 760.0))
        .max_h((window.1 - 48.0).max(200.0))
        .radius(16.0)
        .fill(c.overlay)
        .border(1.0, c.overlay_border)
        .child(head)
        .child(
            col()
                .key("body")
                .w_full()
                .min_h(0.0)
                .shrink()
                .scroll(ScrollSpec::default())
                .child(body),
        )
}
