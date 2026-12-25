//! Pictures, sounds and files on a message.

use rune::{Cursor, El, PlayerState, Tx, col, el, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::{t, tr};
use t3_store::Attachment;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, attachment_icon, font, motion};

use crate::Folds;
use crate::media::{self, Source};
use crate::media_menu::{save, with_menu};
use crate::note::Note;
use crate::playback;
use crate::preview::open_file;
use crate::text::{extension, field, voice_seconds};
use crate::viewer::{Media, framed, open_media};

const WIDTH: f32 = 320.0;
const TALL: f32 = 192.0;
const ROUND: f32 = 16.0;

/// Where each picture of a collage goes, as `[x, y, w, h]`.
pub(crate) fn collage(count: usize) -> Vec<[f32; 4]> {
    const HALF: f32 = (WIDTH - 1.0) / 2.0;
    let wide = (WIDTH - 1.0) * 0.6;
    match count {
        0 => Vec::new(),
        1 => vec![[0.0, 0.0, WIDTH, TALL]],
        2 => vec![[0.0, 0.0, HALF, TALL], [HALF + 1.0, 0.0, HALF, TALL]],
        3 => {
            let (x, narrow) = (wide + 1.0, WIDTH - wide - 1.0);
            vec![[0.0, 0.0, wide, TALL], [x, 0.0, narrow, 95.5], [x, 96.5, narrow, 95.5]]
        }
        _ => {
            let place = |index: usize| {
                let last_alone = index + 1 == count && count % 2 == 1;
                let x = if index.is_multiple_of(2) { 0.0 } else { HALF + 1.0 };
                [x, (index / 2) as f32 * 97.0, if last_alone { WIDTH } else { HALF }, 96.0]
            };
            (0..count).map(place).collect()
        }
    }
}

/// Several files in two columns, each with its own corners.
fn tiles(count: usize, width: f32) -> Vec<[f32; 4]> {
    let w = if count == 1 { width } else { (width - 8.0) / 2.0 };
    let h = w * 0.75;
    let place =
        |index: usize| [(index % 2) as f32 * (w + 8.0), (index / 2) as f32 * (h + 8.0), w, h];
    (0..count).map(place).collect()
}

/// `radii` for the corners a picture shares with the whole shape, none for the others.
fn outer([x, y, w, h]: [f32; 4], [width, height]: [f32; 2], radii: [f32; 4]) -> [f32; 4] {
    let (left, right) = (x < 0.5, x + w > width - 0.5);
    let (top, bottom) = (y < 0.5, y + h > height - 0.5);
    let on = [left && top, right && top, right && bottom, left && bottom];
    std::array::from_fn(|corner| if on[corner] { radii[corner] } else { 0.0 })
}

/// Every picture and video of a message. `joins` says whether its right corners meet a neighbour
/// above and below.
pub(crate) fn gallery(note: &Note, items: &[Media], joins: [bool; 2]) -> El {
    let corner = |joined: bool| if joined { 6.0 } else { ROUND };
    let radii = [ROUND, corner(joins[0]), corner(joins[1]), ROUND];
    if let [item] = items
        && !item.video
    {
        let size = alone(note.app, item);
        return shape(note, items, &[[0.0, 0.0, size[0], size[1]]], |_| radii);
    }
    if items.iter().any(|item| item.video) {
        return shape(note, items, &tiles(items.len(), WIDTH), |_| [ROUND; 4]);
    }
    let places = collage(items.len());
    let size = extent(&places);
    shape(note, items, &places, |index| outer(places[index], size, radii))
}

/// Pictures inside someone else's bubble.
pub(crate) fn small_gallery(note: &Note, items: &[Media]) -> El {
    shape(note, items, &tiles(items.len(), 210.0), |_| [8.0; 4])
}

