//! The row of attached files above the editor.

use rune::{Cursor, El, SurfaceFit, Transition, Tx, col, el, icon as glyph, row, text};
use t3_core::{App, ThreadRef, motion};
use t3_prefs::{t, tr};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, attachment_icon, font, icon, motion::reveal_on_hover,
};

use crate::kind::size_label;
use crate::model::{Again, Attachments, Item, Kind, Source, State};
use crate::{upload, viewer};

const TILE: f32 = 28.0;
const CARD_WIDTH: f32 = 224.0;
const PICTURE: f32 = 64.0;

pub fn view(app: &App, thread: &ThreadRef) -> El {
    let items = app.get::<Attachments>().items(thread);
    if items.is_empty() {
        return el();
    }
    let (pictures, mut files): (Vec<&Item>, Vec<&Item>) =
        items.iter().partition(|item| item.kind == Kind::Image);
    files.sort_by_key(|item| !item.is_video());
    let line = |key: &str, items: Vec<&Item>| {
        let cards = items.into_iter().enumerate().map(|(index, item)| {
            let card = match item.kind {
                Kind::Image => picture(app, thread, item),
                Kind::File => card(app, thread, item),
            };
            card.transition(motion::rise()).enter_delay(motion::stagger(index))
        });
        row().key(key.to_owned()).w_full().flex_wrap().gap(8.0).children(cards)
    };
    let lines = [("pictures", pictures), ("files", files)];
    col()
        .key("attachments")
        .w_full()
        .gap(8.0)
        .role("group")
        .label(t(app, "Attachments", &[]))
        .children(
            lines
                .into_iter()
                .filter(|(_, items)| !items.is_empty())
                .map(|(key, items)| line(key, items)),
        )
}

fn remove(app: &App, thread: &ThreadRef, item: &Item) -> Button {
    let (thread, id) = (thread.clone(), item.key);
    Button::icon(Icon::X, t(app, "Remove {name}", &[("name", item.name.as_str().into())]))
        .key("remove")
        .size(ButtonSize::Micro)
        .on_press(move |app, tx| upload::remove(app, tx, &thread, id))
}

/// What to do about a file that did not go up.
fn trouble(app: &App, thread: &ThreadRef, item: &Item) -> Option<El> {
    let State::Failed(failed) = &item.state else { return None };
    let (thread, id) = (thread.clone(), item.key);
    let label = t(app, "Retry upload for {name}", &[("name", item.name.as_str().into())]);
    Some(match failed.again {
        Again::Never => row()
            .key("failed")
            .size(20.0, 20.0)
            .center()
            .help(failed.reason.clone())
            .label(failed.reason.clone())
            .child(icon(Icon::CircleAlert, 14.0).color(app.colors.error)),
        Again::Upload | Again::Verify => Button::icon(Icon::RefreshCw, label)
            .key("retry")
            .size(ButtonSize::Micro)
            .kind(ButtonKind::GhostDanger)
            .tooltip(failed.reason.clone())
            .on_press(move |app, tx| upload::retry(app, tx, &thread, id))
            .build(app),
    })
}

/// An image as itself. Pressing it opens the viewer.
fn picture(app: &App, thread: &ThreadRef, item: &Item) -> El {
    let c = &app.colors;
    let key = format!("attachment-{}", item.key);
    let ground = el().size(PICTURE, PICTURE).radius(8.0).fill(c.text.alpha(0.06));
    let shown = match &item.thumb {
        Some(thumb) => ground.pixels_fit(thumb, SurfaceFit::Fill),
        None => ground.center().child(icon(Icon::Image, 18.0).color(c.text_faint)),
    };
    let shown = open_on_press(app, thread, item, shown.key("open")).help(item.name.clone());
    let state = match &item.state {
        State::Uploading(upload) => upload.percent.map(|percent| {
            let percent = tr(app).percent(f64::from(percent) / 100.0, 0);
            text(percent).font(font::SMALL_MEDIUM).color(c.text)
        }),
        State::Preparing => {
            Some(text(t(app, "Preparing", &[])).font(font::TINY).color(c.text_muted))
        }
        _ => trouble(app, thread, item),
    };
    // Dims the picture so what is over it can be read.
    let veil = state.map(|state| {
        el().key("state")
            .absolute(0.0, 0.0)
            .size(PICTURE, PICTURE)
            .radius(8.0)
            .center()
            .fill(c.canvas.alpha(0.6))
            .child(state)
            .transition(Transition::opacity())
    });
    let remove = remove(app, thread, item).kind(ButtonKind::Overlay).pill().build(app);
    el().key(key.clone())
        .size(PICTURE, PICTURE)
        .hover_group()
        .child(shown)
        .children(veil)
        .child(reveal_on_hover(el().absolute(PICTURE - 24.0, 4.0).child(remove), key))
}

fn card(app: &App, thread: &ThreadRef, item: &Item) -> El {
    let key = format!("attachment-{}", item.key);
    let remove = remove(app, thread, item).kind(ButtonKind::GhostMuted).build(app);
    row()
        .key(key.clone())
        .h(36.0)
        .max_w(CARD_WIDTH)
        .min_w(0.0)
        .padding(4.0)
        .gap(4.0)
        .items_center()
        .radius(8.0)
        .fill(app.colors.text.alpha(0.06))
        .hover_group()
        .child(body(app, thread, item))
        .children(trouble(app, thread, item))
        .child(reveal_on_hover(remove, key))
}

/// The icon with the name beside it.
fn body(app: &App, thread: &ThreadRef, item: &Item) -> El {
    let c = &app.colors;
    let percent = match &item.state {
        State::Uploading(upload) => {
            upload.percent.map(|p| tr(app).percent(f64::from(p) / 100.0, 0))
        }
        _ => None,
    };
    let detail = (item.size > 0).then(|| percent.unwrap_or_else(|| size_label(app, item.size)));
    let words = row()
        .min_w(0.0)
        .shrink()
        .gap(6.0)
        .items_center()
        .child(
            text(item.name.clone()).font(font::SMALL).color(c.text).truncate().min_w(0.0).shrink(),
        )
        .children(detail.map(|line| text(line).font(font::TINY).color(c.text_muted)));
    let content = row()
        .key("open")
        .h(TILE)
        .min_w(0.0)
        .shrink()
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .child(tile(app, item))
        .child(words);
    open_on_press(app, thread, item, content)
}

fn open_on_press(app: &App, thread: &ThreadRef, item: &Item, content: El) -> El {
    if !opens(item) {
        return content;
    }
    let name = [("name", item.name.as_str().into())];
    let label = if item.is_video() { "Play {name}" } else { "Preview {name}" };
    let (thread, key) = (thread.clone(), item.key);
    content
        .role("button")
        .label(t(app, label, &name))
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, app.colors.focus)
        .cursor(Cursor::Pointer)
        .on_press(move |app: &mut App, tx: &mut Tx| viewer::open(app, tx, &thread, key))
}

fn opens(item: &Item) -> bool {
    match item.kind {
        Kind::Image => item.thumb.is_some(),
        // Only its name and size are known once the original has gone.
        Kind::File => item.source != Source::Server,
    }
}

fn tile(app: &App, item: &Item) -> El {
    let c = &app.colors;
    let tile = row().size(TILE, TILE).center().radius(6.0);
    if item.is_video() {
        return tile.fill(c.text.alpha(0.08)).child(glyph(Icon::Play.glyph(), 12.0).color(c.text));
    }
    tile.child(attachment_icon(&item.name, &item.mime, 16.0))
}
