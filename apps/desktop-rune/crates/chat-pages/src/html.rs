//! An agent's page in the chat, as tall as it says it is.

use rune::{Cx, El, Tx, el, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font};
use t3_web_view::app_shortcuts;

use crate::full;
use crate::html_page::{COLUMN, HtmlPage};
use crate::pages::{self, Pages, Stage, What};

/// About how tall the page will be, for a list that has not drawn it yet.
pub fn estimate(app: &App, page: &HtmlPage) -> f32 {
    page.height_at(COLUMN, app.get::<Pages>().last_height(page))
}

/// The page, as wide as what it is in.
pub fn html(app: &App, cx: &Cx<App>, thread: &ThreadRef, page: &HtmlPage) -> El {
    let key = pages::key(app, thread, &page.attachment);
    let width = cx.layout_size(&key).map_or(COLUMN, |[width, _]| width);
    let pages = app.get::<Pages>();
    let running = pages.page(&key);
    let known = running.and_then(|page| page.height).or_else(|| pages.remembered(page, width));
    let what = What::Html { thread: thread.clone(), page: page.clone(), full: false };

    let frame = el()
        .key(key.clone())
        .w_full()
        .hover_group()
        .on_mount({
            let (key, what) = (key.clone(), what.clone());
            move |app: &mut App, tx: &mut Tx| pages::enter(app, tx, &key, what.clone(), false)
        })
        .on_unmount({
            let key = key.clone();
            move |app: &mut App, tx: &mut Tx| pages::leave(app, tx, &key)
        });
    let frame = if running.is_some_and(|it| it.document.is_some()) {
        frame.min_h(48.0)
    } else {
        frame.h(page.height_at(width, known))
    };
    let Some(running) = running else { return frame };
    let shown = known.is_some() || running.loaded;
    match (&running.view, running.stage) {
        (_, Stage::Running) => {
            let host = if let Some(document) = &running.document {
                document.draw(app, (width - 40.0).max(1.0), 1.0).pr(40.0)
            } else if let Some(view) = &running.view {
                let host = el().key(format!("{key}:page")).w_full().h_full();
                let host = view.place(host, app.colors.is_dark(), app_shortcuts(app));
                // An estimated height would show as a jump.
                host.opacity(if shown { 1.0 } else { 0.0 })
            } else {
                return frame;
            };
            let expand = Button::icon(Icon::Maximize2, t(app, "Open full screen", &[]))
                .key(format!("{key}:expand"))
                .kind(ButtonKind::Secondary)
                .size(ButtonSize::Xs)
                .tooltip_side(rune::Side::Left)
                .on_press({
                    let (thread, page) = (thread.clone(), page.clone());
                    move |app, tx| full::open_page(app, tx, thread.clone(), page.clone())
                })
                .build(app);
            let corner = row()
                .pin(None, Some(8.0), Some(8.0), None)
                .group_opacity(if running.hovered { 1.0 } else { 0.0 }, 1.0)
                .group_focus_within(key)
                .child(expand);
            frame.child(host).child(corner)
        }
        (None, Stage::Waiting) => {
            let show = Button::new(t(app, "Show page", &[]))
                .key(format!("{key}:show"))
                .size(ButtonSize::Sm)
                .on_press(move |app, tx| pages::enter(app, tx, &key, what.clone(), true))
                .build(app);
            frame.child(note(app, &page.title, Some(show)))
        }
        (None, Stage::Failed) => {
            let said = t(app, "Unable to load {title}", &[("title", page.title.clone().into())]);
            let again = Button::new(t(app, "Try again", &[]))
                .key(format!("{key}:again"))
                .size(ButtonSize::Sm)
                .on_press(move |app, tx| pages::start(app, tx, &key, what.clone(), true))
                .build(app);
            frame.child(note(app, &said, Some(again)))
        }
        _ => frame,
    }
}

/// What stands where a page would be.
pub fn note(app: &App, words: &str, button: Option<El>) -> El {
    let words = text(words.to_owned()).font(font::SMALL).color(app.colors.text_muted);
    row()
        .w_full()
        .h_full()
        .px(12.0)
        .gap(12.0)
        .center()
        .radius(8.0)
        .border(1.0, app.colors.hairline)
        .child(words.wrap().shrink())
        .children(button)
}
