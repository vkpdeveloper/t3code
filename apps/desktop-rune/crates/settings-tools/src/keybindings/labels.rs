//! The commands a shortcut can run, by name and by group.

use t3_core::App;

use crate::common::t;

/// `STATIC_KEYBINDING_COMMANDS` from `packages/contracts/src/keybindings.ts`.
pub const COMMANDS: &[&str] = &[
    "workspace.focusNext",
    "workspace.focusPrevious",
    "sidebar.toggle",
    "navigation.back",
    "navigation.forward",
    "terminal.toggle",
    "terminal.split",
    "terminal.splitVertical",
    "terminal.new",
    "terminal.close",
    "terminal.previous",
    "terminal.next",
    "rightPanel.toggle",
    "rightPanel.new",
    "threadPanel.toggle",
    "rightPanel.toggleMaximized",
    "rightPanel.close",
    "view.reopenClosed",
    "pullRequest.copyNumber",
    "diff.toggle",
    "preview.toggle",
    "preview.refresh",
    "preview.focusUrl",
    "preview.zoomIn",
    "preview.zoomOut",
    "preview.resetZoom",
    "preview.find",
    "commandPalette.toggle",
    "filePicker.toggle",
    "projectSearch.toggle",
    "usage.open",
    "theme.select",
    "appearance.cycle",
    "themeEditor.toggle",
    "composer.stash",
    "composer.sendAlternate",
    "composer.sendBackground",
    "composer.sendAndNewThread",
    "composer.sendAndNextThread",
    "composer.dictation",
    "composer.attach",
    "composer.host",
    "composer.cycleHost",
    "composer.effort",
    "composer.increaseEffort",
    "composer.decreaseEffort",
    "composer.mode",
    "composer.workspace",
    "composer.toggleWorktree",
    "composer.previousWorktree",
    "composer.branch",
    "chat.new",
    "chat.newLocal",
    "chat.newWithoutProject",
    "chat.find",
    "chat.citeSelection",
    "editor.openFavorite",
    "usage.cost",
    "usage.tokens",
    "usage.limits",
    "usage.period.day",
    "usage.period.week",
    "usage.period.month",
    "usage.period.quarter",
    "modelPicker.toggle",
    "modelPicker.previousProvider",
    "modelPicker.nextProvider",
    "modelPicker.jump.1",
    "modelPicker.jump.2",
    "modelPicker.jump.3",
    "modelPicker.jump.4",
    "modelPicker.jump.5",
    "modelPicker.jump.6",
    "modelPicker.jump.7",
    "modelPicker.jump.8",
    "modelPicker.jump.9",
    "thread.stop",
    "thread.steerQueuedMessage",
    "thread.editQueuedMessage",
    "thread.previous",
    "thread.next",
    "thread.previousTurn",
    "thread.nextTurn",
    "thread.recent.next",
    "thread.recent.previous",
    "thread.copyReference",
    "thread.toggleRead",
    "thread.settle",
    "thread.pin",
    "thread.popout",
    "thread.regenerateTitle",
    "thread.undo",
    "thread.jump.1",
    "thread.jump.2",
    "thread.jump.3",
    "thread.jump.4",
    "thread.jump.5",
    "thread.jump.6",
    "thread.jump.7",
    "thread.jump.8",
    "thread.jump.9",
];

/// Labels the words of the command itself do not give.
const LABELS: &[(&str, &str)] = &[
    ("workspace.focusNext", "Focus Next Workspace Area"),
    ("workspace.focusPrevious", "Focus Previous Workspace Area"),
    ("composer.sendAlternate", "Composer: Opposite Queue or Steer Action"),
    ("composer.sendBackground", "Composer: Start in Background"),
    ("composer.sendAndNewThread", "Composer: Send and Start New Thread"),
    ("composer.sendAndNextThread", "Composer: Send and Go to Next Thread"),
    ("composer.dictation", "Composer: Start or Finish Dictation"),
    ("composer.attach", "Composer: Attach a File"),
    ("composer.workspace", "Composer: Project"),
    ("composer.toggleWorktree", "Composer: Toggle New Worktree"),
    ("thread.steerQueuedMessage", "Queue: Send First Queued Message"),
    ("thread.editQueuedMessage", "Queue: Edit Last Queued Message"),
    ("thread.copyReference", "Copy Link: Right Panel or Thread"),
    ("thread.recent.next", "Recent Threads: Next"),
    ("thread.recent.previous", "Recent Threads: Previous"),
    ("thread.toggleRead", "Thread: Toggle Read/Unread"),
    ("thread.popout", "Thread: Pop Out into Window"),
    ("usage.open", "Usage: Toggle"),
    ("usage.period.day", "Usage: Period: Past 24h"),
    ("usage.period.week", "Usage: Period: 7 days"),
    ("usage.period.month", "Usage: Period: 30 days"),
    ("usage.period.quarter", "Usage: Period: 90 days"),
    ("view.reopenClosed", "Reopen Closed Tab"),
    ("preview.focusUrl", "Preview: Focus URL"),
    ("preview.find", "Preview: Find on Page"),
];

