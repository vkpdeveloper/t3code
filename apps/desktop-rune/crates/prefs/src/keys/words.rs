//! Shortcuts in plain words: what a command does and when its keys work. The names in the
//! keybindings file stay in that file.

use std::borrow::Cow;

use t3_core::App;

use super::When;
use crate::i18n::{t, tr};

/// What each command does.
const COMMANDS: &[(&str, &str)] = &[
    ("workspace.focusNext", "Move to the next part of the window"),
    ("workspace.focusPrevious", "Move to the previous part of the window"),
    ("sidebar.toggle", "Show or hide the sidebar"),
    ("navigation.back", "Go back"),
    ("navigation.forward", "Go forward"),
    ("terminal.toggle", "Show or hide the terminal"),
    ("terminal.split", "Split the terminal side by side"),
    ("terminal.splitVertical", "Split the terminal top and bottom"),
    ("terminal.new", "Open a new terminal"),
    ("terminal.close", "Close the terminal"),
    ("terminal.previous", "Go to the previous terminal"),
    ("terminal.next", "Go to the next terminal"),
    ("rightPanel.toggle", "Show or hide the right panel"),
    ("rightPanel.new", "Open a new tab in the right panel"),
    ("threadPanel.toggle", "Show or hide thread details"),
    ("rightPanel.toggleMaximized", "Maximize or restore the right panel"),
    ("rightPanel.close", "Close the tab in the right panel"),
    ("view.reopenClosed", "Reopen the last closed tab"),
    ("pullRequest.copyNumber", "Copy the pull request number"),
    ("diff.toggle", "Show or hide the diff"),
    ("preview.toggle", "Show or hide the browser"),
    ("preview.refresh", "Reload the page"),
    ("preview.focusUrl", "Go to the address bar"),
    ("preview.zoomIn", "Zoom in on the page"),
    ("preview.zoomOut", "Zoom out of the page"),
    ("preview.resetZoom", "Reset the page zoom"),
    ("preview.find", "Find on the page"),
    ("commandPalette.toggle", "Open the command palette"),
    ("filePicker.toggle", "Find a file"),
    ("projectSearch.toggle", "Search inside files"),
    ("usage.open", "Open the Usage page"),
    ("theme.select", "Choose a theme"),
    ("appearance.cycle", "Switch between light, dark and system"),
    ("themeEditor.toggle", "Open the theme editor"),
    ("composer.stash", "Stash the message, or bring it back"),
    ("composer.sendAlternate", "Queue instead of steering, or steer instead of queueing"),
    ("composer.sendBackground", "Start the thread in the background"),
    ("composer.sendAndNewThread", "Send and start a new thread"),
    ("composer.sendAndNextThread", "Send and go to the next thread"),
    ("composer.dictation", "Start or finish dictation"),
    ("composer.attach", "Attach a file"),
    ("composer.host", "Choose a machine"),
    ("composer.cycleHost", "Switch to the next machine"),
    ("composer.effort", "Choose the effort"),
    ("composer.increaseEffort", "Raise the effort"),
    ("composer.decreaseEffort", "Lower the effort"),
    ("composer.mode", "Choose permissions"),
    ("composer.workspace", "Choose a project"),
    ("composer.toggleWorktree", "Switch between this checkout and a new worktree"),
    ("composer.previousWorktree", "Use the previous worktree"),
    ("composer.branch", "Choose a branch"),
    ("chat.new", "Start a new thread"),
    ("chat.newLocal", "Start a new thread in this project"),
    ("chat.newWithoutProject", "Start a new thread without a project"),
    ("chat.find", "Find in thread"),
    ("chat.citeSelection", "Cite the selected text"),
    ("editor.openFavorite", "Open the project in your editor"),
    ("usage.cost", "Show cost on the Usage page"),
    ("usage.tokens", "Show tokens on the Usage page"),
    ("usage.limits", "Show limits on the Usage page"),
    ("usage.period.day", "Show usage for the past 24 hours"),
    ("usage.period.week", "Show usage for the past 7 days"),
    ("usage.period.month", "Show usage for the past 30 days"),
    ("usage.period.quarter", "Show usage for the past 90 days"),
    ("modelPicker.toggle", "Choose a model"),
    ("modelPicker.previousProvider", "Go to the previous provider in the model list"),
    ("modelPicker.nextProvider", "Go to the next provider in the model list"),
    ("thread.stop", "Stop the agent"),
    ("thread.steerQueuedMessage", "Send the first queued message now"),
    ("thread.editQueuedMessage", "Edit the last queued message"),
    ("thread.previous", "Go to the previous thread"),
    ("thread.next", "Go to the next thread"),
    ("thread.previousTurn", "Go to the previous prompt"),
    ("thread.nextTurn", "Go to the next prompt"),
    ("thread.recent.next", "Go to the next recent thread"),
    ("thread.recent.previous", "Go to the previous recent thread"),
    ("thread.copyReference", "Copy a link to the pull request or thread"),
    ("thread.toggleRead", "Mark the thread as read or unread"),
    ("thread.settle", "Settle or unsettle the thread"),
    ("thread.pin", "Pin or unpin the thread"),
    ("thread.popout", "Move the thread to its own window, or back"),
    ("thread.regenerateTitle", "Write a new title for the thread"),
    ("thread.undo", "Undo the last change in the sidebar"),
];

