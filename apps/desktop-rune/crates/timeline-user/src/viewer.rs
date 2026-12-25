//! The image and video viewer over the whole window. A picture flies out of its thumbnail and back.

use std::cell::RefCell;

use rune::{
    ChromeInsets, Cursor, Cx, Drag, El, Key, KeyEvent, MagnifyEvent, Phase, Player, PlayerState,
    SurfaceFit, Transition, Tx, WheelEvent, col, el, row, text,
};
use t3_core::intent::{OpenPicture, PictureSource};
use t3_core::{App, ThreadRef, motion};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font, icon};

use crate::media::{self, Picture, Source};
use crate::media_menu::with_menu;
use crate::playback;
use crate::zoom::{Zoom, fitted};

/// A picture or video the viewer can show. `key` is unique in the window and ties a thumbnail to
/// the viewer.
#[derive(Clone, Debug, PartialEq)]
pub struct Media {
    pub(crate) key: String,
    pub(crate) source: Source,
    pub(crate) name: String,
    pub(crate) video: bool,
    pub(crate) path: Option<String>,
    /// Whether a [`thumbnail`] of it is on the page for the viewer to open from.
    has_thumbnail: bool,
}

impl Media {
    pub fn image(key: impl Into<String>, source: Source, name: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            source,
            name: name.into(),
            video: false,
            path: None,
            has_thumbnail: true,
        }
    }

    pub fn video(key: impl Into<String>, source: Source, name: impl Into<String>) -> Self {
        Self { video: true, ..Self::image(key, source, name) }
    }

    /// Where the file is on the thread's machine, which its menu can copy and open.
    pub fn path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    fn element(&self) -> String {
        format!("media-{}", self.key)
    }
}

#[derive(Default)]
pub(crate) struct Viewer(Option<Open>);

struct Open {
    items: Vec<Media>,
    index: usize,
    thread: Option<ThreadRef>,
    zoom: Zoom,
    /// The offset when a drag began.
    held: [f32; 2],
    player: RefCell<Option<Player>>,
}

/// Opens the viewer on `items[index]`. The others are a step away with the arrow keys. `thread` is
/// where "Open in file viewer" opens.
pub fn open_media(
    app: &mut App,
    tx: &mut Tx,
    items: Vec<Media>,
    index: usize,
    thread: Option<ThreadRef>,
) {
    if items.is_empty() {
        return;
    }
    playback::hush(app);
    let index = index.min(items.len() - 1);
    app.get_mut::<Viewer>().0 = Some(Open {
        items,
        index,
        thread,
        zoom: Zoom::default(),
        held: [0.0; 2],
        player: RefCell::default(),
    });
    media::changed(app);
    tx.animated();
}

/// A picture inside a message, which has no thumbnail of its own to fly out of.
pub(crate) fn open_picture(app: &mut App, tx: &mut Tx, asked: &OpenPicture) {
    let (source, path) = match (&asked.from, &asked.thread) {
        (PictureSource::Direct(url), _) => (Source::url(url.as_str()), None),
        (PictureSource::Host { path, relative }, Some(thread)) => {
            (Source::written(thread, path, *relative), Some(path.clone()))
        }
        (PictureSource::Host { .. }, None) => return,
    };
    media::keep(app, &source, asked.image.clone());
    let name = if asked.name.is_empty() { "image".to_owned() } else { asked.name.clone() };
    let item =
        Media { path, has_thumbnail: false, ..Media::image("message-picture", source, name) };
    open_media(app, tx, vec![item], 0, asked.thread.clone());
}

fn close(app: &mut App, tx: &mut Tx) {
    if let Some(open) = app.get_mut::<Viewer>().0.take()
        && let Some(player) = open.player.into_inner()
    {
        player.pause();
    }
    media::changed(app);
    tx.animated();
    // The thumbnail may be in a row that clips it.
    tx.unclipped_flights();
}

fn step(app: &mut App, tx: &mut Tx, by: isize) {
    let Some(open) = &mut app.get_mut::<Viewer>().0 else { return };
    if open.items.len() < 2 {
        return;
    }
    let count = open.items.len() as isize;
    open.index = (open.index as isize + by).rem_euclid(count) as usize;
    open.zoom = Zoom::default();
    if let Some(player) = open.player.take() {
        player.pause();
    }
    media::changed(app);
    // At once, so the picture left behind does not fly home.
    tx.instant();
}

