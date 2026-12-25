//! The code tab: the diff with its files, conversations and composer.

use rune::{Cursor, Cx, El, KeyEvent, ScrollSpec, Tx, col, el, row, text};
use rune_kit::diff::{Annotation, FileStatus};
use t3_core::{App, motion};
use t3_prefs::{t, ui_state};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, SplitAxis, SplitHandle, Toggle, Tone, font, icon,
    open_link, text_button,
};

use crate::act::{self, Place};
use crate::load::{self, Part};
use crate::model::{Thread, ViewedState};
use crate::state::{Extra, Key, PrCode, Review, find, find_mut, hide_tests};
use crate::threads::{self, Bodies};
use crate::{compose, toolbar, tree};

const TREE_WIDTH: &str = "pr-code.file-tree-width";
const TREE_DEFAULT: f32 = 320.0;
const TREE_LEAST: f32 = 192.0;
const HEADER: f32 = 36.0;
/// Rows drawn with their conversations before they scroll into view, in steps of this many.
const STEP: usize = 100;

pub fn view(app: &App, cx: &mut Cx<App>, key: &Key) -> El {
    let id = format!("pr-code-{}-{}", key.environment, key.url);
    let width = cx.layout_size(id.as_str()).map_or_else(|| cx.window_width(), |[width, _]| width);
    let (opened, closed) = (key.clone(), key.clone());
    let page = col()
        .key(id)
        .w_full()
        .h_full()
        .min_h(0.0)
        .on_mount(move |app: &mut App, tx: &mut Tx| load::open(app, tx, &opened, Part::Code))
        .on_unmount(move |app: &mut App, tx: &mut Tx| {
            load::close(app, tx, &closed, Part::Code);
        });
    let Some(review) = find(app, key) else { return page };
    let page = page.child(toolbar::view(app, key, review, width));
    if let Some(instead) = instead(app, key, review) {
        return page.child(instead);
    }
    page.children(loose(app, cx, key, review)).child(body(app, cx, key, review, width))
}

/// What to say in place of the diff.
fn instead(app: &App, key: &Key, review: &Review) -> Option<El> {
    let c = &app.colors;
    let area = || col().w_full().grow(1.0).min_h(0.0);
    let say = |words: String| text(words).font(font::BODY).color(c.text_muted).wrap();
    let gitlab = review.detail.as_ref().is_some_and(|detail| detail.provider == "gitlab");
    let term = |pull: &'static str, merge: &'static str| if gitlab { merge } else { pull };
    let loading = || {
        let words = term("Loading pull request diff...", "Loading merge request diff...");
        area().center().child(t3_ui::busy(app, t(app, words, &[])))
    };
    let Some(pages) = review.shown_pages() else {
        return Some(match &review.detail_error {
            Some(error) if review.detail.is_none() => {
                area().center().child(unavailable(app, key, review, error))
            }
            _ => loading(),
        });
    };
    if pages.list.is_empty() {
        return Some(match &pages.error {
            Some(error) => area().center().child(unavailable(app, key, review, error)),
            None => loading(),
        });
    }
    if !review.code.files.is_empty() {
        return None;
    }
    if let Some(patch) = pages.list.iter().find_map(|page| page.raw()) {
        let words = "Unsupported diff format. Showing raw patch.";
        return Some(
            area()
                .key("pr-code-raw")
                .scroll(ScrollSpec::default())
                .px(16.0)
                .py(16.0)
                .gap(8.0)
                .child(say(t(app, words, &[])))
                .child(text(patch.to_owned()).font(font::MONO).color(c.text_prose).wrap()),
        );
    }
    if pages.next_cursor().is_some() {
        return Some(loading());
    }
    let line = row().w_full().px(16.0).py(20.0).gap(8.0).flex_wrap().items_center();
    let hidden = review.code.hidden_tests;
    if hidden > 0 {
        let key = key.clone();
        let show = t(app, "Show test files", &[]);
        let show = text_button(app, "pr-code-show-tests", &show, move |app, _| {
            hide_tests(app, &key, false);
        });
        return Some(area().child(line.child(say(toolbar::hidden_tests(app, hidden))).child(show)));
    }
    let words = if review.commit.is_some() {
        "This commit has no file changes."
    } else {
        term("This pull request has no file changes.", "This merge request has no file changes.")
    };
    Some(area().child(line.child(say(t(app, words, &[])))))
}

