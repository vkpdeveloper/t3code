//! The threads around this one: where it came from, the agents it runs and its side chats.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::sync::Arc;

use rune::{El, ScrollFade, ScrollSpec, Tx, col, text};
use t3_core::{App, ThreadRef};
use t3_prefs::{t, t_in};
use t3_store::{
    Id, RelatedKind, Relationship, Run, Status, Store, Subagent, Thread, ThreadDetail,
    detach_session,
};
use t3_ui::{Icon, MenuItem, Toast, disclosure_chevron, font, menu, motion, toast};

use crate::items;
use crate::lineage_row::{delegated_row, remote_row, row_of};
use crate::row::{action, line, mark, name, note, pressable, section};
use crate::state::{
    begin, finish, fold, is_busy, is_unfolded, set_shown, set_unfolded, shown, state,
};
use crate::subagents::{Timing, display_title, has_failed, running_members, workflow_fold};

const FIRST: usize = 6;
const PAGE: usize = 12;
/// How tall a long list gets before it scrolls, and how tall with an open workflow in it.
const LIST: f32 = 216.0;
const LIST_WITH_WORKFLOW: f32 = 448.0;
const DETACH: &str = "detach-session";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The agent that started this thread.
    ParentAgent,
    /// The conversation this one was forked from.
    ForkedFrom,
    Fork,
    SideChat,
    Subagent,
    Transfer,
}

impl Kind {
    fn is_parent(self) -> bool {
        matches!(self, Self::ParentAgent | Self::ForkedFrom)
    }
}

pub(crate) struct Relation<'a> {
    pub id: Id,
    pub kind: Kind,
    /// Absent for threads the sidebar leaves out, such as idle subagents.
    pub thread: Option<&'a Arc<Thread>>,
    pub agent: Option<&'a Subagent>,
}

impl Relation<'_> {
    pub fn timing(&self) -> Option<Timing> {
        let agent = self.agent?;
        let timing = Timing::of(agent);
        // A message to a finished agent starts it again before its record here says so.
        let again = self.thread.filter(|it| !timing.status.is_active() && it.is_working());
        Some(again.map_or(timing, |thread| Timing {
            status: thread.activity().unwrap_or(Status::Running),
            started: thread.working_since().map(|at| at.0),
            completed: None,
        }))
    }

    pub fn status(&self) -> Status {
        let of_thread = || self.thread.and_then(|thread| thread.activity()).unwrap_or(Status::Idle);
        self.timing().map_or_else(of_thread, |timing| timing.status)
    }

    /// Its work ended. One that waits to be asked again counts as running.
    fn is_finished(&self) -> bool {
        let status = self.status();
        status.is_terminal() || status == Status::Idle
    }
}

/// Of the tasks one thread was given, the one to show: what runs, else the newest.
fn is_newer(next: &Subagent, known: &Subagent) -> bool {
    let runs = |it: &Subagent| it.status.is_active() && it.status != Status::Pending;
    let at = |it: &Subagent| it.started_at.unwrap_or(it.updated_at).0;
    (runs(next), at(next)) >= (runs(known), at(known))
}

fn latest_for<'a>(
    agents: &'a [Subagent],
    is_same: impl Fn(&Subagent) -> bool,
) -> Option<&'a Subagent> {
    let own = agents.iter().filter(|agent| is_same(agent));
    own.fold(None, |known, next| match known {
        Some(known) if !is_newer(next, known) => Some(known),
        _ => Some(next),
    })
}

