//! The issues a thread is about.

use rune::{El, Side, Tx, col, row, text};
use t3_core::{App, ThreadRef, intent};
use t3_prefs::{server, tr};
use t3_store::{IssueLink, Store};
use t3_ui::{Brand, Icon, brand, font, host_icon, icon, motion, pull_request_mark};

use crate::feed::IssueDetail;
use crate::live::IssueRef;
use crate::row::{lines, more, pressable};
use crate::state::{fold, is_unfolded, set_unfolded, state};

fn links<'a>(app: &'a App, thread: &ThreadRef) -> &'a [IssueLink] {
    app.get::<Store>().thread(thread).map_or(&[], |thread| &thread.issues)
}

fn at(link: &IssueLink) -> IssueRef {
    IssueRef {
        project: link.project_id.clone(),
        tracker: link.tracker.clone(),
        host: link.host.clone(),
        scope: link.scope.clone(),
        key: link.key.clone(),
    }
}

fn is_open_list(app: &App, thread: &ThreadRef) -> bool {
    is_unfolded(app, &fold(thread, "issues"), false)
}

pub(crate) fn on_screen(app: &App, thread: &ThreadRef) -> Vec<IssueRef> {
    let count = if is_open_list(app, thread) { usize::MAX } else { 1 };
    links(app, thread).iter().take(count).map(at).collect()
}

pub(crate) fn rows(app: &App, thread: &ThreadRef) -> Vec<El> {
    let links = links(app, thread);
    let open = is_open_list(app, thread);
    let mut rows = Vec::new();
    for (index, link) in links.iter().enumerate() {
        let content = row_of(app, thread, link);
        if index == 0 {
            rows.push(content);
        } else {
            rows.push(motion::expand(format!("{}-fold", key_of(link)), open, content));
        }
    }
    if links.len() > 1 {
        let name = fold(thread, "issues");
        let press = move |app: &mut App, tx: &mut Tx| set_unfolded(app, tx, &name, !open, false);
        rows.push(more(app, "issues", open, links.len() - 1, press));
    }
    rows
}

fn key_of(link: &IssueLink) -> String {
    format!("issue-{}/{}/{}/{}", link.tracker, link.host, link.scope, link.key)
}

fn mark(app: &App, detail: Option<&IssueDetail>) -> El {
    let Some(detail) = detail else {
        return icon(Icon::CircleDot, 16.0).color(app.colors.text_muted);
    };
    let reason = detail.state.close_reason.as_deref();
    let (glyph, like) = if detail.state.category == "open" {
        (Icon::CircleDot, "open")
    } else if reason.is_some_and(|reason| reason != "completed") {
        (Icon::CircleSlash, "draft")
    } else {
        (Icon::CircleCheck, "merged")
    };
    icon(glyph, 16.0).color(pull_request_mark(app, like).1)
}

fn row_of(app: &App, thread: &ThreadRef, link: &IssueLink) -> El {
    let c = &app.colors;
    let key = key_of(link);
    let detail = state(app).live.issues.get(&at(link));
    let title = detail.map_or(&link.title, |detail| &detail.title);
    let small = |words: String| text(words).font(font::SMALL).color(c.text_muted);

    let label = t3_prefs::t!(
        app,
        "Issue {key}: {title}",
        key = link.display_key.clone(),
        title = title.clone()
    );
    let state = detail.map(|detail| detail.state.name.clone());
    let head = row()
        .key(format!("{key}-title"))
        .w_full()
        .min_h(32.0)
        .px(10.0)
        .py(6.0)
        .gap(10.0)
        .items_center()
        .radius(8.0)
        .help(lines([Some(title.clone()), state, Some(link.scope.clone())]))
        .help_side(Side::Left)
        .child(mark(app, detail))
        .child(
            text(title.clone())
                .font(font::ROW_MEDIUM)
                .color(c.text_prose)
                .wrap()
                .max_lines(2)
                .min_w(0.0)
                .shrink()
                .grow(1.0),
        );
    let (reference, url) = (thread.clone(), link.url.clone());
    let head = pressable(app, head, label, move |app: &mut App, tx: &mut Tx| {
        let environment = reference.environment.clone();
        let reads_issues = server::capability(app, &environment, "issues");
        if !reads_issues || tx.mods().cmd || tx.mods().ctrl {
            t3_ui::open_link(app, tx, &url);
            return;
        }
        let panel = intent::Panel::Issue { environment, url: url.clone() };
        app.emit(tx, intent::OpenPanel { thread: reference.clone(), panel });
    });

    let assignees = detail.map(|detail| &detail.assignees[..]).unwrap_or_default();
    let names = assignees.iter().map(|it| it.name.clone().unwrap_or_else(|| it.login.clone()));
    let names = names.collect::<Vec<_>>().join(", ");
    let people = (!assignees.is_empty()).then(|| {
        let faces = assignees
            .iter()
            .take(3)
            .map(|it| t3_images::person(app, &it.login, it.avatar_url.as_deref(), 14.0));
        let rest = assignees.len().saturating_sub(3);
        let names = t3_prefs::t!(app, "Assignees: {names}", names = names);
        row()
            .gap(2.0)
            .items_center()
            .label(names.clone())
            .help(names)
            .children(faces)
            .children((rest > 0).then(|| small(format!("+{rest}"))))
    });
    let comments = detail.map(|detail| detail.comment_count as i64).filter(|count| *count > 0);
    let comments = comments.map(|count| {
        let label = t3_prefs::t!(
            app,
            "{count, plural, one {{count} comment} other {{count} comments}}",
            count = count
        );
        row()
            .gap(2.0)
            .items_center()
            .label(label)
            .child(icon(Icon::MessageSquare, 12.0).color(c.text_muted))
            .child(small(tr(app).count(count)))
    });
    let tracker = match &*link.tracker {
        "linear" => brand(app, Brand::Linear, 12.0),
        "jira" => brand(app, Brand::Jira, 12.0),
        tracker => host_icon(app, tracker, 12.0),
    };
    let foot = row()
        .key("issue-foot")
        .w_full()
        .h(20.0)
        .pl(36.0)
        .pr(10.0)
        .gap(6.0)
        .items_center()
        .child(small(link.display_key.clone()))
        .child(tracker)
        .children(people)
        .children(comments);
    col().key(key).w_full().pb(6.0).child(head).child(foot)
}
