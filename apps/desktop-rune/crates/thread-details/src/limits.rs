//! What an account's usage limits say about this thread's agent, before anything is drawn.

use t3_prefs::parse_time;

use crate::feed::{LimitWindow, Limits};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pace {
    Ahead,
    On,
    Under,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
    Plain,
    Warning,
    Error,
}

/// One limit, read at one moment. Every share is a whole percent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Reading {
    pub left: i64,
    pub pace: Option<Pace>,
    /// How much of the window is still to come.
    pub time_left: Option<i64>,
    /// Going to run out before it resets.
    pub ahead: bool,
    pub tone: Tone,
    pub resets_at: Option<i64>,
}

impl Reading {
    pub fn of(window: &LimitWindow, now: i64) -> Self {
        let left = (100.0 - window.used_percent.clamp(0.0, 100.0)).round() as i64;
        let resets_at = window.resets_at.as_deref().and_then(parse_time);
        let length = window.window_duration_mins.map(|mins| mins * 60_000.0).filter(|it| *it > 0.0);
        let elapsed = resets_at.zip(length).map(|(resets_at, length)| {
            ((length - (resets_at - now) as f64) / length).clamp(0.0, 1.0)
        });
        let time_left = elapsed.map(|elapsed| ((1.0 - elapsed) * 100.0).round() as i64);
        let pace = elapsed.map(|elapsed| match window.used_percent - elapsed * 100.0 {
            gap if gap > 5.0 => Pace::Ahead,
            gap if gap < -5.0 => Pace::Under,
            _ => Pace::On,
        });
        let ahead = pace == Some(Pace::Ahead)
            && left > 0
            && time_left.is_some_and(|time| left < time && time < 100);
        let tone = match left {
            ..=10 => Tone::Error,
            11..=20 => Tone::Warning,
            _ if ahead => Tone::Warning,
            _ => Tone::Plain,
        };
        let resets_at = resets_at.filter(|at| *at > now);
        Self { left, pace, time_left, ahead, tone, resets_at }
    }
}

/// The limits that apply to `model`: Claude has weekly ones for a single family of models.
pub(crate) fn windows<'a>(limits: &'a Limits, driver: &str, model: &str) -> Vec<&'a LimitWindow> {
    let is_main = |window: &&LimitWindow| matches!(&*window.id, "primary" | "secondary");
    let has_main = driver == "codex" && limits.windows.iter().any(|window| is_main(&window));
    let applies = |window: &&LimitWindow| match driver {
        "codex" => !(has_main && window.id == "individual"),
        "claudeAgent" => {
            window.id.strip_prefix("seven_day_").is_none_or(|family| model.contains(family))
        }
        _ => true,
    };
    limits.windows.iter().filter(applies).collect()
}

/// The one limit that stands for them all while they are folded.
pub(crate) fn weekly<'a>(windows: &[&'a LimitWindow], driver: &str) -> Option<&'a LimitWindow> {
    let is_general = |window: &LimitWindow| driver != "claudeAgent" || window.id == "seven_day";
    windows.iter().copied().find(|window| window.kind == "weekly" && is_general(window))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 3_600_000;
    const RESET: &str = "2026-01-01T05:00:00Z";

    fn window(id: &str, used_percent: f64) -> LimitWindow {
        LimitWindow {
            id: id.into(),
            kind: "weekly".into(),
            used_percent,
            resets_at: Some(RESET.into()),
            window_duration_mins: Some(300.0),
            ..LimitWindow::default()
        }
    }

    #[test]
    fn a_limit_that_runs_out_before_it_resets_warns_early() {
        let start = parse_time(RESET).unwrap() - 5 * HOUR;
        let quick = Reading::of(&window("five_hour", 60.0), start + HOUR);
        assert_eq!((quick.left, quick.time_left), (40, Some(80)));
        assert_eq!((quick.pace, quick.ahead, quick.tone), (Some(Pace::Ahead), true, Tone::Warning));
        let calm = Reading::of(&window("five_hour", 60.0), start + 3 * HOUR);
        assert_eq!((calm.pace, calm.tone), (Some(Pace::On), Tone::Plain));
        let spent = Reading::of(&window("five_hour", 95.0), start + 5 * HOUR);
        assert_eq!((spent.pace, spent.tone, spent.resets_at), (Some(Pace::On), Tone::Error, None));
    }

    #[test]
    fn only_the_limits_of_the_threads_model_count() {
        let ids = ["five_hour", "seven_day", "seven_day_opus", "seven_day_sonnet"];
        let limits = Limits { windows: ids.map(|id| window(id, 1.0)).into(), ..Limits::default() };
        let shown = windows(&limits, "claudeAgent", "claude-opus-4");
        let ids: Vec<_> = shown.iter().map(|window| &*window.id).collect();
        assert_eq!(ids, ["five_hour", "seven_day", "seven_day_opus"]);
        assert_eq!(weekly(&shown, "claudeAgent").unwrap().id, "seven_day");
    }
}
