//! The pull requests and issues linked to a thread.

use rune::{El, ScrollSpec, Tx, col, el, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::{now_ms, server, t, t_in, tr, ui_state};
use t3_store::{IssueLink, PullRequestLink, PullRequestState, Store};
use t3_ui::{Button, ButtonSize, Icon, MenuItem, font, icon, pull_request_mark};

use crate::state::Surface;
use crate::{show, titles};

const SORT: &str = "linkedPullRequestsSort";

#[derive(Clone, Copy, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum Sort {
    Ready,
    Blocked,
    #[default]
    Updated,
    Number,
}

fn rank(link: &PullRequestLink, sort: Sort) -> u8 {
    let Some(snapshot) = &link.snapshot else { return if sort == Sort::Ready { 2 } else { 4 } };
    let conflict = snapshot.mergeability.as_deref() == Some("conflicting");
    let closed = snapshot.state != PullRequestState::Open;
    let passing = matches!(snapshot.checks_state.as_deref(), Some("passing" | "success"));
    let approved = snapshot.review_decision.as_deref() == Some("approved");
    if sort == Sort::Ready {
        match snapshot {
            _ if conflict => 4,
            _ if closed => 3,
            _ if snapshot.is_draft || !passing => 2,
            _ if approved => 0,
            _ => 1,
        }
    } else {
        match snapshot {
            _ if closed => 6,
            _ if conflict => 0,
            _ if snapshot.review_decision.as_deref() == Some("changes-requested") => 1,
            _ if matches!(snapshot.checks_state.as_deref(), Some("failing" | "failure")) => 2,
            _ if snapshot.is_draft => 3,
            _ if passing && approved => 5,
            _ => 4,
        }
    }
}

fn sort_button(app: &App, selected: Sort) -> El {
    let button = Button::new(t_in(app, "verb, sort a list", "Sort", &[]))
        .tooltip(t(app, "Sort pull requests", &[]))
        .lead(Icon::ArrowDownUp)
        .size(ButtonSize::Xs)
        .build(app);
    t3_ui::menu(app, "linked-sort", button, |menu| {
        menu.items(
            [
                (Sort::Ready, Icon::GitMerge, t(app, "Merge readiness", &[])),
                (Sort::Blocked, Icon::UserLock, t(app, "Blocked on me", &[])),
                (Sort::Updated, Icon::Clock, t(app, "Recently updated", &[])),
                (
                    Sort::Number,
                    Icon::Hash,
                    t_in(app, "sort order, by pull request number", "Number", &[]),
                ),
            ]
            .into_iter()
            .map(|(sort, mark, title)| {
                MenuItem::new(title).icon(mark).radio(selected == sort).on_select(move |app, tx| {
                    ui_state::set(app, SORT, &sort);
                    tx.animated();
                })
            }),
        )
    })
}