pub fn provider_name(review: &Review) -> &'static str {
    match review.detail.as_ref().map(|detail| detail.provider.as_str()) {
        Some("gitlab") => "GitLab",
        Some("forgejo") => "Forgejo",
        Some("bitbucket") => "Bitbucket",
        Some("azure-devops") => "Azure DevOps",
        _ => "GitHub",
    }
}

fn unavailable(app: &App, key: &Key, review: &Review, error: &str) -> El {
    let c = &app.colors;
    let provider = provider_name(review);
    let why = "The environment couldn't load this pull request's diff. Try again, or view the changes on {providerName}.";
    let (again, url) = (key.clone(), key.url.clone());
    let retry = Button::new(t(app, "Try again", &[]))
        .key("pr-code-retry")
        .size(ButtonSize::Sm)
        .on_press(move |app, tx| {
            let nothing = find(app, &again).is_some_and(|review| review.shown_pages().is_none());
            if nothing {
                load::refresh(app, tx, &again);
            }
            load::retry(app, &again);
        });
    let open = Button::new(t(app, "Open on {provider}", &[("provider", provider.into())]))
        .key("pr-code-open")
        .ghost()
        .size(ButtonSize::Sm)
        .lead(Icon::ExternalLink)
        .on_press(move |app, tx| open_link(app, tx, &url));
    col()
        .key("pr-code-unavailable")
        .max_w(440.0)
        .padding(24.0)
        .gap(8.0)
        .items_center()
        .child(icon(Icon::TriangleAlert, 20.0).color(c.attention))
        .child(text(t(app, "Couldn't load the changes", &[])).font(font::HEADING).color(c.text))
        .child(
            text(t(app, why, &[("providerName", provider.into())]))
                .font(font::ROW)
                .color(c.text_muted)
                .align(rune::Align::Center)
                .wrap(),
        )
        .child(row().pt(6.0).gap(6.0).child(retry.build(app)).child(open.build(app)))
        .children((!error.is_empty()).then(|| details(app, key, error, false)))
}

/// The host's own words, folded away.
pub fn details(app: &App, key: &Key, error: &str, open_in_guide: bool) -> El {
    let c = &app.colors;
    let popup = format!("pr-details-{open_in_guide}-{}", key.url);
    let open = t3_ui::is_open(app, &popup);
    let toggled = popup.clone();
    let words = text(error.to_owned()).font(font::MONO).color(c.text_muted).wrap().selectable(true);
    col()
        .w_full()
        .items_center()
        .gap(6.0)
        .child(text_button(app, "pr-details", &t(app, "Technical details", &[]), move |app, tx| {
            t3_ui::toggle(app, tx, &toggled);
        }))
        .children(open.then(|| {
            col()
                .w_full()
                .max_h(160.0)
                .padding(10.0)
                .radius(8.0)
                .fill(c.surface)
                .border(1.0, c.hairline)
                .scroll(ScrollSpec::default())
                .transition(motion::rise())
                .child(words)
        }))
}

/// Conversations with no line to sit on.
fn loose(app: &App, cx: &mut Cx<App>, key: &Key, review: &Review) -> Option<El> {
    if review.code.loose.is_empty() {
        return None;
    }
    let c = &app.colors;
    let threads: Vec<&Thread> = review
        .code
        .loose
        .iter()
        .filter_map(|index| review.activity.review_threads.get(*index))
        .collect();
    let open = review.notes.loose_open;
    let whole = review.shown_pages().is_none_or(|pages| pages.next_cursor().is_none());
    let label = if whole {
        "Conversations not on the current diff"
    } else {
        "Conversations not on the diff loaded so far"
    };
    let label = t(app, label, &[]);
    let toggled = key.clone();
    let head = row()
        .key("pr-loose-head")
        .w_full()
        .px(16.0)
        .py(8.0)
        .gap(6.0)
        .items_center()
        .role("button")
        .label(label.clone())
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .hover_fill(c.row_hover)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            if let Some(review) = find_mut(app, &toggled) {
                review.notes.loose_open = !open;
            }
            tx.motion(motion::LAYOUT);
        })
        .child(text(label).font(font::SMALL).color(c.text_muted).truncate().shrink())
        .child(t3_ui::disclosure_chevron(app, open, 14.0))
        .child(text(threads.len().to_string()).font(font::SMALL).color(c.text_muted));
    let list = open.then(|| {
        let bodies = Bodies::draw(app, cx, review, &threads);
        let mut paths: Vec<&str> = Vec::new();
        for thread in &threads {
            if !paths.contains(&thread.path.as_str()) {
                paths.push(&thread.path);
            }
        }
        let small = |words: String| text(words).font(font::SMALL).color(c.text_muted);
        let groups = paths.into_iter().map(|path| {
            let own = threads.iter().filter(|thread| thread.path == path).map(|thread| {
                let line = thread.line.map(|line| {
                    let words = t(app, "Line {line}", &[("line", line.into())]);
                    el().px(16.0).pt(4.0).child(small(words))
                });
                col()
                    .w_full()
                    .children(line)
                    .child(threads::card(app, key, &thread.id, &bodies, true))
            });
            col()
                .w_full()
                .child(el().w_full().px(16.0).child(small(path.to_owned()).truncate().help(path)))
                .children(own)
        });
        col()
            .key("pr-loose-list")
            .w_full()
            .max_h(256.0)
            .min_h(0.0)
            .pb(4.0)
            .gap(4.0)
            .scroll(ScrollSpec::default())
            .children(groups)
    });
    Some(
        col()
            .key("pr-loose")
            .w_full()
            .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
            .child(head)
            .children(list),
    )
}

