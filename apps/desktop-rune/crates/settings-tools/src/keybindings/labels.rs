//! The commands a shortcut can run, and their groups.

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
    fn every_command_has_plain_words() {
        for command in COMMANDS {
            assert!(t3_prefs::keys::plain_command(command).is_some(), "{command}");
        }
    }

    #[test]
    fn usage_commands_keep_their_order() {
        let mut commands = ["usage.tokens", "view.reopenClosed", "usage.open", "theme.select"];
        commands.sort_by_key(|command| sort_key(command, str::to_owned));
        assert_eq!(commands, ["theme.select", "usage.open", "usage.tokens", "view.reopenClosed"]);
    }
}
