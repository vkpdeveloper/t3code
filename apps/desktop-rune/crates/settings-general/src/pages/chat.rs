//! The composer, follow-ups, links, tool calls and screen readers.

use rune::{Cx, El};
use t3_core::App;
use t3_prefs::client::{
    self, FileLinkTarget, FollowUpBehavior, ScreenReaderAnnouncements, SendShortcut,
    SideThreadTarget, ToolCallVisibility,
};
use t3_prefs::{t, t_in, ui_state};
use t3_ui::Toggle;

use super::page;
use crate::index;
use crate::rows::{advanced, device_choice, device_switch, field, named, section};

pub const RESIZE_IMAGES: &str = "t3code.resizeImageAttachments";
const MODIFIER: &str = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" };

pub fn resizes_images(app: &App) -> bool {
    ui_state::get(app, RESIZE_IMAGES).unwrap_or(true)
}

pub fn view(app: &App, _cx: &mut Cx<App>) -> El {
    page([
        section(app, "Composer", composer(app)),
        section(app, "Follow-ups", [follow_ups(app)]),
        section(app, "Subagents and side chats", [side_threads(app)]),
        section(app, "File links", [file_links(app)]),
        section(app, "Opening threads", [opening(app)]),
        section(app, "Activity", [tool_calls(app)]),
        section(app, "Screen reader", screen_reader(app)),
    ])
}

fn with_modifier(app: &App, source: &str) -> String {
    t(app, source, &[("modifier", MODIFIER.into())])
}

fn composer(app: &App) -> Vec<El> {
    let shortcuts = vec![
        (SendShortcut::Enter, "Enter".to_owned()),
        (
            SendShortcut::ModEnterMultiline,
            with_modifier(app, "{modifier} + Enter for multiline prompts"),
        ),
        (SendShortcut::ModEnter, with_modifier(app, "{modifier} + Enter always")),
    ];
    let resizes = resizes_images(app);
    let resize =
        Toggle::new("resize-switch", index::title(app, "resize-image-attachments"), resizes)
            .hide_label()
            .on_change(|app, on, tx| {
                ui_state::set(app, RESIZE_IMAGES, &on);
                tx.animated();
            })
            .switch(app);
    let resize = named(app, "resize-image-attachments")
        .description(t(
            app,
            "Scale attached images to at most 2000px on the longest edge. Turn off to keep original dimensions up to 10 MB; some providers reject oversized images in long threads. Saved on this device.",
            &[],
        ))
        .control(resize);
    let resize = if resizes {
        resize
    } else {
        resize.on_reset(|app, tx| {
            ui_state::remove(app, RESIZE_IMAGES);
            tx.animated();
        })
    };
    let skills = device_switch(
        app,
        "skills-in-slash-menu",
        "Also include skills in the / command menu. Skills always appear when you type $.",
        field!(show_skills_in_slash_menu),
    );
    vec![
        device_switch(
            app,
            "composer-rich-text",
            "Show formatted Markdown as you type.",
            field!(composer_rich_text_enabled),
        ),
        device_choice(app, "send-shortcut", field!(send_shortcut), shortcuts, 240.0)
            .description(t(app, "Choose when Enter sends a prompt or inserts a new line", &[]))
            .build(app),
        resize.build(app),
        advanced(app, "chat", &["skills-in-slash-menu"], vec![skills]),
    ]
}

fn follow_ups(app: &App) -> El {
    let about = match client::settings(app).send_shortcut {
        SendShortcut::ModEnterMultiline => {
            "Queue follow-ups while the agent runs or steer the current run. Press {modifier} + Enter for single-line prompts or {modifier} + Shift + Enter for multiline prompts to do the opposite for one message."
        }
        SendShortcut::ModEnter => {
            "Queue follow-ups while the agent runs or steer the current run. Press {modifier} + Shift + Enter to do the opposite for one message."
        }
        SendShortcut::Enter => {
            "Queue follow-ups while the agent runs or steer the current run. Press {modifier} + Enter to do the opposite for one message."
        }
    };
    let options = vec![
        (FollowUpBehavior::Queue, t(app, "Queue", &[])),
        (FollowUpBehavior::Steer, t(app, "Steer", &[])),
    ];
    device_choice(app, "follow-up-behavior", field!(follow_up_behavior), options, 120.0)
        .description(with_modifier(app, about))
        .build(app)
}

fn side_threads(app: &App) -> El {
    let about = match client::settings(app).side_thread_open_target {
        SideThreadTarget::Panel => {
            "Where a click opens a subagent, a side chat, or a thread on a linked environment. {modifier}-click or middle-click opens it in the main view instead."
        }
        SideThreadTarget::Main => {
            "Where a click opens a subagent, a side chat, or a thread on a linked environment. {modifier}-click or middle-click opens it in the side panel instead."
        }
    };
    let options = vec![
        (SideThreadTarget::Panel, t(app, "Side panel", &[])),
        (SideThreadTarget::Main, t(app, "Main view", &[])),
    ];
    device_choice(app, "side-thread-open-target", field!(side_thread_open_target), options, 140.0)
        .description(with_modifier(app, about))
        .build(app)
}

fn file_links(app: &App) -> El {
    let options = vec![
        (FileLinkTarget::Dialog, t(app, "Dialog", &[])),
        (FileLinkTarget::Panel, t(app, "Side panel", &[])),
    ];
    let about =
        "Where a click on a file in the chat opens it. The dialog leaves the side panel as it is.";
    device_choice(app, "file-link-open-target", field!(file_link_open_target), options, 140.0)
        .description(t(app, about, &[]))
        .build(app)
}

fn opening(app: &App) -> El {
    device_switch(
        app,
        "open-threads-at-last-user-message",
        "Show your last message at the top with the reply below it, instead of jumping to the end.",
        field!(open_threads_at_last_user_message),
    )
}

fn tool_calls(app: &App) -> El {
    let options = vec![
        (ToolCallVisibility::ShowAll, t(app, "Show all", &[])),
        (ToolCallVisibility::HideSuccessful, t(app, "Hide successful", &[])),
        (ToolCallVisibility::HideAll, t(app, "Hide all", &[])),
        (ToolCallVisibility::Zen, t_in(app, "tool call visibility", "Zen", &[])),
    ];
    let about = "Hide the commands, edits, and searches agents run. Hide successful keeps failures. Zen shows only final answers. Approvals, questions, and errors always show.";
    device_choice(app, "tool-call-visibility", field!(tool_call_visibility), options, 160.0)
        .description(t(app, about, &[]))
        .build(app)
}

fn screen_reader(app: &App) -> Vec<El> {
    let options = vec![
        (ScreenReaderAnnouncements::Status, t(app, "Status only", &[])),
        (ScreenReaderAnnouncements::Messages, t(app, "Status and messages", &[])),
        (ScreenReaderAnnouncements::Everything, t(app, "Everything", &[])),
    ];
    let about = "What a screen reader hears from the open thread: a turn starting, needing you, and ending. Status and messages adds what the agent writes before its last message. Everything adds each step.";
    vec![
        device_choice(
            app,
            "screen-reader-announcements",
            field!(screen_reader_announcements),
            options,
            192.0,
        )
        .description(t(app, about, &[]))
        .build(app),
        device_switch(
            app,
            "screen-reader-window-title",
            "Start the window title with the thread's status, like Needs approval, and its name, so screen readers read them first when you switch apps. Taskbars, shared screens, and time trackers see it too.",
            field!(screen_reader_window_title),
        ),
    ]
}
