//! The issues page: its header and controls, the list, and the open issue beside it.

use rune::{Cx, El, GrowthSpec, ScrollSpec, Tx, col, el, row, text};
use t3_core::{App, motion};
use t3_prefs::{server, t, t_in, ui_state};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Empty, FieldSize, Icon, MenuItem, SplitAxis, SplitHandle, Tone,
    busy, error_state, font, icon, menu, notice, search_input,
};

use crate::filters::Order;
use crate::parts::state_glyph;
use crate::state::{
    Again, change_filters, environments, is_searching, issues, issues_mut, page_shown, projects,
    reload, search_now, searched, select, tracker_hosts, writable_scopes,
};
use crate::words::{tracker_icon, tracker_name};
use crate::{create, detail, detail_state, filter_menu, row, saved_views};

const PANEL_WIDTH: &str = "t3code:issue-panel-width";
const PANEL_MIN: f32 = 380.0;
const LIST_MIN: f32 = 340.0;
/// Below this the controls are icons.
const WORDS: f32 = 640.0;

/// Too narrow for the list and an issue side by side, so the issue covers the list.
fn is_narrow(app: &App) -> bool {
    issues(app).width < PANEL_MIN + LIST_MIN
}

pub fn panel_width(app: &App) -> f32 {
    let state = issues(app);
    if is_narrow(app) {
        return state.width;
    }
    let wanted = state.panel_width.unwrap_or(state.width / 2.0);
    wanted.clamp(PANEL_MIN, state.width - LIST_MIN)
}

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    let state = issues(app);
    let open = state.selected.is_some();
    let narrow = is_narrow(app);
    let list = (!open || !narrow).then(|| list(app, cx));
    let handle = (open && !narrow).then(|| {
        let range = PANEL_MIN..=(state.width - LIST_MIN).max(PANEL_MIN);
        SplitHandle::new("issue-panel-edge", SplitAxis::Horizontal, panel_width(app), range)
            .resizes_next()
            .reset(state.width / 2.0)
            .on_resize(|app, width, done, tx| {
                issues_mut(app).panel_width = Some(width);
                if done {
                    ui_state::set(app, PANEL_WIDTH, &width);
                }
                tx.instant();
            })
            .build(app)
    });
    let beside = open.then(|| beside(app, cx));
    create::dialog(app);
    saved_views::dialog(app);
    row()
        .key("issues-page")
        .w_full()
        .h_full()
        .on_mount(|app: &mut App, tx: &mut Tx| {
            let width = ui_state::get(app, PANEL_WIDTH);
            issues_mut(app).panel_width = width;
            page_shown(app, tx);
        })
        .on_unmount(|app: &mut App, _: &mut Tx| issues_mut(app).showing = false)
        .on_layout(|app: &mut App, [_, _, width, _]| {
            if app.get::<crate::state::Issues>().width != width {
                issues_mut(app).width = width;
            }
        })
        .children(list)
        .children(handle)
        .children(beside)
}

fn list(app: &App, cx: &Cx<App>) -> El {
    let c = &app.colors;
    let title = t_in(app, "page title, list of issues", "Issues", &[]);
    let new = (!writable_scopes(app).is_empty()).then(|| {
        Button::new(t(app, "New issue", &[]))
            .key("new-issue")
            .lead(Icon::Plus)
            .primary()
            .size(ButtonSize::Sm)
            .on_press(create::open)
            .build(app)
    });
    let loading = issues(app).lists.values().any(|list| list.loading);
    let refresh = Button::icon(Icon::RefreshCw, t(app, "Refresh issues", &[]))
        .key("refresh-issues")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .disabled(loading)
        .on_press(|app, tx| reload(app, tx, Again::Fully))
        .build(app);
    let pad = if new.is_some() { 20.0 } else { 12.0 };
    let header = row()
        .w_full()
        .h(52.0)
        .gap(8.0)
        .items_center()
        .child(text(title).font(font::HEADING).color(c.text_strong).role("heading"))
        .child(el().grow(1.0))
        .child(refresh)
        .children(new);
    let header = t3_sidebar_chrome::fit_bar(app, cx, "issues-bar", [20.0, pad], header);
    col()
        .key("issue-list-pane")
        .grow(1.0)
        .min_w(0.0)
        .shrink()
        .h_full()
        .child(header)
        .child(controls(app))
        .child(body(app))
}