fn body(app: &App, cx: &mut Cx<App>, key: &Key, review: &Review, width: f32) -> El {
    let most = (width - 240.0).max(TREE_LEAST);
    let share = (width * 0.4).min(TREE_DEFAULT);
    let size: f32 = ui_state::get(app, TREE_WIDTH).unwrap_or(share);
    let size = size.clamp(TREE_LEAST, most);
    let side = toolbar::tree_open(app).then(|| {
        let handle =
            SplitHandle::new("pr-tree-size", SplitAxis::Horizontal, size, TREE_LEAST..=most)
                .resizes_next()
                .reset(share)
                .on_resize(|app, size, _, _| ui_state::set(app, TREE_WIDTH, &size))
                .build(app);
        row()
            .key("pr-tree-side")
            .h_full()
            .transition(motion::panel())
            .child(handle)
            .child(col().w(size).h_full().min_h(0.0).child(tree::view(app, key, review)))
    });
    let content = col()
        .grow(1.0)
        .min_w(0.0)
        .shrink()
        .h_full()
        .min_h(0.0)
        .child(el().w_full().grow(1.0).min_h(0.0).child(diff(app, cx, key, review)))
        .children(footer(app, key, review));
    row().w_full().grow(1.0).min_h(0.0).child(content).children(side)
}

/// What the end of the loaded pages says.
fn footer(app: &App, key: &Key, review: &Review) -> Option<El> {
    let c = &app.colors;
    let pages = review.shown_pages()?;
    pages.next_cursor()?;
    let state = &review.code.state;
    let failed = pages.error.is_some();
    let at_end = state.visible_rows().end + 1 >= state.row_count();
    if !failed && !(pages.loading && at_end) {
        return None;
    }
    let words =
        if failed { "The rest of this diff could not be loaded." } else { "Loading more files..." };
    let retry = failed.then(|| {
        let key = key.clone();
        Button::new(t(app, "Retry", &[]))
            .key("pr-code-more")
            .size(ButtonSize::Xs)
            .on_press(move |app, _| load::retry(app, &key))
            .build(app)
    });
    Some(
        row()
            .key("pr-code-footer")
            .w_full()
            .h(36.0)
            .gap(8.0)
            .center()
            .border_sides([1.0, 0.0, 0.0, 0.0], c.hairline)
            .child(text(t(app, words, &[])).font(font::SMALL).color(c.text_muted))
            .children(retry),
    )
}

fn near(rows: &std::ops::Range<usize>) -> std::ops::Range<usize> {
    let start = (rows.start / STEP).saturating_sub(2) * STEP;
    start..(rows.end / STEP + 3) * STEP
}

/// The conversations on lines that are on screen or a little way off it.
fn near_threads(review: &Review) -> Vec<&Thread> {
    let state = &review.code.state;
    let near = near(&state.visible_rows());
    let rows = state.annotations().iter().filter(|note| {
        let row = state.row_of_line(note.file, note.at.side, note.at.line);
        row.is_some_and(|row| near.contains(&row))
    });
    rows.filter_map(|note| review.thread(note.id.strip_prefix("t:")?)).collect()
}

