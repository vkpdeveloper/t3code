//! What a timeline item means to the rows: who said it, whether it is work, how it ended.

use std::collections::HashMap;
use std::sync::Arc;

use t3_prefs::client::ToolCallVisibility;
use t3_store::{Attempt, Id, Item, ItemBody, Node, Status, Timestamp, Visibility};

use super::Input;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    User {
        steer: bool,
    },
    Assistant,
    /// Tool calls, thoughts, notices and anything else the agent did.
    Work,
    Plan,
    Subagent,
    /// Stays in view when its turn folds.
    Resource,
    /// Any other card: a fork, a handoff, a stop.
    Event,
}

#[derive(Clone, Copy, Debug)]
pub struct Entry<'a> {
    pub item: &'a Arc<Item>,
    pub kind: Kind,
    pub local: bool,
    pub attempt: Option<&'a Attempt>,
    pub at: Timestamp,
}

pub fn collect<'a>(input: &Input<'a>) -> Vec<Entry<'a>> {
    let attempts: HashMap<_, _> =
        input.attempts.iter().map(|attempt| (&attempt.root_node_id, attempt)).collect();
    let nodes: HashMap<_, _> = input.nodes.iter().map(|node| (&node.id, node)).collect();
    let mut answers: HashMap<&str, &Id> = HashMap::new();
    for (item, _) in &input.items {
        if let (ItemBody::UserInputRequest(ask), Some(run)) = (&item.body, &item.run_id)
            && ask.question_answer.is_some()
        {
            answers.insert(&ask.request_id, run);
        }
    }
    let entry = |(item, visibility): &(&'a Arc<Item>, Visibility)| {
        // The question's own row shows an answer that went to the agent as a message.
        if let ItemBody::UserMessage(message) = &item.body
            && let Some(request) = message.message_id.strip_prefix("async-answer:")
            && answers.get(request).copied() == item.run_id.as_ref()
        {
            return None;
        }
        Some(Entry {
            item,
            kind: kind(item)?,
            local: *visibility == Visibility::Local,
            attempt: item.node_id.as_ref().and_then(|node| attempt_of(node, &nodes, &attempts)),
            at: item.started_at.unwrap_or(item.updated_at),
        })
    };
    input.items.iter().filter_map(entry).collect()
}

fn attempt_of<'a>(
    node: &'a Id,
    nodes: &HashMap<&'a Id, &'a Node>,
    attempts: &HashMap<&'a Id, &'a Attempt>,
) -> Option<&'a Attempt> {
    attempts.get(node).or_else(|| attempts.get(&nodes.get(node)?.root_node_id)).copied()
}

fn kind(item: &Item) -> Option<Kind> {
    Some(match &item.body {
        ItemBody::UserMessage(message) => {
            let intent = &*message.input_intent;
            Kind::User { steer: matches!(intent, "steer" | "promoted_queued_to_steer") }
        }
        ItemBody::AssistantMessage(_) => Kind::Assistant,
        ItemBody::ProposedPlan(_) => Kind::Plan,
        ItemBody::Subagent(_) => Kind::Subagent,
        ItemBody::Fork(_)
        | ItemBody::ThreadCreated(_)
        | ItemBody::SecretRequest(_)
        | ItemBody::LinkRequest(_)
        | ItemBody::FeedbackRequest(_)
        | ItemBody::HandoffRequest(_) => Kind::Resource,
        ItemBody::Handoff(_)
        | ItemBody::RunInterruptResult(_)
        | ItemBody::RunInterruptRequest(_) => Kind::Event,
        // The app gives these no row of their own.
        ItemBody::Checkpoint(_) => return None,
        ItemBody::DynamicTool(_) if t3_timeline_cards::is_page(item) => Kind::Resource,
        _ => Kind::Work,
    })
}