pub fn panel(app: &App, owner: &ThreadRef) -> El {
    let c = &app.colors;
    let thread = app.get::<Store>().thread(owner);
    let mut pulls: Vec<&PullRequestLink> =
        thread.into_iter().flat_map(|thread| thread.shown_pull_requests()).collect();
    let issues: Vec<&IssueLink> = thread.into_iter().flat_map(|thread| &thread.issues).collect();
    t3_pr_detail::link_dialog(app, owner);
    let thread_ref = owner.clone();
    let add = Button::new(t_in(app, "verb, button", "Link pull request", &[]))
        .key("linked-add")
        .lead(Icon::Plus)
        .on_press(move |app, tx| t3_pr_detail::open_link_dialog(app, tx, &thread_ref));
    if pulls.is_empty() && issues.is_empty() {
        return t3_ui::Empty::new(t(app, "No linked pull requests", &[]))
            .description(t(
                app,
                "Pull requests the agent opens from this thread land here. Link one yourself from a URL or a number.",
                &[],
            ))
            .icon(Icon::Link2)
            .compact().action(add)
            .build(app);
    }
    let updated = |link: &PullRequestLink| {
        link.snapshot.as_ref().and_then(|snapshot| snapshot.updated_at).unwrap_or(link.linked_at)
    };
    pulls.sort_by_key(|link| (std::cmp::Reverse(updated(link)), std::cmp::Reverse(link.number)));
    let sort = ui_state::get::<Sort>(app, SORT).unwrap_or_default();
    match sort {
        Sort::Updated => {}
        Sort::Number => pulls.sort_by(|a, b| {
            (&a.host, &a.repository, a.number).cmp(&(&b.host, &b.repository, b.number))
        }),
        _ => pulls.sort_by_key(|link| rank(link, sort)),
    }
    let open = pulls.iter().filter(|link| {
        link.snapshot.as_ref().is_none_or(|snapshot| snapshot.state == PullRequestState::Open)
    });
    let count =
        |source: &str, count: usize| t(app, source, &[("count", t3_prefs::Arg::Int(count as i64))]);
    let mut summary = Vec::new();
    if !pulls.is_empty() {
        summary.push(count(
            "{count, plural, one {{count} linked} other {{count} linked}}",
            pulls.len(),
        ));
        summary
            .push(count("{count, plural, one {{count} open} other {{count} open}}", open.count()));
    }
    let heading = |label: &str| {
        row()
            .px(8.0)
            .py(4.0)
            .child(text(t(app, label, &[])).font(font::SMALL_MEDIUM).color(c.text_muted))
    };
    let many_repositories = pulls.iter().any(|link| link.repository != pulls[0].repository);
    let both = !pulls.is_empty() && !issues.is_empty();
    let sort =
        (pulls.len() > 1).then(|| row().w_full().justify_end().child(sort_button(app, sort)));
    let list = col()
        .w_full()
        .padding(6.0)
        .gap(2.0)
        .children(sort)
        .children((!issues.is_empty()).then(|| heading("Issues")))
        .children(issues.iter().map(|link| issue(app, owner, link)))
        .children(both.then(|| heading("Pull requests").mt(8.0)))
        .children(pulls.iter().map(|link| pull(app, owner, link, many_repositories)));
    let scroll = col()
        .key("linked-items-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list);
    let footer = row()
        .w_full()
        .px(10.0)
        .py(6.0)
        .gap(6.0)
        .items_center()
        .child(
            text(summary.join("  "))
                .font(font::TINY)
                .color(c.text_muted)
                .truncate()
                .min_w(0.0)
                .grow(1.0),
        )
        .child(add.size(ButtonSize::Xs).ghost().build(app));
    col().w_full().h_full().child(scroll).child(el().w_full().h(1.0).fill(c.hairline)).child(footer)
}

fn line(app: &App, key: String, mark: El, title: &str, detail: String) -> El {
    let c = &app.colors;
    row()
        .key(key)
        .w_full()
        .px(8.0)
        .py(6.0)
        .gap(10.0)
        .items_center()
        .radius(8.0)
        .hover_group()
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .role("button")
        .label(title)
        .hover_fill(c.hover())
        .child(mark)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(
                    text(title.to_owned())
                        .font(font::ROW)
                        .color(c.text)
                        .truncate()
                        .help_when_truncated(title.to_owned()),
                )
                .child(text(detail).font(font::TINY).color(c.text_faint).truncate()),
        )
}

fn issue(app: &App, owner: &ThreadRef, link: &IssueLink) -> El {
    let mark = icon(Icon::CircleDot, 16.0).color(app.colors.text_muted);
    let detail = format!("{} · {}", link.display_key, link.scope);
    let row = line(app, format!("linked-{}", link.url), mark, &link.title, detail);
    let surface =
        Surface::Issue { environment: owner.environment.to_string(), url: link.url.clone() };
    let unlink = {
        let (owner, link) = (owner.clone(), link.clone());
        move |app: &mut App, tx: &mut Tx| {
            t3_store::unlink_issue(app, tx, &owner, &link, failed);
        }
    };
    with_menu(app, row, owner, &link.url, surface, |menu| {
        menu.item(
            MenuItem::new(t(app, "Unlink from thread", &[])).icon(Icon::Unlink2).on_select(unlink),
        )
    })
}

