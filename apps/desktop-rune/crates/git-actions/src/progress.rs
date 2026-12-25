//! How far a running action is, from the server's progress events.

use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", rename_all_fields = "camelCase")]
enum Event {
    PhaseStarted {
        label: String,
        created_branch: Option<String>,
    },
    HookStarted {
        hook_name: String,
    },
    HookOutput {
        text: String,
    },
    HookFinished {},
    ActionFinished {
        result: Outcome,
    },
    ActionFailed {
        phase: Option<String>,
        message: String,
        created_branch: Option<String>,
    },
    #[serde(other)]
    Other,
}

/// What an action did.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub(crate) struct Outcome {
    pub branch: Part,
    pub commit: Part,
    pub pr: Part,
    pub toast: Words,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub(crate) struct Part {
    pub status: String,
    pub name: Option<String>,
    pub url: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub(crate) struct Words {
    pub title: String,
    pub description: Option<String>,
}

impl Part {
    pub fn is_created(&self) -> bool {
        self.status == "created"
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Failure {
    /// Branch, commit, push or pr. None when it failed before the first.
    pub phase: Option<String>,
    pub message: String,
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Progress {
    phase: Option<String>,
    hook: Option<String>,
    /// The last line a Git hook printed.
    pub output: Option<String>,
    /// Set even when the action fails or is stopped after creating it.
    pub created_branch: Option<String>,
    pub end: Option<Result<Outcome, Failure>>,
}

/// What it is doing now.
#[derive(Debug, PartialEq)]
pub(crate) enum Doing<'a> {
    Starting,
    Phase(&'a str),
    Hook(&'a str),
}

impl Progress {
    /// Takes one event of action `id`; those of another are ignored.
    pub fn apply(&mut self, id: &str, event: Value) {
        if event["actionId"] != id {
            return;
        }
        let Ok(event) = serde_json::from_value(event) else { return };
        match event {
            Event::PhaseStarted { label, created_branch } => {
                (self.phase, self.hook, self.output) = (Some(label), None, None);
                self.created_branch = created_branch.or(self.created_branch.take());
            }
            Event::HookStarted { hook_name } => {
                (self.hook, self.output) = (Some(hook_name), None);
            }
            Event::HookOutput { text } => {
                let line = text.lines().rev().map(str::trim).find(|line| !line.is_empty());
                self.output = line.map(str::to_owned).or(self.output.take());
            }
            Event::HookFinished {} => (self.hook, self.output) = (None, None),
            Event::ActionFinished { result } => self.end = Some(Ok(result)),
            Event::ActionFailed { phase, message, created_branch } => {
                self.created_branch = created_branch.or(self.created_branch.take());
                self.end = Some(Err(Failure { phase, message }));
            }
            Event::Other => {}
        }
    }

    pub fn doing(&self) -> Doing<'_> {
        match (&self.hook, &self.phase) {
            (Some(hook), _) => Doing::Hook(hook),
            (None, Some(phase)) => Doing::Phase(phase),
            (None, None) => Doing::Starting,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn after(events: &[Value]) -> Progress {
        let mut progress = Progress::default();
        for event in events {
            let mut event = event.clone();
            event["actionId"] = json!("mine");
            progress.apply("mine", event);
        }
        progress
    }

    #[test]
    fn a_hook_takes_over_until_it_ends() {
        let mut events = vec![
            json!({ "kind": "action_started", "phases": ["commit"] }),
            json!({ "kind": "phase_started", "phase": "commit", "label": "Committing..." }),
            json!({ "kind": "hook_started", "hookName": "pre-commit" }),
            json!({ "kind": "hook_output", "hookName": "pre-commit", "stream": "stdout",
                "text": "lint\n  42 files  \n\n" }),
        ];
        let running = after(&events);
        assert_eq!(running.doing(), Doing::Hook("pre-commit"));
        assert_eq!(running.output.as_deref(), Some("42 files"));
        events.push(json!({ "kind": "hook_finished", "hookName": "pre-commit", "exitCode": 0,
            "durationMs": 12 }));
        let back = after(&events);
        assert_eq!((back.doing(), back.output.as_deref()), (Doing::Phase("Committing..."), None));
    }

    #[test]
    fn another_actions_events_are_ignored() {
        let mut progress = Progress::default();
        progress.apply(
            "mine",
            json!({ "actionId": "theirs", "kind": "phase_started",
            "phase": "push", "label": "Pushing..." }),
        );
        assert_eq!(progress.doing(), Doing::Starting);
    }

    #[test]
    fn a_failure_keeps_the_branch_it_made() {
        let failed = after(&[
            json!({ "kind": "phase_started", "phase": "commit", "label": "Committing...",
                "createdBranch": "fix/login" }),
            json!({ "kind": "action_failed", "phase": "commit", "message": "nothing to commit" }),
        ]);
        assert_eq!(failed.created_branch.as_deref(), Some("fix/login"));
        let failure = failed.end.unwrap().unwrap_err();
        assert_eq!(failure.phase.as_deref(), Some("commit"));
    }

    #[test]
    fn the_result_says_what_was_created() {
        let done = after(&[json!({ "kind": "action_finished", "result": {
            "action": "commit_push_pr",
            "branch": { "status": "created", "name": "fix/login" },
            "commit": { "status": "created", "commitSha": "abc" },
            "push": { "status": "pushed" },
            "pr": { "status": "created", "url": "https://example.com/pull/7", "number": 7 },
            "toast": { "title": "Created PR #7", "cta": { "kind": "none" } },
        } })]);
        let outcome = done.end.unwrap().unwrap();
        assert!(outcome.branch.is_created() && outcome.pr.is_created());
        assert_eq!(outcome.branch.name.as_deref(), Some("fix/login"));
    }
}