fn zoom(app: &mut App, change: impl FnOnce(Zoom) -> Zoom) {
    if let Some(open) = &mut app.get_mut::<Viewer>().0 {
        open.zoom = change(open.zoom);
    }
}

fn is_showing(app: &App, item: &Media) -> bool {
    let open = app.try_get::<Viewer>().and_then(|viewer| viewer.0.as_ref());
    open.is_some_and(|open| open.items[open.index].key == item.key)
}

/// A picture cropped to `size` that the viewer opens from and returns to. Give it an `on_press`
/// that calls [`open_media`].
pub fn thumbnail(app: &App, item: &Media, size: [f32; 2], radius: f32) -> El {
    framed(app, item, size, [radius; 4])
}

pub(crate) fn framed(app: &App, item: &Media, [w, h]: [f32; 2], corners: [f32; 4]) -> El {
    let c = &app.colors;
    let side = w.max(h) * 1.5;
    let whole = || el().key("pixels").size(w, h);
    let (shown, failed) = if item.video {
        let still = media::poster(app, &item.source);
        (still.map(|still| whole().video(&still, SurfaceFit::Fill).inert()), false)
    } else {
        match media::image(app, &item.source, Some(side)) {
            Picture::Ready(image) => {
                (Some(whole().pixels_fit(image.pixels(), SurfaceFit::Fill)), false)
            }
            Picture::Loading(_) => (None, false),
            Picture::Failed(_) => (None, true),
        }
    };
    let frame = el()
        .key(item.element())
        .role("button")
        .label(t!(app, "Preview {name}", name = &item.name))
        .size(w, h)
        .corners(corners)
        .cursor(Cursor::Pointer)
        .focusable(true);
    // Its place stays while the picture itself is in the viewer.
    if is_showing(app, item) {
        return frame;
    }
    let empty = shown.is_none();
    let mut picture = el()
        .key("picture")
        .absolute(0.0, 0.0)
        .size(w, h)
        .corners(corners)
        .clip_corners(corners)
        .fill(c.message)
        .matched(item.element())
        .matched_motion(motion::LAYOUT)
        .children(shown);
    if empty && !item.video {
        let line = if failed { t!(app, "Image unavailable") } else { item.name.clone() };
        let label = text(line).font(font::SMALL).color(c.text_muted).truncate().shrink();
        picture = picture.child(row().key("name").size(w, h).px(8.0).center().child(label));
    }
    if item.video {
        let mark = row()
            .size(36.0, 36.0)
            .radius(18.0)
            .center()
            .fill(c.canvas.alpha(0.7))
            .child(icon(Icon::Play, 16.0).color(c.text_strong));
        picture =
            picture.child(row().key("play").absolute(0.0, 0.0).size(w, h).center().child(mark));
    }
    // Pale pictures would otherwise have no edge, and dark ones would melt into the page.
    let ring = (!empty).then(|| {
        el().key("ring")
            .absolute(0.0, 0.0)
            .size(w, h)
            .corners(corners)
            .border(1.0, c.text_strong.alpha(0.08))
            .inert()
    });
    frame.child(picture).children(ring)
}