fn relations<'a>(app: &'a App, thread: &ThreadRef) -> Vec<Relation<'a>> {
    let store = app.get::<Store>();
    let detail = store.detail(thread);
    let agents = detail.map_or(&[][..], |detail| &detail.subagents);
    let mut found: Vec<(Id, Kind)> = Vec::new();
    let mut add = |id: &Id, kind| {
        if *id != thread.thread && found.iter().all(|(known, _)| known != id) {
            found.push((id.clone(), kind));
        }
    };
    let related = detail.map(ThreadDetail::related).unwrap_or_default();
    for parent in &related {
        match parent.kind {
            RelatedKind::ForkedFrom => add(&parent.thread, Kind::ForkedFrom),
            RelatedKind::ParentAgent => add(&parent.thread, Kind::ParentAgent),
            _ => {}
        }
    }
    // Until its detail arrives, the row knows the parent.
    if let Some(record) = store.thread(thread)
        && let Some(parent) = &record.lineage.parent_thread_id
    {
        let is_agent = record.lineage.relationship_to_parent == Some(Relationship::Subagent);
        add(parent, if is_agent { Kind::ParentAgent } else { Kind::ForkedFrom });
    }
    for child in store.children(thread) {
        let is_agent = child.lineage.relationship_to_parent == Some(Relationship::Subagent);
        add(
            &child.id,
            match child.lineage.side_chat {
                true => Kind::SideChat,
                false if is_agent => Kind::Subagent,
                false => Kind::Fork,
            },
        );
    }
    for other in &related {
        match other.kind {
            RelatedKind::Subagent => add(&other.thread, Kind::Subagent),
            RelatedKind::Transfer => add(&other.thread, Kind::Transfer),
            _ => {}
        }
    }
    let target = detail.and_then(ThreadDetail::merge_target);
    let relation = |(id, kind): (Id, Kind)| {
        let environment = thread.environment.clone();
        let shell = store.thread(&ThreadRef { environment, thread: id.clone() });
        let is_child = kind == Kind::Subagent;
        let agent = latest_for(agents, |it| is_child && it.child_thread_id.as_ref() == Some(&id));
        Relation { id, kind, thread: shell, agent }
    };
    let mut relations: Vec<_> = found.into_iter().map(relation).collect();
    relations.sort_by_key(|it| {
        let rank = match it.kind {
            kind if kind.is_parent() => 0,
            _ if Some(&it.id) == target => 1,
            _ => 2,
        };
        let created = it.thread.map(|thread| thread.created_at);
        (rank, created.is_none(), Reverse(created), it.id.clone())
    });
    relations
}

/// Tasks given to agents on other machines, one row for each thread there.
fn remote_agents<'a>(app: &'a App, thread: &ThreadRef) -> Vec<&'a Subagent> {
    let Some(detail) = app.get::<Store>().detail(thread) else { return Vec::new() };
    let mut seen = HashSet::new();
    let mut agents = Vec::new();
    for agent in &detail.subagents {
        let Some(child) = &agent.remote_child else { continue };
        if !seen.insert((&child.environment_id, &child.thread_id)) {
            continue;
        }
        agents.extend(latest_for(&detail.subagents, |other| {
            other.remote_child.as_ref().is_some_and(|it| {
                (&it.environment_id, &it.thread_id) == (&child.environment_id, &child.thread_id)
            })
        }));
    }
    agents
}

pub(crate) fn title_of(app: &App, relation: &Relation) -> Option<String> {
    let workflow = relation.agent.and_then(|agent| agent.workflow.as_ref()?.name.clone());
    let looked_up = || state(app).live.titles.get(&*relation.id).cloned();
    let known = || relation.thread.map(|thread| thread.title.clone());
    let given = || relation.agent.and_then(|agent| agent.title.clone());
    let title = workflow.or_else(looked_up).or_else(known).or_else(given)?;
    Some(if relation.kind == Kind::Subagent { display_title(&title) } else { title })
}

/// The related threads whose names only the server has.
pub(crate) fn unnamed(app: &App, thread: &ThreadRef) -> Vec<Id> {
    let has_no_name =
        |it: &Relation| it.thread.is_none() && it.agent.is_none_or(|agent| agent.title.is_none());
    relations(app, thread).into_iter().filter(has_no_name).map(|it| it.id).collect()
}

/// When a time on the card changes next.
pub(crate) fn next_tick(app: &App, thread: &ThreadRef, now: i64) -> Option<i64> {
    if !items::shows(app, "lineage") {
        return None;
    }
    let mut timings = Vec::new();
    for relation in relations(app, thread) {
        timings.extend(relation.timing());
        let Some(agent) = relation.agent else { continue };
        if let Some(workflow) = &agent.workflow
            && is_unfolded(app, &workflow_fold(thread, &agent.id), false)
        {
            timings.extend(running_members(workflow));
        }
    }
    timings.extend(remote_agents(app, thread).into_iter().map(Timing::of));
    timings.iter().filter_map(|timing| timing.next_tick(now)).min()
}

