//! The row of attached files above the editor.

use rune::{Cursor, El, SurfaceFit, Tx, col, el, icon as glyph, row, text};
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

pub fn view(app: &App, thread: &ThreadRef) -> El {
    let items = app.get::<Attachments>().items(thread);
    if items.is_empty() {
        return el();
    }
    let is_media = |item: &&Item| item.kind == Kind::Image || item.is_video();
    let mut media: Vec<&Item> = items.iter().filter(is_media).collect();
    media.sort_by_key(|item| item.kind == Kind::File);
    let files: Vec<&Item> = items.iter().filter(|item| !is_media(item)).collect();
    let line = |key: &str, items: Vec<&Item>| {
        let cards = items.into_iter().enumerate().map(|(index, item)| {
            card(app, thread, item).transition(motion::rise()).enter_delay(motion::stagger(index))
        });
        row().key(key.to_owned()).w_full().flex_wrap().gap(8.0).children(cards)
    };
    let lines = [("media", media), ("files", files)];
    col()
        .key("attachments")
        .w_full()
        .gap(8.0)
        .pb(12.0)
        .role("group")
        .label(t(app, "Attachments", &[]))
        .children(
            lines
                .into_iter()
                .filter(|(_, items)| !items.is_empty())
                .map(|(key, items)| line(key, items)),
        )
}

fn card(app: &App, thread: &ThreadRef, item: &Item) -> El {
    let c = &app.colors;
    let key = format!("attachment-{}", item.key);
    let failed = match &item.state {
        State::Failed(failed) => Some(failed),
        _ => None,
    };
    let remove = {
        let (thread, id) = (thread.clone(), item.key);
        Button::icon(Icon::X, t(app, "Remove {name}", &[("name", item.name.as_str().into())]))
            .key("remove")
            .size(ButtonSize::Micro)
            .kind(ButtonKind::GhostMuted)
            .on_press(move |app, tx| upload::remove(app, tx, &thread, id))
            .build(app)
    };
    let retry = failed.map(|failed| {
        let (thread, id) = (thread.clone(), item.key);
        let label = t(app, "Retry upload for {name}", &[("name", item.name.as_str().into())]);
        match failed.again {
            Again::Never => row()
                .key("failed")
                .size(20.0, 20.0)
                .center()
                .help(failed.reason.clone())
                .label(failed.reason.clone())
                .child(icon(Icon::CircleAlert, 14.0).color(c.error)),
            Again::Upload | Again::Verify => Button::icon(Icon::RefreshCw, label)
                .key("retry")
                .size(ButtonSize::Micro)
                .kind(ButtonKind::GhostDanger)
                .tooltip(failed.reason.clone())
                .on_press(move |app, tx| upload::retry(app, tx, &thread, id))
                .build(app),
        }
    });
    let edge = if failed.is_some() { c.error.alpha(0.45) } else { c.border };
    row()
        .key(key.clone())
        .h(36.0)
        .max_w(CARD_WIDTH)
        .min_w(0.0)
        .padding(4.0)
        .gap(4.0)
        .items_center()
        .radius(8.0)
        .fill(c.raised)
        .border(1.0, edge)
        .hover_group()
        .child(body(app, thread, item))
        .children(retry)
        .child(reveal_on_hover(remove, key))
}

/// The picture or icon with the name beside it. Pressing it opens the file.
fn body(app: &App, thread: &ThreadRef, item: &Item) -> El {
    let c = &app.colors;
    let name = [("name", item.name.as_str().into())];
    let label = match (item.kind, item.is_video()) {
        (_, true) => t(app, "Play {name}", &name),
        _ => t(app, "Preview {name}", &name),
    };
    let percent = match &item.state {
        State::Uploading(upload) => {
            upload.percent.map(|p| tr(app).percent(f64::from(p) / 100.0, 0))
        }
        _ => None,
    };
    let preparing = matches!(item.state, State::Preparing) && item.kind == Kind::Image;
    let title = match &percent {
        Some(percent) if item.kind == Kind::Image => percent.clone(),
        _ if preparing => t(app, "Preparing", &[]),
        _ => item.name.clone(),
    };
    let detail = (item.kind == Kind::File && item.size > 0)
        .then(|| percent.unwrap_or_else(|| size_label(app, item.size)));
    let words = row()
        .min_w(0.0)
        .shrink()
        .gap(6.0)
        .items_center()
        .child(text(title).font(font::SMALL).color(c.text).truncate().min_w(0.0).shrink())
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
    if !opens(item) {
        return content;
    }
    let (thread, key) = (thread.clone(), item.key);
    content
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, c.focus)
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
    if let Some(thumb) = &item.thumb {
        return tile.fill(c.row_highlight).pixels_fit(thumb, SurfaceFit::Fill);
    }
    if item.kind == Kind::Image {
        return tile.fill(c.row_highlight).child(icon(Icon::Image, 14.0).color(c.text_faint));
    }
    if item.is_video() {
        return tile
            .fill(c.canvas)
            .border(1.0, c.hairline)
            .child(glyph(Icon::Play.glyph(), 12.0).color(c.text));
    }
    tile.child(attachment_icon(&item.name, &item.mime, 16.0))
}
