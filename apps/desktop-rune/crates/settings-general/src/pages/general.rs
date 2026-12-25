//! Notifications, sidebar, confirmations, display and privacy.

use rune::{Cx, El};
use t3_core::App;
use t3_prefs::client::{
    self, ConfirmQuit, NotificationMode, ProjectGrouping, ProjectSort, TimestampFormat,
};
use t3_prefs::{LANGUAGES, t, t_in, ui_state};
use t3_sidebar_chrome as chrome;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, MenuItem, Toggle, menu};

use super::{page, telemetry_view};
use crate::index;
use crate::rows::{device, device_choice, device_switch, device_toggle, field, named, section};

/// How projects were grouped before grouping was turned off.
const LAST_GROUPING: &str = "settings.lastProjectGrouping";

pub fn view(app: &App, _cx: &mut Cx<App>) -> El {
    page([
        section(app, "Notifications", notifications(app)),
        section(app, "Sidebar", sidebar(app)),
        section(app, "Confirmations", confirmations(app)),
        section(app, "Display", display(app)),
        section(app, "Privacy & telemetry", telemetry_view::rows(app)),
    ])
}

fn notifications(app: &App) -> Vec<El> {
    let say = |source: &str| t(app, source, &[]);
    let modes = vec![
        (NotificationMode::Off, say("Off")),
        (NotificationMode::Notifications, say("Notifications only")),
        (NotificationMode::Sound, say("Sound only")),
        (NotificationMode::NotificationsAndSound, say("Notifications with sound")),
    ];
    let off = client::settings(app).notification_mode == NotificationMode::Off;
    let about = "System alerts when a thread finishes, fails, or needs input or approval. Applies to this device while T3 Code is open.";
    vec![
        device_choice(app, "thread-notifications", field!(notification_mode), modes, 200.0)
            .description(say(about))
            .build(app),
        device_toggle(
            app,
            "notifications-only-when-needed",
            field!(notifications_only_when_needed),
            off,
        )
        .description(say("Approvals, questions and failures. Finished turns stay quiet."))
        .build(app),
        device_switch(
            app,
            "in-app-notifications",
            "Show a toast when another thread finishes, fails, or needs input or approval while this app has focus.",
            field!(in_app_notifications_enabled),
        ),
        device_switch(
            app,
            "host-request-notifications",
            "Show a notification when a machine asks to join. Dismissing or rejecting a request silences new notifications for 24 hours.",
            field!(host_request_notifications_enabled),
        ),
    ]
}

