//! Provider errors and usage limits, with what can be done about them.

use rune::{El, Tx, col, text};
use t3_core::{App, ThreadRef};
use t3_prefs::{now_ms, t, tr};
use t3_store::{
    ErrorItem, Id, Item, LimitRecovery, RecoverLimit, Retry, Status, Store, Thread, Timestamp,
};
use t3_ui::{Button, ButtonSize, Icon, Toast, font, icon, toast};

use crate::line::{self, Line};
use crate::{clock, lifecycle, state};

pub(crate) fn row(app: &App, thread: &ThreadRef, item: &Item, error: &ErrorItem) -> El {
    let c = &app.colors;
    let failure = &error.failure;
    let is_limit = &*failure.class == "usage_limit";
    let failed = item.status == Status::Failed;
    let message = failure.message.trim();
    let title = item.title.as_deref().map(str::trim).filter(|title| !title.is_empty());

    let (label, detail) = match &error.retry {
        Some(retry) => (
            retry_label(app, item.status, is_limit, retry),
            retry_detail(app, message, item, retry),
        ),
        None if is_limit => (limit_label(app, failure.reset_at), None),
        None => {
            let label = title.map_or_else(|| t(app, "Provider error", &[]), str::to_owned);
            let detail = (!message.is_empty() && message != label).then(|| message.to_owned());
            (label, detail)
        }
    };
    let ink = match (failed, is_limit) {
        (true, true) => c.attention,
        (true, false) => c.error,
        _ => c.text_muted,
    };
    let glyph = match (failed, is_limit) {
        (_, true) => Icon::Gauge,
        (true, false) => Icon::TriangleAlert,
        (false, false) => Icon::RotateCcw,
    };
    let words = text(label.clone()).font(line::TEXT).color(ink).wrap().shrink();
    let at = item.completed_at.or(item.started_at).unwrap_or(item.updated_at);
    let mut line =
        Line::new(format!("error-{}", item.id), icon(glyph, 16.0).color(ink), words, label)
            .end_opt(lifecycle::retry(app, thread, item))
            .end(line::note(app, tr(app).time(at.0)));
    if let Some(detail) = detail {
        line = line.below(line::prose(detail, c.text_muted));
    }
    if let Some(url) = failure.verification_url.clone().filter(|url| url.starts_with("https://")) {
        let verify = Button::new(t(app, "Verify Google account", &[]))
            .key(format!("verify-{}", item.id))
            .size(ButtonSize::Xs)
            .trail(Icon::ExternalLink)
            .on_press(move |app, tx| t3_ui::open_link(app, tx, &url));
        line = line.below(rune::row().py(4.0).child(verify.build(app)));
    }
    // Only the turn that was cut off last can still be picked up.
    let latest = app.get::<Store>().thread(thread).and_then(|shell| shell.latest_run_id.as_ref());
    if failed && is_limit && item.run_id.is_some() && item.run_id.as_ref() == latest {
        line = line.below(recovery(app, thread, false));
    }
    line.build(app)
}

fn limit_label(app: &App, reset: Option<Timestamp>) -> String {
    match reset {
        Some(reset) => {
            let time = tr(app).upcoming(reset.0, now_ms());
            t(app, "Usage limit reached. Retry after {time}.", &[("time", time.into())])
        }
        None => t(app, "Usage limit reached.", &[]),
    }
}

fn retry_label(app: &App, status: Status, is_limit: bool, retry: &Retry) -> String {
    let progress = match retry.max_attempts {
        Some(most) => format!("{}/{most}", retry.attempt),
        None => retry.attempt.to_string(),
    };
    let one = retry.attempt == 1 && retry.max_attempts.is_none();
    let words = match status {
        Status::Completed if one => "Provider recovered ({progress} retry)",
        Status::Completed => "Provider recovered ({progress} retries)",
        Status::Failed if is_limit && one => "Usage limit reached after {progress} retry",
        Status::Failed if is_limit => "Usage limit reached after {progress} retries",
        Status::Failed if one => "Provider error after {progress} retry",
        Status::Failed => "Provider error after {progress} retries",
        status if status.is_active() => "Retrying provider ({progress})",
        _ => "Provider retry stopped ({progress})",
    };
    t(app, words, &[("progress", progress.into())])
}

