//! What a row says about an agent: how it stands, how long it has worked, and for a workflow the
//! agents inside it.

use rune::{Color, El, Tx, col, row, text};
use t3_core::{App, ThreadRef, intent};
use t3_prefs::client::{self, SideThreadTarget};
use t3_prefs::server::model_name;
use t3_prefs::{now_ms, t, t_in, tr};
use t3_store::{Id, Status, Subagent, Workflow, WorkflowAgent};
use t3_ui::{
    ButtonKind, Icon, Placement, agent_icon, disclosure_chevron, font, hover_card, icon, motion,
};

use crate::row::{action, line, name, pressable};
use crate::state::{fold, is_unfolded, set_unfolded};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Timing {
    pub status: Status,
    pub started: Option<i64>,
    pub completed: Option<i64>,
}

impl Timing {
    pub fn of(agent: &Subagent) -> Self {
        Self {
            status: agent.display_status(),
            started: agent.started_at.map(|at| at.0),
            completed: agent.completed_at.map(|at| at.0),
        }
    }

    fn of_member(agent: &WorkflowAgent) -> Self {
        let status = if agent.stopped == Some(true) { Status::Cancelled } else { agent.state };
        Self { status, started: agent.started_at, completed: agent.completed_at }
    }

    /// None before it starts, and for one that ended without saying when.
    pub fn elapsed(&self, now: i64) -> Option<i64> {
        let end = if self.status.is_active() { now } else { self.completed? };
        Some((end - self.started?).max(0))
    }

    /// When the words for [`Timing::elapsed`] change next.
    pub fn next_tick(&self, now: i64) -> Option<i64> {
        let elapsed = self.elapsed(now).filter(|_| self.status.is_active())?;
        let step = if elapsed < 60_000 { 1_000 } else { 60_000 };
        Some(now + step - elapsed % step)
    }
}

pub(crate) fn has_failed(status: Status) -> bool {
    status == Status::Failed
}

pub(crate) fn status_label(app: &App, status: &str) -> String {
    let label = match status {
        "preparing" | "starting" => "Starting",
        "running" => "Running",
        "pending" | "queued" => "Queued",
        "waiting" => "Waiting",
        "completed" => "Done",
        "failed" => "Failed",
        "cancelled" | "interrupted" => "Stopped",
        "rolled_back" => "Reverted",
        "resolved_native" => "Resolved (native)",
        "resolved_portable" => "Resolved (portable)",
        "consumed" => "Consumed",
        "superseded" => "Superseded",
        "idle" => "Idle",
        _ => "Unknown",
    };
    t_in(app, "agent status", label, &[])
}

/// The time it took, or its state in words when that says more.
pub(crate) fn trailing(app: &App, timing: &Timing) -> (String, Color) {
    let c = &app.colors;
    let is_parked = timing.status == Status::Waiting;
    match timing.elapsed(now_ms()).filter(|_| !has_failed(timing.status) && !is_parked) {
        Some(elapsed) => (tr(app).working(elapsed), c.text_muted),
        None => {
            let color = if has_failed(timing.status) { c.error } else { c.text_muted };
            (status_label(app, timing.status.as_str()), color)
        }
    }
}

/// Agents that share a title and pass each other names like `/root/find_usages`.
pub(crate) fn display_title(title: &str) -> String {
    let prefix = "subagent:";
    let has_prefix = title.get(..prefix.len()).is_some_and(|it| it.eq_ignore_ascii_case(prefix));
    let title = if has_prefix { title[prefix.len()..].trim_start() } else { title };
    let Some(path) = title.strip_prefix("/root/") else { return title.to_owned() };
    let last = path.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
    let words = last.split(|c: char| c == '_' || c.is_whitespace()).filter(|word| !word.is_empty());
    let words: Vec<String> = words
        .map(|word| {
            let mut letters = word.chars();
            let first = letters.next().map(|it| it.to_uppercase().to_string());
            first.unwrap_or_default() + letters.as_str()
        })
        .collect();
    if words.is_empty() { title.to_owned() } else { words.join(" ") }
}

