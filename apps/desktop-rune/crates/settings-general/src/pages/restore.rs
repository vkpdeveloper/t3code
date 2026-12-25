//! Puts every setting saved on this device back to its default.

use rune::El;
use t3_core::App;
use t3_prefs::client::{self, ClientSettings};
use t3_prefs::{t, ui_state};
use t3_sidebar_chrome as chrome;
use t3_ui::{Button, ButtonKind, ButtonSize, Confirm, Icon, confirm};

use super::{chat, general};

struct Item {
    label: &'static str,
    changed: fn(&ClientSettings, &ClientSettings) -> bool,
    reset: fn(&mut ClientSettings, &ClientSettings),
}

macro_rules! items {
    ($($label:literal: $($field:ident),+;)+) => {
        &[$(Item {
            label: $label,
            changed: |now, default| $(now.$field != default.$field)||+,
            reset: |now, default| { $(now.$field = default.$field.clone();)+ },
        },)+]
    };
}

const ITEMS: &[Item] = items! {
    "Contrast": appearance_contrast;
    "Glass opacity": glass_opacity;
    "Diff colors": diff_color_scheme;
    "Chat width": chat_width;
    "HTML preview width": html_preview_width;
    "Effort display": effort_display;
    "Render math": math_rendering_enabled;
    "Panel animations": panel_animation_duration_ms;
    "Environment identification": environment_identification_mode;
    "Language": language;
    "Show usage consumed": usage_limits_show_used;
    "Time format": timestamp_format;
    "Thread notifications": notification_mode;
    "Only when a thread needs you": notifications_only_when_needed;
    "T3 Connect join requests": host_request_notifications_enabled;
    "In-app notifications": in_app_notifications_enabled;
    "Project Grouping": sidebar_project_grouping_mode;
    "Project order": sidebar_project_sort_order;
    "Working section": sidebar_working_shelf_enabled;
    "Word wrap": word_wrap;
    "Shared panel width": shared_panel_width;
    "Interface font": font_size_interface, font_family_sans;
    "Prompt font": font_size_prompt, font_family_composer;
    "Code font": font_size_code, font_family_code;
    "Terminal font": font_size_terminal, font_family_terminal;
    "Font smoothing": font_smoothing;
    "Sidebar thread rows": sidebar_row_layout;
    "Thread details": thread_details_usage_enabled, thread_details_items, thread_details_order;
    "Default diff file state": diff_files_collapsed;
    "Diff whitespace changes": diff_ignore_whitespace;
    "Diff layout": diff_layout;
    "Open subagents, pull requests, and changes panels proactively": proactive_panels_enabled;
    "Show skills in slash menu": show_skills_in_slash_menu;
    "Rich text composer": composer_rich_text_enabled;
    "Send shortcut": send_shortcut;
    "Follow-up behavior": follow_up_behavior;
    "Open subagents and side chats in": side_thread_open_target;
    "Open file links in": file_link_open_target;
    "Tool calls in chat": tool_call_visibility;
    "Open threads at your last message": open_threads_at_last_user_message;
    "Screen reader announcements": screen_reader_announcements;
    "Screen reader window title": screen_reader_window_title;
    "Unpin confirmation": confirm_thread_unpin;
    "Archive confirmation": confirm_thread_archive;
    "Terminal close confirmation": confirm_terminal_close;
    "Delete confirmation": confirm_thread_delete;
    "Quit shortcut": confirm_quit;
};

fn changed(app: &App) -> Vec<String> {
    let (now, default) = (client::settings(app), ClientSettings::default());
    let links = (!chrome::hidden_links(app).is_empty()).then_some("Navigation entries");
    let images = (!chat::resizes_images(app)).then_some("Resize image attachments");
    let items = ITEMS.iter().filter(|item| (item.changed)(now, &default)).map(|item| item.label);
    links.into_iter().chain(items).chain(images).map(|label| t(app, label, &[])).collect()
}

pub fn button(app: &App) -> El {
    Button::new(t(app, "Restore device defaults", &[]))
        .key("restore-defaults")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .lead(Icon::RotateCcw)
        .disabled(changed(app).is_empty())
        .on_press(|app, tx| {
            let settings = changed(app).join(", ");
            let body = t(app, "This will reset: {settings}.", &[("settings", settings.into())]);
            let question = Confirm::new(t(app, "Restore default settings?", &[]))
                .body(body)
                .action(t(app, "Reset", &[]))
                .danger()
                .on_confirm(|app, tx| {
                    general::show_links(app, tx);
                    ui_state::remove(app, chat::RESIZE_IMAGES);
                    client::update(app, tx, |settings| {
                        let default = ClientSettings::default();
                        for item in ITEMS {
                            (item.reset)(settings, &default);
                        }
                    });
                    tx.animated();
                });
            confirm(app, tx, question);
        })
        .build(app)
}
