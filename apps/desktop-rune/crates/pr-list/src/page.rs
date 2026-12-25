//! The page: the list, and the pull request it opened beside it.

use rune::{Cx, El, GrowthSpec, Key, KeyEvent, ScrollSpec, Tx, col, el, row, text};
use t3_core::{App, EnvironmentId};
use t3_prefs::{keys, now_ms, t, ui_state};
use t3_ui::{
    Button, ButtonSize, Icon, MenuItem, SplitAxis, SplitHandle, Toast, context_menu, copy, font,
    icon, open_link, toast,
};

use crate::actions::{self, Checkout};
use crate::load;
use crate::model::Row;
use crate::order::Group;
use crate::prefs::WIDTH;
use crate::row::{self, Shape};
use crate::state::{DETAIL_WIDTH, Line, state, state_mut};
use crate::{header, hosts, states, views};

pub const LIST: &str = "pull-request-list";
const PAGE: &str = "pull-requests";
const PANE: &str = "pull-request-list-pane";
/// Narrower than this, the pull request takes the place of the list.
const BESIDE: f32 = 840.0;
const LEAST_LIST: f32 = 380.0;
const LEAST_DETAIL: f32 = 420.0;

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    let list = state(app);
    let width = cx.layout_with(PAGE, |[_, _, width, _]: [f32; 4]| width.round());
    let width = width.unwrap_or_else(|| cx.window_width());
    let beside = width >= BESIDE && !list.maximized;
    let detail = list.detail_width.clamp(LEAST_DETAIL, (width - LEAST_LIST).max(LEAST_DETAIL));
    let list_width = if list.selected.is_some() { width - detail } else { width };

    views::dialog(app);
    let shown = list.selected.clone();
    let pane = (shown.is_none() || beside).then(|| list_pane(app, cx, list_width));
    let body = row().w_full().h_full().min_h(0.0).children(pane);
    let body = match &shown {
        None => body,
        Some(selection) => {
            let handle = beside.then(|| {
                let most = (width - LEAST_LIST).max(LEAST_DETAIL);
                SplitHandle::new(
                    "pull-request-split",
                    SplitAxis::Horizontal,
                    detail,
                    LEAST_DETAIL..=most,
                )
                .resizes_next()
                .reset(DETAIL_WIDTH.min(most))
                .on_resize(|app, width, done, _| {
                    state_mut(app).detail_width = width;
                    if done {
                        ui_state::set(app, WIDTH, &width);
                    }
                })
                .build(app)
            });
            let panel =
                detail_pane(app, cx, &selection.environment, &selection.url, width >= BESIDE);
            let panel = if beside { panel.w(detail) } else { panel.grow(1.0).w(0.0) };
            body.children(handle).child(panel)
        }
    };
    el().key(PAGE)
        .w_full()
        .h_full()
        .min_h(0.0)
        .on_key(|app: &mut App, event: &KeyEvent, tx: &mut Tx| key(app, event, tx))
        .child(body)
}

fn detail_pane(
    app: &App,
    cx: &mut Cx<App>,
    environment: &EnvironmentId,
    url: &str,
    wide: bool,
) -> El {
    let c = &app.colors;
    let maximized = state(app).maximized;
    let (mark, words) = match maximized {
        true => (Icon::Minimize2, "Restore panel size"),
        false => (Icon::Maximize2, "Maximize panel"),
    };
    let tool = |mark, words: &str, command: &str| {
        let button = Button::icon(mark, t(app, words, &[])).size(ButtonSize::Sm);
        match keys::label(app, command) {
            Some(keys) => button.shortcut(keys),
            None => button,
        }
    };
    let bar = row()
        .w_full()
        .h(48.0)
        .gap(4.0)
        .items_center()
        .child(el().grow(1.0))
        .children(wide.then(|| {
            tool(mark, words, "rightPanel.toggleMaximized")
                .on_press(|app, tx| {
                    let list = state_mut(app);
                    list.maximized = !list.maximized;
                    tx.animated();
                })
                .build(app)
        }))
        .child(
            tool(Icon::X, "Close panel", "rightPanel.close")
                .on_press(actions::close_detail)
                .build(app),
        );
    let bar = t3_sidebar_chrome::fit_bar(app, cx, "pull-request-bar", [12.0; 2], bar);
    let content = t3_pr_detail::panel(app, cx, environment, url);
    col()
        .key("pull-request-detail")
        .h_full()
        .min_h(0.0)
        .fill(c.canvas)
        .child(bar)
        .child(el().w_full().h(1.0).fill(c.hairline))
        .child(col().key(url.to_owned()).w_full().grow(1.0).min_h(0.0).child(content))
}