pub(crate) fn overlay(app: &App, cx: &mut Cx<App>) -> El {
    let layer = el().key("media-viewer").absolute(0.0, 0.0).w_full().h_full();
    let Some(open) = app.try_get::<Viewer>().and_then(|viewer| viewer.0.as_ref()) else {
        return layer;
    };
    let (w, h) = cx.window_size();
    let stage = [w, h];
    let item = &open.items[open.index];
    let c = &app.colors;
    let fade = || Transition::opacity().springs(motion::OVERLAY);
    let scrim = el()
        .key("scrim")
        .absolute(0.0, 0.0)
        .size(w, h)
        .fill(c.canvas.alpha(0.9))
        .a11y_hidden()
        .transition(fade())
        .on_press(close);
    let shown = if item.video { video(app, open, stage) } else { picture(app, open, stage) };
    let count = open.items.len();
    let mut chrome = vec![header(app, open, stage, cx.chrome_insets())];
    if count > 1 {
        let arrow = |key: &str, glyph, label: String, by| {
            Button::icon(glyph, label)
                .key(key)
                .kind(ButtonKind::Overlay)
                .size(ButtonSize::Lg)
                .on_press(move |app, tx| step(app, tx, by))
                .build(app)
        };
        let y = h / 2.0 - 18.0;
        chrome.push(
            arrow("previous", Icon::ChevronLeft, t!(app, "Previous media"), -1)
                .absolute(16.0, y)
                .transition(fade()),
        );
        chrome.push(
            arrow("next", Icon::ChevronRight, t!(app, "Next media"), 1)
                .absolute(w - 52.0, y)
                .transition(fade()),
        );
    }
    let label = if item.video { t!(app, "Video preview") } else { t!(app, "Image preview") };
    let window = el()
        .key("stage")
        .absolute(0.0, 0.0)
        .size(w, h)
        .role("dialog")
        .label(label)
        .transition(Transition::none())
        .modal_tx(false, close)
        .focus_return(item.element())
        .on_key(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| key(app, event, stage, tx))
        .child(shown)
        .children(chrome);
    let window = if item.video {
        // Keeps the page behind from scrolling.
        window.on_wheel(|_: &mut App, _: WheelEvent, _: &mut Tx| true)
    } else {
        let fit = fit(app, open, stage);
        window
            .on_wheel(move |app: &mut App, event: WheelEvent, tx: &mut Tx| {
                zoom(app, |zoom| zoom.pan([event.dx, event.dy], fit, stage));
                if event.precise {
                    tx.instant()
                } else {
                    tx.motion(motion::CONTROL)
                }
                true
            })
            .on_magnify(move |app: &mut App, event: MagnifyEvent, tx: &mut Tx| {
                let at = [event.x - stage[0] / 2.0, event.y - stage[1] / 2.0];
                zoom(app, |zoom| zoom.by(1.0 + event.delta, at, fit, stage));
                if event.ticks.is_some() {
                    tx.motion(motion::CONTROL)
                } else {
                    tx.instant()
                }
                true
            })
    };
    layer.child(scrim).child(window)
}

fn header(app: &App, open: &Open, [w, _]: [f32; 2], window: ChromeInsets) -> El {
    let (item, count) = (&open.items[open.index], open.items.len());
    let mut title = item.name.clone();
    if count > 1 {
        title.push_str(&format!(" ({}/{count})", open.index + 1));
    }
    let close_label =
        if item.video { t!(app, "Close video preview") } else { t!(app, "Close image preview") };
    row()
        .key("header")
        .absolute(0.0, 0.0)
        .w(w)
        .h(window.height.max(52.0))
        // Beside the window's own buttons, never under them.
        .pl(16.0 + window.leading)
        .pr(if window.trailing > 0.0 { window.trailing + 4.0 } else { 16.0 })
        .gap(12.0)
        .items_center()
        .transition(Transition::opacity().springs(motion::OVERLAY))
        .justify_between()
        // Dark behind it, for when a pale picture is zoomed under the name.
        .child(
            row()
                .shrink()
                .px(8.0)
                .py(4.0)
                .ml(-8.0)
                .radius(8.0)
                .fill(app.colors.canvas.alpha(0.7))
                .child(
                    text(title)
                        .font(font::BODY_MEDIUM)
                        .color(app.colors.text_strong)
                        .truncate()
                        .shrink(),
                ),
        )
        .child(
            Button::icon(Icon::X, close_label)
                .key("close")
                .kind(ButtonKind::Overlay)
                .size(ButtonSize::Md)
                .on_press(close)
                .build(app),
        )
}

fn natural(app: &App, open: &Open) -> [f32; 2] {
    let item = &open.items[open.index];
    if item.video {
        let size = open.player.borrow().as_ref().and_then(Player::natural_size);
        let size = size.or_else(|| media::poster(app, &item.source)?.natural_size());
        return size.map_or([1280.0, 720.0], |(w, h)| [w as f32, h as f32]);
    }
    media::image(app, &item.source, None)
        .natural_size()
        .or_else(|| media::any_loaded(app, &item.source)?.intrinsic_size())
        .unwrap_or([640.0, 400.0])
}

fn fit(app: &App, open: &Open, stage: [f32; 2]) -> [f32; 2] {
    let vector = open.items[open.index].name.to_ascii_lowercase().ends_with(".svg");
    fitted(natural(app, open), stage, vector)
}

