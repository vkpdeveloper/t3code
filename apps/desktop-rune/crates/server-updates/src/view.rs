//! The pieces the places that show servers are built from.

use rune::{El, LiveRegion, Side, Tx, col, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, EnvironmentId, Route};
use t3_prefs::{t, t_in, ui_state};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, Toast, font, icon, motion, status_dot, text_button, toast,
};

use crate::run::{self, Progress, Stage, split_link};
use crate::{Behind, DISMISSED, Offer, Servers, all_behind, behind, label, offer, progress};

/// The button for a server that is behind: update it, try again, or copy what to run there.
pub fn action(app: &App, environment: &EnvironmentId) -> Option<El> {
    if !app.environments.contains_key(environment) {
        return None;
    }
    if run::is_running(app, environment) {
        return None;
    }
    let state = progress(app, environment);
    let behind = behind(app, environment)?;
    let offer = offer(app, environment)?;
    let words = match &offer {
        Offer::Update { .. } | Offer::NotAllowed if state.is_some() => t(app, "Retry", &[]),
        Offer::Update { .. } | Offer::NotAllowed => {
            t_in(app, "verb, updates the server", "Update", &[])
        }
        Offer::Command { updates: true, .. } => t(app, "Copy update command", &[]),
        Offer::Command { updates: false, .. } => t(app, "Copy relaunch command", &[]),
        Offer::Told(_) => return None,
    };
    let args = [
        ("serverVersion", behind.server.as_str().into()),
        ("clientVersion", behind.app.as_str().into()),
    ];
    let environment = environment.clone();
    let button = Button::new(words)
        .key(format!("server-update-{environment}"))
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Xs)
        .tooltip(t(app, "Update available: {serverVersion} → {clientVersion}", &args))
        .disabled(offer == Offer::NotAllowed)
        .on_press(move |app, tx| match crate::offer(app, &environment) {
            Some(Offer::Command { command, updates }) => {
                copy(app, tx, &environment, command, updates);
            }
            _ => run::update(app, tx, &environment),
        });
    Some(button.build(app))
}

fn copy(app: &mut App, tx: &mut Tx, environment: &str, command: String, updates: bool) {
    let (title, words) = if updates {
        (
            "Update command copied",
            "Run `{command}` on {serverLabel}, then restart t3 with your usual options.",
        )
    } else {
        (
            "Relaunch command copied",
            "Stop t3 on {serverLabel}, then relaunch with `{command}` using the same subcommand and options. This does not update an installed t3 command.",
        )
    };
    let args =
        [("command", command.as_str().into()), ("serverLabel", label(app, environment).into())];
    let notice = Toast::success(t(app, title, &[])).description(t(app, words, &args));
    t3_ui::copy(tx, command);
    toast(app, tx, notice);
}

fn stage_words(app: &App, stage: Stage) -> String {
    t(app, if stage == Stage::Downloading { "Downloading…" } else { "Restarting…" }, &[])
}

/// How an update goes, or why there is no button for one.
pub fn line(app: &App, environment: &str) -> Option<El> {
    let c = &app.colors;
    let words = |words: String, ink| text(words).font(font::SMALL).color(ink).wrap().shrink();
    let line = || row().w_full().gap(8.0).items_center().transition(motion::rise());
    match progress(app, environment) {
        Some(Progress::Running(stage)) => Some(
            line()
                .key("server-update-running")
                .live_region(LiveRegion::Polite)
                .child(status_dot(c.text, 6.0))
                .child(words(stage_words(app, stage), c.text)),
        ),
        Some(Progress::Failed(message)) => {
            let (message, link) = split_link(message);
            let link = link.map(str::to_owned).map(|link| {
                text_button(app, "server-update-more", t(app, "More info", &[]), move |_, tx| {
                    let _ = tx.open_url(&link);
                })
            });
            Some(
                line()
                    .key("server-update-failed")
                    .role("alert")
                    .child(status_dot(c.error, 6.0))
                    .child(words(message.to_owned(), c.error).selectable(true))
                    .children(link),
            )
        }
        None => {
            match offer(app, environment).filter(|_| app.environments.contains_key(environment)) {
                Some(Offer::Told(why)) => {
                    Some(line().key("server-update-told").child(words(why, c.text_muted)))
                }
                _ => None,
            }
        }
    }
}