fn list_pane(app: &App, cx: &mut Cx<App>, expected: f32) -> El {
    let measured = cx.layout_with(PANE, |[_, _, width, _]: [f32; 4]| width.round());
    let width = measured.unwrap_or(expected);
    let list = state(app);
    let content = if list.shown > 0 {
        col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .children(states::banner(app))
            .child(rows(app, cx, width))
    } else {
        states::nothing(app)
    };
    col()
        .key(PANE)
        .grow(1.0)
        .w(0.0)
        .h_full()
        .min_h(0.0)
        .child(header::view(app, cx, width))
        .child(row_menu(app, content))
}

fn rows(app: &App, cx: &mut Cx<App>, width: f32) -> El {
    let list = state(app);
    let known = list.overview();
    let shape = Shape {
        narrow: width < 520.0,
        labels: if width < 700.0 {
            1
        } else if width < 1000.0 {
            2
        } else {
            3
        },
        hosts: known.is_some_and(|merged| merged.providers.len() > 1),
        environments: load::environments(app).len() > 1,
    };
    // Every time shown is in minutes or longer.
    let now = now_ms();
    cx.wake_at_unix((now / 60_000 + 1) * 60_000);

    let headings = list.lines.iter().enumerate();
    let headings: Vec<usize> =
        headings.filter(|(_, line)| matches!(line, Line::Heading(..))).map(|(at, _)| at).collect();
    let lines = col()
        .key("pull-request-lines")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            list.lines.len(),
            row::HEIGHT,
            |app: &App, at| match state(app).lines.get(at) {
                Some(Line::Heading(group, _)) => format!("heading-{group:?}").into(),
                Some(Line::Row(row)) => format!("line-{}", row.key()).into(),
                _ => "end".into(),
            },
            move |app: &App, at| match state(app).lines.get(at) {
                Some(Line::Heading(group, count)) => heading(app, *group, *count),
                Some(Line::Row(row)) => row::view(app, row, shape, now),
                Some(Line::End) => states::end(app),
                None => el(),
            },
        )
        .virtual_rows_version(list.revision)
        .virtual_sticky_headers(headings)
        .on_visible_rows(|app: &mut App, range| {
            load::scrolled(app, range);
            false
        });
    col()
        .key(LIST)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .role("listbox")
        .label(t(app, "Pull requests", &[]))
        .focusable(true)
        .no_focus_ring()
        .on_key(|app: &mut App, event: &KeyEvent, tx: &mut Tx| list_key(app, event, tx))
        .scroll(ScrollSpec::default())
        .child(lines.pb(8.0))
}

fn heading(app: &App, group: Group, count: usize) -> El {
    let c = &app.colors;
    let (mark, words) = match group {
        Group::Authored => (Icon::PenLine, "Authored"),
        Group::ReviewRequested => (Icon::Eye, "Review requested"),
        Group::Others => (Icon::Users, "Others"),
    };
    row()
        .w_full()
        .h(36.0)
        .px(21.0)
        .gap(8.0)
        .items_center()
        .fill(c.canvas)
        .role("heading")
        .child(icon(mark, 14.0).color(c.text_faint))
        .child(text(t(app, words, &[])).font(font::SMALL_MEDIUM).color(c.text_muted))
        .child(text(count.to_string()).font(font::TINY).color(c.text_faint))
        .child(el().h(1.0).grow(1.0).fill(c.hairline))
}

