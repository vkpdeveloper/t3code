//! The stash above the composer: a small count at rest, the list of prompts when open.

use rune::{Cx, El, Key, KeyEvent, ScrollSpec, Tx, col, el, row, text};
use t3_core::{App, ThreadRef, motion};
use t3_prefs::{keys, now_ms, t, t_in, tr};
use t3_store::Id;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, disclosure_chevron, font, icon};

use crate::stash::{self, Entry, Stash, snippet};
use crate::thumbs::{is_image, thumbnail};

pub const LIST: &str = "stash-list";
const ROW: f32 = 28.0;

pub fn row_key(id: &str) -> String {
    format!("stash-{id}")
}

pub fn stash(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    let stash = app.get::<Stash>();
    let holder = col().key("stash").w_full();
    match stash.open_in(thread) {
        Some(open) => holder.child(panel(app, cx, thread, &stash.entries, open.highlighted)),
        None if stash.entries.is_empty() => holder,
        None => holder.child(badge(app, thread.clone(), stash.entries.len())),
    }
}

fn title(app: &App) -> String {
    t_in(app, "noun, saved prompts set aside for later", "Stash", &[])
}

fn badge(app: &App, thread: ThreadRef, count: usize) -> El {
    let c = &app.colors;
    row()
        .key("stash-badge")
        .self_end()
        .h(24.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(6.0)
        .hover_group()
        .hover_fill(c.hover())
        .role("button")
        .label(t!(app, "Stashed prompts: {count}. Open stash.", count = count))
        .expanded(false)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| stash::toggle_stash(app, tx, &thread))
        .child(icon(Icon::Bookmark, 14.0).color(c.text_faint).group_color(c.text))
        .child(text(title(app)).font(font::SMALL).color(c.text_muted).group_color(c.text))
        .child(t3_ui::motion::number(app, "stash-count", count, font::SMALL, c.text_faint))
        .transition(motion::swap())
}

fn panel(
    app: &App,
    cx: &mut Cx<App>,
    thread: &ThreadRef,
    entries: &[Entry],
    highlighted: usize,
) -> El {
    let c = &app.colors;
    let header = row()
        .key("stash-header")
        .h(36.0)
        .px(16.0)
        .gap(8.0)
        .center_y()
        .hover_group()
        .role("button")
        .label(t(app, "Close stash", &[]))
        .expanded(true)
        .on_press(|app: &mut App, tx: &mut Tx| stash::close(app, tx, true))
        .child(icon(Icon::Bookmark, 14.0).color(c.text_faint))
        .child(text(title(app)).font(font::SMALL_MEDIUM).color(c.text_muted))
        .child(el().grow(1.0))
        .child(t3_ui::motion::number(app, "stash-count", entries.len(), font::SMALL, c.text_faint))
        .child(disclosure_chevron(app, true, 12.0));
    let rows = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| line(app, thread, entry, index, highlighted));
    let empty = entries.is_empty().then(|| {
        let hint = keys::label(app, "composer.stash").map(|shortcut| {
            t!(
                app,
                "Press {shortcut} with a prompt in the composer to stash it.",
                shortcut = shortcut
            )
        });
        let line = |words: String, color| text(words).font(font::SMALL).color(color).wrap();
        col()
            .px(8.0)
            .pb(8.0)
            .gap(2.0)
            .child(line(t(app, "Nothing stashed yet.", &[]), c.text_muted))
            .children(hint.map(|hint| line(hint, c.text_faint)))
    });
    let tallest = 384.0_f32.min(cx.window_size().1 * 0.4);
    let list = col()
        .max_h(tallest)
        .px(8.0)
        .pb(8.0)
        .scroll(ScrollSpec::default())
        .children(rows)
        .children(empty);
    let place = thread.clone();
    let owner = thread.clone();
    col()
        .key(LIST)
        .w_full()
        .radius(16.0)
        .fill(c.composer)
        .border(1.0, c.composer_border)
        .role("list")
        .label(t(app, "Stashed prompts", &[]))
        .focusable(true)
        .on_key(move |app: &mut App, event: &KeyEvent, tx| key(app, event, tx, &place))
        .on_escape(|app: &mut App, tx| stash::close(app, tx, true))
        .on_focus_within_change(move |app: &mut App, inside, tx| {
            if !inside && app.get::<Stash>().open_in(&owner).is_some() {
                stash::close(app, tx, false);
            }
        })
        .child(header)
        .child(list)
        .transition(motion::popup(1.0, 1.0))
}