/// Updates every server that can be, once there are several.
pub fn update_all(app: &App) -> Option<El> {
    let ready: Vec<EnvironmentId> = all_behind(app)
        .into_iter()
        .map(|(id, _)| id)
        .filter(|id| !run::is_running(app, id))
        .filter(|id| matches!(offer(app, id), Some(Offer::Update { .. })))
        .collect();
    (ready.len() > 1).then(|| {
        Button::new(t(app, "Update all", &[]))
            .key("server-update-all")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Sm)
            .on_press(move |app, tx| run::update_many(app, tx, ready.clone()))
            .build(app)
    })
}

/// Over the message box of a thread, while the server it lives on updates or could not.
pub fn banner(app: &App, environment: &EnvironmentId) -> Option<El> {
    let c = &app.colors;
    let state = progress(app, environment)?;
    let name = label(app, environment);
    let named = |text: &str| t(app, text, &[("environment", name.as_str().into())]);
    let (title, words, ink) = match state {
        Progress::Running(stage) => {
            (named("Updating {environment} server"), stage_words(app, stage), c.text_muted)
        }
        Progress::Failed(message) => (
            named("Could not update {environment} server"),
            split_link(message).0.to_owned(),
            c.error,
        ),
    };
    let is_failed = matches!(state, Progress::Failed(_));
    let lines = col()
        .grow(1.0)
        .w(0.0)
        .child(text(title).font(font::ROW).color(c.text).wrap())
        .child(text(words).font(font::SMALL).color(c.text_muted).wrap().max_lines(3));
    let close = is_failed.then(|| {
        let environment = environment.clone();
        Button::icon(Icon::X, t(app, "Dismiss update notice", &[]))
            .key("server-update-dismiss")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Sm)
            .on_press(move |app, tx| run::dismiss(app, tx, &environment))
            .build(app)
    });
    let mark = if is_failed { Icon::TriangleAlert } else { Icon::Download };
    Some(
        row()
            .key("server-update-banner")
            .w_full()
            .pl(16.0)
            .pr(8.0)
            .py(8.0)
            .gap(8.0)
            .items_center()
            .live_region(LiveRegion::Polite)
            .child(icon(mark, 16.0).color(ink))
            .child(lines)
            .children(is_failed.then(|| action(app, environment)).flatten())
            .children(close),
    )
}

/// What the notice in the sidebar is about.
enum Notice {
    Updating(Vec<(EnvironmentId, Stage)>),
    Failed(Vec<EnvironmentId>),
    Behind(Vec<(EnvironmentId, Behind)>),
}

fn dismissal(environment: &str, behind: &Behind) -> String {
    format!("{environment}:{}:{}", behind.app, behind.server)
}

fn notice(app: &App) -> Option<Notice> {
    let known = crate::servers(app)?;
    let (mut updating, mut failed) = (Vec::new(), Vec::new());
    for id in known.runs.keys() {
        match progress(app, id)? {
            Progress::Running(stage) => updating.push((id.clone(), stage)),
            Progress::Failed(_) => failed.push(id.clone()),
        }
    }
    updating.sort_by_cached_key(|(id, _)| label(app, id));
    failed.sort_by_cached_key(|id| label(app, id));
    if !updating.is_empty() {
        return Some(Notice::Updating(updating));
    }
    if !failed.is_empty() {
        return Some(Notice::Failed(failed));
    }
    let mut behind = all_behind(app);
    behind.retain(|(id, behind)| !known.dismissed.contains(&dismissal(id, behind)));
    (!behind.is_empty()).then_some(Notice::Behind(behind))
}