pub fn command_label(app: &App, command: &str) -> String {
    if let Some((_, label)) = LABELS.iter().find(|(known, _)| *known == command) {
        return t(app, label, &[]);
    }
    if let Some(n) = command.strip_prefix("thread.jump.") {
        return t(app, "Thread: Jump: {n}", &[("n", n)]);
    }
    if let Some(n) = command.strip_prefix("modelPicker.jump.") {
        return t(app, "Model Picker: Jump: {n}", &[("n", n)]);
    }
    let script = command.strip_prefix("script.").and_then(|rest| rest.strip_suffix(".run"));
    if let Some(script) = script {
        return t(app, "Run Script: {name}", &[("name", &words(script))]);
    }
    t(app, &command.split('.').map(words).collect::<Vec<_>>().join(": "), &[])
}

/// `toggleMaximized` as "Toggle Maximized", `run-tests` as "Run Tests".
fn words(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len() + 4);
    let mut before = ' ';
    for letter in segment.chars() {
        let divides = matches!(letter, '-' | '_') || letter.is_whitespace();
        let camel =
            letter.is_ascii_uppercase() && (before.is_ascii_lowercase() || before.is_ascii_digit());
        if (divides || camel) && !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
        if !divides {
            let first = out.is_empty() || out.ends_with(' ');
            if first { out.extend(letter.to_uppercase()) } else { out.push(letter) }
        }
        before = letter;
    }
    out.trim_end().to_owned()
}

pub const GROUPS: [&str; 8] = [
    "Navigation",
    "Threads",
    "Composer",
    "Terminal",
    "Preview & diff",
    "Appearance",
    "Project scripts",
    "Other",
];

/// Where in [`GROUPS`] a command belongs.
pub fn group_of(command: &str) -> usize {
    match command.split('.').next().unwrap_or_default() {
        "navigation" | "sidebar" | "rightPanel" | "commandPalette" | "filePicker"
        | "projectSearch" | "editor" => 0,
        "thread" | "chat" | "pullRequest" => 1,
        "composer" | "modelPicker" => 2,
        "terminal" => 3,
        "preview" | "diff" => 4,
        "theme" | "appearance" | "themeEditor" => 5,
        "script" => 6,
        _ => 7,
    }
}

/// Sorts by `name`, with the usage commands together in their own order.
pub fn sort_key(command: &str, name: impl Fn(&str) -> String) -> (String, usize) {
    const USAGE: [&str; 8] = [
        "usage.open",
        "usage.cost",
        "usage.tokens",
        "usage.limits",
        "usage.period.day",
        "usage.period.week",
        "usage.period.month",
        "usage.period.quarter",
    ];
    match USAGE.iter().position(|usage| *usage == command) {
        Some(rank) => (name("usage.cost").to_lowercase(), rank),
        None => (name(command).to_lowercase(), 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_read_as_words() {
        assert_eq!(words("toggleMaximized"), "Toggle Maximized");
        assert_eq!(words("run-unit_tests"), "Run Unit Tests");
        assert_eq!(words("e2eRun"), "E2e Run");
    }

    #[test]
    fn usage_commands_keep_their_order() {
        let mut commands = ["usage.tokens", "view.reopenClosed", "usage.open", "theme.select"];
        commands.sort_by_key(|command| sort_key(command, str::to_owned));
        assert_eq!(commands, ["theme.select", "usage.open", "usage.tokens", "view.reopenClosed"]);
    }
}
