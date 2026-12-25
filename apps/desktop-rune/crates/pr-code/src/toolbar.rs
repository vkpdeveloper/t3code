//! The line above the diff: which commits it covers, what has been read, and how it is drawn.

use rune::{El, Tx, el, row, text};
use t3_core::{App, motion};
use t3_prefs::client::{self, DiffLayout};
use t3_prefs::{t, t_in, ui_state};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, MenuItem, Placement, Segmented, disclosure_chevron, font,
    icon, menu, text_button,
};

use crate::load;
use crate::model::ViewedStore;
use crate::state::{Key, Review, Shape, arrange, find_mut, hide_tests, shape};

const TREE_OPEN: &str = "pr-code.file-tree";
/// Below this the view controls fold into one menu.
const NARROW: f32 = 512.0;
/// From here a commit is named by its message, and hidden tests are counted.
const MEDIUM: f32 = 576.0;
const WIDE: f32 = 672.0;
const COMMIT_PAGE: usize = 10;

pub fn tree_open(app: &App) -> bool {
    ui_state::get(app, TREE_OPEN).unwrap_or(false)
}

pub fn view(app: &App, key: &Key, review: &Review, width: f32) -> El {
    let c = &app.colors;
    let now = shape(app, key);
    row()
        .w_full()
        .h(40.0)
        .px(16.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
        .child(
            row()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(12.0)
                .items_center()
                .children(scope(app, key, review, width >= MEDIUM))
                .child(facts(app, key, review, now, width)),
        )
        .child(controls(app, key, review, now, width))
}

fn words(app: &App, words: impl Into<String>) -> El {
    text(words.into()).font(font::SMALL.features("'tnum' 1")).color(app.colors.text_muted).nowrap()
}

fn scope(app: &App, key: &Key, review: &Review, named: bool) -> Option<El> {
    let c = &app.colors;
    let commits = review.commits();
    if commits.is_empty() {
        return None;
    }
    let selected = review.selected_commit();
    let everything = t(app, "All commits", &[]);
    let name = selected.map_or(&everything, |commit| &commit.message_headline);
    let label = match selected {
        Some(commit) if !named => text(commit.short().to_owned()).font(font::MONO),
        _ => text(name.clone()).font(font::SMALL_MEDIUM),
    };
    let popup = "pr-code-scope";
    let trigger = row()
        .h(24.0)
        .max_w(256.0)
        .min_w(0.0)
        .shrink()
        .px(8.0)
        .gap(4.0)
        .items_center()
        .radius(6.0)
        .fill(c.raised)
        .hover_fill(c.row_selected)
        .press_scale(0.98)
        .role("button")
        .label(t(app, "Diff scope: {scope}", &[("scope", name.clone().into())]))
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 1.0, c.focus)
        .child(label.color(c.text).truncate().min_w(0.0).shrink())
        .child(disclosure_chevron(app, true, 12.0));
    Some(menu(app, popup, trigger, |list| {
        let choose = |commit: Option<String>| {
            let key = key.clone();
            move |app: &mut App, tx: &mut Tx| load::select_commit(app, tx, &key, commit.clone())
        };
        let list = list.max_width(448.0).item(
            MenuItem::new(everything.clone())
                .key("all")
                .radio(review.commit.is_none())
                .on_select(choose(None)),
        );
        let shown = commits.iter().take(review.commits_shown).map(|commit| {
            MenuItem::new(commit.message_headline.clone())
                .key(commit.oid.clone())
                .detail(commit.short())
                .radio(review.commit.as_ref() == Some(&commit.oid))
                .on_select(choose(Some(commit.oid.clone())))
        });
        let list = list.items(shown);
        let left = commits.len().saturating_sub(review.commits_shown);
        let key = key.clone();
        list.maybe((left > 0).then(|| {
            MenuItem::new(t(app, "Show more ({count} left)", &[("count", left.into())]))
                .key("more")
                .keep_open()
                .on_select(move |app, _| {
                    if let Some(review) = find_mut(app, &key) {
                        review.commits_shown += COMMIT_PAGE;
                    }
                })
        }))
    }))
}