/// Opens an agent beside the thread or in its place, as the setting says; the platform's modifier
/// picks the other.
pub(crate) fn open_beside(app: &mut App, tx: &mut Tx, owner: &ThreadRef, child: &Id) {
    let child = ThreadRef { environment: owner.environment.clone(), thread: child.clone() };
    let other = if cfg!(target_os = "macos") { tx.mods().cmd } else { tx.mods().ctrl };
    let usual = client::settings(app).side_thread_open_target == SideThreadTarget::Main;
    if other != usual {
        app.emit(tx, intent::Navigate(t3_core::Route::Thread(child)));
        return;
    }
    let panel = intent::Panel::Subagent(child);
    app.emit(tx, intent::OpenPanel { thread: owner.clone(), panel });
}

pub(crate) struct About {
    pub title: String,
    pub driver: String,
    pub model: Option<String>,
    pub timing: Timing,
    /// The last thing it said or did.
    pub preview: Option<String>,
}

/// Puts the card with an agent's model, time and last words behind its row.
pub(crate) fn with_card(app: &App, key: &str, row: El, about: &About) -> El {
    hover_card(app, key, row, Placement::LeftStart, || card(app, about))
}

fn card(app: &App, about: &About) -> El {
    let c = &app.colors;
    let small = |words: String, color| text(words).font(font::SMALL).color(color);
    let status = about.timing.status;
    let (glyph, color) = match status {
        Status::Completed => (Icon::Check, c.success),
        Status::Failed => (Icon::CircleX, c.error),
        status if status.is_active() => (Icon::CircleDashed, c.accent),
        _ => (Icon::CircleDashed, c.text_muted),
    };
    let took = about.timing.elapsed(now_ms()).map(|it| small(tr(app).duration(it), c.text_muted));
    let model = about.model.clone().map(|model| {
        row()
            .gap(8.0)
            .items_center()
            .child(agent_icon(app, &about.driver, 12.0))
            .child(small(model, c.text_prose).truncate().min_w(0.0).shrink())
    });
    let preview = about.preview.as_deref().map(str::trim).filter(|it| !it.is_empty());
    let preview = preview.map(|it| small(it.to_owned(), c.text_muted).wrap().max_lines(4));
    let standing = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(icon(glyph, 12.0).color(color))
        .child(small(status_label(app, status.as_str()), color))
        .child(rune::el().grow(1.0))
        .children(took);
    col()
        .w(260.0)
        .gap(8.0)
        .child(
            text(about.title.clone())
                .font(font::ROW_MEDIUM)
                .color(c.text_strong)
                .wrap()
                .max_lines(3),
        )
        .children(model)
        .child(standing)
        .children(preview)
}

/// A row's end: `words`, giving way on hover to the button that stops what runs.
pub(crate) fn end(key: &str, words: String, color: Color, stop: Option<El>) -> El {
    let words = text(words).font(font::TINY.features("'tnum' 1")).color(color);
    let Some(stop) = stop else { return words };
    let key = format!("{key}-end");
    row()
        .key(key.clone())
        .h(24.0)
        .min_w(24.0)
        .items_center()
        .justify_end()
        .child(words.group_opacity(1.0, 0.0))
        .child(motion::reveal_on_hover(row().h(24.0).items_center().child(stop), key).pin(
            None,
            Some(0.0),
            Some(0.0),
            None,
        ))
}

pub(crate) fn stop_button(
    app: &App,
    key: String,
    label: String,
    tip: String,
    busy: bool,
    press: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    action(key, Icon::Square, label)
        .kind(ButtonKind::GhostDanger)
        .tooltip(tip)
        .tooltip_side(rune::Side::Left)
        .busy(busy)
        .on_press(press)
        .build(app)
}

pub(crate) struct Phase<'a> {
    index: u32,
    title: String,
    members: Vec<&'a WorkflowAgent>,
}

