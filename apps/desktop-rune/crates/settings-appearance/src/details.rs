//! Which parts of the thread details card show. `thread-details` keeps the same rules for the card
//! itself, but does not share them.

use std::collections::BTreeMap;

use rune::{El, Tx};
use t3_core::App;
use t3_prefs::client;
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, MenuItem, Placement, SettingsRow, menu};

/// Id, name, and whether it shows until someone chooses.
const ITEMS: [(&str, &str, bool); 15] = [
    ("environment", "Environment", true),
    ("workspace", "Local checkout or worktree", true),
    ("openIn", "Open in editor", true),
    ("scripts", "Project scripts", true),
    ("branch", "Branch and pull request", true),
    ("repositories", "Repositories", true),
    ("changes", "Changes", true),
    ("servers", "Servers", true),
    ("automations", "Automations", true),
    ("lineage", "Lineage", true),
    ("sideChats", "Side chats", true),
    ("tasks", "Agent tasks", false),
    ("usage", "Usage limits", false),
    ("context", "Context window", false),
    ("machineLoad", "Machine load", false),
];

/// Items split out of an older one start as that one was set, until changed themselves.
const SPLIT_FROM: [(&str, &str); 2] =
    [("repositories", "gitActions"), ("workspace", "environment")];

type Choices = BTreeMap<String, bool>;

fn by_default(id: &str, choices: &Choices, usage: bool) -> bool {
    if matches!(id, "usage" | "context") {
        return usage;
    }
    match SPLIT_FROM.iter().find(|(split, _)| *split == id) {
        Some((_, from)) => choices.get(*from).copied().unwrap_or(true),
        None => ITEMS.iter().any(|(item, _, on)| *item == id && *on),
    }
}

fn shows(id: &str, choices: &Choices, usage: bool) -> bool {
    choices.get(id).copied().unwrap_or_else(|| by_default(id, choices, usage))
}

/// Keeps only choices that differ from the default, so a later default reaches everyone else.
fn choose(id: &str, on: bool, choices: &Choices, usage: bool) -> Choices {
    let mut next = choices.clone();
    if on == by_default(id, choices, usage) {
        next.remove(id);
    } else {
        next.insert(id.into(), on);
    }
    // Changing the older item would otherwise change the split one's default with it.
    if let Some((split, _)) = SPLIT_FROM.iter().find(|(_, from)| *from == id)
        && !choices.contains_key(*split)
    {
        next.insert((*split).into(), choices.get(id).copied().unwrap_or(true));
    }
    next
}

fn reset(app: &mut App, tx: &mut Tx) {
    client::update(app, tx, |settings| {
        settings.thread_details_items.clear();
        settings.thread_details_order.clear();
        settings.thread_details_usage_enabled = false;
    });
}

pub(crate) fn row(app: &App) -> El {
    let now = client::settings(app);
    let (choices, usage) = (&now.thread_details_items, now.thread_details_usage_enabled);
    let on = |id: &str| shows(id, choices, usage);
    let enabled = ITEMS.iter().filter(|(id, ..)| on(id)).count();
    let changed =
        !now.thread_details_order.is_empty() || ITEMS.iter().any(|(id, _, shown)| on(id) != *shown);
    let counts = [("enabled", enabled.into()), ("total", ITEMS.len().into())];
    let trigger = Button::new(t(app, "{enabled} of {total} on", &counts))
        .key("thread-details-items-button")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .chevron()
        .build(app)
        .w(crate::interface::SELECT_WIDTH)
        .label(t(app, "Thread details: {enabled} of {total} on", &counts));
    let control = menu(app, "thread-details-items-menu", trigger, |menu| {
        let rows = ITEMS.iter().map(|(id, name, _)| {
            let shown = on(id);
            MenuItem::new(t(app, name, &[])).checked(shown).keep_open().on_select(move |app, tx| {
                client::update(app, tx, |settings| {
                    let usage = settings.thread_details_usage_enabled;
                    settings.thread_details_items =
                        choose(id, !shown, &settings.thread_details_items, usage);
                });
            })
        });
        menu.placement(Placement::BottomEnd)
            .label(t(app, "Show in thread details", &[]))
            .items(rows)
            .separator()
            .item(
                MenuItem::new(t(app, "Reset to default", &[])).disabled(!changed).on_select(reset),
            )
    });
    let about = "Choose what the thread details card shows. On the card, right-click for this list or drag an item to move it.";
    let row = SettingsRow::new("thread-details-items", t(app, "Thread details", &[]))
        .description(t(app, about, &[]))
        .control(control);
    if changed { row.on_reset(reset) } else { row }.build(app)
}
