//! The panel: pickers and view controls on top, the diff below, the file tree beside it.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use rune::{Cx, El, KeyEvent, Tx, col, el, row, text};
use rune_kit::diff::DiffRowKind;
use t3_core::{App, ThreadRef, motion};
use t3_prefs::client::{self, DiffLayout};
use t3_prefs::{t, ui_state};
use t3_ui::{Button, ButtonKind, ButtonSize, Empty, Icon, SplitAxis, SplitHandle, font};

use crate::gap::{Opener, gap};
use crate::model::{DRAFT, Diffs, HIDE_TESTS, Panel, Phase, layout};
use crate::scope::{self, Blocked, Scope, Target};
use crate::{comment, file, load, look, menus, tree};

const TREE_OPEN: &str = "diff.fileTree";
const TREE_SHARE: &str = "diff.fileTreeShare";
const TREE_DEFAULT: f32 = 0.4;
/// Below this the pickers and the view controls each get a row.
const ONE_ROW: f32 = 620.0;

pub fn panel(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    let target = scope::target(app, thread);
    let width = cx.layout_size("diff-panel").map_or(cx.window_width(), |[width, _]| width);
    let mut wanted = DefaultHasher::new();
    (thread, &target, layout(app)).hash(&mut wanted);
    let owner = thread.clone();
    // Mounts anew whenever what should be on screen changes, wherever the change came from.
    let loader = el().key(format!("diff-load-{:x}", wanted.finish())).on_mount(
        move |app: &mut App, _: &mut Tx| {
            load::open(app, &owner);
            load::ensure(app, &owner);
        },
    );
    let (owner, left) = (thread.clone(), thread.clone());
    let presence = el()
        .key(format!("diff-shown-{}", thread.thread))
        .on_mount(move |app: &mut App, tx: &mut Tx| {
            load::open(app, &owner);
            app.get_mut::<Diffs>().panel_mut(&owner).on_screen = true;
            load::repositories(app, &owner);
            tx.live_only();
        })
        .on_unmount(move |app: &mut App, tx: &mut Tx| {
            app.get_mut::<Diffs>().panel_mut(&left).on_screen = false;
            tx.live_only();
        });
    let fallback = Panel::default();
    let state = app.get::<Diffs>().panel(thread).unwrap_or(&fallback);
    let owner = thread.clone();
    let area = t3_ui::context_menu(app, file::MENU, el(), |menu| file::menu(app, &owner, menu));
    col()
        .key("diff-panel")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(app.colors.canvas)
        .child(header(app, thread, state, &target, width))
        .children(notice(app, state))
        .child(body(app, thread, state, &target, width))
        .child(loader)
        .child(presence)
        .child(area)
}

fn header(app: &App, thread: &ThreadRef, panel: &Panel, target: &Target, width: f32) -> El {
    let line = || row().w_full().h(40.0).px(10.0).gap(6.0).items_center();
    let pickers = row()
        .min_w(0.0)
        .grow(1.0)
        .shrink()
        .gap(6.0)
        .items_center()
        .children(menus::repositories(app, thread, target))
        .child(
            row().key("diff-scopes").min_w(0.0).shrink().child(menus::scopes(app, thread, target)),
        )
        .children(
            menus::bases(app, thread, target)
                .map(|bases| row().key("diff-bases").min_w(0.0).shrink().child(bases)),
        );
    let (added, removed) = panel.totals();
    let stat = look::stat(app, added, removed);
    let controls = controls(app, thread, panel);
    let bar =
        col().key("diff-header").w_full().border_sides([0.0, 0.0, 1.0, 0.0], app.colors.hairline);
    if width >= ONE_ROW {
        return bar.child(line().child(pickers).child(stat).child(controls));
    }
    let second = line().h(34.0).child(stat).child(row().grow(1.0)).child(controls);
    bar.child(line().h(38.0).child(pickers)).child(second)
}

fn control(app: &App, key: &str, icon: Icon, label: &str, on: bool) -> Button {
    Button::icon(icon, t(app, label, &[]))
        .key(key)
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .pressed(on)
}

