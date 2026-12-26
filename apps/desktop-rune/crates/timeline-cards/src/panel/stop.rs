//! Stopping an agent from the panel, whoever runs it.

use rune::{El, Tx};
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_store::Store;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, Toast, icon, toast};

use crate::overview::{self, Agent};
use crate::state;

/// The Stop button, for agents that can be reached.
pub(super) fn button(
    app: &App,
    parent: &ThreadRef,
    agent: &Agent,
    key: &str,
    title: &str,
) -> Option<El> {
    let target = stop_target(agent)?;
    let label = match target {
        Stop::Workflow => t(app, "Stop entire workflow", &[]),
        _ => t(app, "Stop subagent {threadTitle}", &[("threadTitle", title.into())]),
    };
    let tip = match target {
        Stop::Workflow => label.clone(),
        _ => t(app, "Stop subagent", &[]),
    };
    let busy_key = format!("{key}-stop");
    let parent = parent.clone();
    let record = agent.record.map(|record| record.id.clone());
    let child = agent
        .record
        .and_then(|record| crate::subagent::thread_of(app, &parent, record))
        .or_else(|| {
            agent
                .thread_id
                .map(|id| ThreadRef { environment: parent.environment.clone(), thread: id.into() })
        });
    let square = icon(Icon::Square, 12.0).color(app.colors.error);
    let press = {
        let busy_key = busy_key.clone();
        move |app: &mut App, tx: &mut Tx| {
            stop(app, tx, &parent, &busy_key, target, record.as_deref(), child.as_ref());
        }
    };
    Some(
        Button::icon(Icon::Square, label)
            .key(busy_key.clone())
            .kind(ButtonKind::Ghost)
            .size(ButtonSize::Micro)
            .lead_el(square)
            .busy(state::is_busy(app, &busy_key))
            .tooltip(tip)
            .on_press(press)
            .build(app),
    )
}

#[derive(Clone, Copy)]
enum Stop {
    Workflow,
    Agent,
    /// An agent only its thread knows of.
    Thread,
}

fn stop_target(agent: &Agent) -> Option<Stop> {
    if let Some(record) = agent.record {
        let native = &*record.origin == "provider_native";
        if overview::plain_status(record.status).is_active() {
            if record.workflow.is_some() {
                return record.can_stop_workflow().then_some(Stop::Workflow);
            }
            if !native && record.child_thread_id.is_some() {
                return Some(Stop::Agent);
            }
            if record.can_stop_native() {
                return Some(Stop::Agent);
            }
        }
        if native {
            return None;
        }
    }
    (agent.active && agent.thread.is_some_and(|thread| !thread.is_provider_subagent()))
        .then_some(Stop::Thread)
}

fn stop(
    app: &mut App,
    tx: &mut Tx,
    parent: &ThreadRef,
    key: &str,
    target: Stop,
    record: Option<&str>,
    child: Option<&ThreadRef>,
) {
    if !state::begin(app, tx, key) {
        return;
    }
    let done = {
        let key = key.to_owned();
        move |app: &mut App, tx: &mut Tx, result: Result<(), t3_core::RpcError>| {
            state::end(app, tx, &key);
            if let Err(error) = result {
                let title = match target {
                    Stop::Workflow => t(app, "Could not stop workflow", &[]),
                    _ => t(app, "Could not stop subagent", &[]),
                };
                toast(app, tx, Toast::error(title).description(error.to_string()));
            }
        }
    };
    let known = record.and_then(|id| app.get::<Store>().detail(parent)?.subagent(id).cloned());
    match (target, known, child) {
        (Stop::Workflow, Some(known), _) => {
            t3_store::stop_workflow(app, tx, parent, &known.id, done);
        }
        (Stop::Agent, Some(known), _) => t3_store::stop_subagent(app, tx, parent, &known, done),
        (Stop::Thread, _, Some(child)) => t3_store::interrupt(app, tx, child, None, done),
        _ => state::end(app, tx, key),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use t3_store::Subagent;

    #[test]
    fn only_a_strong_task_reference_targets_an_individual_native_agent() {
        let mut agent: Subagent = serde_json::from_value(json!({
            "status": "running", "origin": "provider_native", "driver": "githubCopilot",
            "runId": "parent", "nativeTaskRef": { "nativeId": "task", "strength": "strong" }
        }))
        .unwrap();
        assert!(agent.can_stop_native());
        assert!(!agent.can_stop_workflow());
        agent.driver = "claudeAgent".into();
        assert!(agent.can_stop_native());
        agent.native_task_ref.as_mut().unwrap().strength = "weak".into();
        assert!(!agent.can_stop_native());
        assert!(agent.can_stop_workflow());
        agent.native_task_ref = None;
        assert!(!agent.can_stop_workflow());
    }
}