/// The web app's names, where the words of the command itself do not give them.
const WEB_NAMES: &[(&str, &str)] = &[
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

/// Each condition as it reads while it holds and while it does not.
const CONDITIONS: &[(&str, &str, &str)] = &[
    ("terminalFocus", "in the terminal", "not in the terminal"),
    ("terminalOpen", "while the terminal is open", "while the terminal is closed"),
    ("previewFocus", "in the browser", "not in the browser"),
    ("previewOpen", "while the browser is open", "while the browser is closed"),
    ("composerFocus", "in the message box", "not in the message box"),
    ("composerEmpty", "while the message box is empty", "while the message box has text"),
    ("composerRequiresModifier", "while Enter adds a new line", "while Enter sends the message"),
    ("editableFocus", "in a text field", "not in a text field"),
    ("modelPickerOpen", "while the model list is open", "while the model list is closed"),
    ("rightPanelOpen", "while the right panel is open", "while the right panel is closed"),
    ("draftThreadRoute", "in a new thread", "not in a new thread"),
    ("turnRunning", "while the agent is working", "while the agent is not working"),
    ("isMac", "on a Mac", "not on a Mac"),
    ("isWeb", "in a web browser", "not in a web browser"),
    ("isDesktop", "in the desktop app", "not in the desktop app"),
    ("usagePageOpen", "on the Usage page", "not on the Usage page"),
    ("true", "always", "never"),
    ("false", "never", "always"),
];

fn jump(command: &str) -> Option<(&'static str, &str)> {
    let thread = command.strip_prefix("thread.jump.").map(|n| ("Go to thread {n}", n));
    let model = || command.strip_prefix("modelPicker.jump.").map(|n| ("Choose model {n}", n));
    thread.or_else(model)
}

fn script(command: &str) -> Option<String> {
    Some(words(command.strip_prefix("script.")?.strip_suffix(".run")?))
}

/// What the command does, in English: "Open the command palette". `None` for one this app does
/// not know.
pub fn plain_command(command: &str) -> Option<Cow<'static, str>> {
    if let Some((label, n)) = jump(command) {
        return Some(label.replace("{n}", n).into());
    }
    let known = COMMANDS.iter().find(|(known, _)| *known == command);
    known.map(|(_, label)| Cow::Borrowed(*label))
}

/// What the command does. A language without these words yet has those of the web app.
pub fn command_label(app: &App, command: &str) -> String {
    let translator = tr(app);
    if let Some((label, n)) = jump(command).filter(|(label, _)| translator.knows(label)) {
        return t(app, label, &[("n", n.into())]);
    }
    if let Some(name) = script(command) {
        return t(app, "Run {name}", &[("name", name.into())]);
    }
    match COMMANDS.iter().find(|(known, _)| *known == command) {
        Some((_, label)) if translator.knows(label) => t(app, label, &[]),
        _ => web_command_label(app, command),
    }
}

