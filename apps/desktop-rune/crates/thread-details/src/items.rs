//! Which blocks the card shows and in what order. Both are client settings the Electron app reads
//! too, so ids it knows and this app does not draw keep their place.

use std::collections::BTreeMap;

use rune::Tx;
use t3_core::App;
use t3_prefs::client;

/// Something people can hide. `on` is whether it shows until they choose.
pub(crate) struct Item {
    pub id: &'static str,
    pub label: &'static str,
    pub on: bool,
}

const fn item(id: &'static str, label: &'static str, on: bool) -> Item {
    Item { id, label, on }
}

pub(crate) const ITEMS: &[Item] = &[
    item("environment", "Environment", true),
    item("workspace", "Local checkout or worktree", true),
    item("openIn", "Open in editor", true),
    item("scripts", "Project scripts", true),
    item("branch", "Branch and pull request", true),
    item("repositories", "Repositories", true),
    item("changes", "Changes", true),
    item("servers", "Servers", true),
    item("automations", "Automations", true),
    item("lineage", "Lineage", true),
    item("sideChats", "Side chats", true),
    item("tasks", "Agent tasks", false),
    item("usage", "Usage limits", false),
    item("context", "Context window", false),
    item("machineLoad", "Machine load", false),
];

/// Blocks of one group that stand next to each other share a section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group {
    Workspace,
    VersionControl,
    Bot,
}

pub(crate) struct Block {
    pub id: &'static str,
    pub label: &'static str,
    pub group: Option<Group>,
}

const fn block(id: &'static str, label: &'static str, group: Option<Group>) -> Block {
    Block { id, label, group }
}

const WORKSPACE: Option<Group> = Some(Group::Workspace);
const VERSION_CONTROL: Option<Group> = Some(Group::VersionControl);
const BOT: Option<Group> = Some(Group::Bot);

pub(crate) const BLOCKS: &[Block] = &[
    block("environment", "Environment", WORKSPACE),
    block("workspace", "Local checkout or worktree", WORKSPACE),
    block("botsHere", "Your bots in the thread", None),
    block("botNow", "Bot status", None),
    block("botNeedsYou", "Bot requests", None),
    block("botSessions", "Bot sessions", None),
    block("botRoutines", "Bot routines", None),
    block("botActivity", "Bot activity", BOT),
    block("botFiles", "Bot files", BOT),
    block("botMemory", "Bot memory", BOT),
    block("botSkills", "Bot skills", BOT),
    block("botSecrets", "Bot secrets", BOT),
    block("openIn", "Open in editor", WORKSPACE),
    block("scripts", "Project scripts", WORKSPACE),
    block("branch", "Branch and pull request", VERSION_CONTROL),
    block("git", "Git actions", VERSION_CONTROL),
    block("repositories", "Repositories", VERSION_CONTROL),
    block("petDrawings", "Pet drawings", None),
    block("servers", "Servers", None),
    block("automations", "Automations", None),
    block("relationships", "Lineage and side chats", None),
    block("tasks", "Agent tasks", None),
    block("usage", "Usage limits", None),
    block("context", "Context window", None),
    block("machineLoad", "Machine load", None),
];

/// Items split out of an older one start as that one was set, until changed themselves.
const SPLIT_FROM: &[(&str, &str)] = &[("repositories", "gitActions"), ("workspace", "environment")];

type Choices = BTreeMap<String, bool>;

fn is_on_by_default(item: &Item, choices: &Choices, usage: bool) -> bool {
    if matches!(item.id, "usage" | "context") {
        return usage;
    }
    match SPLIT_FROM.iter().find(|(id, _)| *id == item.id) {
        Some((_, from)) => choices.get(*from).copied().unwrap_or(true),
        None => item.on,
    }
}

fn is_visible(item: &Item, choices: &Choices, usage: bool) -> bool {
    choices.get(item.id).copied().unwrap_or_else(|| is_on_by_default(item, choices, usage))
}

/// Keeps only choices that differ from the default, so a later default reaches everyone else.
fn choose(item: &Item, on: bool, choices: &Choices, usage: bool) -> Choices {
    let mut next = choices.clone();
    if on == is_on_by_default(item, choices, usage) {
        next.remove(item.id);
    } else {
        next.insert(item.id.into(), on);
    }
    // Changing the older item would otherwise change the split one's default with it.
    if let Some((split, _)) = SPLIT_FROM.iter().find(|(_, from)| *from == item.id)
        && !choices.contains_key(*split)
    {
        next.insert((*split).into(), choices.get(item.id).copied().unwrap_or(true));
    }
    next
}

