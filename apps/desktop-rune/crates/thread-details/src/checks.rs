//! A pull request's checks: how they stand together, and the list behind the count.

use rune::{Color, El, ScrollFade, ScrollSpec, Tx, col, row, text};
use t3_core::App;
use t3_prefs::{t, t_in};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, Placement, Popover, busy_mark, font, icon, text_button,
};

use crate::feed::Check;
use crate::state::{set_shown, shown};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rollup {
    Failing,
    Pending,
    Passing,
}

fn has_failed(check: &Check) -> bool {
    matches!(&*check.status, "failure" | "cancelled")
}

fn waits_for_user(check: &Check) -> bool {
    check.status == "action-required"
}

/// None when nothing ran that says anything either way.
pub(crate) fn rollup(checks: &[Check]) -> Option<Rollup> {
    if checks.iter().any(has_failed) {
        Some(Rollup::Failing)
    } else if checks.iter().any(|it| it.status == "pending" || waits_for_user(it)) {
        Some(Rollup::Pending)
    } else {
        checks.iter().any(|it| it.status == "success").then_some(Rollup::Passing)
    }
}

/// Whether asking again soon would tell nothing new.
pub(crate) fn is_settled(checks: &[Check]) -> bool {
    let is_real = |check: &&Check| check.placeholder != Some(true);
    !checks.iter().filter(is_real).any(|it| it.status == "pending" || waits_for_user(it))
}

struct Counts {
    failed: i64,
    running: i64,
    waiting: i64,
    passed: i64,
    total: i64,
}

fn counts(checks: &[Check]) -> Counts {
    let count = |is: fn(&Check) -> bool| checks.iter().filter(|check| is(check)).count() as i64;
    Counts {
        failed: count(has_failed),
        running: count(|check| check.status == "pending"),
        waiting: count(waits_for_user),
        passed: count(|check| check.status == "success"),
        total: checks.len() as i64,
    }
}

/// "2 of 9 running · 1 failed"
pub(crate) fn summary(app: &App, checks: &[Check]) -> String {
    let Counts { failed, running, waiting, passed, total } = counts(checks);
    if total == 0 {
        return t(app, "No checks reported", &[]);
    }
    let mut parts = Vec::new();
    if running > 0 {
        parts.push(t3_prefs::t!(app, "{n} of {total} running", n = running, total = total));
    }
    if waiting > 0 {
        parts.push(t3_prefs::t!(app, "{n} of {total} awaiting action", n = waiting, total = total));
    }
    if failed > 0 && parts.is_empty() {
        parts.push(t3_prefs::t!(app, "{n} of {total} failing", n = failed, total = total));
    } else if failed > 0 {
        parts.push(t3_prefs::t!(app, "{n} failed", n = failed));
    }
    if !parts.is_empty() {
        return parts.join(" · ");
    }
    if passed == total {
        return t(app, "All checks passed", &[]);
    }
    t3_prefs::t!(app, "{n} of {total} passing", n = passed, total = total)
}

fn count_label(app: &App, checks: &[Check]) -> Option<String> {
    let Counts { failed, running, waiting, .. } = counts(checks);
    if failed > 0 {
        Some(t3_prefs::t!(app, "{n} failed", n = failed))
    } else if waiting > 0 {
        Some(t3_prefs::t!(app, "{n} awaiting action", n = waiting))
    } else {
        (running > 0).then(|| t3_prefs::t!(app, "{n} running", n = running))
    }
}

fn status_mark(app: &App, status: &str) -> El {
    let c = &app.colors;
    let (glyph, color) = match status {
        "pending" => return busy_mark(app, 14.0),
        "action-required" => (Icon::CircleDot, c.attention),
        "success" => (Icon::CircleCheck, c.success),
        "failure" => (Icon::CircleX, c.error),
        "cancelled" => (Icon::OctagonX, c.text_faint),
        "skipped" => (Icon::CircleSlash, c.text_faint),
        _ => (Icon::CircleDashed, c.text_faint),
    };
    icon(glyph, 14.0).color(color)
}

fn status_label(app: &App, check: &Check) -> String {
    let is_workflow = check.url.as_deref().is_some_and(|url| url.contains("/actions/runs/"));
    let label = match &*check.status {
        "action-required" if is_workflow => return t(app, "Awaiting approval", &[]),
        "action-required" => return t(app, "Awaiting action", &[]),
        "pending" => "Running",
        "success" => "Passed",
        "failure" => "Failed",
        "cancelled" => "Cancelled",
        "skipped" => "Skipped",
        _ => "Neutral",
    };
    t_in(app, "check status", label, &[])
}