/// The name the web app has for the command: "Command Palette: Toggle". Search finds this too.
pub fn web_command_label(app: &App, command: &str) -> String {
    if let Some((_, label)) = WEB_NAMES.iter().find(|(known, _)| *known == command) {
        return t(app, label, &[]);
    }
    if let Some(n) = command.strip_prefix("thread.jump.") {
        return t(app, "Thread: Jump: {n}", &[("n", n.into())]);
    }
    if let Some(n) = command.strip_prefix("modelPicker.jump.") {
        return t(app, "Model Picker: Jump: {n}", &[("n", n.into())]);
    }
    if let Some(name) = script(command) {
        return t(app, "Run Script: {name}", &[("name", name.into())]);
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

/// A condition with every "not" moved onto the names, where it reads as words.
enum Said {
    One(String),
    All(Vec<Said>),
    Any(Vec<Said>),
}

fn say(when: &When, holds: bool) -> Said {
    let (all, left, right) = match when {
        When::Identifier { name } => {
            let known = CONDITIONS.iter().find(|(known, ..)| known == name);
            return Said::One(match known {
                Some((_, yes, no)) => (if holds { *yes } else { *no }).to_owned(),
                None if holds => name.clone(),
                None => format!("not {name}"),
            });
        }
        When::Not { node } => return say(node, !holds),
        When::And { left, right } => (holds, left, right),
        When::Or { left, right } => (!holds, left, right),
    };
    let mut parts = Vec::new();
    for side in [left, right] {
        match (say(side, holds), all) {
            (Said::All(inner), true) | (Said::Any(inner), false) => parts.extend(inner),
            (part, _) => parts.push(part),
        }
    }
    if all { Said::All(parts) } else { Said::Any(parts) }
}

impl Said {
    fn text(&self) -> String {
        let (parts, word) = match self {
            Self::One(text) => return text.clone(),
            Self::All(parts) => (parts, "and"),
            Self::Any(parts) => (parts, "or"),
        };
        let grouped = parts.iter().any(|part| !matches!(part, Self::One(_)));
        let mut texts: Vec<String> = parts
            .iter()
            .map(|part| match part {
                Self::Any(_) => format!("either {}", part.text()),
                _ => part.text(),
            })
            .collect();
        let last = texts.pop().unwrap_or_default();
        let comma = if grouped { "," } else { "" };
        format!("{}{comma} {word} {last}", texts.join(", "))
    }
}

/// English source for the condition shown in settings, for example "Not in the terminal".
pub fn when_label(when: &When) -> String {
    let text = say(when, true).text();
    let mut letters = text.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// Conditions the shortcut editor can offer, including those no default uses.
pub fn condition_names() -> impl Iterator<Item = &'static str> {
    CONDITIONS.iter().map(|(name, ..)| *name)
}

/// Whether [`when_label`] has words for a condition.
pub fn knows_condition(name: &str) -> bool {
    condition_names().any(|known| known == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::defaults::DEFAULTS;

    #[test]
    fn conditions_read_as_words() {
        let said = |text: &str| when_label(&When::parse(text).unwrap());
        for (text, words) in [
            ("!terminalFocus", "Not in the terminal"),
            ("terminalFocus && !isMac", "In the terminal and not on a Mac"),
            (
                "composerFocus && !draftThreadRoute && !turnRunning",
                "In the message box, not in a new thread and while the agent is not working",
            ),
            ("!(terminalFocus || previewFocus)", "Not in the terminal and not in the browser"),
            ("!(isMac && isWeb)", "Not on a Mac or not in a web browser"),
            (
                "!terminalFocus && (!editableFocus || composerFocus)",
                "Not in the terminal, and either not in a text field or in the message box",
            ),
            ("isMac && isWeb || isDesktop", "On a Mac and in a web browser, or in the desktop app"),
            ("!somethingNew", "Not somethingNew"),
            ("!!false", "Never"),
        ] {
            assert_eq!(said(text), words, "{text}");
        }
    }

    #[test]
    fn the_defaults_have_plain_words() {
        fn check(when: &When) {
            match when {
                When::Identifier { name } => assert!(knows_condition(name), "{name}"),
                When::Not { node } => check(node),
                When::And { left, right } | When::Or { left, right } => {
                    check(left);
                    check(right);
                }
            }
        }
        for (_, command, when) in DEFAULTS {
            assert!(plain_command(command).is_some(), "{command}");
            if !when.is_empty() {
                check(&When::parse(when).unwrap());
            }
        }
    }

    #[test]
    fn unknown_commands_read_as_their_own_words() {
        assert_eq!(words("toggleMaximized"), "Toggle Maximized");
        assert_eq!(words("run-unit_tests"), "Run Unit Tests");
        assert_eq!(words("e2eRun"), "E2e Run");
    }
}