/// The box the picture is drawn in, tied to its thumbnail.
fn place(item: &Media, [w, h]: [f32; 2], offset: [f32; 2], stage: [f32; 2]) -> El {
    el().key(format!("shown-{}", item.key))
        .absolute((stage[0] - w) / 2.0 + offset[0], (stage[1] - h) / 2.0 + offset[1])
        .size(w, h)
        .radius(8.0)
        .clip_rounded(8.0)
        .matched(item.element())
        .matched_motion(motion::LAYOUT)
        .transition(if item.has_thumbnail {
            Transition::opacity().springs(motion::OVERLAY)
        } else {
            motion::popup(0.5, 0.5)
        })
}

fn picture(app: &App, open: &Open, stage: [f32; 2]) -> El {
    let c = &app.colors;
    let item = &open.items[open.index];
    let whole = media::image(app, &item.source, None);
    if let Picture::Failed(_) = whole {
        let remote = matches!(item.source, Source::Url(_));
        let line = if remote {
            t!(app, "This image could not be loaded.")
        } else {
            t!(app, "Image unavailable. The file may have been moved or deleted.")
        };
        return failure(app, item, line, stage);
    }
    let fit = fit(app, open, stage);
    let Zoom { scale, offset } = open.zoom;
    let [w, h] = [fit[0] * scale, fit[1] * scale];
    let image = match whole {
        Picture::Ready(image) => Some(image),
        _ => media::any_loaded(app, &item.source),
    };
    let toggle =
        move |app: &mut App, at: [f32; 2], tx: &mut Tx| {
            zoom(app, |zoom| {
                if zoom.is_zoomed() { Zoom::default() } else { zoom.to(2.0, at, fit, stage) }
            });
            tx.motion(motion::LAYOUT);
        };
    let mut frame = place(item, [w, h], offset, stage)
        .role("button")
        .label(if open.zoom.is_zoomed() { t!(app, "Zoom out") } else { t!(app, "Zoom in") })
        .focusable(true)
        .focus_ring(2.0, 2.0, c.focus)
        .cursor(if open.zoom.is_zoomed() { Cursor::Grab } else { Cursor::Pointer })
        .on_drag(move |app: &mut App, drag: &mut Drag, tx: &mut Tx| match drag.phase {
            Phase::Down => {
                if let Some(open) = &mut app.get_mut::<Viewer>().0 {
                    open.held = open.zoom.offset;
                }
            }
            Phase::Move => {
                if let Some(open) = &mut app.get_mut::<Viewer>().0 {
                    let from = Zoom { offset: open.held, ..open.zoom };
                    open.zoom = from.pan([drag.dx, drag.dy], fit, stage);
                    tx.instant();
                }
            }
            Phase::Up if !drag.cancelled() && drag.dx.hypot(drag.dy) < 4.0 => {
                let middle = [drag.x - drag.w / 2.0, drag.y - drag.h / 2.0];
                toggle(app, [middle[0] + offset[0], middle[1] + offset[1]], tx);
            }
            _ => {}
        })
        .on_key(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            let pressed = matches!(&event.key, Key::Enter)
                || matches!(&event.key, Key::Text(typed) if typed == " ");
            if pressed {
                toggle(app, [0.0, 0.0], tx);
            }
            pressed
        });
    frame = match image {
        Some(image) => {
            frame.child(el().key("pixels").size(w, h).pixels_fit(image.pixels(), SurfaceFit::Fill))
        }
        None => frame.fill(c.surface),
    };
    with_menu(app, "viewer-menu", frame, item, open.thread.as_ref())
}

