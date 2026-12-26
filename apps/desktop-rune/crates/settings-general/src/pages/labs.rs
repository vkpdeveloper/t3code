//! Features that are still changing.

use rune::{Cx, El, col, row, text};
use t3_core::App;
use t3_prefs::server::{self, ServerSettings};
use t3_prefs::{client, t};
use t3_ui::{Button, ButtonSize, Icon, Tone, font, icon, settings_card};

use super::{nested, page};
use crate::rows::{Scoped, device_switch, field, number, section};
use crate::scope::Kind;

pub fn view(app: &App, _cx: &mut Cx<App>) -> El {
    let warning = (!client::settings(app).labs_warning_accepted).then(|| warning(app));
    page(warning.into_iter().chain([section(app, "Beta", beta(app))]))
}

fn warning(app: &App) -> El {
    let c = &app.colors;
    let title = text(t(app, "These are EXPERIMENTAL features.", &[]));
    let body = text(t(app, "Things here can break, change and disappear at any point", &[]));
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(title.font(font::BODY_MEDIUM).color(c.text).wrap().shrink())
        .child(body.font(font::SMALL).color(c.text_muted).wrap().shrink());
    let dismiss = Button::icon(Icon::X, t(app, "Dismiss", &[]))
        .key("labs-warning-dismiss")
        .size(ButtonSize::Xs)
        .on_press(|app, tx| {
            client::update(app, tx, |settings| settings.labs_warning_accepted = true);
            tx.animated();
        });
    let mark = icon(Icon::TriangleAlert, 16.0).color(Tone::Warning.color(app));
    let line = row().w_full().gap(12.0).px(16.0).py(12.0).child(mark).child(words);
    settings_card(app).child(line.child(dismiss.build(app)))
}