/// A mark with an explanation to hover.
fn mark(app: &App, glyph: Icon, warns: bool, name: &str, why: String) -> El {
    let c = &app.colors;
    row()
        .key(format!("pr-code-mark-{name}"))
        .role("img")
        .label(t(app, name, &[]))
        .help(why)
        .child(icon(glyph, 14.0).color(if warns { c.attention } else { c.text_muted }))
}

struct Counts {
    files: usize,
    more_files: bool,
    viewed: usize,
    more_viewed: bool,
}

fn counts(review: &Review, hides_tests: bool) -> Counts {
    let loaded = review.code.files.len();
    let has_next = review.shown_pages().is_some_and(|pages| pages.next_cursor().is_some());
    let reported = match review.selected_commit() {
        Some(commit) => commit.changed_files.unwrap_or(0),
        None => review.detail.as_ref().map_or(0, |detail| detail.changed_files),
    };
    let reported = if hides_tests { 0 } else { reported };
    let files = reported.max(loaded);
    let overall = review.viewed.count();
    let store = review.detail.as_ref().and_then(|detail| detail.capabilities.viewed_files);
    let whole = store == Some(ViewedStore::Host)
        && review.commit.is_none()
        && !hides_tests
        && overall <= files;
    let shown = || {
        let paths = review.code.files.iter().map(|file| file.path());
        paths.filter(|path| review.viewed.is_viewed(path)).count()
    };
    let viewed = if whole { overall } else { shown() };
    Counts {
        files,
        more_files: has_next && (reported == 0 || reported < files),
        viewed,
        more_viewed: !whole && (has_next || loaded < files) && viewed < overall,
    }
}

fn facts(app: &App, key: &Key, review: &Review, now: Shape, width: f32) -> El {
    let count = counts(review, now.hide_tests);
    let has_next = review.shown_pages().is_some_and(|pages| pages.next_cursor().is_some());
    let loaded = !review.code.files.is_empty();
    let files = if count.more_files {
        t(app, "{count}+ files", &[("count", count.files.into())])
    } else {
        crate::counted(app, "{count} file", "{count} files", count.files)
    };
    let hidden = review.code.hidden_tests;
    let tests = (hidden > 0 && (loaded || has_next) && width >= WIDE).then(|| {
        let key = key.clone();
        text_button(app, "pr-code-hidden-tests", &hidden_tests(app, hidden), move |app, _| {
            hide_tests(app, &key, false);
        })
    });
    let answered = review.shown_pages().is_some_and(|pages| !pages.list.is_empty());
    let mut line = row()
        .min_w(0.0)
        .shrink()
        .gap(8.0)
        .items_center()
        .children((answered || count.files > 0).then(|| words(app, files)))
        .children(tests);
    if review.tracks_viewed() && loaded {
        line = line.child(viewed(app, review, &count));
    }
    let withheld = review
        .shown_pages()
        .is_some_and(|pages| pages.list.iter().any(|page| page.answer.truncated))
        || review
            .code
            .files
            .iter()
            .any(|file| file.is_withheld() || (file.diff.binary && file.diff.hunks.is_empty()));
    if withheld {
        let why =
            "The host withheld part of this diff: a binary file, or a change too large to inline.";
        let name = "Some of this diff was not shown";
        line = line.child(mark(app, Icon::TriangleAlert, true, name, t(app, why, &[])));
    }
    if review.commit.is_some() && review.can_comment_on_lines() {
        let why =
            "A comment is anchored to the whole change, so switch to All commits to write one.";
        let name = "Line comments are written from the whole change";
        line = line.child(mark(app, Icon::MessageSquareOff, false, name, t(app, why, &[])));
    }
    line
}

