//! The details that open beside a row once the pointer rests on it.

use rune::{Color, El, Tx, col, el, row, text};
use rune_kit::Placement;
use rune_kit::headless::FloatingPlacement;
use t3_core::{App, ThreadRef};
use t3_prefs::{server, t, tr};
use t3_store::{PullRequestLink, Thread};
use t3_ui::{Icon, agent_icon, font, icon, is_open, machine_icon, motion};

use crate::items::{machine, numbers};
use crate::pull_requests::{mark, stacks, state as pr_state};
use crate::state::{self, GROUP_MENU, SNOOZE_MENU, THREAD_MENU, rows};
use crate::status::facts;
use crate::{actions, row_key};

const PULL_REQUESTS: usize = 8;

pub fn draw(app: &App) {
    let Some(target) = &rows(app).card else { return };
    let busy = [THREAD_MENU, SNOOZE_MENU, GROUP_MENU].iter().any(|menu| is_open(app, menu));
    if busy || state::is_renaming(app, target) {
        return;
    }
    let Some(content) = content(app, target) else { return };
    let c = &app.colors;
    let over = target.clone();
    let panel = col()
        .key(state::card_key(target))
        .max_w(320.0)
        .radius(8.0)
        .fill(c.overlay)
        .border(1.0, c.overlay_border)
        .shadow(8.0, 24.0, Color::BLACK.alpha(0.5))
        .padding(12.0)
        .child(content)
        .on_hover_change(move |app: &mut App, inside, tx: &mut Tx| {
            state::hover(app, tx, &over, inside);
        });
    let panel = FloatingPlacement::new(Placement::RightStart)
        .gap(6.0)
        .apply(panel, row_key(target).as_str())
        .transition(motion::popup(0.0, 0.0));
    app.popups(|layer| layer.push(panel));
}

fn content(app: &App, target: &ThreadRef) -> Option<El> {
    let facts = facts(app, target)?;
    let c = &app.colors;
    let thread = facts.thread;
    let muted = |glyph: Icon| icon(glyph, 12.0).color(c.text_faint);
    let line = |glyph: El, words: El| {
        row()
            .w_full()
            .gap(8.0)
            .items_center()
            .child(row().size(14.0, 16.0).center().child(glyph))
            .child(words)
    };
    let words = |words: &str| {
        text(words).font(font::SMALL).color(c.text_muted).truncate().shrink().min_w(0.0)
    };
    let mut lines = Vec::new();
    if let Some(project) = facts.project {
        lines.push(line(
            t3_images::project(app, &target.environment, project, 14.0),
            words(&project.title),
        ));
    }
    let machine = machine(app, &target.environment);
    if !machine.label.is_empty() {
        lines.push(line(machine_icon(app, machine.kind, 12.0), words(machine.label)));
    }
    if let Some(branch) = thread.branch.as_deref().filter(|branch| !branch.is_empty()) {
        lines.push(line(muted(Icon::GitBranch), words(branch).elide_middle()));
    }
    if let Some(path) = &thread.worktree_path {
        let name = path.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or(path);
        lines.push(line(muted(Icon::FolderGit2), words(name).elide_middle()));
    }
    lines.extend(
        model(app, target, thread)
            .map(|(driver, label)| line(agent_icon(app, driver, 12.0), words(&label))),
    );
    if let Some(from) = left_behind(app, target, thread) {
        let label = t(app, "Handed off from {names}", &[("names", from.as_str().into())]);
        lines.push(line(muted(Icon::ArrowRightLeft), words(&label)));
    }
    if thread.last_error.is_some() {
        let limited = thread.last_error_class.as_deref() == Some("usage_limit");
        let (color, label) = if limited {
            (c.attention, "Usage limit reached")
        } else {
            (c.error, "Error occurred")
        };
        let glyph = icon(Icon::CircleAlert, 12.0).color(color);
        lines.push(line(glyph, words(&t(app, label, &[])).color(color)));
    }
    let title = text(thread.title.clone()).font(font::BODY_MEDIUM).color(c.text_strong);
    let requests: Vec<&PullRequestLink> = thread.shown_pull_requests().collect();
    let requests = (!requests.is_empty()).then(|| pull_requests(app, target, &requests));
    // A pull request's title gives way to its numbers, so it needs the room up front.
    let width = if requests.is_some() { 296.0 } else { 0.0 };
    Some(
        col()
            .min_w(width)
            .gap(8.0)
            .child(title.wrap().max_lines(4))
            .child(col().w_full().gap(4.0).children(lines))
            .children(requests),
    )
}