fn key(app: &mut App, event: &KeyEvent, tx: &mut Tx, thread: &ThreadRef) -> bool {
    let stash = app.get::<Stash>();
    let highlighted = stash.open_in(thread).and_then(|open| stash.entries.get(open.highlighted));
    let highlighted = highlighted.map(|entry| entry.id.clone());
    let mods = &event.mods;
    let is_plain = !(mods.cmd || mods.ctrl || mods.alt || mods.shift);
    match event.key {
        Key::Up if is_plain => stash::step(app, tx, -1),
        Key::Down if is_plain => stash::step(app, tx, 1),
        Key::Enter if is_plain && !tx.key_repeat() => {
            if let Some(id) = highlighted {
                stash::restore(app, tx, thread, &id);
            }
        }
        Key::Backspace
            if (mods.cmd || mods.ctrl) && !mods.alt && !mods.shift && !tx.key_repeat() =>
        {
            if let Some(id) = highlighted {
                stash::delete(app, tx, &id);
            }
        }
        _ => return false,
    }
    true
}

fn line(app: &App, thread: &ThreadRef, entry: &Entry, index: usize, highlighted: usize) -> El {
    let c = &app.colors;
    let key = row_key(&entry.id);
    let snippet = snippet(app, entry);
    let images = entry.attachments.iter().filter(|file| is_image(file));
    let files = entry.attachments.iter().filter(|file| !is_image(file)).count();
    let pictures = images.clone().take(3).enumerate().map(|(index, image)| {
        thumbnail(app, image, 16.0, 4.0).ml(if index == 0 { 0.0 } else { -6.0 })
    });
    let pictures = images.clone().next().map(|_| row().children(pictures));
    let files = (files > 0).then(|| {
        row()
            .center_y()
            .gap(3.0)
            .child(icon(Icon::File, 12.0).color(c.text_faint))
            .child(text(files.to_string()).font(font::SMALL).color(c.text_faint))
    });
    let ago = tr(app).ago(entry.created_at, now_ms());
    let (place, id, gone): (_, Id, Id) = (thread.clone(), entry.id.clone(), entry.id.clone());
    let selection =
        (index == highlighted).then(|| t3_ui::motion::selection(app, "stash-highlight", 8.0));
    let delete = Button::icon(Icon::X, t(app, "Delete stashed prompt", &[]))
        .key(format!("{key}-delete"))
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Micro)
        .on_press(move |app, tx| stash::delete(app, tx, &gone))
        .build(app);
    row()
        .key(key.clone())
        .h(ROW)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .hover_group()
        .role("button")
        .label(t!(app, "Restore stashed prompt: {snippet}", snippet = &snippet))
        // Not on hover: a list opening under a still pointer keeps its first row.
        .on_pointer_move_local(move |app: &mut App, _, tx| stash::highlight(app, tx, index))
        .on_press(move |app: &mut App, tx: &mut Tx| stash::restore(app, tx, &place, &id))
        .children(selection)
        .child(icon(Icon::FileText, 14.0).key("icon").color(c.text_faint))
        .child(
            text(snippet)
                .key("snippet")
                .font(font::SMALL)
                .color(c.text_prose)
                .truncate()
                .min_w(0.0)
                .grow(1.0)
                .shrink(),
        )
        .children(pictures.map(|it| it.key("pictures")))
        .children(files.map(|it| it.key("files")))
        .child(text(ago).key("ago").font(font::SMALL).color(c.text_faint))
        .child(t3_ui::motion::reveal_on_hover(delete, key.clone()))
        .transition(motion::rise())
        .animate_layout()
}