pub fn hidden_tests(app: &App, count: usize) -> String {
    crate::counted(app, "{count} test file hidden", "{count} test files hidden", count)
}

fn viewed(app: &App, review: &Review, count: &Counts) -> El {
    let c = &app.colors;
    let store = review.detail.as_ref().and_then(|detail| detail.capabilities.viewed_files);
    let here = store == Some(ViewedStore::Environment);
    let plus = |more: bool| if more { "+" } else { "" };
    let label = if here {
        t(app, "viewed in {app}", &[("app", "T3 Code".into())])
    } else {
        t_in(app, "files marked as viewed", "viewed", &[])
    };
    let font = font::SMALL.features("'tnum' 1");
    let error = review.viewed.error.as_ref().map(|error| {
        let why = "The boxes below are whatever was last read, and empty if nothing has been read yet. {error}";
        let why = t(app, why, &[("error", error.clone().into())]);
        mark(app, Icon::TriangleAlert, true, "Your ticks could not be read", why)
    });
    let kept = here.then(|| {
        let why = "This host keeps no shared record of which files you have read, so these ticks are kept by this environment. They follow you between the apps connected to it, but the host's own web UI will not show them.";
        let name = "These ticks are kept here, not on the host";
        mark(app, Icon::Info, false, name, t(app, why, &[]))
    });
    let partial = review.viewed.truncated.then(|| {
        let why = "This change has more files than the host will report ticks for in one read, so the count is short and some boxes below start empty.";
        let name = "This count covers only part of the change";
        mark(app, Icon::TriangleAlert, true, name, t(app, why, &[]))
    });
    row()
        .min_w(0.0)
        .shrink()
        .gap(4.0)
        .items_center()
        .child(t3_ui::motion::number(app, "pr-code-viewed", count.viewed, font, c.text_muted))
        .child(words(
            app,
            format!("{}/ {}{}", plus(count.more_viewed), count.files, plus(count.more_files)),
        ))
        .child(words(app, label).truncate().min_w(0.0).shrink())
        .children(kept)
        .children(error)
        .children(partial)
}

fn control(key: &str, glyph: Icon, label: String, on: bool) -> Button {
    Button::icon(glyph, label)
        .key(key)
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .pressed(on)
}

fn set_whitespace(app: &mut App, key: &Key, hide: bool) {
    let Some(review) = find_mut(app, key) else { return };
    review.code.whitespace = Some(hide);
    // Its lines may not be in the diff drawn next.
    review.notes.draft = None;
    review.code.state.set_selection(None);
    arrange(app, key);
}

fn set_wrap(app: &mut App, key: &Key, wrap: bool) {
    if let Some(review) = find_mut(app, key) {
        review.code.wrap = Some(wrap);
        arrange(app, key);
    }
}

fn set_split(app: &mut App, tx: &mut Tx, key: &Key, split: bool) {
    client::update(app, tx, |settings| {
        settings.diff_layout = if split { DiffLayout::Split } else { DiffLayout::Stacked };
    });
    arrange(app, key);
}