/// The agent and model, naming the account when the machine has several for that agent.
fn model<'a>(app: &'a App, target: &ThreadRef, thread: &Thread) -> Option<(&'a str, String)> {
    let provider = server::provider(app, &target.environment, &thread.provider_instance_id)?;
    let model = &thread.model_selection.model;
    let known = provider.models.iter().find(|it| *it.slug == **model);
    let mut label = known.map_or_else(|| model.to_string(), |it| it.name.to_string());
    let same = server::providers(app, &target.environment);
    if same.iter().filter(|it| it.driver == provider.driver).count() > 1 {
        let name = provider.display_name.as_deref().unwrap_or(&provider.instance_id);
        label = format!("{label} · {name}");
    }
    Some((&provider.driver, label))
}

fn left_behind(app: &App, target: &ThreadRef, thread: &Thread) -> Option<String> {
    let mut names: Vec<&str> = Vec::new();
    for instance in &thread.provider_instance_history {
        let provider = server::provider(app, &target.environment, instance);
        let name = provider.and_then(|it| it.display_name.as_deref()).unwrap_or(instance);
        if *instance != thread.provider_instance_id && !names.contains(&name) {
            names.push(name);
        }
    }
    (!names.is_empty()).then(|| names.join(", "))
}

fn pull_requests(app: &App, target: &ThreadRef, links: &[&PullRequestLink]) -> El {
    let c = &app.colors;
    let mut left = PULL_REQUESTS;
    let mut list = col().w_full().gap(2.0);
    for stack in stacks(links) {
        let shown = &stack[..stack.len().min(left)];
        left -= shown.len();
        if shown.is_empty() {
            break;
        }
        if stack.len() > 1 {
            let heading = text(t(app, "Stack", &[])).font(font::TINY_MEDIUM).color(c.text_faint);
            list = list.child(heading);
        }
        list = list.children(shown.iter().map(|link| pull_request(app, target, link)));
    }
    let more = links.len().saturating_sub(PULL_REQUESTS);
    let more = (more > 0).then(|| {
        let label = t(app, "+{count} more", &[("count", (more as i64).into())]);
        text(label).font(font::TINY).color(c.text_faint)
    });
    col().w_full().gap(8.0).child(el().w_full().h(1.0).fill(c.hairline)).child(list.children(more))
}

fn pull_request(app: &App, target: &ThreadRef, link: &PullRequestLink) -> El {
    let c = &app.colors;
    let (glyph, color) = mark(app, pr_state(link));
    let snapshot = link.snapshot.as_ref();
    let number = text(format!("#{}", link.number)).font(numbers(font::SMALL)).color(c.text_muted);
    let title = snapshot.map(|it| {
        text(it.title.clone())
            .font(font::SMALL)
            .color(c.text)
            .truncate()
            .shrink()
            .min_w(0.0)
            .grow(1.0)
    });
    let count = |sign: char, count: Option<u64>, color| {
        let count = count.filter(|count| *count > 0)?;
        let words = format!("{sign}{}", tr(app).count(count as i64));
        Some(text(words).font(numbers(font::TINY)).color(color))
    };
    let (added, removed) = (
        count('+', snapshot.and_then(|it| it.additions), c.added),
        count('-', snapshot.and_then(|it| it.deletions), c.removed),
    );
    let (thread, url) = (target.clone(), link.url.clone());
    let label = snapshot.map_or_else(|| format!("#{}", link.number), |it| it.title.clone());
    row()
        .key(link.url.clone())
        .w_full()
        .h(24.0)
        .px(4.0)
        .gap(6.0)
        .items_center()
        .radius(4.0)
        .hover_fill(c.row_highlight)
        .role("link")
        .label(label)
        .focusable(true)
        .press_on_return()
        .on_press(move |app: &mut App, tx: &mut Tx| {
            actions::open_pull_request(app, tx, &thread, &url);
        })
        .child(icon(glyph, 12.0).color(color))
        .child(number)
        .children(title)
        .children(added)
        .children(removed)
}