fn controls(app: &App, thread: &ThreadRef, panel: &Panel) -> El {
    let on = |run: fn(&mut App, &mut Tx, &ThreadRef)| {
        let thread = thread.clone();
        move |app: &mut App, tx: &mut Tx| run(app, tx, &thread)
    };
    let now = layout(app);
    let hides_space = app.get::<Diffs>().ignore_whitespace(app);
    let folded = panel.all_folded();
    let empty = panel.shown.is_empty();
    let tests = panel.entries.iter().any(|entry| crate::paths::is_test(&entry.path));
    let refresh = if panel.busy { "Refreshing diff" } else { "Refresh diff" };
    let fold = if folded { "Expand all files" } else { "Collapse all files" };
    let split = if now.split { "Stacked diff view" } else { "Split diff view" };
    let wrap = if now.wrap { "Disable line wrapping" } else { "Enable line wrapping" };
    let space = if hides_space { "Show whitespace changes" } else { "Hide whitespace changes" };
    let hidden = panel.hidden_tests();
    let tests_label = match hidden {
        _ if !now.hide_tests => t(app, "Hide test files", &[]),
        1 => t(app, "Show 1 hidden test file", &[]),
        count => t(app, "Show {count} hidden test files", &[("count", count.into())]),
    };
    let tree = tree_open(app);
    let tests = tests.then(|| {
        let mark = if now.hide_tests { Icon::FlaskConicalOff } else { Icon::FlaskConical };
        Button::icon(mark, tests_label)
            .key("diff-tests")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .pressed(now.hide_tests)
            .on_press(move |app, tx| set_hide_tests(app, tx, !now.hide_tests))
            .build(app)
    });
    let tree_label = if tree { "Hide file tree" } else { "Show file tree" };
    row()
        .gap(2.0)
        .items_center()
        .child(
            control(app, "diff-refresh", Icon::RefreshCw, refresh, false)
                .disabled(panel.busy)
                .on_press(on(|app, _, thread| {
                    load::repositories(app, thread);
                    load::refresh(app, thread);
                }))
                .build(app),
        )
        .child(
            control(
                app,
                "diff-fold",
                if folded { Icon::UnfoldVertical } else { Icon::FoldVertical },
                fold,
                false,
            )
            .disabled(empty)
            .on_press(on(fold_all))
            .build(app),
        )
        .child(
            control(
                app,
                "diff-split",
                if now.split { Icon::Rows3 } else { Icon::Columns2 },
                split,
                false,
            )
            .on_press(move |app, tx| {
                client::update(app, tx, |settings| {
                    settings.diff_layout =
                        if now.split { DiffLayout::Stacked } else { DiffLayout::Split };
                });
            })
            .build(app),
        )
        .child(
            control(app, "diff-wrap", Icon::WrapText, wrap, now.wrap)
                .on_press(move |app, _| app.get_mut::<Diffs>().wrap = Some(!now.wrap))
                .build(app),
        )
        .child(
            control(app, "diff-space", Icon::Pilcrow, space, hides_space)
                .on_press(move |app, _| {
                    app.get_mut::<Diffs>().show_whitespace = Some(hides_space);
                })
                .build(app),
        )
        .children(tests)
        .child(
            control(app, "diff-tree-toggle", Icon::FolderTree, tree_label, tree)
                .on_press(move |app, tx| {
                    ui_state::set(app, TREE_OPEN, &!tree);
                    tx.motion(motion::LAYOUT);
                })
                .build(app),
        )
}

fn tree_open(app: &App) -> bool {
    ui_state::get(app, TREE_OPEN).unwrap_or(false)
}

pub fn set_hide_tests(app: &mut App, _: &mut Tx, hide: bool) {
    ui_state::set(app, HIDE_TESTS, &hide);
}

fn fold_all(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let panel = app.get_mut::<Diffs>().panel_mut(thread);
    let fold = !panel.all_folded();
    let reading = panel.diff.visible_file();
    panel.fold_all(fold);
    panel.diff.scroll_to_file(reading, tx);
    load::fill(app, thread);
}

fn notice(app: &App, panel: &Panel) -> Option<El> {
    let c = &app.colors;
    let words = "This preview exceeds the size limit. Changes shown are incomplete.";
    let line = || {
        let words = text(t(app, words, &[])).font(font::TINY).color(c.text_muted).wrap();
        row()
            .w_full()
            .px(12.0)
            .py(6.0)
            .fill(c.surface)
            .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
            .child(words)
    };
    (panel.cut && !panel.entries.is_empty()).then(line)
}