/// A picture on its own keeps its shape: at most as tall as a collage, and never enlarged.
fn alone(app: &App, item: &Media) -> [f32; 2] {
    let picture = media::image(app, &item.source, Some(TALL * 2.0));
    let Some([w, h]) = picture.natural_size() else { return [TALL, TALL] };
    let height = h.min(TALL).max(24.0);
    [(w * height / h.max(1.0)).clamp(24.0, 420.0), height]
}

fn extent(places: &[[f32; 4]]) -> [f32; 2] {
    let edge = |axis: usize| places.iter().map(|it| it[axis] + it[axis + 2]).fold(0.0, f32::max);
    [edge(0), edge(1)]
}

fn shape(
    note: &Note,
    items: &[Media],
    places: &[[f32; 4]],
    corners: impl Fn(usize) -> [f32; 4],
) -> El {
    let size = extent(places);
    let pictures = items.iter().zip(places).enumerate().map(|(index, (item, &[x, y, w, h]))| {
        let (all, thread) = (items.to_vec(), note.thread.clone());
        let picture = framed(note.app, item, [w, h], corners(index)).absolute(x, y).on_press(
            move |app: &mut App, tx: &mut Tx| {
                open_media(app, tx, all.clone(), index, Some(thread.clone()));
            },
        );
        with_menu(note.app, &format!("menu-{}", item.key), picture, item, Some(note.thread))
    });
    el().key("gallery").size(size[0], size[1]).children(pictures)
}

fn label(app: &App, file: &Attachment) -> String {
    let pasted = file.source.as_ref().and_then(|source| field(source, "type"));
    if pasted == Some("pasted-text") { t!(app, "Pasted text") } else { file.name.clone() }
}

fn details(app: &App, file: &Attachment, sending: bool) -> String {
    if sending {
        return t!(app, "Sending…");
    }
    let size = tr(app).bytes(file.full_size_bytes.unwrap_or(file.size_bytes));
    if label(app, file) != file.name {
        return size;
    }
    match extension(&file.name) {
        "" => format!("{} · {size}", t!(app, "File")),
        kind => format!("{} · {size}", kind.to_uppercase()),
    }
}

/// The files of a message, folded to three when there are more than four.
pub(crate) fn cards(note: &Note, files: &[&Attachment], end: f32) -> El {
    let app = note.app;
    let folds = files.len() > 4;
    let key = format!("files-{}", note.key);
    let open = app.get::<Folds>().is_open(&key);
    let shown = if folds && !open { 3 } else { files.len() };
    let mut list = col().key("cards").items_end().gap(4.0);
    for (index, file) in files[..shown].iter().enumerate() {
        let corner = if !folds && index + 1 == files.len() { end } else { ROUND };
        list = list.child(card(note, file, [ROUND, ROUND, corner, ROUND]));
    }
    if !folds {
        return list;
    }
    let label = if open {
        t!(app, "Show less")
    } else {
        t!(app, "Show {count} more", count = files.len() - 3)
    };
    list.child(
        Button::new(label)
            .key("more-files")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .expanded(open)
            .on_press(move |app, tx| {
                app.get_mut::<Folds>().toggle(&key);
                tx.motion(motion::LAYOUT);
            })
            .build(app),
    )
}

fn card(note: &Note, file: &Attachment, corners: [f32; 4]) -> El {
    let (app, c) = (note.app, &note.app.colors);
    let name = label(app, file);
    let (opened, thread) = (file.clone(), note.thread.clone());
    let tile = row()
        .size(36.0, 36.0)
        .radius(8.0)
        .center()
        .fill(c.canvas.alpha(0.6))
        .child(attachment_icon(&file.name, &file.mime_type, 18.0));
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .child(text(name.clone()).font(font::BODY_MEDIUM).color(c.text).truncate())
        .child(
            text(details(app, file, note.sending)).font(font::SMALL).color(c.text_muted).truncate(),
        );
    let open = row()
        .key(format!("open-{}-{}", note.key, file.id))
        .role("button")
        .label(t!(app, "Preview {name}", name = &name))
        .grow(1.0)
        .min_w(0.0)
        .gap(10.0)
        .items_center()
        .radius(8.0)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .focus_ring(2.0, 2.0, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| open_file(app, tx, &thread, &opened))
        .child(tile)
        .child(words);
    row()
        .key(format!("file-{}", file.id))
        .w(256.0)
        .py(8.0)
        .pl(8.0)
        .pr(4.0)
        .gap(4.0)
        .items_center()
        .corners(corners)
        .fill(c.message)
        .child(open)
        .child(download(note, file, &name))
}

