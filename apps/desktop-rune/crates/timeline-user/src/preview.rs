//! A file opened from a message, in a dialog: text, tables, documents and PDFs.

use std::sync::Arc;

use rune::{Cx, El, Tx, col, el, text};
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_store::Attachment;
use t3_ui::{Button, Dialog, Icon, font};

use crate::attachments::save_file;
use crate::media::{self, Source};

const DIALOG: &str = "message-file";
/// Longer files show their beginning, so opening a log never stalls the window.
const LONGEST: usize = 200_000;

#[derive(Default)]
pub(crate) struct Preview(Option<Opened>);

struct Opened {
    thread: ThreadRef,
    file: Attachment,
    content: Content,
}

enum Content {
    Loading,
    Text(String, bool),
    Html(t3_documents::Html),
    Document(Arc<[u8]>),
    /// Nothing here can draw it.
    Unknown,
    Failed(String),
}

pub fn fetch_html(
    app: &App,
    source: &Source,
    then: impl FnOnce(&mut App, &mut Tx, Option<t3_documents::Html>) + Send + 'static,
) {
    media::fetch(app, source, move |app, _, bytes| {
        media::away(app, move || t3_documents::Html::read(&bytes.ok()?), then);
    });
}

pub(crate) fn open_file(app: &mut App, tx: &mut Tx, thread: &ThreadRef, file: &Attachment) {
    let opened = Opened { thread: thread.clone(), file: file.clone(), content: Content::Loading };
    app.get_mut::<Preview>().0 = Some(opened);
    t3_ui::open(app, tx, DIALOG);
    let (source, id) = (Source::attachment(&thread.environment, file), file.id.clone());
    let document = t3_documents::supports(&file.name);
    let html = file.mime_type.split(';').next() == Some("text/html")
        || matches!(
            crate::text::extension(&file.name).to_ascii_lowercase().as_str(),
            "html" | "htm"
        );
    media::fetch(app, &source, move |app, tx, bytes| {
        let read = move || match bytes {
            Err(why) => Content::Failed(why),
            Ok(bytes) if document => Content::Document(bytes.into()),
            Ok(bytes) if html => {
                t3_documents::Html::read(&bytes).map(Content::Html).unwrap_or_else(|| words(bytes))
            }
            Ok(bytes) => words(bytes),
        };
        media::away(app, read, move |app, tx, content| {
            let opened = app.get_mut::<Preview>().0.as_mut();
            if let Some(opened) = opened.filter(|opened| opened.file.id == id) {
                opened.content = content;
                tx.animated();
            }
        });
        tx.animated();
    });
}

fn words(bytes: Vec<u8>) -> Content {
    let long = bytes.len() > LONGEST;
    let mut bytes = bytes;
    bytes.truncate(LONGEST);
    if bytes.contains(&0) {
        return Content::Unknown;
    }
    let read = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        // Only the cut may split a letter.
        Err(error) if long && bytes.len() - error.valid_up_to() < 4 => {
            std::str::from_utf8(&bytes[..error.valid_up_to()]).unwrap_or_default()
        }
        Err(_) => return Content::Unknown,
    };
    Content::Text(read.to_owned(), long)
}

pub(crate) fn overlay(app: &App, cx: &mut Cx<App>) -> El {
    if let Some(opened) = &app.get::<Preview>().0 {
        let (w, h) = cx.window_size();
        let wide = matches!(opened.content, Content::Document(_));
        Dialog::new(DIALOG, &opened.file.name)
            .width((w - 32.0).min(if wide { 1040.0 } else { 760.0 }))
            .height((h - 64.0).min(if wide { 860.0 } else { 640.0 }))
            .flush()
            .build(app, |dialog| {
                let (thread, file) = (opened.thread.clone(), opened.file.clone());
                dialog.child(content(app, cx, opened, h)).action(
                    Button::new(t!(app, "Download"))
                        .key("download")
                        .lead(Icon::Download)
                        .on_press(move |app, tx| save_file(app, tx, &thread, &file)),
                )
            });
    }
    el().absolute(0.0, 0.0)
}

fn content(app: &App, cx: &mut Cx<App>, opened: &Opened, window: f32) -> El {
    let c = &app.colors;
    let say = |line: String| {
        col()
            .w_full()
            .h(200.0)
            .px(24.0)
            .center()
            .child(text(line).font(font::BODY).color(c.text_muted).wrap())
    };
    match &opened.content {
        Content::Loading => say(t!(app, "Loading…")),
        Content::Failed(why) => say(why.clone()),
        Content::Unknown => say(t!(app, "Preview unavailable for this file type.")),
        Content::Document(bytes) => col()
            .w_full()
            .h((window - 64.0).min(860.0) - 125.0)
            .child(t3_documents::viewer(app, cx, &opened.file.name, bytes)),
        Content::Html(page) => {
            let width = cx.layout_size(DIALOG).map_or(760.0, |[width, _]| width);
            let area = col().key(DIALOG).w_full().px(24.0).pb(20.0).child(page.draw(
                app,
                width - 48.0,
                1.0,
            ));
            crate::select::area(app, area, &opened.thread, DIALOG, Some(DIALOG))
        }
        Content::Text(words, cut) => col()
            .key("words")
            .w_full()
            .px(24.0)
            .pb(20.0)
            .gap(12.0)
            .child(text(words.clone()).font(font::MONO).color(c.text).selectable(true).wrap())
            .children(cut.then(|| {
                let line = t!(app, "Preview truncated. Download the file to see all of it.");
                text(line).font(font::SMALL).color(c.text_muted)
            })),
    }
}
