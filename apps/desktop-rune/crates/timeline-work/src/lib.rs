//! Tool calls, commands, edits, reasoning, live command output and the item inspector.

mod command;
mod content;
mod detail;
mod entry;
mod group;
mod labels;
mod look;
mod output;
mod patch;
mod paths;
mod read_excerpt;
mod row;
mod state;
mod summary;
mod t3_tools;
mod thought;

use std::sync::Arc;

use rune::{Cx, El, el};
use t3_core::{App, ThreadRef};
use t3_store::{Item, ItemBody, Store};

pub use state::Toggled;

pub fn register(app: &mut App) {
    state::register(app);
}

/// Draws one work item by id: a command, a file read, an edit, a search, a tool call, a thought.
/// It keeps what is costly between frames itself. Do not wrap it in a `rune::memo` keyed on the
/// item alone: what it shows also depends on whether it is open.
pub fn row(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, item: &str) -> El {
    let detail = app.get::<Store>().detail(thread);
    match detail.and_then(|detail| detail.item(item)) {
        Some(item) => row::draw(app, cx, thread, item, row::Place::Alone),
        None => el(),
    }
}

/// Draws neighbouring work items of one run as a line that sums them up and opens to the list.
/// `active` is true while the run works and this is its last group: the line then names the step
/// under way. A single item draws as [`row`] does. `items[0]` names the group, so it must stay
/// the same while later items join.
pub fn group(
    app: &App,
    cx: &mut Cx<App>,
    thread: &ThreadRef,
    items: &[Arc<str>],
    active: bool,
) -> El {
    group::draw(app, cx, thread, items, active)
}

/// Whether an item belongs in a [`group`] with its neighbours.
pub fn is_work(item: &Item) -> bool {
    matches!(
        item.body,
        ItemBody::Reasoning(_)
            | ItemBody::CommandExecution(_)
            | ItemBody::FileChange(_)
            | ItemBody::FileSearch(_)
            | ItemBody::WebSearch(_)
            | ItemBody::DynamicTool(_)
    )
}

/// Whether an item has anything to draw. Thoughts without words and tools that never began do not.
pub fn is_shown(item: &Item) -> bool {
    entry::Entry::new(item).is_visible()
}
