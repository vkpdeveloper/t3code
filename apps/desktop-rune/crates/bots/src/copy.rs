//! Words the bot screens share.

use rune::Tx;
use serde_json::Value;
use t3_core::{App, RpcError, ThreadRef};
use t3_prefs::{Arg, t, t_in, tr};
use t3_store::Store;
use t3_ui::{Toast, toast};

use crate::data::BotRef;
use crate::model::{Bot, RunFailure};
use crate::rules::{BotStatus, SessionStatus, Step};

const DOING: &str = "what a session a bot started is doing";
const STATUS: &str = "a bot's status";

pub fn say_failed(app: &mut App, tx: &mut Tx, failed: &str, error: &RpcError) {
    let title = t(app, failed, &[]);
    toast(app, tx, Toast::error(title).description(error.to_string()));
}

pub fn step(app: &App, environment: &str, step: &Step) -> String {
    let words = match step {
        Step::Thinking => "Thinking",
        Step::Reading => "Reading files",
        Step::Searching => "Searching the web",
        Step::Editing => "Editing files",
        Step::Running => "Running a command",
        Step::Browsing => "Browsing",
        Step::Writing => "Writing",
        Step::Waiting { name, thread } => {
            let titled = || {
                let thread = thread.clone()?;
                let reference = ThreadRef { environment: environment.into(), thread };
                Some(app.get::<Store>().thread(&reference)?.title.trim().to_owned())
            };
            let name = name.clone().or_else(titled).filter(|name| !name.is_empty());
            if let Some(name) = name {
                return t_in(app, DOING, "Waiting for {name}", &[("name", Arg::from(name))]);
            }
            "Waiting"
        }
    };
    t_in(app, DOING, words, &[])
}

/// Whole minutes of work, from the first one.
pub fn minutes(app: &App, since: Option<i64>) -> Option<String> {
    let whole = (t3_prefs::now_ms() - since?) / 60_000;
    (whole >= 1).then(|| tr(app).working(whole * 60_000))
}

/// A bot's one status; None while it is ready, which needs no word.
pub fn status(app: &App, at: &BotRef, status: &BotStatus) -> Option<String> {
    Some(match status {
        BotStatus::NeedsYou => t_in(app, STATUS, "Needs you", &[]),
        BotStatus::Offline => match machine(app, at) {
            Some(name) => t(app, "{environment} is offline", &[("environment", Arg::from(name))]),
            None => t_in(app, STATUS, "Offline", &[]),
        },
        BotStatus::Working { step: doing, since } => {
            let label = match doing {
                Some(doing) => step(app, &at.environment, doing),
                None => t_in(app, STATUS, "Working", &[]),
            };
            match minutes(app, *since) {
                Some(minutes) => format!("{label} · {minutes}"),
                None => label,
            }
        }
        BotStatus::Paused => t_in(app, STATUS, "Paused", &[]),
        BotStatus::Ready => return None,
    })
}

pub fn machine(app: &App, at: &BotRef) -> Option<String> {
    machine_name(app, &at.environment)
}

pub fn machine_name(app: &App, environment: &str) -> Option<String> {
    app.environments.get(environment).map(|it| it.label.clone())
}

pub fn session_status(app: &App, status: SessionStatus) -> String {
    let words = match status {
        SessionStatus::NeedsYou => "Needs you",
        SessionStatus::Working => "Working",
        SessionStatus::Done => "Done",
        SessionStatus::Failed => "Failed",
        SessionStatus::Stopped => "Stopped",
        SessionStatus::Starting => "Starting",
    };
    t_in(app, "a session's status", words, &[])
}

/// Why a run failed.
pub fn failure(app: &App, at: &BotRef, bot: &Bot, failure: &RunFailure) -> String {
    match &*failure.reason {
        "usage_limit" => match failure.resets_at {
            Some(at) => {
                let time = tr(app).upcoming(at.0, t3_prefs::now_ms());
                t(app, "Out of usage until {time}", &[("time", Arg::from(time))])
            }
            None => t(app, "Out of usage", &[]),
        },
        "sign_in" => {
            let instance = &bot.model_selection.instance_id;
            // Its routines may run on another provider, and the run does not say which it was.
            let routine = bot.routine_model_selection.as_ref();
            let sure = routine.is_none_or(|routine| routine.instance_id == *instance);
            let provider = t3_prefs::server::provider(app, &at.environment, instance);
            let provider = provider.filter(|_| sure);
            match provider.and_then(|it| it.display_name.clone()) {
                Some(name) => t(app, "Signed out of {provider}", &[("provider", Arg::from(name))]),
                None => t(app, "Signed out", &[]),
            }
        }
        "stopped" => t(app, "It was cut off", &[]),
        "missed" => {
            let Some(routine) = failure.about.clone() else {
                return t(app, "A routine did not run", &[]);
            };
            let routine = ("routine", Arg::from(routine));
            match machine(app, at) {
                Some(name) => t(
                    app,
                    "{routine} did not run: {machine} was off",
                    &[routine, ("machine", Arg::from(name))],
                ),
                None => t(app, "{routine} did not run", &[routine]),
            }
        }
        _ => t(app, "Something broke", &[]),
    }
}

/// About what a system notification shows without being opened.
const PREVIEW: usize = 140;