fn video(app: &App, open: &Open, stage: [f32; 2]) -> El {
    let item = &open.items[open.index];
    let mut slot = open.player.borrow_mut();
    if slot.is_none()
        && let Some(player) = media::player(app, &item.source, false)
    {
        playback::toggle(app, &player);
        *slot = Some(player);
    }
    let player = slot.clone();
    drop(slot);
    if let Some(PlayerState::Failed(_)) = player.as_ref().map(Player::state) {
        return failure(app, item, t!(app, "This video could not be loaded."), stage);
    }
    let [w, h] = fit(app, open, stage);
    let mut frame = place(item, [w, h], [0.0, 0.0], stage).fill(app.colors.surface);
    if let Some(still) = media::poster(app, &item.source) {
        frame = frame.child(
            el().key("still").absolute(0.0, 0.0).size(w, h).video(&still, SurfaceFit::Fill).inert(),
        );
    }
    let Some(player) = player else { return frame };
    let playing = player.is_playing();
    let (pressed, toggled) = (player.clone(), player.clone());
    let screen =
        el().key("video").absolute(0.0, 0.0).size(w, h).video(&player, SurfaceFit::Fit).on_press(
            move |app: &mut App, _: &mut Tx| {
                playback::toggle(app, &pressed);
                media::changed(app);
            },
        );
    let controls = row()
        .key("controls")
        .absolute(8.0, h - 44.0)
        .size((w - 16.0).max(0.0), 36.0)
        .px(4.0)
        .gap(8.0)
        .items_center()
        .radius(8.0)
        .fill(app.colors.canvas.alpha(0.7))
        .child(
            playback::play_button(app, "play", playing)
                .on_press(move |app, _| {
                    playback::toggle(app, &toggled);
                    media::changed(app);
                })
                .build(app),
        )
        .child(playback::progress(app, "video", &player).pr(4.0))
        .children((player.has_sound() == Some(true)).then(|| mute(app, &player)));
    with_menu(app, "viewer-menu", frame.child(screen).child(controls), item, open.thread.as_ref())
}

fn mute(app: &App, player: &Player) -> El {
    let (muted, player) = (player.muted(), player.clone());
    let (glyph, label) =
        if muted { (Icon::VolumeX, t!(app, "Unmute")) } else { (Icon::Volume2, t!(app, "Mute")) };
    Button::icon(glyph, label)
        .key("mute")
        .kind(ButtonKind::Ghost)
        .size(ButtonSize::Compact)
        .on_press(move |app, _| {
            player.set_muted(!muted);
            media::changed(app);
        })
        .build(app)
}

fn failure(app: &App, item: &Media, line: String, stage: [f32; 2]) -> El {
    let c = &app.colors;
    let size = [stage[0].min(400.0) - 32.0, 140.0];
    let retry = item.clone();
    place(item, size, [0.0, 0.0], stage).fill(c.surface).child(
        col()
            .size(size[0], size[1])
            .padding(20.0)
            .gap(12.0)
            .center()
            .child(
                text(line).font(font::BODY).color(c.text_muted).align(rune::Align::Center).wrap(),
            )
            .child(
                Button::new(t!(app, "Retry"))
                    .key("retry")
                    .size(ButtonSize::Sm)
                    .on_press(move |app, _| {
                        if let Some(open) = &app.get::<Viewer>().0 {
                            open.player.take();
                        }
                        media::retry(app, &retry.source);
                    })
                    .build(app),
            ),
    )
}

fn key(app: &mut App, event: &KeyEvent, stage: [f32; 2], tx: &mut Tx) -> bool {
    let Some(open) = &app.get::<Viewer>().0 else { return false };
    let (still, fit) = (open.items[open.index].video, fit(app, open, stage));
    let zoomed = open.zoom.is_zoomed();
    let pan = match event.key {
        Key::Left => Some([40.0, 0.0]),
        Key::Right => Some([-40.0, 0.0]),
        Key::Up => Some([0.0, 40.0]),
        Key::Down => Some([0.0, -40.0]),
        _ => None,
    };
    if let Some(by) = pan.filter(|_| zoomed) {
        zoom(app, |zoom| zoom.pan(by, fit, stage));
        tx.motion(motion::CONTROL);
        return true;
    }
    match &event.key {
        Key::Left => step(app, tx, -1),
        Key::Right => step(app, tx, 1),
        Key::Text(typed) if !still => {
            let change: fn(Zoom) -> f32 = match &**typed {
                "+" | "=" => |zoom| zoom.scale * 1.5,
                "-" => |zoom| zoom.scale / 1.5,
                "0" => |_| 1.0,
                _ => return false,
            };
            zoom(app, |zoom| zoom.to(change(zoom), [0.0, 0.0], fit, stage));
            tx.motion(motion::CONTROL);
        }
        _ => return false,
    }
    true
}