/// One menu for every row, because rows are built after the window has collected its popups.
fn row_menu(app: &App, content: El) -> El {
    let area = col().w_full().grow(1.0).min_h(0.0).child(content);
    // Rows open it themselves, so a press beside them opens nothing.
    let _ = context_menu(app, row::MENU, el(), |menu| {
        let Some(entry) = state(app).menu_row.clone() else { return menu };
        let kind = hosts::label(&entry.provider);
        let (url, address) = (entry.url.clone(), entry.url.clone());
        let mut menu = menu
            .item(MenuItem::new(t(app, "Copy link", &[])).icon(Icon::Link).on_select(
                move |app, tx| {
                    copy(tx, url.clone());
                    let done = t(app, "Link copied", &[]);
                    toast(app, tx, Toast::success(done));
                },
            ))
            .item(
                MenuItem::new(t(app, "Open on {host}", &[("host", kind.into())]))
                    .icon(Icon::ExternalLink)
                    .on_select(move |app, tx| open_link(app, tx, &address)),
            );
        if actions::can_check_out(app, &entry) {
            let place = |words: &str, mark, how| {
                let entry: Row = entry.clone();
                MenuItem::new(t(app, words, &[]))
                    .icon(mark)
                    .on_select(move |app, tx| actions::check_out(app, tx, &entry, how))
            };
            menu = menu
                .separator()
                .label(t(app, "Check out", &[]))
                .item(place("In a separate worktree", Icon::GitBranch, Checkout::Worktree))
                .item(place("In this repository", Icon::FolderGit2, Checkout::Here));
        }
        let quick = actions::available(app, &entry);
        if !quick.is_empty() {
            menu = menu.separator();
        }
        menu.items(quick.into_iter().map(|action| {
            let entry = entry.clone();
            let item = MenuItem::new(t(app, action.label(), &[])).icon(action.icon());
            let item = if action.is_final() { item.danger() } else { item };
            item.on_select(move |app, tx| actions::start(app, tx, &entry, action))
        }))
    });
    area
}

#[derive(Clone, Copy)]
pub enum Step {
    First,
    Last,
    By(isize),
}

pub fn step(app: &mut App, tx: &mut Tx, step: Step) {
    let list = state(app);
    let keys: Vec<String> = list.rows().map(|row| row.key()).collect();
    let Some(last) = keys.len().checked_sub(1) else { return };
    let selected = || list.rows().position(|row| list.is_selected(row));
    let at =
        list.at.as_ref().and_then(|at| keys.iter().position(|key| key == at)).or_else(selected);
    let next = match (step, at) {
        (Step::Last, _) => last,
        (Step::First, _) | (_, None) => 0,
        (Step::By(by), Some(at)) => at.saturating_add_signed(by).min(last),
    };
    let key = keys[next].clone();
    match list.lines.last() {
        Some(Line::End) if next == last => tx.scroll_into_view("end"),
        _ => tx.scroll_into_view(format!("line-{key}")),
    }
    state_mut(app).at = Some(key);
}

fn list_key(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.mods.cmd || event.mods.ctrl || event.mods.alt {
        return false;
    }
    match event.key {
        Key::Down => step(app, tx, Step::By(1)),
        Key::Up => step(app, tx, Step::By(-1)),
        Key::PageDown => step(app, tx, Step::By(8)),
        Key::PageUp => step(app, tx, Step::By(-8)),
        Key::Home => step(app, tx, Step::First),
        Key::End => step(app, tx, Step::Last),
        Key::Enter => {
            let list = state(app);
            let Some(row) = list.at.as_ref().and_then(|at| list.row(at)).cloned() else {
                return false;
            };
            actions::select(app, tx, &row.environment, &row.url);
        }
        _ => return false,
    }
    true
}

fn key(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.is_command('f') {
        if state(app).selected.is_some() && state(app).maximized {
            return false;
        }
        tx.focus(header::SEARCH, true);
        return true;
    }
    if event.key == Key::Escape {
        if state(app).selected.is_some() {
            actions::close_detail(app, tx);
        } else if !state(app).search.text.is_empty() {
            header::clear(app, tx);
        } else {
            return false;
        }
        return true;
    }
    // The right panel's shortcuts belong to threads; on this page they move its own panel.
    let pressed = keys::recorded(event, tx);
    let is = |app: &App, command| pressed.is_some() && keys::chord(app, command) == pressed;
    let open = state(app).selected.is_some();
    if is(app, "rightPanel.toggleMaximized") && open {
        let list = state_mut(app);
        list.maximized = !list.maximized;
        tx.animated();
    } else if (is(app, "rightPanel.close") || is(app, "rightPanel.toggle")) && open {
        actions::close_detail(app, tx);
    } else if is(app, "rightPanel.toggle") {
        let list = state(app);
        match list.at.as_ref().and_then(|at| list.row(at)).cloned() {
            Some(row) => actions::select(app, tx, &row.environment, &row.url),
            None => {
                let words = t(app, "Select a pull request first", &[]);
                toast(app, tx, Toast::info(words));
            }
        }
    } else {
        return false;
    }
    true
}
