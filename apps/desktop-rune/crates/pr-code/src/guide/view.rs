//! The guide tab: what stands in for a guide until there is one, and the tour around its stops.

use rune::{Cx, El, Key as Press, KeyEvent, ScrollSpec, Tx, col, el, row, text};
use t3_core::{App, motion};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font, icon};

use super::{GuideState, Tour, go_to, step, stop, stop_files, write};
use crate::handoff;
use crate::load::{self, Part};
use crate::model::{Guide, Stop};
use crate::state::{Key, Review, find};
use crate::tab::details;

/// From here the list of stops stands beside the stop.
const RAIL_BESIDE: f32 = 896.0;
const RAIL: f32 = 256.0;

pub fn tab(app: &App, cx: &mut Cx<App>, key: &Key) -> El {
    let id = format!("pr-guide-{}-{}", key.environment, key.url);
    let width = cx.layout_size(id.as_str()).map_or_else(|| cx.window_width(), |[width, _]| width);
    let (opened, closed, pressed) = (key.clone(), key.clone(), key.clone());
    let page = col()
        .key(id.clone())
        .w_full()
        .h_full()
        .min_h(0.0)
        .focusable(true)
        .on_mount(move |app: &mut App, tx: &mut Tx| {
            load::open(app, tx, &opened, Part::Guide);
            // Next to a thread the composer keeps the keyboard until the guide is pressed.
            if !handoff::has_thread(app, &opened) {
                tx.focus(id.as_str(), false);
            }
        })
        .on_unmount(move |app: &mut App, tx: &mut Tx| {
            load::close(app, tx, &closed, Part::Guide);
        })
        .on_key(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            let mods = event.mods;
            if mods.cmd || mods.ctrl || mods.alt || mods.shift || mods.logo {
                return false;
            }
            let Press::Text(typed) = &event.key else { return false };
            let forward = match typed.as_str() {
                "j" => true,
                "k" => false,
                _ => return false,
            };
            step(app, tx, &pressed, forward);
            true
        });
    let Some(review) = find(app, key) else { return page };
    let state = &review.guide;
    let Some(guide) = state.guide() else { return page.child(absent(app, key, state)) };
    let tour = state.tour();
    let narrow = width < RAIL_BESIDE;
    let list = || rail(app, key, guide, &tour);
    let beside = (!narrow).then(|| {
        col()
            .key("pr-guide-rail")
            .w(RAIL + 16.0)
            .h_full()
            .min_h(0.0)
            .py(16.0)
            .pl(16.0)
            .gap(12.0)
            .scroll(ScrollSpec::default())
            .child(read_count(app, guide, &tour))
            .child(list())
    });
    let main = col()
        .w_full()
        .gap(16.0)
        .children(banner(app, key, state))
        .children(missing_diff(app, review))
        .child(match state.stop() {
            Some((at, shown)) => {
                let around = stop::Around { at, guide, width, list: narrow.then(list) };
                stop::view(app, cx, key, review, shown, around)
            }
            None => text(t(app, "This change has no files to tour.", &[]))
                .font(font::BODY)
                .color(app.colors.text_muted),
        });
    let scroller = col()
        .key("pr-guide-scroll")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .px(16.0)
        // Room for the review button over the last row.
        .pt(16.0)
        .pb(72.0)
        .scroll(ScrollSpec::default())
        .child(main);
    let across = row().w_full().h_full().min_h(0.0).max_w(1600.0).gap(8.0).children(beside);
    page.child(row().w_full().h_full().min_h(0.0).justify_center().child(across.child(scroller)))
}

fn write_button(app: &App, key: &Key, label: &str, size: ButtonSize) -> El {
    let running = find(app, key).is_some_and(|review| review.guide.is_running());
    let key = key.clone();
    let label = if running { "Reading the change..." } else { label };
    Button::new(t(app, label, &[]))
        .key("pr-guide-write")
        .kind(ButtonKind::Outline)
        .size(size)
        .lead(Icon::ScrollText)
        .disabled(running)
        .on_press(move |app, _| write(app, &key))
        .build(app)
}

fn absent(app: &App, key: &Key, state: &GuideState) -> El {
    let c = &app.colors;
    let area = col().w_full().h_full().min_h(0.0).center().padding(16.0);
    let error = state.error.as_deref();
    let running = state.is_running();
    if !state.is_loaded() && error.is_none() && !running {
        return area.child(t3_ui::busy(app, t(app, "Loading the guide...", &[])));
    }
    let failure = state.failure().filter(|_| !running);
    let (title, words, action) = if running {
        let words = "An agent is reading the change. A large one takes a few minutes. You can leave; you will be told when it is ready.";
        ("Writing a review guide", words, "Write guide")
    } else if failure.is_some() {
        let words = "Check the review guide model in Settings → Source control & issues.";
        ("Could not write a review guide", words, "Try again")
    } else {
        let words = "A guide is a tour of the change: stops through the code in reading order, with the calls only a maintainer can make.";
        ("No review guide yet", words, "Write guide")
    };
    let words = match error.filter(|_| failure.is_none()) {
        Some(error) => error.to_owned(),
        None => t(app, words, &[]),
    };
    area.child(
        col()
            .key(title)
            .w_full()
            .max_w(448.0)
            .gap(8.0)
            .items_center()
            .transition(motion::rise())
            .child(text(t(app, title, &[])).font(font::HEADING).color(c.text))
            .child(
                text(words).font(font::ROW).color(c.text_muted).align(rune::Align::Center).wrap(),
            )
            .child(el().pt(6.0).child(write_button(app, key, action, ButtonSize::Sm)))
            .children(failure.map(|detail| details(app, key, detail, true))),
    )
}