impl Phase<'_> {
    /// An idle member can still be asked for more, so its phase is not over.
    fn is_running(&self) -> bool {
        let is_live = |status: Status| status.is_active() || status == Status::Idle;
        self.members.iter().any(|member| is_live(Timing::of_member(member).status))
    }

    fn settled(&self) -> usize {
        let done = |it: &&&WorkflowAgent| Timing::of_member(it).status.is_terminal();
        self.members.iter().filter(done).count()
    }

    fn timing(&self) -> Timing {
        let started = self.members.iter().filter_map(|it| it.started_at).min();
        let completed = self.members.iter().filter_map(|it| it.completed_at).max();
        let status = if self.is_running() { Status::Running } else { Status::Completed };
        Timing { status, started, completed }
    }
}

/// The phases that have agents, in order, and the agents that belong to none. The declared plan
/// lags behind the agents, so both name phases, and the plan's name wins.
pub(crate) fn phases(workflow: &Workflow) -> (Vec<Phase<'_>>, Vec<&WorkflowAgent>) {
    let mut phases: Vec<Phase> = Vec::new();
    let mut loose = Vec::new();
    for agent in &workflow.agents {
        let Some(index) = agent.phase_index else {
            loose.push(agent);
            continue;
        };
        let planned = workflow.phases.iter().find(|phase| phase.index == index);
        let title = planned.map(|phase| &phase.title).or(agent.phase_title.as_ref());
        let title = title.cloned().unwrap_or_default();
        match phases.iter_mut().find(|phase| phase.index == index) {
            Some(phase) => {
                if phase.title.is_empty() {
                    phase.title = title;
                }
                phase.members.push(agent);
            }
            None => phases.push(Phase { index, title, members: vec![agent] }),
        }
    }
    phases.sort_by_key(|phase| phase.index);
    phases.iter_mut().for_each(|phase| phase.members.sort_by_key(|agent| agent.index));
    loose.sort_by_key(|agent| agent.index);
    (phases, loose)
}

/// The times that run while a workflow's row is open.
pub(crate) fn running_members(workflow: &Workflow) -> impl Iterator<Item = Timing> + '_ {
    workflow.agents.iter().map(Timing::of_member).filter(|timing| timing.status.is_active())
}

pub(crate) fn workflow_fold(thread: &ThreadRef, subagent: &str) -> String {
    fold(thread, &format!("workflow-{subagent}"))
}

/// What unfolds under a workflow's row.
pub(crate) fn workflow_body(
    app: &App,
    thread: &ThreadRef,
    agent: &Subagent,
    workflow: &Workflow,
) -> El {
    let c = &app.colors;
    let (phases, loose) = phases(workflow);
    let is_empty = phases.is_empty() && loose.is_empty();
    let sections = phases.iter().map(|phase| phase_section(app, thread, agent, phase));
    let loose = loose.iter().map(|member| member_row(app, thread, agent, member));
    let none = text(t(app, "No agents yet", &[])).font(font::TINY).color(c.text_faint);
    col()
        .w_full()
        .pl(26.0)
        .children(sections)
        .children(loose)
        .children(is_empty.then(|| row().px(10.0).py(6.0).child(none)))
}