fn pull(app: &App, owner: &ThreadRef, link: &PullRequestLink, with_repository: bool) -> El {
    let c = &app.colors;
    let state = titles::link_state(link);
    let (glyph, color) = pull_request_mark(app, state);
    let title = link.snapshot.as_ref().map_or(&link.repository, |snapshot| &snapshot.title);
    let mut detail = vec![format!("#{}", link.number)];
    if with_repository {
        detail.push(link.repository.clone());
    }
    if let Some(at) = link.snapshot.as_ref().and_then(|snapshot| snapshot.updated_at) {
        detail.push(tr(app).ago_short(at.0, now_ms()));
    }
    let watching = link.watch.is_some() && matches!(state, "open" | "draft");
    let changes = link.snapshot.as_ref().and_then(|snapshot| {
        let (added, removed) = (snapshot.additions?, snapshot.deletions?);
        let part = |value: String, ink| text(value).font(font::TINY.mono()).color(ink);
        Some(
            row()
                .gap(4.0)
                .child(part(format!("+{added}"), c.success))
                .child(part(format!("-{removed}"), c.error)),
        )
    });
    let mark = icon(glyph, 16.0).color(color);
    let check = link.snapshot.as_ref().and_then(|snapshot| {
        let (glyph, color, label) = match snapshot.checks_state.as_deref()? {
            "passing" | "success" => (Icon::CircleCheck, c.success, "Checks passing"),
            "failing" | "failure" => (Icon::CircleX, c.error, "Checks failing"),
            "pending" => (Icon::Clock, c.attention, "Checks running"),
            _ => return None,
        };
        let label = t(app, label, &[]);
        Some(icon(glyph, 14.0).color(color).label(label.clone()).help(label))
    });
    let row = line(app, format!("linked-{}", link.url), mark, title, detail.join(" · "))
        .children(check)
        .children(
            watching
                .then(|| icon(Icon::Eye, 14.0).color(c.text_muted).label(t(app, "Watching", &[]))),
        )
        .children(changes);
    let surface =
        Surface::PullRequest { environment: owner.environment.to_string(), url: link.url.clone() };
    let watch = {
        let (owner, link) = (owner.clone(), link.clone());
        move |app: &mut App, tx: &mut Tx| {
            let until = (!watching).then_some("merged");
            t3_store::watch_pull_request(app, tx, &owner, &link, until, failed);
        }
    };
    let unlink = {
        let (owner, link) = (owner.clone(), link.clone());
        move |app: &mut App, tx: &mut Tx| {
            t3_store::unlink_pull_request(app, tx, &owner, &link, failed);
        }
    };
    let can_watch = matches!(state, "open" | "draft")
        && server::capability(app, &owner.environment, "threadPullRequestWatch")
        && (watching
            || app.get::<Store>().thread(owner).is_some_and(|thread| {
                thread.archived_at.is_none()
                    && thread.settled_at.is_none()
                    && thread.settled_override.as_deref() != Some("settled")
                    && !thread.is_subagent()
            }));
    let watch_label = if watching { "Stop watching" } else { "Watch for changes" };
    let unlink_label =
        if &*link.source == "stack" { "Dismiss from thread" } else { "Unlink from thread" };
    with_menu(app, row, owner, &link.url, surface, |menu| {
        let eye = if watching { Icon::EyeOff } else { Icon::Eye };
        menu.maybe(
            can_watch.then(|| MenuItem::new(t(app, watch_label, &[])).icon(eye).on_select(watch)),
        )
        .item(MenuItem::new(t(app, unlink_label, &[])).icon(Icon::Unlink2).on_select(unlink))
    })
}

fn with_menu(
    app: &App,
    line: El,
    owner: &ThreadRef,
    url: &str,
    surface: Surface,
    more: impl FnOnce(t3_ui::Menu) -> t3_ui::Menu,
) -> El {
    let (owner, address) = (owner.clone(), url.to_owned());
    let open = move |app: &mut App, tx: &mut Tx| {
        if tx.mods().cmd || tx.mods().ctrl {
            t3_ui::open_link(app, tx, &address);
        } else {
            show(app, tx, &owner, surface.clone());
        }
    };
    let key = format!("linked-menu-{url}");
    let action = format!("linked-more-{url}");
    let button = Button::icon(Icon::Ellipsis, t(app, "More", &[]))
        .key(action.clone())
        .size(ButtonSize::Xs)
        .on_press({
            let (key, action) = (key.clone(), action.clone());
            move |_, tx| {
                let key = key.clone();
                tx.read_layout::<App>(action.clone(), move |app, rect, tx| {
                    if let Some([x, y, _, height]) = rect {
                        t3_ui::open_menu_at(app, tx, &key, [x, y + height]);
                    }
                });
            }
        })
        .build(app);
    let line = line
        .on_press(open.clone())
        .child(t3_ui::motion::reveal_on_hover(button, format!("linked-{url}")));
    t3_ui::context_menu(app, &key, line, |menu| {
        let link = url.to_owned();
        more(
            menu.item(
                MenuItem::new(t(app, "Copy link", &[]))
                    .icon(Icon::Copy)
                    .on_select(move |_, tx| t3_ui::copy(tx, link.clone())),
            )
            .item(
                MenuItem::new(t_in(app, "verb, open a link", "Open", &[]))
                    .icon(Icon::ArrowUpRight)
                    .on_select(open),
            ),
        )
    })
}

fn failed(app: &mut App, tx: &mut Tx, result: Result<(), t3_core::RpcError>) {
    if let Err(error) = result {
        t3_ui::toast(app, tx, t3_ui::Toast::error(error.to_string()));
    }
}