fn diff(app: &App, cx: &mut Cx<App>, key: &Key, review: &Review) -> El {
    let bodies = Bodies::draw(app, cx, review, &near_threads(review));
    let own = || key.clone();
    let (get, get_mut, head, note, mark, line, select, fetch, rows, seen, keys) =
        (own(), own(), own(), own(), own(), own(), own(), own(), own(), own(), own());
    let ask = own();
    let can_select = act::can_select(app, key, Place::Code);
    let mut view = t3_diff::view(
        app,
        move |app| find(app, &get).map_or(&app.get::<PrCode>().blank, |it| &it.code.state),
        move |app| {
            let all = app.get_mut::<PrCode>();
            match all.reviews.get_mut(&get_mut) {
                Some(review) => &mut review.code.state,
                None => &mut all.blank,
            }
        },
    )
    .key("pr-code-diff")
    .look(review.code.id.look(app))
    .header_height(HEADER)
    .file_header(move |app, file, folded| header(app, &head, file, folded))
    .file_note(move |app, file| file_note(app, &note, file))
    .annotation(move |app, annotation| annotated(app, &mark, annotation, &bodies))
    .decorate_row(move |app, meta, el| threads::mark_resolved(app, &line, meta, el))
    .on_fetch_text(move |app, file, tx| load::text(app, tx, &fetch, file))
    .on_visible_file(move |app, _| {
        // The tree and the header beside it follow the file being read.
        let _ = find_mut(app, &seen);
    })
    .on_visible_rows(move |app, visible| {
        let near = near(&visible);
        let moved = find_mut(app, &rows)
            .is_some_and(|review| std::mem::replace(&mut review.code.near, near.clone()) != near);
        load::load_visible(app, &rows) || moved
    });
    if can_select {
        view = view
            .on_select(move |app, range, tx| {
                if let Some(range) = range {
                    act::start_comment(app, tx, &select, Place::Code, range);
                }
            })
            .on_comment(move |app, range, tx| {
                act::start_comment(app, tx, &ask, Place::Code, range);
            });
    }
    let view = view.build(app, &app.kit);
    col().key("pr-code-diff-area").w_full().h_full().min_h(0.0).child(view).on_key(
        move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            find_mut(app, &keys).is_some_and(|review| review.code.state.key(event, tx))
        },
    )
}

/// What sits under a line.
pub fn annotated(app: &App, key: &Key, note: &Annotation, bodies: &Bodies) -> El {
    if note.id == "draft" {
        return compose::composer(app, key);
    }
    if let Some(id) = note.id.strip_prefix("t:") {
        return threads::card(app, key, id, bodies, false);
    }
    let pending = note
        .id
        .strip_prefix("p:")
        .and_then(|id| find(app, key)?.drafts.pending.iter().find(|comment| comment.id == id));
    pending.map_or_else(el, |comment| threads::pending(app, key, comment))
}

fn toggle(app: &mut App, tx: &mut Tx, key: &Key, file: usize) {
    let Some(review) = find_mut(app, key) else { return };
    let Some(path) = review.code.files.get(file).map(|file| file.path().to_owned()) else {
        return;
    };
    let fold = !review.code.state.collapsed(file);
    let pinned = review.code.state.sticky_file() == Some(file);
    review.fold(&path, fold);
    if fold && pinned {
        // Its header was held at the top. Without this the view would land rows further down.
        review.code.state.scroll_to_file(file, tx);
    }
    load::load_visible(app, key);
}

fn set_viewed(app: &mut App, tx: &mut Tx, key: &Key, file: usize, on: bool) {
    let range = tx.mods().shift;
    let Some(review) = find_mut(app, key) else { return };
    let paths: Vec<String> = review.code.files.iter().map(|file| file.path().to_owned()).collect();
    let Some(path) = paths.get(file) else { return };
    let from = review.code.last_viewed.replace(path.clone()).filter(|_| range);
    let from = from.and_then(|from| paths.iter().position(|path| *path == from)).unwrap_or(file);
    let pinned = review.code.state.sticky_file() == Some(file);
    load::mark_viewed(app, key, &paths[from.min(file)..=from.max(file)], on);
    if let Some(review) = find_mut(app, key).filter(|_| pinned && on) {
        review.code.state.scroll_to_file(file, tx);
    }
    load::load_visible(app, key);
}