fn download(note: &Note, file: &Attachment, name: &str) -> El {
    let (file, thread) = (file.clone(), note.thread.clone());
    Button::icon(Icon::Download, t!(note.app, "Download {name}", name = name))
        .key(format!("download-{}", file.id))
        .size(ButtonSize::Sm)
        .kind(ButtonKind::GhostMuted)
        .disabled(note.sending)
        .on_press(move |app, tx| save_file(app, tx, &thread, &file))
        .build(note.app)
}

pub(crate) fn save_file(app: &mut App, tx: &mut Tx, thread: &ThreadRef, file: &Attachment) {
    let source = Source::attachment(&thread.environment, file);
    let busy = t!(app, "Downloading file…");
    let failed = t!(app, "Could not download file");
    save(tx, &t!(app, "Download"), source, &file.name, busy, failed);
}

/// A sound with its own controls.
pub(crate) fn sound(note: &Note, file: &Attachment) -> El {
    let (app, c) = (note.app, &note.app.colors);
    let source = Source::attachment(&note.thread.environment, file);
    let key = format!("{}-{}", note.key, file.id);
    let player = playback::sound(app, &source);
    let playing = player.as_ref().is_some_and(|player| player.is_playing());
    let pressed = source.clone();
    let play = playback::play_button(app, &format!("play-{key}"), playing)
        .disabled(note.sending)
        .on_press(move |app, _| {
            playback::toggle_sound(app, &pressed);
            media::changed(app);
        })
        .build(app);
    let voice = voice_seconds(file);
    let name = if voice.is_some() { t!(app, "Voice recording") } else { file.name.clone() };
    let mut line = row()
        .key(format!("sound-{}", file.id))
        .w(288.0)
        .h(44.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(ROUND)
        .fill(c.message)
        .label(name.clone())
        .child(play);
    let failed = player.as_ref().is_some_and(|it| matches!(it.state(), PlayerState::Failed(_)));
    let length = if failed { Some(t!(app, "Unavailable")) } else { voice.map(playback::clock) };
    line = match player.filter(|player| player.duration().is_some() && !failed) {
        Some(player) => line.child(playback::progress(app, &key, &player)),
        None => line
            .child(text(name).font(font::BODY).color(c.text).truncate().shrink().grow(1.0))
            .children(length.map(|length| text(length).font(font::SMALL).color(c.text_muted))),
    };
    line.child(download(note, file, &file.name))
}

/// A file as one line inside someone else's bubble.
pub(crate) fn line(note: &Note, file: &Attachment) -> El {
    let (app, c) = (note.app, &note.app.colors);
    let name = label(app, file);
    let (opened, thread) = (file.clone(), note.thread.clone());
    row()
        .key(format!("line-{}", file.id))
        .w_full()
        .gap(8.0)
        .items_center()
        .child(attachment_icon(&file.name, &file.mime_type, 16.0))
        .child(text(name.clone()).font(font::BODY).color(c.text).truncate().shrink().grow(1.0))
        .child(text(details(app, file, note.sending)).font(font::SMALL).color(c.text_muted))
        .child(
            row()
                .mr(-6.0)
                .child(
                    Button::icon(Icon::Eye, t!(app, "Preview {name}", name = &name))
                        .key(format!("view-{}", file.id))
                        .size(ButtonSize::Compact)
                        .kind(ButtonKind::GhostMuted)
                        .on_press(move |app, tx| open_file(app, tx, &thread, &opened))
                        .build(app),
                )
                .child(download(note, file, &name)),
        )
}
