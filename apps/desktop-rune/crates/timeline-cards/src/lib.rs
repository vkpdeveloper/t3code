//! Timeline rows that are neither messages nor plain tool calls: plans, subagents, lifecycle
//! notes, errors, answered requests, images, web apps and kinds this build does not know.
//!
//! The timeline asks [`owns`] whether an item belongs here and draws it with [`row`]. Rows of
//! working agents show a running time, so do not keep them in a `rune::memo` keyed on the item.

mod answered;
mod app_card;
mod clock;
mod feedback;
mod lifecycle;
mod line;
mod media;
mod move_request;
mod names;
mod overview;
mod panel;
mod plan;
mod plan_text;
mod problem;
mod setup;
mod state;
mod subagent;
mod text;
mod tool_sign_in;

use rune::{Cx, El, el};
use t3_core::{App, Slot, ThreadRef};
use t3_store::{Item, ItemBody, Store};

pub use lifecycle::{created_thread_card, fresh_session_row, merge_back_row, model_switch_note};
pub use panel::subagents_panel;
pub use problem::limit_recovery;
pub use setup::{
    SetupChanged, SetupPhase, SetupSnapshot, follow_setup, setup, setup_card, setup_chip,
};

pub fn register(app: &mut App) {
    app.insert(state::Cards::default());
    setup::register(app);
    app.fill(Slot::Overlay("timeline-cards"), plan::save_dialog);
}

/// One plan, subagent, lifecycle or app card. Empty for an item that has nothing to show.
pub fn row(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, item: &str) -> El {
    let detail = app.get::<Store>().detail(thread);
    match detail.and_then(|detail| detail.item(item)) {
        Some(item) => item_row(app, cx, thread, item),
        None => el(),
    }
}

/// Whether [`row`] draws this item. Messages, reasoning, commands, file changes, searches, most
/// tool calls and the requests that wait for an answer are drawn by other features.
pub fn owns(item: &Item) -> bool {
    match &item.body {
        ItemBody::UserMessage(_)
        | ItemBody::AssistantMessage(_)
        | ItemBody::Reasoning(_)
        | ItemBody::FileChange(_)
        | ItemBody::CommandExecution(_)
        | ItemBody::FileSearch(_)
        | ItemBody::WebSearch(_)
        | ItemBody::SecretRequest(_)
        | ItemBody::LinkRequest(_) => false,
        ItemBody::DynamicTool(tool) => {
            app_card::reference(tool).is_some()
                || media::has_images(tool)
                || answered::sent(item, tool).is_some()
        }
        _ => true,
    }
}

/// Whether [`row`] draws anything for an item it [`owns`]. The timeline leaves the others out
/// rather than give them a gap.
pub fn is_shown(item: &Item) -> bool {
    match &item.body {
        ItemBody::Checkpoint(_) | ItemBody::RunInterruptRequest(_) => false,
        ItemBody::ProposedPlan(plan) => !plan.markdown.trim().is_empty(),
        _ => true,
    }
}

/// [`row`] for a caller that has the item at hand.
pub fn item_row(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, item: &Item) -> El {
    if !is_shown(item) {
        return el();
    }
    match &item.body {
        ItemBody::ProposedPlan(plan) => plan::card(app, cx, thread, item, plan),
        ItemBody::TodoList(list) => answered::todo_list(app, item, list),
        ItemBody::UserInputRequest(request) => answered::questions(app, thread, item, request),
        ItemBody::ApprovalRequest(request) => answered::approval(app, item, request),
        ItemBody::Subagent(agent) => subagent::row(app, thread, item, agent),
        ItemBody::Notification(news) => subagent::notification(app, cx, thread, item, news),
        ItemBody::RunInterruptResult(stop) => lifecycle::interrupted(app, thread, item, stop),
        ItemBody::SystemNotice(notice) => answered::notice(app, thread, item, notice),
        ItemBody::Error(error) => problem::row(app, thread, item, error),
        ItemBody::Compaction(compaction) => {
            lifecycle::compaction(app, cx, thread, item, compaction)
        }
        ItemBody::Handoff(handoff) => lifecycle::handoff(app, thread, item, handoff),
        ItemBody::Fork(fork) => lifecycle::fork(app, thread, item, fork),
        ItemBody::ThreadCreated(created) => lifecycle::created(app, thread, item, created),
        ItemBody::FeedbackRequest(request) => feedback::card(app, thread, item, request),
        ItemBody::HandoffRequest(request) => move_request::card(app, thread, item, request),
        ItemBody::DynamicTool(tool) => {
            if let Some(said) = answered::sent(item, tool) {
                answered::message(app, cx, thread, item, said)
            } else if let Some(reference) = app_card::reference(tool) {
                app_card::card(app, thread, item, tool, &reference)
            } else if media::has_images(tool) {
                media::card(app, thread, item, tool)
            } else {
                el()
            }
        }
        ItemBody::Other(value) => answered::unknown(app, item, value),
        _ => el(),
    }
}