fn header(app: &App, key: &Key, index: usize, folded: bool) -> El {
    let c = &app.colors;
    let Some(review) = find(app, key) else { return row() };
    let Some((file, shown)) = review.file_pair(index) else { return row() };
    let path = file.path();
    let previous = (file.old_path() != path).then(|| {
        row()
            .min_w(0.0)
            .shrink()
            .gap(6.0)
            .items_center()
            .child(t3_diff::path_label(app, file.old_path()))
            .child(icon(Icon::ArrowRight, 12.0).color(c.text_faint))
    });
    let (letter, hue) = t3_diff::status_mark(app, file.diff.status);
    let status = (file.diff.status != FileStatus::Modified)
        .then(|| text(letter).font(font::TINY_MEDIUM).color(hue));
    // A file the host left out still says how much changed in it.
    let left_out = file.is_withheld().then(|| {
        let mut stats = review
            .shown_pages()
            .into_iter()
            .flat_map(|pages| &pages.list)
            .flat_map(|page| &page.answer.omitted_file_stats);
        stats.find(|stat| stat.path == path).map(|stat| (stat.additions, stat.deletions))
    });
    let (added, removed) =
        left_out.flatten().unwrap_or_else(|| (shown.additions(), shown.deletions()));
    let owner = key.clone();
    let toggle_label = if folded { "Expand diff" } else { "Collapse diff" };
    row()
        .key(format!("pr-file-{path}"))
        .w_full()
        .h(HEADER)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .fill(c.surface)
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
        .hover_fill(c.row_hover)
        .cursor(Cursor::Pointer)
        .role("button")
        .label(t(app, toggle_label, &[]))
        .expanded(!folded)
        .on_press(move |app: &mut App, tx: &mut Tx| toggle(app, tx, &owner, index))
        .child(t3_ui::disclosure_chevron(app, !folded, 14.0))
        .child(t3_ui::file_icon(path, 16.0))
        .children(previous)
        .child(t3_diff::path_label(app, path))
        .children(status)
        .child(row().grow(1.0))
        .child(t3_diff::stat(app, added, removed))
        .children(review.tracks_viewed().then(|| viewed(app, key, review, index, path)))
}

fn viewed(app: &App, key: &Key, review: &Review, index: usize, path: &str) -> El {
    let state = review.viewed_state(path);
    let changed = state == ViewedState::Dismissed;
    let owner = key.clone();
    let label = t(app, "Viewed", &[]);
    let ink = if state == ViewedState::Viewed { app.colors.text_muted } else { app.colors.text };
    let check =
        Toggle::new(format!("pr-viewed-{path}"), label.clone(), state == ViewedState::Viewed)
            .hide_label()
            .on_change(move |app, on, tx| set_viewed(app, tx, &owner, index, on))
            .checkbox(app)
            .gap(6.0)
            .items_center()
            .child(text(label).font(font::SMALL).color(ink));
    let mark = changed.then(|| {
        let why = "This file has been pushed to since you marked it viewed.";
        text(t(app, "Changed", &[]))
            .font(font::SMALL)
            .color(app.colors.attention)
            .help(t(app, why, &[]))
            .transition(motion::swap())
    });
    row().gap(8.0).items_center().children(mark).child(check)
}

/// What a file without lines says in their place.
fn file_note(app: &App, key: &Key, index: usize) -> El {
    let c = &app.colors;
    let Some(review) = find(app, key) else { return row() };
    let Some((file, shown)) = review.file_pair(index) else { return row() };
    let line = || row().w_full().px(16.0).py(10.0).gap(8.0).items_center();
    let say = |words: &str| {
        line().child(text(t(app, words, &[])).font(font::SMALL).color(c.text_muted).wrap())
    };
    if file.diff.binary {
        return say("Binary file not shown");
    }
    if file.change_type() == "rename-pure" {
        return say("File renamed without changes.");
    }
    if !file.is_withheld() {
        return say(if shown.hunks.is_empty() { "No changes" } else { "" });
    }
    let extra = review.code.extras.get(file.path());
    let readable = review.shown_pages().is_some_and(|pages| pages.withheld_readable());
    let (words, action) = match extra {
        Some(Extra::Failed) => ("Couldn't load this diff.", Some("Retry")),
        Some(Extra::Loaded { .. }) => ("No text diff for this file.", None),
        Some(Extra::Loading) => ("Diff too large to display.", Some("Loading...")),
        None => ("Diff too large to display.", Some("Load diff")),
    };
    let action = action.filter(|_| readable).map(|label| {
        let (key, path) = (key.clone(), file.path().to_owned());
        Button::new(t(app, label, &[]))
            .key(format!("pr-withheld-{path}"))
            .kind(ButtonKind::WarningOutline)
            .size(ButtonSize::Micro)
            .disabled(matches!(extra, Some(Extra::Loading)))
            .on_press(move |app, _| load::withheld(app, &key, &path))
            .build(app)
    });
    let ink = Tone::Warning.color(app);
    line()
        .fill(ink.alpha(0.08))
        .child(icon(Icon::TriangleAlert, 14.0).color(ink))
        .child(text(t(app, words, &[])).font(font::SMALL).color(ink).wrap().shrink())
        .children(action)
}