impl<'a> Entry<'a> {
    pub fn id(&self) -> &'a Id {
        &self.item.id
    }

    /// Names a message's row alike before and after the server has it, so it stays in place.
    pub fn message_key(&self) -> Id {
        match &self.item.body {
            ItemBody::UserMessage(message) => message.message_id.clone(),
            _ => self.id().clone(),
        }
    }

    pub fn run(&self) -> Option<&'a Id> {
        self.item.run_id.as_ref()
    }

    /// Whether the agent's next words answer this: a message, or news that woke it.
    pub fn starts_response(&self) -> bool {
        self.kind == Kind::User { steer: false } || self.is_notification()
    }

    pub fn is_steer(&self) -> bool {
        self.kind == Kind::User { steer: true }
    }

    pub fn is_work(&self) -> bool {
        self.kind == Kind::Work
    }

    pub fn is_notification(&self) -> bool {
        matches!(self.item.body, ItemBody::Notification(_))
    }

    pub fn is_compaction(&self) -> bool {
        matches!(self.item.body, ItemBody::Compaction(_))
    }

    pub fn is_reasoning(&self) -> bool {
        matches!(self.item.body, ItemBody::Reasoning(_))
    }

    pub fn is_question_answer(&self) -> bool {
        matches!(&self.item.body, ItemBody::UserInputRequest(ask) if ask.question_answer.is_some())
    }

    /// Sent beside the turn, as a side note that does not end it.
    pub fn is_async_reply(&self) -> bool {
        matches!(&self.item.body, ItemBody::AssistantMessage(message)
            if message.delivery.as_ref().is_some_and(|delivery| delivery == "async"))
    }

    pub fn phase(&self) -> Option<&'a str> {
        match &self.item.body {
            ItemBody::AssistantMessage(message) => message.phase.as_deref(),
            _ => None,
        }
    }

    pub fn is_blank(&self) -> bool {
        self.item.text().is_none_or(|text| text.trim().is_empty())
    }

    /// A child of a T3 Code thread this news is about, and the kind of news.
    pub fn notification(&self) -> Option<(&'a str, Option<&'a str>)> {
        let ItemBody::Notification(news) = &self.item.body else { return None };
        let field = |key| news.source.get(key).and_then(serde_json::Value::as_str);
        Some((field("kind").unwrap_or_default(), field("childThreadId")))
    }

    pub fn is_command_completion(&self) -> bool {
        matches!(&self.item.body, ItemBody::Notification(news)
            if &*news.outcome == "completed" && news.source["kind"] == "command")
    }

    pub fn is_resource(&self) -> bool {
        self.kind == Kind::Resource
    }

    /// An error of the turn itself, not one inside a tool call.
    pub fn is_failed_turn(&self) -> bool {
        matches!(self.item.body, ItemBody::Error(_))
            && self.item.status == Status::Failed
            && self.item.parent_item_id.is_none()
    }

    /// Whether folding a turn may hide it.
    pub fn folds(&self) -> bool {
        match self.kind {
            Kind::Assistant | Kind::Subagent | Kind::Resource => true,
            Kind::Work => !matches!(self.item.body, ItemBody::SystemNotice(_)),
            _ => false,
        }
    }

    /// Work that always has a row to itself.
    pub fn stands_alone(&self) -> bool {
        match &self.item.body {
            ItemBody::Error(_) => self.item.status == Status::Failed,
            ItemBody::SystemNotice(_) | ItemBody::TodoList(_) => true,
            // Web apps, pictures and words the agent sent.
            ItemBody::DynamicTool(_) => t3_timeline_cards::owns(self.item),
            _ => self.is_question_answer(),
        }
    }

    /// Whether it is a card rather than a line, when nothing beside it makes a group.
    pub fn is_card(&self) -> bool {
        !self.is_notification() && t3_timeline_cards::owns(self.item)
    }

    pub fn is_running(&self) -> bool {
        is_running(self.item)
    }

    pub fn is_tool_like(&self) -> bool {
        is_tool_like(self.item)
    }

    pub fn failed(&self) -> bool {
        failed(self.item)
    }

    /// Whether a group lists it. Work that was left hanging says nothing.
    pub fn shows_in_group(&self, live: bool) -> bool {
        match &self.item.body {
            ItemBody::Reasoning(body) => body.text_omitted || !self.is_blank(),
            _ if !self.is_tool_like() || self.failed() => true,
            _ => match self.item.status {
                Status::Pending | Status::Running | Status::Waiting => live,
                Status::Idle => false,
                _ => true,
            },
        }
    }

    pub fn hidden_by(&self, tools: ToolCallVisibility) -> bool {
        let hideable = matches!(
            self.item.body,
            ItemBody::CommandExecution(_)
                | ItemBody::FileChange(_)
                | ItemBody::FileSearch(_)
                | ItemBody::WebSearch(_)
                | ItemBody::DynamicTool(_)
        );
        hideable
            && !self.stands_alone()
            && match tools {
                ToolCallVisibility::ShowAll => false,
                ToolCallVisibility::HideSuccessful => {
                    self.item.status == Status::Completed && !self.failed()
                }
                _ => true,
            }
    }

    /// When it ended, for how long a turn took.
    pub fn end(&self) -> Timestamp {
        match self.kind {
            Kind::User { .. } | Kind::Assistant => self.item.updated_at,
            _ if matches!(self.item.status, Status::Interrupted | Status::Cancelled) => {
                self.item.completed_at.unwrap_or(self.at)
            }
            _ => self.at,
        }
    }
}

pub fn is_running(item: &Item) -> bool {
    matches!(item.status, Status::Pending | Status::Running | Status::Waiting)
}

pub fn is_tool_like(item: &Item) -> bool {
    matches!(
        item.body,
        ItemBody::Reasoning(_)
            | ItemBody::CommandExecution(_)
            | ItemBody::FileChange(_)
            | ItemBody::FileSearch(_)
            | ItemBody::WebSearch(_)
            | ItemBody::DynamicTool(_)
            | ItemBody::Subagent(_)
            | ItemBody::ThreadCreated(_)
            | ItemBody::UserInputRequest(_)
            | ItemBody::ApprovalRequest(_)
    )
}

/// Whether a call did not work, which its status alone does not always say.
pub fn failed(item: &Item) -> bool {
    match item.status {
        Status::Failed => is_tool_like(item),
        Status::Interrupted | Status::Cancelled => {
            item.tool_non_execution_kind.as_deref() == Some("declined")
        }
        _ => match &item.body {
            ItemBody::CommandExecution(command) => match command.exit_code {
                Some(code) => code != 0,
                None => command.output_indicates_failure == Some(true),
            },
            ItemBody::DynamicTool(tool) => tool.output.as_ref().is_some_and(|output| {
                ["isError", "is_error"].iter().any(|flag| output[flag] == true)
            }),
            _ => false,
        },
    }
}

/// `/compact` on its own, which its divider stands for.
pub fn is_compact_command(item: &Item) -> bool {
    matches!(&item.body, ItemBody::UserMessage(message)
        if message.attachments.is_empty() && message.text.trim().eq_ignore_ascii_case("/compact"))
}