fn banner(app: &App, key: &Key, state: &GuideState) -> Option<El> {
    let c = &app.colors;
    let running = state.is_running();
    let failure = state.failure().filter(|_| !running);
    let words = if running {
        "Rewriting this guide. You will be told when the new one is ready."
    } else if failure.is_some() {
        "Could not rewrite this guide. Check the review guide model in Settings → Source control."
    } else if state.is_stale() {
        "Written before the latest push."
    } else {
        return None;
    };
    let (mark, ink) = match running {
        true => (Icon::Info, c.text_muted),
        false => (Icon::TriangleAlert, c.attention),
    };
    let line = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(icon(mark, 14.0).color(ink))
        .child(
            text(t(app, words, &[]))
                .font(font::SMALL)
                .color(c.text_prose)
                .wrap()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .children((!running).then(|| write_button(app, key, "Rewrite", ButtonSize::Xs)));
    Some(
        col()
            .key("pr-guide-banner")
            .w_full()
            .px(12.0)
            .py(8.0)
            .gap(8.0)
            .radius(12.0)
            .fill(c.surface)
            .transition(motion::rise())
            .child(line)
            .children(failure.map(|detail| details(app, key, detail, true))),
    )
}

fn missing_diff(app: &App, review: &Review) -> Option<El> {
    let error = review.pages.get(&None)?.error.clone()?;
    let words = "The diff could not be loaded, so excerpts are missing: {error}";
    let words = t(app, words, &[("error", error.into())]);
    Some(text(words).font(font::SMALL).color(app.colors.text_muted).wrap())
}

fn read_count(app: &App, guide: &Guide, tour: &Tour) -> El {
    let read = [("reviewed", tour.read.len().into()), ("total", guide.stops.len().into())];
    text(t(app, "{reviewed} of {total} read", &read))
        .font(font::SMALL.features("'tnum' 1"))
        .color(app.colors.text_muted)
        .px(8.0)
}

/// The list of stops, with the ones already read ticked.
fn rail(app: &App, key: &Key, guide: &Guide, tour: &Tour) -> El {
    let stops = guide.stops.iter().enumerate();
    col()
        .key("pr-guide-stops")
        .role("navigation")
        .label(t(app, "Review tour", &[]))
        .w_full()
        .gap(2.0)
        .children(stops.map(|(at, stop)| rail_row(app, key, tour, at, stop)))
}

fn rail_row(app: &App, key: &Key, tour: &Tour, at: usize, stop: &Stop) -> El {
    let c = &app.colors;
    let (active, read) = (tour.at == at, tour.read.contains(&at));
    let mark = if read {
        let check = icon(Icon::Check, 14.0).color(c.success).transition(t3_ui::motion::pop());
        check.key("read")
    } else {
        let number = text((at + 1).to_string()).font(font::SMALL.features("'tnum' 1"));
        number.color(if active { c.text } else { c.text_faint }).key("unread")
    };
    let bullet = row().size(16.0, 20.0).center().child(mark);
    let files = match stop_files(stop).len() {
        0 => t(app, "Context, no code", &[]),
        count => crate::counted(app, "{count} file", "{count} files", count),
    };
    let close = stop.attention.is_some().then(|| {
        row()
            .gap(4.0)
            .items_center()
            .child(icon(Icon::Eye, 12.0).color(c.attention))
            .child(text(t(app, "Look closely", &[])).font(font::SMALL).color(c.text_muted))
    });
    let owner = key.clone();
    let line = row()
        .key(format!("pr-guide-stop-{at}"))
        .w_full()
        .px(8.0)
        .py(6.0)
        .gap(8.0)
        .items_start()
        .radius(8.0)
        .role("button")
        .label(stop.title.clone())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| go_to(app, tx, &owner, at));
    let line = if active {
        line.child(t3_ui::motion::selection(app, "pr-guide", 8.0))
    } else {
        line.hover_fill(c.hover())
    };
    line.child(bullet.key("bullet")).child(
        col()
            .key("words")
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(2.0)
            .child(text(stop.title.clone()).font(font::ROW).color(c.text).wrap())
            .child(
                row()
                    .flex_wrap()
                    .gaps(4.0, 6.0)
                    .items_center()
                    .children(close)
                    .child(text(files).font(font::SMALL).color(c.text_muted)),
            ),
    )
}