fn controls(app: &App) -> El {
    let state = issues(app);
    let words = row::list_width(app) >= WORDS;
    let label = t(app, "Search issues", &[]);
    let search = search_input(&state.search, label, FieldSize::Sm)
        .on_edit(|app: &mut App| &mut issues_mut(app).search)
        .on_change(searched)
        .on_submit(search_now);
    let search =
        if is_searching(app) { search.trailing(t3_ui::busy_mark(app, 14.0)) } else { search };
    let search = col().grow(1.0).w(0.0).max_w(360.0).child(search.build(&app.kit));

    let order = state.filters.order;
    let label = t_in(app, "verb, button that sorts a list", "Sort", &[]);
    let sort = tool(Icon::ArrowDownUp, label, words)
        .key("issue-sort")
        .tooltip(t(app, "Sort issues", &[]))
        .build(app);
    let sort = menu(app, "issue-sort", sort, |menu| {
        let choice = |label: &str, value: Order| {
            MenuItem::new(t(app, label, &[]))
                .radio(order == value)
                .on_select(move |app, tx| change_filters(app, tx, |it| it.order = value))
        };
        menu.item(choice("Recently updated", Order::Updated)).item(choice("Newest", Order::Created))
    });

    row()
        .w_full()
        .pl(20.0)
        .pr(12.0)
        .pb(8.0)
        .gap(4.0)
        .items_center()
        .child(search)
        .child(el().grow(0.001))
        .children(tracker_menu(app, words))
        .child(saved_views::button(app, words))
        .child(sort)
        .child(filter_menu::button(app, words))
}

/// A quiet control: its words where there is room, otherwise its icon with a tooltip.
pub fn tool(mark: Icon, label: String, words: bool) -> Button {
    let button = if words { Button::new(label).lead(mark) } else { Button::icon(mark, label) };
    button.kind(ButtonKind::GhostMuted).size(ButtonSize::Sm)
}

fn tracker_menu(app: &App, words: bool) -> Option<El> {
    let hosts = tracker_hosts(app);
    let picked = issues(app).filters.host.clone();
    if hosts.len() < 2 && picked.is_none() {
        return None;
    }
    let is_picked = |host: &str| picked.as_ref().is_some_and(|it| it.eq_ignore_ascii_case(host));
    let current = hosts.iter().find(|(_, host, _)| is_picked(host));
    // Two hosts of one kind are only told apart by their address.
    let label = |kind: &str, host: &str| {
        let twins = hosts.iter().filter(|(other, ..)| other == kind).count() > 1;
        if twins { host.to_owned() } else { tracker_name(kind).to_owned() }
    };
    let shown = current.map_or_else(|| t(app, "All", &[]), |(kind, host, _)| label(kind, host));
    let trigger = match current {
        Some((kind, ..)) => Button::new(shown).lead_el(tracker_icon(app, kind, 14.0)),
        None if words => Button::new(shown).lead(Icon::Globe),
        None => Button::icon(Icon::Globe, shown),
    };
    let trigger = trigger
        .key("issue-tracker")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .tooltip(t(app, "Filter by tracker", &[]));
    Some(menu(app, "issue-tracker", trigger.build(app), |menu| {
        let all = MenuItem::new(t(app, "All", &[]))
            .key("all")
            .radio(picked.is_none())
            .on_select(|app, tx| change_filters(app, tx, |it| it.host = None));
        menu.item(all).items(hosts.iter().map(|(kind, host, configured)| {
            let value = host.clone();
            MenuItem::new(label(kind, host))
                .key(host.clone())
                .lead(tracker_icon(app, kind, 14.0))
                .radio(is_picked(host))
                .disabled(!configured)
                .on_select(move |app, tx| {
                    change_filters(app, tx, |it| it.host = Some(value.clone()));
                })
        }))
    }))
}

