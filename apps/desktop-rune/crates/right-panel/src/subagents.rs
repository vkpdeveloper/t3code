//! Every agent a thread started, and the agents those started.

use rune::{Cx, El};
use t3_core::{App, ThreadRef};
use t3_store::{Store, Subagent, TaskKind};

/// Deeper than this is a loop in the data, not a team of agents.
const DEEPEST: usize = 8;

/// The subagents under a thread that have a conversation of their own, each after its parent.
pub fn descendants(app: &App, owner: &ThreadRef) -> Vec<(ThreadRef, usize)> {
    fn walk(store: &Store, parent: &ThreadRef, depth: usize, found: &mut Vec<(ThreadRef, usize)>) {
        for child in store.children(parent).into_iter().filter(|child| child.is_subagent()) {
            let child =
                ThreadRef { environment: parent.environment.clone(), thread: child.id.clone() };
            found.push((child.clone(), depth));
            if depth < DEEPEST {
                walk(store, &child, depth + 1, found);
            }
        }
    }
    let mut found = Vec::new();
    walk(app.get::<Store>(), owner, 0, &mut found);
    found
}

/// Ones the provider runs by itself, known only from the parent's own conversation.
fn native<'a>(app: &'a App, owner: &'a ThreadRef) -> impl Iterator<Item = &'a Subagent> {
    let store = app.get::<Store>();
    let detail = store.detail(owner).into_iter();
    detail.flat_map(|detail| &detail.subagents).filter(move |agent| {
        let child = agent.child_thread_id.clone();
        let thread =
            child.map(|thread| ThreadRef { environment: owner.environment.clone(), thread });
        thread.is_none_or(|thread| store.thread(&thread).is_none())
    })
}

pub fn is_empty(app: &App, owner: &ThreadRef) -> bool {
    let store = app.get::<Store>();
    !is_expected(app, owner)
        && !store.children(owner).iter().any(|child| child.is_subagent())
        && native(app, owner).next().is_none()
}

/// The thread's row counts subagents before their own data arrives.
fn is_expected(app: &App, owner: &ThreadRef) -> bool {
    app.get::<Store>().thread(owner).is_some_and(|thread| {
        thread.running_subagent_count.is_some_and(|count| count > 0)
            || thread.pending_background_tasks.iter().any(|task| task.kind == TaskKind::Subagent)
    })
}

pub fn panel(app: &App, cx: &mut Cx<App>, owner: &ThreadRef) -> El {
    let opened: Vec<_> = crate::tabs(app, owner)
        .into_iter()
        .flat_map(|t| &t.surfaces)
        .filter_map(|s| s.child())
        .collect();
    t3_timeline_cards::subagents_panel(app, cx, owner, &opened)
}
