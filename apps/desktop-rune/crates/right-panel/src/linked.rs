//! The pull requests and issues linked to a thread.

use rune::{El, ScrollSpec, Tx, col, el, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::{now_ms, t, tr};
use t3_store::{IssueLink, PullRequestLink, PullRequestState, Store};
use t3_ui::{Icon, MenuItem, font, icon, pull_request_mark};

use crate::state::Surface;
use crate::{show, titles};

pub fn panel(app: &App, owner: &ThreadRef) -> El {
    let c = &app.colors;
    let thread = app.get::<Store>().thread(owner);
    let mut pulls: Vec<&PullRequestLink> =
        thread.into_iter().flat_map(|thread| thread.shown_pull_requests()).collect();
    let issues: Vec<&IssueLink> = thread.into_iter().flat_map(|thread| &thread.issues).collect();
    if pulls.is_empty() && issues.is_empty() {
        return t3_ui::Empty::new(t(app, "No linked pull requests", &[]))
            .description(t(
                app,
                "Pull requests the agent opens from this thread land here. Link one yourself from a URL or a number.",
                &[],
            ))
            .icon(Icon::Link2)
            .compact()
            .build(app);
    }
    let updated = |link: &PullRequestLink| {
        link.snapshot.as_ref().and_then(|snapshot| snapshot.updated_at).unwrap_or(link.linked_at)
    };
    pulls.sort_by_key(|link| (std::cmp::Reverse(updated(link)), std::cmp::Reverse(link.number)));
    let open = pulls.iter().filter(|link| {
        link.snapshot.as_ref().is_some_and(|snapshot| snapshot.state == PullRequestState::Open)
    });
    let count = |source: &str, count: usize| t(app, source, &[("count", (count as i64).into())]);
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
    let list = col()
        .w_full()
        .padding(6.0)
        .gap(2.0)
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
    let footer = (!summary.is_empty()).then(|| {
        col().w_full().child(el().w_full().h(1.0).fill(c.hairline)).child(
            row()
                .px(10.0)
                .py(6.0)
                .child(text(summary.join("  ")).font(font::TINY).color(c.text_muted)),
        )
    });
    col().w_full().h_full().child(scroll).children(footer)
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
        .role("button")
        .label(title)
        .hover_fill(c.row_hover)
        .child(mark)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(text(title.to_owned()).font(font::ROW).color(c.text).truncate())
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
    let row = line(app, format!("linked-{}", link.url), mark, title, detail.join(" · "))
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
    let can_watch = matches!(state, "open" | "draft");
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
    let line = line.on_press(move |app: &mut App, tx: &mut Tx| {
        show(app, tx, &owner, surface.clone());
    });
    t3_ui::context_menu(app, &format!("linked-menu-{url}"), line, |menu| {
        more(
            menu.item(
                MenuItem::new(t(app, "Copy link", &[]))
                    .icon(Icon::Copy)
                    .on_select(move |_, tx| t3_ui::copy(tx, address.clone())),
            ),
        )
    })
}

fn failed(app: &mut App, tx: &mut Tx, result: Result<(), t3_core::RpcError>) {
    if let Err(error) = result {
        t3_ui::toast(app, tx, t3_ui::Toast::error(error.to_string()));
    }
}
