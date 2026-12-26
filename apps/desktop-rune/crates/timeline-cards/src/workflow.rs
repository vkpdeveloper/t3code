//! The first message of a provider workflow is its script. Its progress lives on the parent.

use rune::{Cx, El, Tx, col, row, text};
use t3_core::intent::{OpenPanel, Panel};
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_store::{Item, ItemBody, Status, Store, Subagent, ThreadDetail, UserMessage};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font, icon, status_dot};

use crate::line::{self, Line};
use crate::{clock, overview, state, subagent};

pub(crate) fn opening(
    app: &App,
    cx: &mut Cx<App>,
    thread: &ThreadRef,
    detail: &ThreadDetail,
    item: &Item,
    message: &UserMessage,
) -> Option<El> {
    if message.workflow_script == Some(false)
        || detail.items().find(|it| matches!(it.body, ItemBody::UserMessage(_)))?.id != item.id
    {
        return None;
    }
    let parent = ThreadRef {
        environment: thread.environment.clone(),
        thread: detail.thread.lineage.parent_thread_id.clone()?,
    };
    let record = app.get::<Store>().detail(&parent).and_then(|detail| {
        detail.subagents.iter().find(|agent| agent.child_thread_id.as_ref() == Some(&thread.thread))
    });
    let workflow = record.and_then(|it| it.workflow.as_ref());
    if workflow.is_none()
        && !message.workflow_script.unwrap_or_else(|| starts_with_meta(&message.text))
    {
        return None;
    }
    let key = format!("workflow-{}-{}", thread.thread, item.id);
    let description = record.and_then(|it| it.title.as_deref());
    let name = workflow.and_then(|it| it.name.as_deref());
    let title = name.or(description).map(str::to_owned).unwrap_or_else(|| t(app, "Workflow", &[]));
    let c = &app.colors;
    let heading = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text(t(app, "Workflow started", &[])).font(font::TINY_MEDIUM).color(c.text_muted))
        .child(text(title.clone()).font(font::BODY_MEDIUM).color(c.text).truncate())
        .children(
            description
                .filter(|it| *it != title)
                .map(|words| text(words.to_owned()).font(font::SMALL).color(c.text_muted).wrap()),
        );
    let phases = record
        .zip(workflow)
        .map(|(record, workflow)| overview::phases(record, workflow))
        .unwrap_or_default();
    let header = row()
        .w_full()
        .items_start()
        .gap(8.0)
        .child(icon(Icon::Workflow, 15.0).color(c.text_muted))
        .child(heading)
        .children(progress(app, &phases));
    let origin = detail
        .thread
        .workflow_run
        .as_ref()
        .or_else(|| app.get::<Store>().thread(&parent)?.workflow_run.as_ref());
    let header = if let Some(origin) = origin
        && let Some(environment) = origin["environmentId"].as_str()
        && let Some(run) = origin["runId"].as_str()
        && !run.is_empty()
        && !environment.is_empty()
    {
        let thread = thread.clone();
        let panel = Panel::WorkflowRun { environment: environment.into(), run: run.into() };
        let go = Button::icon(Icon::ArrowUpRight, t(app, "Open run", &[]))
            .key(format!("{key}-run"))
            .size(ButtonSize::Sm)
            .on_press(move |app, tx| {
                app.emit(tx, OpenPanel { thread: thread.clone(), panel: panel.clone() })
            });
        header.child(go.build(app))
    } else {
        header
    };
    let opened = parent.clone();
    let mut body = col()
        .key(key.clone())
        .w_full()
        .gap(8.0)
        .on_mount(move |app: &mut App, _: &mut Tx| t3_store::open_thread(app, &opened))
        .on_unmount(move |app: &mut App, _: &mut Tx| t3_store::close_thread(app, &parent))
        .child(header);
    if let Some(record) = record {
        for phase in phases {
            let mut section = col().w_full().px(6.0);
            if let Some(title) = phase.title {
                let count = format!("{}/{}", phase.settled(), phase.members.len());
                section = section.child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(
                            text(title.to_owned())
                                .font(font::SMALL_MEDIUM)
                                .color(c.text_muted)
                                .truncate()
                                .shrink(),
                        )
                        .child(line::note(app, count)),
                );
            }
            body = body.child(
                section.children(phase.members.iter().map(|it| member(app, thread, record, it))),
            );
        }
    }
    let marks = t3_thread_find::marks(app, thread, &item.id);
    let script = message.text.trim_end();
    let long = script.lines().nth(13).is_some();
    let folded = long && marks.is_none() && !state::is_open(app, &key, false);
    let fence = "`".repeat(script.split(|c| c != '`').map(str::len).max().unwrap_or(0).max(2) + 1);
    let markdown = format!("{fence}javascript\n{script}\n{fence}");
    let code = t3_markdown::searched(app, cx, &key, &markdown, false, Some(thread), marks.as_ref());
    let frame = col().w_full().child(code);
    body =
        body.child(if folded { frame.max_h(176.0).clip_fade(0.0, 0.0, 0.0, 28.0) } else { frame });
    if long && marks.is_none() {
        let label = if folded { "Show full script" } else { "Show less" };
        let toggle = Button::new(t(app, label, &[]))
            .key(format!("{key}-fold"))
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .expanded(!folded)
            .on_press(move |app, tx| state::set_open(app, tx, &key, folded));
        body = body.child(row().child(toggle.build(app)));
    }
    Some(body)
}