fn body(app: &App, thread: &ThreadRef, panel: &Panel, target: &Target, width: f32) -> El {
    let area = || col().key("diff-state").w_full().grow(1.0).min_h(0.0);
    let say = |words: &str| {
        area()
            .center()
            .padding(16.0)
            .child(text(t(app, words, &[])).font(font::ROW).color(app.colors.text_muted).wrap())
    };
    let loading = || {
        let words = match &target.scope {
            Scope::Uncommitted => "Loading uncommitted changes...",
            Scope::Commit(_) => "Loading commit...",
            Scope::Branch => "Loading changes...",
            _ => "Loading checkpoint diff...",
        };
        area().center().child(t3_ui::busy(app, t(app, words, &[])))
    };
    match &target.query {
        Err(Blocked::Waiting) => return loading(),
        Err(Blocked::NoTurns) => return say("No completed turns yet."),
        Err(Blocked::NoFolder) => {
            return say("Turn diffs are unavailable because this project is not a git repository.");
        }
        Ok(_) => {}
    }
    match &panel.phase {
        Phase::Idle | Phase::Loading => return loading(),
        Phase::Failed(reason) => {
            let owner = thread.clone();
            let retry = Button::new(t(app, "Retry", &[]))
                .key("diff-retry")
                .size(ButtonSize::Sm)
                .on_press(move |app, _| load::refresh(app, &owner));
            let title = t(app, "Could not load the diff", &[]);
            let state = Empty::new(title).description(reason.clone()).tone(t3_ui::Tone::Error);
            return area().center().child(state.compact().action(retry).build(app));
        }
        Phase::Ready if panel.entries.is_empty() => {
            return say("No net changes in this selection.");
        }
        Phase::Ready if panel.shown.is_empty() => {
            return area().child(file::only_tests(app, panel.hidden_tests()));
        }
        Phase::Ready => {}
    }
    let share: f32 = ui_state::get(app, TREE_SHARE).unwrap_or(TREE_DEFAULT);
    let most = (width - 200.0).max(140.0);
    let size = (width * share).clamp(140.0, most);
    let side = tree_open(app).then(|| {
        let handle = SplitHandle::new("diff-tree-size", SplitAxis::Horizontal, size, 140.0..=most)
            .resizes_next()
            .reset(width * TREE_DEFAULT)
            .on_resize(move |app, size, _, _| ui_state::set(app, TREE_SHARE, &(size / width)))
            .build(app);
        row().key("diff-beside").h_full().transition(motion::panel()).child(handle).child(
            col().key("diff-side").w(size).h_full().min_h(0.0).child(tree::view(app, thread)),
        )
    });
    let content =
        col().key("diff-content").grow(1.0).min_w(0.0).shrink().h_full().min_h(0.0).child(diff(
            app,
            thread,
            panel,
            width - side.as_ref().map_or(0.0, |_| size),
        ));
    row().key("diff-body").w_full().grow(1.0).min_h(0.0).child(content).children(side)
}

fn diff(app: &App, thread: &ThreadRef, panel: &Panel, width: f32) -> El {
    let own = || thread.clone();
    let (get, get_mut, text) = (own(), own(), own());
    let opener = Opener {
        get: Rc::new(move |app| {
            &app.get::<Diffs>().panel(&get).expect("the diff shows only with a panel").diff
        }),
        get_mut: Rc::new(move |app| &mut app.get_mut::<Diffs>().panel_mut(&get_mut).diff),
        fetch: Rc::new(move |app, file, tx| load::read_text(app, tx, &text, file)),
        head: Rc::new(|_, file| file::head_key(file)),
    };
    let (get, get_mut) = (opener.get.clone(), opener.get_mut.clone());
    let (head, note, mark, ask, rows, keys) = (own(), own(), own(), own(), own(), own());
    let drafting = panel.draft.is_some();
    let view = look::view(app, panel.id, move |app| get(app), move |app| get_mut(app))
        .key("diff-code")
        .file_header(move |app, index, folded| file::header(app, &head, index, folded))
        .file_note(move |app, index| file::note(app, &note, index, width))
        .annotation(move |app, annotation| {
            if annotation.id == DRAFT {
                comment::draft(app, &mark, annotation)
            } else {
                file::cut(app)
            }
        })
        .decorate_row(move |app, meta, line| match meta.kind {
            DiffRowKind::Gap(at) => gap(app, meta.file, at, &opener),
            _ => line,
        })
        .on_comment(move |app, range, tx| comment::start(app, tx, &ask, range))
        .comment_filter(move |_, _| !drafting)
        .on_visible_rows(move |app, _| load::fill(app, &rows))
        .build(app, &app.kit);
    col().w_full().h_full().min_h(0.0).child(view).on_key(
        move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            app.get_mut::<Diffs>().panel_mut(&keys).diff.key(event, tx)
        },
    )
}