/// The first line of a message as plain text, code blocks left out.
pub fn preview(message: &str) -> Option<String> {
    let mut code = false;
    let outside = message.lines().filter(|line| {
        let fence = line.trim_start().starts_with("```");
        code ^= fence;
        !code && !fence
    });
    let text = t3_markdown::plain_text(&outside.collect::<Vec<_>>().join("\n"));
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    if line.chars().count() <= PREVIEW {
        return Some(line.to_owned());
    }
    let cut: String = line.chars().take(PREVIEW - 1).collect();
    Some(format!("{}…", cut.trim_end()))
}

/// What a class of error and its message come down to, as the server sorts a bot's own runs.
pub fn failure_reason(class: Option<&str>, message: &str) -> &'static str {
    const SIGNED_OUT: [&str; 14] = [
        "unauthorized",
        "unauthorised",
        "unauthenticated",
        "could not authenticate",
        "authentication required",
        "not logged in",
        "not signed in",
        "log in again",
        "sign in again",
        "login again",
        "/login",
        "token expired",
        "session expired",
        "invalid api key",
    ];
    let message = message.to_lowercase();
    let numbers = message.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| word == "401");
    if class == Some("usage_limit") {
        "usage_limit"
    } else if numbers
        || message.starts_with("sign in to ")
        || SIGNED_OUT.iter().any(|it| message.contains(it))
    {
        "sign_in"
    } else if class == Some("transport_error") {
        "stopped"
    } else {
        "provider"
    }
}

const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

pub fn day(app: &App, index: usize) -> String {
    t(app, DAYS[index % 7], &[])
}

pub fn schedule(app: &App, schedule: &Value) -> String {
    let tr = tr(app);
    match schedule["type"].as_str().unwrap_or("") {
        "webhook" => t(app, "On webhook", &[]),
        "once" => {
            let at = schedule["runAt"].as_str().and_then(t3_prefs::parse_time).unwrap_or_default();
            t(app, "Once, {time}", &[("time", Arg::from(tr.date_time(at)))])
        }
        "interval" => {
            let ms = schedule["everyMs"].as_i64().unwrap_or_default();
            every(app, ms)
        }
        _ => {
            let time = tr.time_of_day(schedule["timeOfDay"].as_str().unwrap_or(""));
            let days: Vec<u8> = schedule["weekdays"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|day| Some(day.as_u64()? as u8))
                .collect();
            at_time(app, time, &days)
        }
    }
}

pub fn at_time(app: &App, time: String, days: &[u8]) -> String {
    let time = ("time", Arg::from(time));
    let mut sorted = days.to_vec();
    sorted.sort_unstable();
    match &sorted[..] {
        [] | [_, _, _, _, _, _, _] => t(app, "Daily at {time}", &[time]),
        [1, 2, 3, 4, 5] => t(app, "Weekdays at {time}", &[time]),
        days => {
            let names: Vec<String> = days.iter().map(|index| day(app, *index as usize)).collect();
            t(app, "{days} at {time}", &[("days", Arg::from(names.join(", "))), time])
        }
    }
}

fn every(app: &App, ms: i64) -> String {
    const UNITS: [(i64, &str, &str); 5] = [
        (7 * 86_400_000, "Every week", "weeks"),
        (86_400_000, "Every day", "days"),
        (3_600_000, "Every hour", "hours"),
        (60_000, "Every minute", "minutes"),
        (1_000, "Every second", "seconds"),
    ];
    if let Some((_, one, _)) = UNITS.iter().find(|(unit, ..)| *unit == ms) {
        return t(app, one, &[]);
    }
    let mut left = ms;
    let mut parts = Vec::new();
    for (unit, _, name) in UNITS {
        let count = left / unit;
        left %= unit;
        if count > 0 {
            let name = if count == 1 { &name[..name.len() - 1] } else { name };
            parts.push(format!("{count} {}", t(app, name, &[])));
        }
    }
    t(app, "Every {duration}", &[("duration", Arg::from(parts.join(" ")))])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_is_the_first_plain_line() {
        let first = |text: &str| preview(text);
        assert_eq!(first("```\nls\n```\n## **Done** with `a`").as_deref(), Some("Done with a"));
        assert_eq!(first("  \n"), None);
        assert_eq!(first(&"é".repeat(200)).map(|it| it.chars().count()), Some(PREVIEW));
    }

    #[test]
    fn failures_are_sorted_by_class_then_words() {
        assert_eq!(failure_reason(Some("usage_limit"), "401"), "usage_limit");
        assert_eq!(failure_reason(Some("provider_error"), "HTTP 401: no"), "sign_in");
        assert_eq!(failure_reason(None, "Port 4010 is busy"), "provider");
        assert_eq!(failure_reason(Some("transport_error"), "gone"), "stopped");
    }

    #[test]
    fn schedules_read_as_words() {
        let mut app = App::default();
        t3_prefs::register_in(&mut app, std::path::Path::new("/nonexistent/t3-bots-test"));
        let words = |value: Value| schedule(&app, &value);
        let every = |ms: i64| words(serde_json::json!({ "type": "interval", "everyMs": ms }));
        assert_eq!(every(3_600_000), "Every hour");
        assert_eq!(every(9_000_000), "Every 2 hours 30 minutes");
        assert_eq!(at_time(&app, "9:00".into(), &[5, 1, 2, 3, 4]), "Weekdays at 9:00");
        assert_eq!(at_time(&app, "9:00".into(), &[2, 1]), "Mon, Tue at 9:00");
    }
}
