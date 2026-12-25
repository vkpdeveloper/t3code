//! What the bot did on its own, newest first.

use rune::{El, Tx, col, row, text};
use t3_core::App;
use t3_prefs::{Arg, t, t_in, tr};
use t3_ui::{Button, ButtonKind, ButtonSize, font};

use super::{Part, details, details_mut, listed, opens, read_part, small};
use crate::chat;
use crate::data::all;
use crate::model::ActivityEntry;

pub const PAGE: u32 = 50;
/// The most runs the server lists at once.
const MOST: u32 = 500;

pub fn view(app: &App) -> El {
    listed(app, Part::Activity, &details(app).activity, |runs| {
        if runs.is_empty() {
            return small(app, t(app, "No runs on its own yet.", &[]));
        }
        let limit = details(app).activity_limit;
        let more = (runs.len() >= limit as usize && limit < MOST).then(|| {
            Button::new(t(app, "Show more", &[]))
                .key("more")
                .kind(ButtonKind::GhostMuted)
                .size(ButtonSize::Xs)
                .on_press(|app: &mut App, _: &mut Tx| {
                    let limit = &mut details_mut(app).activity_limit;
                    *limit = (*limit + PAGE * 2).min(MOST);
                    read_part(app, Part::Activity);
                })
                .build(app)
        });
        let rows = merged(runs).into_iter().map(|(run, quiet)| entry(app, run, quiet));
        col().w_full().gap(8.0).children(rows).child(row().children(more))
    })
}

/// Runs in a row that had nothing to report, as one: the newest, and how many there were.
fn merged(runs: &[ActivityEntry]) -> Vec<(&ActivityEntry, usize)> {
    let mut rows: Vec<(&ActivityEntry, usize)> = Vec::new();
    for run in runs {
        if &*run.outcome != "stayed_quiet" {
            rows.push((run, 0));
        } else if let Some((_, quiet @ 1..)) = rows.last_mut() {
            *quiet += 1;
        } else {
            rows.push((run, 1));
        }
    }
    rows
}

fn trigger(app: &App, run: &ActivityEntry) -> String {
    // Another bot's request names that bot, as long as it still exists.
    if let Some(from) = &run.from_bot_id
        && let Some((_, asker)) = all(app).find(|(_, bot)| bot.id == *from)
    {
        return asker.name.clone();
    }
    if let Some(remote) = &run.from_remote_bot {
        return format!("{} ({})", remote.name, remote.machine);
    }
    let words = match &*run.trigger {
        "webhook" => "From another app",
        "bot_message" => "Bot message",
        "task" => "A helper finished",
        "session" => "Session update",
        "pr" => "Pull request",
        "tag" => "Tagged in a session",
        "reaction" => "Your reaction",
        "brief" => "Morning brief",
        "glance" => "Looked at your screen",
        _ => "Routine",
    };
    t_in(app, "what started a bot's run", words, &[])
}

fn outcome(app: &App, run: &ActivityEntry, quiet: usize) -> String {
    const OUTCOME: &str = "bot run outcome";
    let words = match &*run.outcome {
        "running" => "Running",
        "replied" => "Replied",
        "answered" => {
            return t_in(
                app,
                "bot run outcome, a reply sent to another bot",
                "Answered a bot",
                &[],
            );
        }
        "acted" => {
            let context = "something a bot did to a session it manages";
            return t_in(app, context, "Worked on a session", &[]);
        }
        "stayed_quiet" if quiet > 1 => {
            let count = [("count", Arg::from(quiet as i64))];
            return t(app, "Checked {count} times, nothing to report", &count);
        }
        "stayed_quiet" => "Nothing to report",
        "failed" => "Failed",
        _ => match run.skip_count {
            Some(count) => {
                let words =
                    if count == 1 { "Skipped {count} time" } else { "Skipped {count} times" };
                return t_in(app, OUTCOME, words, &[("count", Arg::from(i64::from(count)))]);
            }
            None => "Skipped",
        },
    };
    t_in(app, OUTCOME, words, &[])
}

fn entry(app: &App, run: &ActivityEntry, quiet: usize) -> El {
    let c = &app.colors;
    let tr = tr(app);
    let now = t3_prefs::now_ms();
    let started = tr.day_time(run.started_at.0, now);
    let when = match run.finished_at.filter(|_| run.skip_count.is_some()) {
        Some(finished) => format!("{started} - {}", tr.day_time(finished.0, now)),
        None => started,
    };
    // An action on a session is the bot's own doing; nothing woke it.
    let about = if &*run.outcome == "acted" || quiet > 1 {
        when
    } else {
        format!("{} · {when}", trigger(app, run))
    };
    let failed = &*run.outcome == "failed";
    let said = outcome(app, run, quiet);
    let tint = if failed { c.error } else { c.text };
    let opened = run.run_id.clone().filter(|_| matches!(&*run.outcome, "replied" | "failed"));
    let name = match opened {
        Some(run) => opens(app, said, font::SMALL_MEDIUM, tint, move |app, tx| {
            chat::reveal_run(app, tx, &run);
        }),
        None => text(said).font(font::SMALL_MEDIUM).color(tint),
    };
    let reason = run.reason.clone().filter(|reason| !reason.is_empty() && quiet < 2);
    col()
        .key(format!("run-{}", run.id))
        .w_full()
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .child(name)
                .child(text(about).font(font::SMALL).color(c.text_muted).truncate().shrink()),
        )
        .children(reason.map(|reason| small(app, reason)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_runs_in_a_row_are_one() {
        let run = |outcome: &str| ActivityEntry { outcome: outcome.into(), ..Default::default() };
        let runs = ["stayed_quiet", "stayed_quiet", "replied", "stayed_quiet"].map(run);
        let counts: Vec<_> = merged(&runs).into_iter().map(|(_, quiet)| quiet).collect();
        assert_eq!(counts, [2, 0, 1]);
    }
}