fn body(app: &App) -> El {
    let state = issues(app);
    let known = app.environments.keys().any(|env| server::is_loaded(app, env));
    let capable = environments(app);
    if capable.is_empty() {
        if !known && !app.environments.is_empty() {
            return waiting(app);
        }
        return Empty::new(t(app, "Issues unavailable", &[]))
            .description(t(app, "Update this environment's T3 Code server to browse issues.", &[]))
            .icon(Icon::CircleDot)
            .compact()
            .build(app);
    }
    let lists = || capable.iter().filter_map(|env| state.lists.get(env));
    let failure = lists().find_map(|list| list.failure.clone());
    let retry = |app: &mut App, tx: &mut Tx| reload(app, tx, Again::Quietly);
    if state.lists.is_empty() {
        let all = projects(app);
        let hidden = !all.is_empty()
            && all.iter().all(|(env, project)| state.filters.hides(env, &project.id));
        if !hidden {
            return waiting(app);
        }
        let show = Button::new(t(app, "Show all projects", &[]))
            .key("show-all-projects")
            .kind(ButtonKind::Outline)
            .on_press(|app, tx| change_filters(app, tx, |it| it.hide_projects.clear()));
        return Empty::new(t(app, "Every project is hidden", &[]))
            .icon(Icon::Folder)
            .compact()
            .action(show)
            .build(app);
    }
    if lists().all(|list| list.page.is_none()) {
        if lists().any(|list| list.loading) {
            return waiting(app);
        }
        let title = t(app, "Could not load issues", &[]);
        return error_state(app, title, failure.unwrap_or_default(), retry);
    }
    if state.groups.is_empty() && lists().all(|list| !list.loading) {
        let words = "Add a project whose remote is on a supported tracker.";
        return Empty::new(t(app, "No trackers to read", &[]))
            .description(t(app, words, &[]))
            .icon(Icon::CircleDot)
            .compact()
            .build(app);
    }

    let partly = failure.map(|reason| {
        let words = "{error} Showing the issues that loaded.";
        let words = t(app, words, &[("error", reason.into())]);
        let again = Button::new(t(app, "Retry", &[]))
            .key("retry-list")
            .kind(ButtonKind::Outline)
            .on_press(retry);
        col().w_full().px(20.0).pb(8.0).child(notice(app, Tone::Warning, words, Some(again)))
    });
    // Rows of the filters before stay, dimmed, until the new ones answer.
    let stale = lists().any(|list| list.loading && !list.is_current());
    let rows = col()
        .key("issue-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .role("list")
        .virtual_rows::<App>(
            state.lines.len(),
            row::height(app),
            |app, at| row::line_key(app, at).into(),
            row::line,
        );
    let scroller = col()
        .key("issue-scroller")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(8.0)
        .pb(16.0)
        .scroll(ScrollSpec::default())
        .opacity(if stale { 0.5 } else { 1.0 })
        .child(rows);
    col().w_full().grow(1.0).min_h(0.0).children(partly).child(scroller)
}

fn waiting(app: &App) -> El {
    col().w_full().grow(1.0).center().child(busy(app, t(app, "Loading issues", &[])))
}

/// The open issue, or a pull request opened from it, with a way back.
fn beside(app: &App, cx: &mut Cx<App>) -> El {
    let c = &app.colors;
    let state = issues(app);
    let Some(key) = &state.selected else { return el() };
    let issue = detail_state::held(app, key).and_then(|issue| issue.detail.as_ref());
    let listed = crate::state::listed(app, key);
    let summary = issue.map(|it| &it.issue).or(listed.as_ref().map(|row| &row.entry.issue));
    let name = summary.map_or_else(String::new, |issue| issue.display_key.clone());
    let close = Button::icon(Icon::X, t(app, "Close panel", &[]))
        .key("close-issue")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .on_press(|app, tx| select(app, tx, None))
        .build(app);
    let lead = if state.pull_request.is_some() {
        Button::new(name)
            .key("back-to-issue")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Sm)
            .lead(Icon::ChevronLeft)
            .on_press(|app, tx| {
                issues_mut(app).pull_request = None;
                tx.animated();
            })
            .build(app)
    } else {
        let mark = summary.map_or_else(
            || icon(Icon::CircleDot, 14.0).color(c.text_muted),
            |issue| state_glyph(app, &issue.state, 14.0),
        );
        row()
            .gap(6.0)
            .items_center()
            .child(mark)
            .child(text(name).font(font::ROW_MEDIUM).color(c.text))
    };
    let strip =
        row().w_full().h(52.0).items_center().child(lead).child(el().grow(1.0)).child(close);
    let strip = t3_sidebar_chrome::fit_bar(app, cx, "issue-bar", [20.0, 12.0], strip);
    let content = match &state.pull_request {
        Some((environment, url)) => t3_pr_detail::panel(app, cx, environment, url),
        None => detail::view(app, cx, key, None),
    };
    col()
        .key("issue-panel")
        .w(panel_width(app))
        .h_full()
        .transition(motion::panel())
        .child(strip)
        .child(col().w_full().grow(1.0).min_h(0.0).child(content))
}