/// The count beside a pull request, which opens the whole list.
pub(crate) fn button(app: &App, key: &str, rollup: Rollup, checks: &[Check]) -> El {
    let c = &app.colors;
    let (heading, glyph, color) = match rollup {
        Rollup::Passing => ("All checks have passed", Icon::CircleCheck, c.success),
        Rollup::Failing => ("Some checks were not successful", Icon::CircleX, c.error),
        Rollup::Pending => ("Some checks haven't completed yet", Icon::CircleDot, c.attention),
    };
    let summary = summary(app, checks);
    let is_running = rollup == Rollup::Pending && !checks.iter().any(waits_for_user);
    let mark = if is_running { busy_mark(app, 14.0) } else { icon(glyph, 14.0).color(color) };
    let words = if rollup == Rollup::Failing { c.error } else { c.text_muted };
    let trigger = row()
        .h(20.0)
        .px(4.0)
        .gap(4.0)
        .items_center()
        .radius(4.0)
        .role("button")
        .label(t3_prefs::t!(app, "Open checks: {summary}", summary = summary.clone()))
        .focusable(true)
        .press_on_return()
        .hover_fill(c.row_hover)
        .focus_ring(1.5, 0.0, c.focus)
        .child(mark)
        .children(count_label(app, checks).map(|label| text(label).font(font::SMALL).color(words)));
    let heading = t(app, heading, &[]);
    Popover::new(key).label(heading.clone()).placement(Placement::BottomStart).width(320.0).build(
        app,
        trigger,
        || list(app, key, heading, summary, checks),
    )
}

fn list(app: &App, key: &str, heading: String, summary: String, checks: &[Check]) -> El {
    let c = &app.colors;
    let all = format!("{key}-all");
    let shows_all = shown(app, &all, 0) > 0;
    let mut open: Vec<&Check> =
        checks.iter().filter(|it| has_failed(it) || waits_for_user(it)).collect();
    open.extend(checks.iter().filter(|it| it.status == "pending"));
    let is_done = |it: &&Check| matches!(&*it.status, "success" | "skipped" | "neutral");
    let done: Vec<&Check> = checks.iter().filter(is_done).collect();
    let folds = !open.is_empty() && !done.is_empty();
    if !folds || shows_all {
        open.extend(done);
    }
    let rows = open.into_iter().enumerate().map(|(index, check)| line(app, key, index, check));
    let rows = col()
        .key(format!("{key}-list"))
        .w_full()
        .max_h(256.0)
        .gap(6.0)
        .scroll(ScrollSpec::default())
        .scroll_fade(ScrollFade::strength(16.0))
        .children(rows);
    let label = if shows_all { t(app, "Show less", &[]) } else { t(app, "Show all", &[]) };
    let toggle = folds.then(|| {
        Button::new(label)
            .key(format!("{key}-toggle"))
            .kind(ButtonKind::Ghost)
            .size(ButtonSize::Xs)
            .expanded(shows_all)
            .on_press(move |app: &mut App, tx: &mut Tx| {
                set_shown(app, tx, &all, usize::from(!shows_all));
            })
            .build(app)
    });
    col()
        .w_full()
        .gap(8.0)
        .items_start()
        .child(text(heading).font(font::ROW_MEDIUM).color(c.text_strong).wrap())
        .child(text(summary).font(font::SMALL).color(c.text_muted).wrap())
        .child(rows)
        .children(toggle)
}

fn line(app: &App, key: &str, index: usize, check: &Check) -> El {
    let c = &app.colors;
    let words = |text_: String, color: Color| text(text_).font(font::SMALL).color(color);
    let about = check.description.clone().filter(|it| !it.is_empty());
    let link = check.url.clone().map(|url| {
        let key = format!("{key}-{index}-details");
        text_button(app, key, t(app, "Details", &[]), move |app, tx| {
            t3_ui::open_link(app, tx, &url);
        })
    });
    row()
        // Names can repeat.
        .key(format!("{key}-{index}-{}", check.name))
        .w_full()
        .min_h(18.0)
        .gap(8.0)
        .items_center()
        .help(about.unwrap_or_else(|| check.name.clone()))
        .child(status_mark(app, &check.status))
        .child(words(check.name.clone(), c.text_prose).truncate().min_w(0.0).shrink().grow(1.0))
        .child(words(status_label(app, check), c.text_muted))
        .children(link)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(status: &str) -> Check {
        Check { status: status.into(), ..Check::default() }
    }

    #[test]
    fn a_failure_outweighs_what_still_runs() {
        let checks = ["success", "pending", "cancelled"].map(check);
        assert_eq!(rollup(&checks), Some(Rollup::Failing));
        assert_eq!(rollup(&checks[..2]), Some(Rollup::Pending));
        assert_eq!(rollup(&checks[..1]), Some(Rollup::Passing));
        assert_eq!(rollup(&["skipped", "neutral"].map(check)), None);
    }

    #[test]
    fn a_stand_in_check_keeps_nothing_waiting() {
        let stand_in = Check { placeholder: Some(true), ..check("pending") };
        assert!(is_settled(&[check("success"), stand_in]));
        assert!(!is_settled(&[check("pending")]));
    }
}