fn controls(app: &App, key: &Key, review: &Review, now: Shape, width: f32) -> El {
    let on = |run: Box<dyn Fn(&mut App, &mut Tx, &Key)>| {
        let key = key.clone();
        move |app: &mut App, tx: &mut Tx| run(app, tx, &key)
    };
    let look = if width < NARROW { options(app, key, now) } else { shapes(app, key, now) };
    let has_files = !review.code.files.is_empty();
    let folds = has_files.then(|| {
        let folded = review.all_folded();
        let (glyph, label) = if folded {
            (Icon::ChevronsUpDown, "Expand all files")
        } else {
            (Icon::ChevronsDownUp, "Collapse all files")
        };
        control("pr-code-fold", glyph, t(app, label, &[]), false)
            .on_press(on(Box::new(move |app, tx, key| {
                let Some(review) = find_mut(app, key) else { return };
                let reading = review.code.state.visible_file();
                review.fold_all(!folded, now.hide_tests);
                review.code.state.scroll_to_file(reading, tx);
                load::load_visible(app, key);
            })))
            .build(app)
    });
    let has_tests = review.code.hidden_tests > 0
        || review.code.files.iter().any(|file| crate::order::is_test(file.path()));
    let tests = has_tests.then(|| {
        let label = if now.hide_tests { "Show test files" } else { "Hide test files" };
        control("pr-code-tests", Icon::FlaskConicalOff, t(app, label, &[]), now.hide_tests)
            .on_press(on(Box::new(move |app, _, key| hide_tests(app, key, !now.hide_tests))))
            .build(app)
    });
    let tree = has_files.then(|| {
        let open = tree_open(app);
        let label = if open { "Hide file tree" } else { "Show file tree" };
        control("pr-code-tree", Icon::FolderTree, t(app, label, &[]), open)
            .on_press(on(Box::new(move |app, tx, _| {
                ui_state::set(app, TREE_OPEN, &!open);
                tx.motion(motion::LAYOUT);
            })))
            .build(app)
    });
    row().gap(2.0).items_center().child(look).children(folds).children(tests).children(tree)
}

/// Whitespace, layout and wrapping, each with a control of its own.
fn shapes(app: &App, key: &Key, now: Shape) -> El {
    let space =
        if now.hide_whitespace { "Show whitespace changes" } else { "Hide whitespace changes" };
    let wrap = if now.wrap { "Disable line wrapping" } else { "Enable line wrapping" };
    let labels = [t(app, "Stacked diff view", &[]), t(app, "Split diff view", &[])];
    let (spaced, wrapped, split) = (key.clone(), key.clone(), key.clone());
    let layout = Segmented::new("pr-code-layout", &labels, usize::from(now.split))
        .icon(0, Icon::Rows3)
        .icon(1, Icon::Columns2)
        .icon_only()
        .tooltip(0, labels[0].clone())
        .tooltip(1, labels[1].clone())
        .on_change(move |app, index, tx| set_split(app, tx, &split, index == 1));
    row()
        .gap(2.0)
        .items_center()
        .child(
            control("pr-code-space", Icon::Pilcrow, t(app, space, &[]), now.hide_whitespace)
                .on_press(move |app, _| set_whitespace(app, &spaced, !now.hide_whitespace))
                .build(app),
        )
        .child(el().px(2.0).child(layout.build(app)))
        .child(
            control("pr-code-wrap", Icon::TextWrap, t(app, wrap, &[]), now.wrap)
                .on_press(move |app, _| set_wrap(app, &wrapped, !now.wrap))
                .build(app),
        )
}

/// The same three in one menu.
fn options(app: &App, key: &Key, now: Shape) -> El {
    let trigger = control("pr-code-options", Icon::Settings2, t(app, "Diff options", &[]), false);
    let (spaced, wrapped) = (key.clone(), key.clone());
    let layout = |label: &str, split: bool| {
        let key = key.clone();
        MenuItem::new(t_in(app, "diff layout", label, &[]))
            .key(label)
            .radio(now.split == split)
            .on_select(move |app, tx| set_split(app, tx, &key, split))
    };
    menu(app, "pr-code-options-menu", trigger.build(app), |menu| {
        menu.placement(Placement::BottomEnd)
            .item(
                MenuItem::new(t(app, "Hide whitespace changes", &[]))
                    .checked(now.hide_whitespace)
                    .keep_open()
                    .on_select(move |app, _| set_whitespace(app, &spaced, !now.hide_whitespace)),
            )
            .item(
                MenuItem::new(t(app, "Wrap lines", &[]))
                    .checked(now.wrap)
                    .keep_open()
                    .on_select(move |app, _| set_wrap(app, &wrapped, !now.wrap)),
            )
            .separator()
            .item(layout("Stacked", false))
            .item(layout("Split", true))
    })
}
