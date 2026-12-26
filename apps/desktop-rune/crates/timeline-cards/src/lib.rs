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
mod workflow;

use rune::{Cx, El, el};
use t3_core::{App, Slot, ThreadRef};
use t3_store::{Item, ItemBody, Store};

pub use lifecycle::{created_thread_card, fresh_session_row, merge_back_row, model_switch_note};
pub use panel::{agent_header, provider_info, subagents_panel};
pub use problem::limit_recovery;
pub use setup::{
    SetupChanged, SetupPhase, SetupSnapshot, follow_setup, setup, setup_card, setup_chip,
};

pub fn register(app: &mut App) {
    app.insert(state::Cards::default());
    app.insert(t3_timeline_user::MessageCard(message_card));
    setup::register(app);
    app.fill(Slot::Overlay("timeline-cards"), plan::save_dialog);
}

fn message_card(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, item: &Item) -> Option<El> {
    let ItemBody::UserMessage(message) = &item.body else { return None };
    let detail = app.get::<Store>().detail(thread)?;
    if detail.thread.is_provider_subagent()
        && let Some(opening) = workflow::opening(app, cx, thread, detail, item, message)
    {
        return Some(opening);
    }
    let sender = message.linked_sender.as_ref()?;
    let id = message.message_id.strip_prefix("thread:import:")?.strip_suffix(":continue")?;
    (!id.is_empty() && id.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()))
        .then(|| lifecycle::moved(app, thread, item, sender))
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
            t3_chat_pages::html_page(item).is_some()
                || app_card::reference(tool).is_some()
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

/// Whether an item is a page that may be wider than the chat.
pub fn may_be_wide(item: &Item) -> bool {
    t3_chat_pages::html_page(item).is_some()
}

/// Whether an item is a page to look at rather than work the agent did.
pub fn is_page(item: &Item) -> bool {
    t3_chat_pages::html_page(item).is_some() || t3_chat_pages::is_tool_app(item)
}

/// About how tall [`row`] is, for a list that has not drawn it yet.
pub fn estimate(app: &App, thread: &ThreadRef, item: &str) -> f32 {
    const LINE: f32 = 60.0;
    let detail = app.get::<Store>().detail(thread);
    let Some(item) = detail.and_then(|detail| detail.item(item)) else { return LINE };
    if let Some(page) = t3_chat_pages::html_page(item) {
        return t3_chat_pages::html_estimate(app, &page);
    }
    let shown = t3_chat_pages::tool_app(thread, item);
    LINE + shown.map_or(0.0, |shown| t3_chat_pages::tool_app_estimate(app, &shown))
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
            } else if let Some(page) = t3_chat_pages::html_page(item) {
                t3_chat_pages::html(app, cx, thread, &page)
            } else if let Some(reference) = app_card::reference(tool) {
                app_card::card(app, cx, thread, item, tool, &reference)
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