/// The saved order first; a block it never mentions keeps its default neighbour.
fn resolve_order(saved: &[String]) -> Vec<&'static Block> {
    let mut order: Vec<&Block> = Vec::with_capacity(BLOCKS.len());
    for id in saved {
        let known = BLOCKS.iter().find(|block| block.id == id);
        if let Some(block) = known.filter(|block| order.iter().all(|it| it.id != block.id)) {
            order.push(block);
        }
    }
    for (index, block) in BLOCKS.iter().enumerate() {
        if order.iter().any(|it| it.id == block.id) {
            continue;
        }
        let previous = index.checked_sub(1).map(|index| BLOCKS[index].id);
        let at = order.iter().position(|it| Some(it.id) == previous).map_or(0, |at| at + 1);
        order.insert(at, block);
    }
    order
}

/// Moves a block to where `target` stands. The default order is saved as nothing.
fn reorder(saved: &[String], id: &str, target: &str) -> Vec<String> {
    let mut order: Vec<&str> = resolve_order(saved).iter().map(|block| block.id).collect();
    let at = |order: &[&str], id: &str| order.iter().position(|it| *it == id);
    let (Some(from), Some(to)) = (at(&order, id), at(&order, target)) else {
        return saved.to_vec();
    };
    let moved = order.remove(from);
    order.insert(to, moved);
    if order.iter().eq(BLOCKS.iter().map(|block| &block.id)) {
        return Vec::new();
    }
    order.into_iter().map(str::to_owned).collect()
}

pub(crate) fn shows(app: &App, id: &str) -> bool {
    let settings = client::settings(app);
    ITEMS.iter().find(|item| item.id == id).is_some_and(|item| {
        is_visible(item, &settings.thread_details_items, settings.thread_details_usage_enabled)
    })
}

pub(crate) fn order(app: &App) -> Vec<&'static Block> {
    resolve_order(&client::settings(app).thread_details_order)
}

pub(crate) fn is_changed(app: &App) -> bool {
    let settings = client::settings(app);
    !resolve_order(&settings.thread_details_order)
        .iter()
        .map(|it| it.id)
        .eq(BLOCKS.iter().map(|it| it.id))
        || ITEMS.iter().any(|item| shows(app, item.id) != item.on)
}

pub(crate) fn set(app: &mut App, tx: &mut Tx, item: &'static Item, on: bool) {
    client::update(app, tx, |settings| {
        let usage = settings.thread_details_usage_enabled;
        settings.thread_details_items = choose(item, on, &settings.thread_details_items, usage);
    });
}

pub(crate) fn move_block(app: &mut App, tx: &mut Tx, id: &str, target: &str) {
    client::update(app, tx, |settings| {
        settings.thread_details_order = reorder(&settings.thread_details_order, id, target);
    });
}

pub(crate) fn reset(app: &mut App, tx: &mut Tx) {
    client::update(app, tx, |settings| {
        settings.thread_details_items.clear();
        settings.thread_details_order.clear();
        settings.thread_details_usage_enabled = false;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(id: &str) -> &'static Item {
        ITEMS.iter().find(|item| item.id == id).unwrap()
    }

    fn ids(saved: &[&str]) -> Vec<&'static str> {
        let saved: Vec<String> = saved.iter().map(|id| id.to_string()).collect();
        resolve_order(&saved).iter().map(|block| block.id).collect()
    }

    #[test]
    fn a_block_the_saved_order_misses_follows_its_default_neighbour() {
        let order = ids(&["tasks", "gone", "environment", "tasks"]);
        assert_eq!(order.len(), BLOCKS.len());
        assert_eq!(&order[..2], ["tasks", "usage"]);
        let at = |id| order.iter().position(|it| *it == id).unwrap();
        assert_eq!(at("workspace"), at("environment") + 1);
    }

    #[test]
    fn moving_a_block_back_saves_nothing() {
        let moved = reorder(&[], "tasks", "environment");
        assert_eq!(moved[0], "tasks");
        assert!(reorder(&moved, "tasks", "usage").first().is_some_and(|id| id == "environment"));
        assert!(reorder(&moved, "tasks", "relationships").is_empty());
    }

    #[test]
    fn hiding_an_item_keeps_the_one_split_from_it() {
        let hidden = choose(find("environment"), false, &Choices::new(), false);
        assert!(!is_visible(find("environment"), &hidden, false));
        assert!(is_visible(find("workspace"), &hidden, false));
        let back = choose(find("environment"), true, &hidden, false);
        assert!(!back.contains_key("environment"));
    }
}