fn phase_section(app: &App, thread: &ThreadRef, agent: &Subagent, phase: &Phase) -> El {
    let c = &app.colors;
    let title = if phase.title.is_empty() {
        t3_prefs::t!(app, "Phase {number}", number = i64::from(phase.index) + 1)
    } else {
        phase.title.clone()
    };
    let fold = fold(thread, &format!("workflow-{}-{}", agent.id, phase.index));
    let default = phase.is_running();
    let open = is_unfolded(app, &fold, default);
    let failed = phase.members.iter().any(|it| has_failed(Timing::of_member(it).status));
    let failed = (failed && !default).then(|| {
        let label = t_in(app, "workflow phase status", "Failed", &[]);
        text(label).font(font::TINY).color(c.error)
    });
    let count = t3_prefs::t!(
        app,
        "{count, plural, one {{settled}/{count} agent} other {{settled}/{count} agents}}",
        count = phase.members.len() as i64,
        settled = phase.settled() as i64
    );
    let took = phase.timing().elapsed(now_ms()).map(|it| tr(app).working(it));
    let tiny =
        |words: String| text(words).font(font::TINY.features("'tnum' 1")).color(c.text_muted);
    let color = if default { c.text_prose } else { c.text_muted };
    let head = line(format!("phase-{}-{}", agent.id, phase.index))
        .expanded(open)
        .child(name(app, title.clone()).font(font::SMALL_MEDIUM).color(color))
        .children(failed)
        .child(tiny(count))
        .children(took.map(tiny))
        .child(disclosure_chevron(app, open, 12.0));
    let head = pressable(app, head, title, {
        let fold = fold.clone();
        move |app: &mut App, tx: &mut Tx| set_unfolded(app, tx, &fold, !open, default)
    });
    let members = phase.members.iter().map(|member| member_row(app, thread, agent, member));
    let members = col().w_full().children(members);
    col().w_full().child(head).child(motion::expand(format!("{fold}-body"), open, members))
}

fn member_row(app: &App, thread: &ThreadRef, agent: &Subagent, member: &WorkflowAgent) -> El {
    let key = format!("member-{}-{}", agent.id, member.index);
    let timing = Timing::of_member(member);
    let (words, color) = if member.cached == Some(true) {
        let context = "workflow agent whose answer was reused from an earlier run";
        (t_in(app, context, "Cached", &[]), app.colors.text_muted)
    } else {
        trailing(app, &timing)
    };
    let about = About {
        title: member.label.clone(),
        driver: agent.driver.to_string(),
        model: member
            .model
            .as_ref()
            .map(|model| model_name(app, &thread.environment, &agent.provider_instance_id, model)),
        timing,
        preview: member.result.clone(),
    };
    let row = line(key.clone())
        .child(agent_icon(app, &agent.driver, 16.0))
        .child(name(app, member.label.clone()))
        .child(end(&key, words, color, None));
    let row = match member.child_thread_id.clone() {
        Some(child) => {
            let owner = thread.clone();
            let label = t3_prefs::t!(app, "Open {title} chat", title = member.label.clone());
            pressable(app, row, label, move |app: &mut App, tx: &mut Tx| {
                open_beside(app, tx, &owner, &child);
            })
        }
        None => row,
    };
    with_card(app, &key, row, &about)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn titles_drop_what_only_the_agent_needs() {
        assert_eq!(display_title("Subagent: Find usages"), "Find usages");
        assert_eq!(display_title("/root/plan/find_usages"), "Find Usages");
        assert_eq!(display_title("Fix /root/x"), "Fix /root/x");
    }

    #[test]
    fn a_running_time_ticks_by_the_second_then_by_the_minute() {
        let timing = Timing { status: Status::Running, started: Some(0), completed: None };
        assert_eq!(timing.next_tick(1_250), Some(2_000));
        assert_eq!(timing.next_tick(61_000), Some(120_000));
        let done = Timing { status: Status::Completed, completed: Some(5_000), ..timing };
        assert_eq!((done.elapsed(9_000), done.next_tick(9_000)), (Some(5_000), None));
    }

    #[test]
    fn phases_come_from_the_plan_and_from_the_agents() {
        let agent = |index: u32, phase: Option<u32>, state: &str| {
            json!({ "index": index, "label": "a", "state": state, "phaseIndex": phase,
                    "phaseTitle": "Guess" })
        };
        let workflow: Workflow = serde_json::from_value(json!({
            "phases": [{ "index": 1, "title": "Check" }, { "index": 2, "title": "Not begun" }],
            "agents": [agent(2, Some(1), "running"), agent(1, Some(0), "completed"),
                       agent(0, None, "completed")],
        }))
        .expect("a workflow");
        let (phases, loose) = phases(&workflow);
        let titles: Vec<_> = phases.iter().map(|it| (&*it.title, it.is_running())).collect();
        assert_eq!(titles, [("Guess", false), ("Check", true)]);
        assert_eq!(loose.len(), 1);
    }
}