fn progress(app: &App, phases: &[overview::Phase]) -> Option<El> {
    let (mut working, mut done, mut failed, mut stopped) = (0usize, 0usize, 0usize, 0usize);
    for member in phases.iter().flat_map(|phase| &phase.members) {
        match member.status {
            Status::Completed => done += 1,
            Status::Failed => failed += 1,
            status if status.is_terminal() => stopped += 1,
            _ => working += 1,
        }
    }
    let total = working + done + failed + stopped;
    if total == 0 {
        return None;
    }
    let parts = [
        (total, if total == 1 { "{count} agent" } else { "{count} agents" }),
        (working, "{count} working"),
        (done, "{count} done"),
        (failed, "{count} failed"),
        (stopped, "{count} stopped"),
    ];
    let words: Vec<_> = parts
        .into_iter()
        .filter(|(n, _)| *n != 0)
        .map(|(n, label)| t(app, label, &[("count", n.into())]))
        .collect();
    Some(text(words.join(" · ")).font(font::TINY).color(app.colors.text_muted).wrap().shrink())
}

fn member(app: &App, thread: &ThreadRef, record: &Subagent, member: &overview::Member) -> El {
    let agent = member.agent;
    let c = &app.colors;
    let child = agent
        .child_thread_id
        .clone()
        .map(|id| ThreadRef { environment: thread.environment.clone(), thread: id });
    let info = child.as_ref().and_then(|child| app.get::<Store>().thread(child)).map(|it| &**it);
    let shown = overview::AgentStatus::of(info, member.status);
    let color = match member.status {
        _ if shown.needs_user() => c.attention,
        Status::Completed => c.success,
        Status::Failed => c.error,
        Status::Running => c.link,
        _ => c.text_faint,
    };
    let key = format!("workflow-{}-{}", record.id, agent.index);
    let status = subagent::status_label(app, shown);
    let elapsed =
        clock::elapsed(app, member.started, member.ended, member.status.is_active(), true);
    let mut line = Line::new(
        key,
        status_dot(color, 7.0),
        line::words(app, agent.label.clone()),
        format!("{}, {status}", agent.label),
    )
    .end(line::note(app, status).color(color))
    .end_opt(elapsed.map(|time| line::note(app, time)));
    if let Some(result) = agent.result.as_deref().filter(|s| !s.is_empty()) {
        line = line.below(
            text(result.to_owned()).font(font::SMALL).color(c.text_muted).truncate().help(result),
        );
    }
    if let Some(child) = child {
        line = line
            .end(line::mark(app, Icon::ChevronRight))
            .on_press(move |app, tx| crate::lifecycle::open_beside(app, tx, &child));
    }
    line.build(app)
}

fn starts_with_meta(mut script: &str) -> bool {
    loop {
        script = script.trim_start();
        if let Some(line) = script.strip_prefix("//") {
            script =
                line.split_once(['\r', '\n', '\u{2028}', '\u{2029}']).map_or("", |(_, rest)| rest);
        } else if let Some(block) = script.strip_prefix("/*") {
            script = block.split_once("*/").map_or("", |(_, rest)| rest);
        } else {
            break;
        }
    }
    let mut words = script.split_whitespace();
    words.next() == Some("export")
        && words.next() == Some("const")
        && words.next().is_some_and(|word| word.split(['=', ':']).next() == Some("meta"))
}