/// Page links in the sidebar, as `t3-sidebar-chrome` names them.
fn links(app: &App) -> [(&'static str, Icon, String); 3] {
    let issues = t_in(app, "sidebar link to the list of issues", "Issues", &[]);
    [
        ("pullRequests", Icon::GitPullRequestArrow, t(app, "Pull requests", &[])),
        ("issues", Icon::CircleDot, issues),
        ("usage", Icon::ChartNoAxesColumn, t(app, "Usage", &[])),
    ]
}

fn navigation_entries(app: &App) -> El {
    let hidden = |link: &str| chrome::hidden_links(app).iter().any(|known| known == link);
    let links = links(app);
    let shown = links.iter().filter(|(link, ..)| !hidden(link)).count();
    let count = [("shown", (shown as i64).into()), ("total", (links.len() as i64).into())];
    let trigger = Button::new(t(app, "{shown} of {total} on", &count))
        .key("navigation-entries-trigger")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .chevron()
        .build(app);
    let items = links.map(|(link, mark, label)| {
        let hide = !hidden(link);
        MenuItem::new(label)
            .key(link)
            .icon(mark)
            .checked(hide)
            .keep_open()
            .on_select(move |app, tx| chrome::set_link_hidden(app, tx, link, hide))
    });
    let row = named(app, "navigation-entries")
        .description(t(
            app,
            "Choose which links appear in the sidebar. Settings always stays visible. Saved on this device.",
            &[],
        ))
        .control(menu(app, "navigation-entries-menu", trigger, |menu| menu.items(items)));
    if shown == 3 {
        return row.build(app);
    }
    row.on_reset(show_links).build(app)
}

pub fn show_links(app: &mut App, tx: &mut rune::Tx) {
    for link in chrome::hidden_links(app).to_vec() {
        chrome::set_link_hidden(app, tx, &link, false);
    }
}

fn sidebar(app: &App) -> Vec<El> {
    let say = |source: &str| t(app, source, &[]);
    let mode = client::settings(app).sidebar_project_grouping_mode;
    let grouping = Toggle::new(
        "project-grouping-switch",
        index::title(app, "project-grouping"),
        mode != ProjectGrouping::Separate,
    )
    .hide_label()
    .on_change(move |app, on, tx| {
        let next = if on {
            ui_state::get(app, LAST_GROUPING).unwrap_or(ProjectGrouping::Repository)
        } else {
            ui_state::set(app, LAST_GROUPING, &mode);
            ProjectGrouping::Separate
        };
        client::update(app, tx, |s| s.sidebar_project_grouping_mode = next);
    })
    .switch(app);
    let orders = vec![
        (ProjectSort::UpdatedAt, say("Last user message")),
        (ProjectSort::CreatedAt, say("Created at")),
        (ProjectSort::Manual, say("Manual")),
    ];
    vec![
        navigation_entries(app),
        device(app, "project-grouping", field!(sidebar_project_grouping_mode))
            .description(say("Combine matching repositories across environments."))
            .control(grouping)
            .build(app),
        device_choice(app, "project-order", field!(sidebar_project_sort_order), orders, 180.0)
            .description(say(
                "Order of projects in the sidebar project picker and command palette.",
            ))
            .build(app),
        device_switch(
            app,
            "working-shelf",
            "Fold working and monitoring threads into a Working section. They return to the top of the inbox when they need you. The boring sidebar in Labs has no Working section.",
            field!(sidebar_working_shelf_enabled),
        ),
    ]
}

fn confirmations(app: &App) -> Vec<El> {
    let quits = vec![
        (ConfirmQuit::Direct, t(app, "Direct", &[])),
        (ConfirmQuit::Hold, t(app, "Hold", &[])),
        (ConfirmQuit::DoubleClick, t(app, "Double press", &[])),
    ];
    vec![
        device_switch(
            app,
            "unpin-confirmation",
            "Ask before unpinning a thread from the pinned section.",
            field!(confirm_thread_unpin),
        ),
        device_switch(
            app,
            "archive-confirmation",
            "Require a second click on the inline archive action before a thread is archived.",
            field!(confirm_thread_archive),
        ),
        device_switch(
            app,
            "delete-confirmation",
            "Ask before deleting a thread and its chat history.",
            field!(confirm_thread_delete),
        ),
        device_switch(
            app,
            "terminal-close-confirmation",
            "Ask before closing terminals and stopping their running processes.",
            field!(confirm_terminal_close),
        ),
        device_choice(app, "quit-confirmation", field!(confirm_quit), quits, 150.0)
            .description(t(app, "Hold mode also quits on two quick presses.", &[]))
            .build(app),
    ]
}

fn display(app: &App) -> Vec<El> {
    let say = |source: &str| t(app, source, &[]);
    let system = || say("System default");
    let languages = std::iter::once(("system".to_owned(), system()))
        .chain(LANGUAGES.iter().map(|l| (l.code.to_owned(), l.name.to_owned())))
        .collect();
    let language = crate::rows::choice(
        app,
        "language",
        languages,
        Some(client::settings(app).language.clone()),
        200.0,
        false,
        |app, code, tx| client::update(app, tx, |s| s.language = code),
    );
    let clocks = vec![
        (TimestampFormat::Locale, system()),
        (TimestampFormat::TwelveHour, say("12-hour")),
        (TimestampFormat::TwentyFourHour, say("24-hour")),
    ];
    vec![
        device_switch(
            app,
            "usage-limits-show-used",
            "Fill usage limit bars from 0% to 100% used instead of draining the remaining allowance.",
            field!(usage_limits_show_used),
        ),
        device(app, "language", field!(language))
            .description(say("System default follows your browser or OS language."))
            .control(language)
            .build(app),
        device_choice(app, "time-format", field!(timestamp_format), clocks, 160.0)
            .description(say("System default follows your browser or OS clock preference."))
            .build(app),
    ]
}