/// A fork is merged from its last finished run, unless newer work is under way.
pub(crate) fn run_to_merge(detail: &ThreadDetail) -> Option<&Run> {
    let is_done = |run: &&Run| matches!(run.status, Status::Waiting | Status::Completed);
    let last = detail.runs.iter().filter(is_done).max_by_key(|it| it.ordinal)?;
    let is_busy = |status| matches!(status, Status::Preparing | Status::Starting | Status::Running);
    let is_blocked = detail.runs.iter().any(|it| it.ordinal > last.ordinal && is_busy(it.status));
    (!is_blocked).then_some(last)
}

/// The provider process that serves the thread, while it is up.
fn live_session(detail: &ThreadDetail) -> Option<Id> {
    let is_up = |status: &str| !matches!(status, "stopped" | "error");
    let own = |id: &Id| detail.provider_threads.iter().find(|it| it.id == *id);
    let active = detail.active_run().and_then(|run| run.provider_thread_id.as_ref());
    let active = active.or(detail.thread.active_provider_thread_id.as_ref()).and_then(own);
    let attached = || {
        detail.provider_threads.iter().find(|it| {
            it.app_thread_id.as_ref() == Some(&detail.thread.id) && it.provider_session_id.is_some()
        })
    };
    let session = active.or_else(attached).and_then(|it| it.provider_session_id.as_ref());
    let found = match session {
        Some(id) => detail.provider_sessions.iter().find(|session| session.id == *id),
        None => detail.provider_sessions.iter().rev().find(|session| is_up(&session.status)),
    }?;
    is_up(&found.status).then(|| found.id.clone())
}

pub(crate) fn sections(app: &App, thread: &ThreadRef) -> Vec<El> {
    let c = &app.colors;
    let mut related = Vec::new();
    let mut active = Vec::new();
    let mut previous = Vec::new();
    let mut side_chats = Vec::new();
    for relation in relations(app, thread) {
        match relation.kind {
            Kind::SideChat => side_chats.push(relation),
            Kind::Subagent if relation.is_finished() => previous.push(relation),
            Kind::Subagent => active.push(relation),
            _ => related.push(relation),
        }
    }
    let (remote_previous, remote_active): (Vec<_>, Vec<_>) = remote_agents(app, thread)
        .into_iter()
        .partition(|agent| agent.status.is_terminal() || agent.status == Status::Idle);
    let store = app.get::<Store>();
    let detail = store.detail(thread);
    let session = detail.and_then(live_session);
    let delegated = store.thread(thread).and_then(|it| it.delegated_from.as_ref());
    let is_running = |it: &&Relation| it.status() == Status::Running;
    let is_loose = |it: &&Subagent| {
        it.child_thread_id.is_none() && it.remote_child.is_none() && it.status == Status::Running
    };
    let running = active.iter().filter(is_running).count()
        + remote_active.iter().filter(|agent| agent.status == Status::Running).count()
        + detail.map_or(0, |detail| detail.subagents.iter().filter(is_loose).count());

    let mut sections = Vec::new();
    let previous_count = previous.len() + remote_previous.len();
    let has_rows = !related.is_empty()
        || !active.is_empty()
        || !remote_active.is_empty()
        || previous_count > 0
        || running > 0
        || delegated.is_some()
        || (session.is_some() && !side_chats.is_empty());
    if items::shows(app, "lineage") && has_rows {
        let title = if running > 0 {
            t3_prefs::t!(app, "Lineage · {n} running", n = running as i64)
        } else {
            t_in(app, "thread details section: parent and child agents", "Lineage", &[])
        };
        let failed = previous.iter().filter(|it| has_failed(it.status())).count()
            + remote_previous.iter().filter(|it| has_failed(it.status)).count();
        let height = |agents: &[Relation]| {
            let mut agents = agents.iter().filter_map(|it| it.agent);
            let is_open = |agent: &Subagent| {
                agent.workflow.is_some()
                    && is_unfolded(app, &workflow_fold(thread, &agent.id), false)
            };
            if agents.any(is_open) { LIST_WITH_WORKFLOW } else { LIST }
        };
        let mut body: Vec<El> = Vec::new();
        body.extend(delegated.and_then(|from| delegated_row(app, from)));
        let rows = related.iter().filter_map(|it| row_of(app, thread, it)).collect();
        body.extend(list(app, thread, "related", LIST, rows));
        let rows = active.iter().filter_map(|it| row_of(app, thread, it));
        let rows = rows.chain(remote_active.iter().map(|it| remote_row(app, it))).collect();
        body.extend(list(app, thread, "active", height(&active), rows));
        if previous_count > 0 {
            let name_of_fold = fold(thread, "previousAgents");
            let open = is_unfolded(app, &name_of_fold, false);
            let label = t(app, "Previous agents", &[]);
            let failed = (failed > 0)
                .then(|| note(t3_prefs::t!(app, "{n} failed", n = failed as i64), c.error));
            let count = (!open).then(|| {
                note(previous_count.to_string(), c.text_muted).key("previous-agents-count")
            });
            let head = line("previous-agents")
                .expanded(open)
                .child(mark(app, Icon::Bot))
                .child(name(app, label.clone()))
                .children(failed)
                .children(count)
                .child(disclosure_chevron(app, open, 14.0));
            body.push(pressable(app, head, label, move |app: &mut App, tx: &mut Tx| {
                set_unfolded(app, tx, &name_of_fold, !open, false);
            }));
            let rows = previous.iter().filter_map(|it| row_of(app, thread, it));
            let rows = rows.chain(remote_previous.iter().map(|it| remote_row(app, it))).collect();
            let rows =
                col().w_full().children(list(app, thread, "previous", height(&previous), rows));
            body.push(motion::expand("previous-agents-list", open, rows));
        }
        let more = session.map(|session| more_menu(app, thread, session));
        let actions = more.into_iter().collect();
        sections.push(section(app, &title, actions, body).key("lineage-section"));
    }
    if items::shows(app, "sideChats") && !side_chats.is_empty() {
        let running = side_chats.iter().filter(is_running).count();
        let title = if running > 0 {
            t3_prefs::t!(app, "Side chats · {n} running", n = running as i64)
        } else {
            t(app, "Side chats", &[])
        };
        let rows = side_chats.iter().filter_map(|it| row_of(app, thread, it)).collect();
        let body = list(app, thread, "sideChats", LIST, rows);
        sections.push(section(app, &title, Vec::new(), body).key("side-chats-section"));
    }
    sections
}