fn beta(app: &App) -> Vec<El> {
    let scoped = Scoped::new(app);
    let say = |source: &str| t(app, source, &[]);
    let device = client::settings(app);
    let mut rows = vec![device_switch(
        app,
        "boring-sidebar",
        "Group sidebar threads into project folders. Pinned threads stay on top, and Snoozed and Settled stay below the folders.",
        field!(boring_sidebar_enabled),
    )];
    if device.boring_sidebar_enabled {
        let multiline = device_switch(
            app,
            "boring-sidebar-multiline",
            "Show folder threads on two lines: the title, then the items you place on the sidebar thread card in Appearance.",
            field!(boring_sidebar_multiline_rows),
        );
        rows.push(nested(app, multiline));
    }
    rows.extend([
        scoped
            .switch(app, "thread-groups", "threadGroupsEnabled", "In the sidebar, choose Add to group… or Move to group… (under Organize if shown). Forks and agent-started threads join automatically. Subagents stay separate.", field!(thread_groups_enabled))
            .build(app),
        device_switch(
            app,
            "thread-group-tint",
            "Tint a thread group and its threads with the group's icon color.",
            field!(sidebar_thread_group_tint),
        ),
    ]);
    rows.extend(scoped.having(app, "botsEnabled").map(|scoped| {
        scoped
            .switch(app, "bots", "botsEnabled", "Keep long-lived agents with one job each, in the sidebar. A bot has its own thread, memory and files on this machine, and can run on a schedule. Turn it on for each machine.", field!(bots_enabled))
            .build(app)
    }));
    #[cfg(any(windows, target_os = "linux"))]
    rows.push(device_switch(
        app,
        "keep-running-in-tray",
        if cfg!(target_os = "linux") {
            "Closing the window keeps T3 Code running in the system tray, so agents and remote connections keep working. Open or quit it from the tray icon. If your desktop has no system tray, closing the window quits T3 Code."
        } else {
            "Closing the window keeps T3 Code running in the system tray, so agents and remote connections keep working. Open or quit it from the tray icon."
        },
        field!(keep_running_in_tray),
    ));
    rows.extend([
        device_switch(
            app,
            "thread-popout-windows",
            "Open a thread in its own window, from its title or right-click menu.",
            field!(thread_popout_windows_enabled),
        ),
        scoped
            .switch(app, "guest-links", "guestSharingEnabled", "Share a thread with a guest who watches it live in a browser and sends messages you approve. Needs T3 Connect: sign in and link this machine in Sharing & access. Turning it off stops every guest link.", field!(guest_sharing_enabled))
            .build(app),
        scoped
            .switch(app, "workflows-beta", "workflowsEnabled", "Run multi-step workflows from files in the workflows folder of this server's T3 home. Open them from the command palette. While off, nothing in that folder runs; runs wait until it is on again.", field!(workflows_enabled))
            .build(app),
    ]);
    if scoped.shown(app, field!(workflows_enabled)).value {
        rows.push(nested(app, skipped_runs(app, &scoped)));
    }
    let names = [
        ("providers", "Codex, Claude, Pi, OpenCode 1.x".into()),
        ("openCode", "OpenCode 2.3.1+".into()),
    ];
    let compaction = "Prepare context while the agent works with {providers}. For {openCode}, changes apply the next time T3 Code starts the server. In Codex tests, pauses fell from 7–8 seconds to about 20 ms. Codex requires remote compaction v2 and applies changes on the next turn.";
    rows.push(
        scoped
            .switch(
                app,
                "background-compaction-beta",
                "backgroundCompactionEnabled",
                "",
                field!(background_compaction_enabled),
            )
            .description(t(app, compaction, &names))
            .build(app),
    );
    if everywhere_can(app, &scoped, "fastWorktreeCheckout") {
        let about = if scoped
            .targets
            .iter()
            .any(|target| server::capability(app, &target.environment, "createWorktreeAhead"))
        {
            "On Windows and Linux, prepares a new thread’s worktree while you type. If you don’t send, it’s deleted after five minutes. On a Mac, clones new worktrees from a cached checkout, which is deleted when you turn this off."
        } else {
            "On a Mac, clone new worktrees from a checkout cached in the T3 home folder instead of writing every file. Uses Git’s normal checkout when it can’t. Turning it off deletes the cache."
        };
        rows.push(
            scoped
                .switch(
                    app,
                    "worktree-fast-checkout",
                    "fastWorktreeCheckout",
                    about,
                    field!(fast_worktree_checkout),
                )
                .build(app),
        );
    }
    if everywhere_can(app, &scoped, "deleteOldToolCalls") {
        rows.push(
            scoped
                .switch(app, "delete-old-tool-calls", "deleteOldToolCalls", "", field!(delete_old_tool_calls))
                .description(say("Permanently delete tool calls and reasoning after a subagent is idle for 2 days or another thread for 30 days, and long tool input and output from before a compaction after 2 days. Messages and answers stay. Runs only when the database is over 1 GiB."))
                .build(app),
        );
    }
    rows
}

/// Whether every server in the scope has the feature, for settings a project cannot change.
fn everywhere_can(app: &App, scoped: &Scoped, capability: &str) -> bool {
    matches!(scoped.kind, Kind::All | Kind::Environment)
        && !scoped.targets.is_empty()
        && scoped
            .targets
            .iter()
            .all(|target| server::capability(app, &target.environment, capability))
}

fn skipped_runs(app: &App, scoped: &Scoped) -> El {
    let id = "workflow-skipped-runs";
    let setting = field!(ServerSettings, workflow_skipped_runs_kept);
    let shown = scoped.shown(app, setting);
    let value = (!shown.mixed).then_some(shown.value);
    let target = scoped.clone();
    let label = crate::index::title(app, id);
    let control = number(app, id.into(), &label, value, 0..=10_000, 96.0, move |app, kept, tx| {
        target.set(app, tx, setting, kept);
    });
    scoped
        .row(app, id, "workflowSkippedRunsKept", setting)
        .description(t(app, "How many skipped runs each workflow keeps in its history. Older skipped runs are deleted; runs that did something are always kept.", &[]))
        .control(control)
        .build(app)
}