/// The notice above the sidebar's footer. It opens the connection settings.
pub fn pill(app: &App) -> Option<El> {
    let c = &app.colors;
    let notice = notice(app)?;
    let about = |count: usize, one: Option<&EnvironmentId>, single: &str, many: &str| match one {
        Some(id) if count == 1 => t(app, single, &[("environment", label(app, id).into())]),
        _ => t(app, many, &[("count", (count as i64).into())]),
    };
    let (mark, tint, fill, title, help) = match &notice {
        Notice::Updating(all) => {
            let title = about(
                all.len(),
                all.first().map(|(id, _)| id),
                "Updating {environment} server",
                "{count, plural, one {Updating {count} machine} other {Updating {count} machines}}",
            );
            let line = |(id, stage): &(EnvironmentId, Stage)| {
                format!("{}: {}", label(app, id), stage_words(app, *stage))
            };
            let help = all.iter().map(line).collect::<Vec<_>>();
            (Icon::Download, c.text_muted, c.raised, title, help)
        }
        Notice::Failed(all) => {
            let title = about(
                all.len(),
                all.first(),
                "Could not update {environment} server",
                "{count, plural, one {Could not update {count} machine} other {Could not update {count} machines}}",
            );
            let line = |id: &EnvironmentId| match progress(app, id) {
                Some(Progress::Failed(message)) => split_link(message).0.to_owned(),
                _ => String::new(),
            };
            let help = all.iter().map(line).collect();
            (Icon::TriangleAlert, c.error, c.error.alpha(0.12), title, help)
        }
        Notice::Behind(all) => {
            let title = about(
                all.len(),
                None,
                "",
                "{count, plural, one {Update available for {count} machine} other {Update available for {count} machines}}",
            );
            let line = |(id, behind): &(EnvironmentId, Behind)| {
                format!("{}: {} → {}", label(app, id), behind.server, behind.app)
            };
            let help = all.iter().map(line).collect();
            (Icon::CircleArrowUp, c.text_muted, c.raised, title, help)
        }
    };
    let words = row()
        .key("sidebar-server-update-open")
        .grow(1.0)
        .w(0.0)
        .min_h(28.0)
        .pl(8.0)
        .py(4.0)
        .gap(6.0)
        .center_y()
        .radius(8.0)
        .role("button")
        .label(title.clone())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .help(help.join("\n"))
        .help_side(Side::Top)
        .on_press(|app: &mut App, tx: &mut Tx| {
            app.emit(tx, Navigate(Route::Settings("connections")));
        })
        .child(icon(mark, 14.0).color(tint))
        .child(text(title).font(font::TINY_MEDIUM).color(c.text).wrap().max_lines(2).shrink());
    let pill = row()
        .key("sidebar-server-update")
        .w_full()
        .center_y()
        .radius(8.0)
        .fill(fill)
        .live_region(LiveRegion::Polite)
        .transition(motion::swap())
        .child(words);
    let close = Button::icon(Icon::X, t(app, "Dismiss update notice", &[]))
        .key("sidebar-server-update-dismiss")
        .size(ButtonSize::Micro)
        .tooltip_side(Side::Top);
    let close = match notice {
        Notice::Updating(_) => return Some(pill),
        Notice::Failed(all) => {
            close.on_press(move |app, tx| all.iter().for_each(|id| run::dismiss(app, tx, id)))
        }
        Notice::Behind(all) => close.on_press(move |app, tx| {
            let keys = all.iter().map(|(id, behind)| dismissal(id, behind));
            let dismissed = &mut app.get_mut::<Servers>().dismissed;
            dismissed.extend(keys);
            let dismissed = dismissed.clone();
            ui_state::set(app, DISMISSED, &dismissed);
            tx.animated();
        }),
    };
    Some(pill.pr(4.0).child(close.build(app)))
}