/// A list that starts short and grows a page at a time, scrolling once it is long.
fn list(app: &App, thread: &ThreadRef, id: &str, height: f32, rows: Vec<El>) -> Vec<El> {
    if rows.is_empty() {
        return Vec::new();
    }
    let key = fold(thread, &format!("lineage-{id}"));
    let count = shown(app, &key, FIRST);
    let hidden = rows.len().saturating_sub(count);
    let is_long = rows.len() > FIRST;
    let rows = rows.into_iter().take(count);
    let rows = rows.enumerate().map(|(index, row)| motion::list_item(row, index % PAGE));
    let mut list = col()
        .key(format!("{key}-rows"))
        .w_full()
        .role("list")
        .label(t(app, "Related threads", &[]))
        .children(rows);
    if is_long {
        list = list
            .max_h(height)
            .scroll(ScrollSpec::default())
            .scroll_fade(ScrollFade::strength(16.0));
    }
    let more = (hidden > 0).then(|| {
        let words = t3_prefs::t!(app, "Show {n} more", n = hidden.min(PAGE) as i64);
        let label = text(words.clone()).font(font::ROW_MEDIUM).color(app.colors.text_muted);
        let row = line(format!("{key}-more")).child(mark(app, Icon::Plus)).child(label);
        pressable(app, row, words, move |app: &mut App, tx: &mut Tx| {
            set_shown(app, tx, &key, count + PAGE);
        })
    });
    std::iter::once(list).chain(more).collect()
}

fn more_menu(app: &App, thread: &ThreadRef, session: Id) -> El {
    let label = t(app, "More thread actions", &[]);
    let trigger =
        action("lineage-more", Icon::Ellipsis, label).busy(is_busy(app, DETACH)).build(app);
    menu(app, "thread-details-lineage", trigger, |menu| {
        let thread = thread.clone();
        let label = t(app, "Disconnect agent session", &[]);
        menu.item(MenuItem::new(label).icon(Icon::Unplug).on_select(move |app, tx| {
            if !begin(app, tx, DETACH) {
                return;
            }
            detach_session(app, tx, &thread, &session, |app, tx, done| {
                finish(app, tx, DETACH);
                if let Err(error) = done {
                    let title = t(app, "Could not disconnect agent session", &[]);
                    toast(app, tx, Toast::error(title).description(error.to_string()));
                }
            });
        }))
    })
}
