//! Checks: how they stand beside the tabs, and each of them in the summary.

use rune::{El, ScrollSpec, col, el, row, text};
use t3_prefs::t;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, Placement, Popover, Tone, font, icon, open_link,
    text_button,
};

use super::menu::tone_of;
use super::{Scene, merge, muted};
use crate::actions;
use crate::logic::{self, ChecksState, ChecksSummary, checks_state, ordered, summarize};
use crate::prompt::Finding;
use crate::state;
use crate::wire::*;
use crate::{handoff, prompt};

fn mark(status: CheckStatus) -> Icon {
    match status {
        CheckStatus::Success => Icon::CircleCheck,
        CheckStatus::Failure | CheckStatus::Cancelled => Icon::CircleX,
        CheckStatus::ActionRequired => Icon::CircleAlert,
        CheckStatus::Pending => Icon::CircleDashed,
        _ => Icon::CircleSlash,
    }
}

fn status_label(check: &Check) -> &'static str {
    match check.status {
        CheckStatus::Pending => "Running",
        CheckStatus::ActionRequired if check.awaits_approval() => "Awaiting approval",
        CheckStatus::ActionRequired => "Awaiting action",
        CheckStatus::Success => "Passed",
        CheckStatus::Failure => "Failed",
        CheckStatus::Cancelled => "Cancelled",
        CheckStatus::Skipped => "Skipped",
        CheckStatus::Neutral | CheckStatus::Unknown => "Neutral",
    }
}

fn summary(scene: &Scene, summary: ChecksSummary) -> String {
    let of = |source: &str, some: usize, total: usize| {
        let args = [("count", (some as i64).into()), ("total", (total as i64).into())];
        t(scene.app, source, &args)
    };
    match summary {
        ChecksSummary::None => scene.t("No checks reported"),
        ChecksSummary::Failing(failed, total) => of("{count} of {total} failing", failed, total),
        ChecksSummary::AwaitingApproval(count) => scene.count(
            "{count, plural, one {{count} workflow} other {{count} workflows}} awaiting approval",
            count,
        ),
        ChecksSummary::AwaitingAction(count) => scene.count(
            "{count, plural, one {{count} check} other {{count} checks}} awaiting action",
            count,
        ),
        ChecksSummary::Running(count, total) => of("{count} of {total} running", count, total),
        ChecksSummary::AllPassed => scene.t("All checks passed"),
        ChecksSummary::Passed(count, total) => of("{count} of {total} passing", count, total),
    }
}

fn tone(state: Option<ChecksState>) -> Tone {
    match state {
        Some(ChecksState::Passing) => Tone::Success,
        Some(ChecksState::Failing) => Tone::Error,
        Some(ChecksState::Pending) => Tone::Warning,
        None => Tone::Neutral,
    }
}

/// Beside the tabs: the button that lets held workflows run, or how the checks stand.
pub fn status(scene: &Scene) -> Option<El> {
    let (app, detail) = (scene.app, scene.detail);
    let action = Action::ApproveWorkflows;
    if logic::can(detail, action) && !scene.pr.is_stale() {
        let label = if scene.narrow { "Approve workflows" } else { "Approve workflows to run" };
        let words =
            merge::Words { rest: scene.t(label), ask: "Confirm approve?", busy: "Approving..." };
        let busy = scene.pr.is_busy(action.as_str());
        let button = merge::twice(scene, "workflows", words, busy, move |app, tx, key| {
            actions::run(app, tx, key, action);
        });
        return Some(button.kind(ButtonKind::WarningOutline).size(ButtonSize::Xs).build(app));
    }
    if detail.checks.is_empty() {
        return None;
    }
    let state = checks_state(&detail.checks);
    let sums = summarize(&detail.checks);
    let icon_of = match state {
        Some(ChecksState::Passing) => Icon::CircleCheck,
        Some(ChecksState::Failing) => Icon::CircleX,
        Some(ChecksState::Pending) => Icon::CircleDashed,
        None => Icon::CircleSlash,
    };
    let trigger = if scene.tight() {
        Button::icon(icon_of, summary(scene, sums))
    } else {
        Button::new(summary(scene, sums)).kind(ButtonKind::GhostMuted)
    };
    let trigger = trigger
        .key("pr-checks-trigger")
        .size(ButtonSize::Xs)
        .lead_el(icon(icon_of, 13.0).color(tone(state).color(app)))
        .build(app);
    let title = scene.t(match state {
        Some(ChecksState::Failing) => "Some checks were not successful",
        Some(ChecksState::Pending) => "Some checks haven't completed yet",
        Some(ChecksState::Passing) => "All checks have passed",
        None => "Checks",
    });
    let popover = Popover::new("pr-checks")
        .label(title.clone())
        .placement(Placement::BottomEnd)
        .padding(12.0)
        .width(340.0);
    Some(popover.build(app, trigger.mr(-8.0), || {
        let heading = text(title).font(font::ROW_MEDIUM).color(app.colors.text).wrap();
        col()
            .w_full()
            .gap(8.0)
            .child(col().gap(2.0).child(heading).child(muted(app, summary(scene, sums))))
            .children(outdated(scene))
            .child(brief(scene))
    }))
}