fn retry_detail(app: &App, message: &str, item: &Item, retry: &Retry) -> Option<String> {
    let delay = retry.retry_delay_ms.filter(|_| item.status.is_active()).map(|delay| {
        if delay < 1000 {
            t(app, "Retrying in {n}ms.", &[("n", delay.into())])
        } else {
            t(app, "Retrying in {n}s.", &[("n", delay.div_ceil(1000).into())])
        }
    });
    let parts = [Some(message.to_owned()).filter(|text| !text.is_empty()), delay];
    let parts: Vec<String> = parts.into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// The thread's latest turn, cut off by a usage limit that says when it ends.
struct Limit {
    run: Id,
    reset: Timestamp,
    resumes: bool,
    snoozed: bool,
    passed: bool,
}

fn limit(shell: &Thread) -> Option<Limit> {
    let settled = shell.settled_override.as_deref() == Some("settled");
    let limited = shell.last_error_class.as_deref() == Some("usage_limit");
    if settled || !limited || shell.pending_runtime_request.is_some() || shell.is_working() {
        return None;
    }
    let (run, reset) = (shell.latest_run_id.clone()?, shell.usage_limit_reset_at?);
    if shell.latest_run_completed_at.is_some_and(|stopped| reset <= stopped) {
        return None;
    }
    let passed = reset.0 <= now_ms();
    let planned = |plan: &&LimitRecovery| plan.run_id == run && plan.reset_at == reset;
    let plan = shell.limit_recovery.as_ref().filter(planned);
    let asleep = plan.is_some_and(|plan| plan.snooze == Some(true));
    Some(Limit {
        resumes: plan.is_some_and(|plan| plan.auto_resume),
        snoozed: asleep && shell.snoozed_until == Some(reset) && !passed,
        run,
        reset,
        passed,
    })
}

/// What can be done about a usage limit that stopped the thread: resume at the reset, or sleep
/// until then. Empty when no limit is in the way, or nothing says when it ends.
pub fn limit_recovery(app: &App, thread: &ThreadRef) -> El {
    recovery(app, thread, true)
}

/// `alone` when nothing beside it says when the limit ends.
fn recovery(app: &App, thread: &ThreadRef, alone: bool) -> El {
    let Some(limit) = app.get::<Store>().thread(thread).and_then(|shell| limit(shell)) else {
        return rune::el();
    };
    if !limit.passed {
        // The wording turns over at the reset.
        clock::redraw_at(app, limit.reset.0 + 500);
    }
    let c = &app.colors;
    let time = tr(app).upcoming(limit.reset.0, now_ms());
    let when = match (limit.resumes && !limit.passed, limit.passed) {
        (true, _) => "Resumes {time}",
        (_, true) => "Reset {time}",
        _ => "Resets {time}",
    };
    let says_more = alone || limit.resumes || limit.passed;
    let when = says_more.then(|| {
        let when = t(app, when, &[("time", time.into())]);
        text(when).font(font::SMALL).color(c.text_muted).wrap()
    });
    let key = format!("limit-{}-{}", thread.thread, limit.run);
    let busy = |part: &str| state::is_busy(app, &format!("{key}-{part}"));
    let any = busy("resume") || busy("snooze");
    let button = |part: &str, label: &str, off: bool, change: RecoverLimit| {
        let label = if busy(part) { "Saving..." } else { label };
        let (thread, key) = (thread.clone(), format!("{key}-{part}"));
        let snoozes = part == "snooze";
        Button::new(t(app, label, &[]))
            .key(key.clone())
            .size(ButtonSize::Xs)
            .disabled(any || off)
            .on_press(move |app, tx| recover(app, tx, &thread, &key, &change, snoozes))
            .build(app)
    };
    let change = |auto_resume, snooze| RecoverLimit {
        run: limit.run.clone(),
        reset_at: limit.reset,
        auto_resume,
        snooze,
    };
    let resume = match (limit.resumes, limit.passed) {
        (true, _) => "Cancel auto-resume",
        (false, true) => "Resume now",
        (false, false) => "Resume at reset",
    };
    let snooze = if limit.snoozed { "Wake now" } else { "Snooze until reset" };
    let buttons = rune::row()
        .gap(6.0)
        .flex_wrap()
        .child(button("resume", resume, false, change(Some(!limit.resumes), None)))
        .child(button(
            "snooze",
            snooze,
            !limit.snoozed && limit.passed,
            change(None, Some(!limit.snoozed)),
        ));
    col().key(key.clone()).w_full().gap(6.0).py(4.0).children(when).child(buttons)
}

fn recover(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    key: &str,
    change: &RecoverLimit,
    snoozes: bool,
) {
    let title = if snoozes { "Could not snooze thread" } else { "Could not change auto-resume" };
    if change.snooze == Some(true) && change.reset_at.0 <= now_ms() {
        let why = t(app, "The reset time has passed. Retry the thread manually.", &[]);
        let title = t(app, title, &[]);
        return toast(app, tx, Toast::error(title).description(why));
    }
    if !state::begin(app, tx, key) {
        return;
    }
    let key = key.to_owned();
    t3_store::recover_from_limit(app, tx, thread, change, move |app, tx, result| {
        state::end(app, tx, &key);
        if let Err(error) = result {
            let title = t(app, title, &[]);
            toast(app, tx, Toast::error(title).description(error.to_string()));
        }
    });
}