/// The detail could not be read again, so these may no longer be true.
fn outdated(scene: &Scene) -> Option<El> {
    scene.pr.detail.error.as_ref()?;
    let words = "Check details are out of date. Refresh the pull request to update them.";
    Some(super::remark(scene.app, Tone::Warning, scene.t(words)))
}

/// Checks that need attention, with the finished ones behind a button.
fn brief(scene: &Scene) -> El {
    let checks = ordered(&scene.detail.checks);
    let live = checks.iter().filter(|check| check.failed() || check.waits()).count();
    let folds = live > 0 && live < checks.len();
    let all = scene.pr.is_open("checks-all", false);
    let shown = if folds && !all { live } else { checks.len() };
    let rows =
        checks[..shown].iter().enumerate().map(|(at, check)| check_row(scene, check, at, false));
    let more = folds.then(|| {
        let label = scene.t(if all { "Show less" } else { "Show all" });
        let flip = scene.on(|app, tx, key| state::flip(app, tx, key, "checks-all"));
        text_button(scene.app, "pr-checks-all", label, flip)
    });
    col()
        .w_full()
        .gap(8.0)
        .child(
            col()
                .key("pr-checks-scroll")
                .w_full()
                .max_h(256.0)
                .scroll(ScrollSpec::default())
                .children(rows),
        )
        .children(more)
}

fn check_row(scene: &Scene, check: &Check, index: usize, fixes: bool) -> El {
    let (app, c) = (scene.app, &scene.app.colors);
    let id = format!("check-{index}-{}", check.name);
    let fix = (fixes && check.failed() && scene.detail.state == State::Open).then(|| {
        let check = check.clone();
        let hand = scene.on(move |app, tx, key| {
            handoff::hand_off(app, tx, key, |detail, beside| {
                prompt::fix(detail, Finding::Check(&check), beside)
            });
        });
        fix_button(scene, format!("{id}-fix"), hand)
    });
    let details = check.url.clone().map(|url| {
        text_button(app, format!("{id}-details"), scene.t("Details"), move |app, tx| {
            open_link(app, tx, &url);
        })
    });
    let about = check.description.clone().filter(|text| !text.is_empty());
    row()
        .key(id)
        .w_full()
        .min_h(28.0)
        .gap(8.0)
        .items_center()
        .child(icon(mark(check.status), 14.0).color(tone_of(check.status).color(app)))
        .child(
            text(check.name.clone())
                .font(font::ROW)
                .color(c.text)
                .truncate()
                .shrink()
                .min_w(0.0)
                .grow(1.0)
                .help(about.unwrap_or_else(|| check.name.clone())),
        )
        .children(fix)
        .child(muted(app, scene.t(status_label(check))).nowrap())
        .children(details)
}

/// "Fix" beside the composer, "Fix in a thread" anywhere else.
pub fn fix_button(
    scene: &Scene,
    key: String,
    run: impl Fn(&mut t3_core::App, &mut rune::Tx) + 'static,
) -> El {
    let busy = scene.app.get::<state::Panels>().handing_off;
    let label = if scene.in_thread() || scene.narrow { "Fix" } else { "Fix in a thread" };
    Button::new(scene.t(label))
        .key(key)
        .lead(Icon::Wrench)
        .size(ButtonSize::Xs)
        .kind(ButtonKind::GhostMuted)
        .disabled(busy)
        .on_press(run)
        .build(scene.app)
}

/// The summary's own list of checks.
pub fn section(scene: &Scene) -> El {
    let checks = ordered(&scene.detail.checks);
    if checks.is_empty() {
        return muted(scene.app, scene.t("No checks reported."));
    }
    let stale = outdated(scene).map(|note| el().w_full().pb(6.0).child(note));
    let rows = checks.iter().enumerate().map(|(at, check)| {
        let line = if at == 0 { 0.0 } else { 1.0 };
        el().w_full()
            .py(2.0)
            .border_sides([line, 0.0, 0.0, 0.0], scene.app.colors.hairline)
            .child(check_row(scene, check, at, true))
    });
    col().w_full().children(stale).children(rows)
}

/// How many need attention, for the section's heading.
pub fn count(scene: &Scene) -> Option<El> {
    let checks = &scene.detail.checks;
    if checks.is_empty() {
        return None;
    }
    let words = summary(scene, summarize(checks));
    let ink = tone(checks_state(checks)).color(scene.app);
    Some(text(words).font(font::SMALL).color(ink).nowrap())
}
