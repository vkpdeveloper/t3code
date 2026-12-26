//! What a pet says and when: how a reply fits in a bubble, a call to another bot, the brief.

use jiff::tz::TimeZone;
use t3_store::Timestamp;

use crate::wire::{Bot, Calling, QuietHours, Run};

const SHORT: usize = 90;
const MEDIUM: usize = 280;

/// How a reply shows above the pet: a short one in a small bubble, a longer one in a wider bubble,
/// and a long one by its opening paragraph, cut only between sentences.
#[derive(Clone, Debug, PartialEq)]
pub struct Bubble {
    pub text: String,
    /// In points, before the pet's text scale.
    pub width: f32,
    /// How long it takes to read, after which it folds into an unread dot.
    pub seconds: f64,
    /// The rest is in the chat.
    pub more: bool,
}

pub fn bubble(reply: &str) -> Bubble {
    let sized = |text: String, width, more| {
        let seconds = (6.0 + 0.05 * text.chars().count() as f64).min(20.0);
        Bubble { text, width, seconds, more }
    };
    let text = one_line(reply);
    match text.chars().count() {
        ..=SHORT => sized(text, 260.0, false),
        n if n <= MEDIUM => sized(text, 300.0, false),
        _ => sized(opening(reply), 300.0, true),
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn opening(reply: &str) -> String {
    let mut paragraph = Vec::new();
    for line in reply.lines() {
        if !line.trim().is_empty() {
            paragraph.push(line);
        } else if !paragraph.is_empty() {
            break;
        }
    }
    let paragraph = one_line(&paragraph.join(" "));
    let mut end = 0;
    for sentence in sentence_ends(&paragraph) {
        if end > 0 && paragraph[..sentence].trim_end().chars().count() > MEDIUM {
            break;
        }
        end = sentence;
    }
    paragraph[..end].trim_end().to_owned()
}

/// Where each sentence ends, its closing quotes and brackets included.
fn sentence_ends(text: &str) -> Vec<usize> {
    let mut ends = Vec::new();
    let mut stopped = false;
    for (at, char) in text.char_indices() {
        let closes = matches!(char, '.' | '!' | '?')
            || stopped && (matches!(char, '"' | '\'' | ')' | ']') || char.is_whitespace());
        if stopped && !closes {
            ends.push(at);
        }
        stopped = closes;
    }
    ends.push(text.len());
    ends
}

const CALL_SLOW_MS: i64 = 45_000;
const CALL_FORGET_MS: i64 = 10 * 60_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CallPhase {
    Calling,
    Answering,
    /// Taking long enough that the pet says so and gets on with other things.
    Slow,
    Failed,
}

/// Where a call to another bot stands. `None` once it is too old to show.
pub fn call_phase(call: &Calling, now: Timestamp) -> Option<CallPhase> {
    let elapsed = now.0 - call.since.0;
    match call.phase.as_str() {
        "failed" => Some(CallPhase::Failed),
        _ if elapsed > CALL_FORGET_MS => None,
        "calling" => Some(CallPhase::Calling),
        _ if elapsed >= CALL_SLOW_MS => Some(CallPhase::Slow),
        _ => Some(CallPhase::Answering),
    }
}

/// When `call_phase` next changes on its own.
pub fn call_changes_at(call: &Calling, now: Timestamp) -> Option<Timestamp> {
    if call.phase == "failed" {
        return None;
    }
    let slow = (call.phase != "calling").then_some(CALL_SLOW_MS);
    let ends = slow.into_iter().chain([CALL_FORGET_MS + 1]);
    ends.map(|after| call.since.plus(after)).find(|at| *at > now)
}

/// Whether the pet says what its bot brought up on its own: not while the bot is muted or in its
/// quiet hours, but always the morning brief, which has a time the person chose.
pub fn speaks_up(bot: &Bot, latest_run: Option<&str>, said: Timestamp) -> bool {
    let is_latest = |run: &&Run| Some(&*run.run_id) == latest_run;
    let is_brief = bot.recent_runs.iter().filter(is_latest).any(|run| run.trigger == "brief");
    is_brief || !(bot.muted || is_quiet(bot.quiet_hours.as_ref(), said))
}

/// By the clock in the hours' own time zone. An unknown zone has none, so nothing goes missing.
fn is_quiet(hours: Option<&QuietHours>, at: Timestamp) -> bool {
    hours.is_some_and(|hours| in_quiet_hours(&hours.from, &hours.to, &hours.time_zone, at))
}

/// Whether a moment falls between two times of the day, by the clock in their own time zone.
pub fn in_quiet_hours(from: &str, to: &str, time_zone: &str, at: Timestamp) -> bool {
    let Ok(zone) = TimeZone::get(time_zone) else { return false };
    let Ok(at) = jiff::Timestamp::from_millisecond(at.0) else { return false };
    let time = at.to_zoned(zone).strftime("%H:%M").to_string();
    let time = time.as_str();
    if from <= to { time >= from && time < to } else { time >= from || time < to }
}

/// The hour of the day where the person is.
pub fn local_hour(at: Timestamp) -> i8 {
    let at = jiff::Timestamp::from_millisecond(at.0).unwrap_or_default();
    at.to_zoned(TimeZone::system()).hour()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Brief {
    pub run: String,
    /// It replied, rather than still being written.
    pub ready: bool,
}

/// The latest morning brief while the person has not seen it. Only while it is the chat's latest
/// run, so not one from an earlier day or one they already answered.
pub fn unseen_brief(
    runs: &[Run],
    latest_run: Option<&str>,
    seen: Option<&str>,
    now: Timestamp,
) -> Option<Brief> {
    let brief = runs.iter().find(|run| run.trigger == "brief")?;
    let id = &*brief.run_id;
    let fresh = now.0 - brief.at.0 <= 12 * 60 * 60_000;
    let ready = brief.outcome == "replied";
    let shows = Some(id) == latest_run && Some(id) != seen && fresh;
    (shows && (ready || brief.outcome == "running")).then(|| Brief { run: id.to_owned(), ready })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_replies_show_whole_sentences_of_the_opening() {
        let short = bubble("All  done.\nNice.");
        assert_eq!(
            (short.text.as_str(), short.width, short.more),
            ("All done. Nice.", 260.0, false)
        );
        assert_eq!(bubble(&"a".repeat(200)).width, 300.0);

        let sentence = format!("{}. ", "word ".repeat(30).trim());
        let long = bubble(&format!("\n\nFirst (really!) {}\n\nSecond part.", sentence.repeat(3)));
        assert!(long.more && long.text.ends_with("word."));
        assert!(long.text.starts_with("First (really!) word") && long.text.len() <= MEDIUM);
        assert!(long.seconds <= 20.0);

        // A single sentence too long for a bubble is still not cut in the middle.
        let endless = "word ".repeat(100);
        assert_eq!(bubble(&endless).text, endless.trim());
    }

    #[test]
    fn a_call_turns_slow_and_is_then_forgotten() {
        let call = |phase: &str| Calling { phase: phase.into(), ..Calling::default() };
        let phase = |name: &str, ms| call_phase(&call(name), Timestamp(ms));
        assert_eq!(phase("calling", 50_000), Some(CallPhase::Calling));
        assert_eq!(phase("answering", 44_999), Some(CallPhase::Answering));
        assert_eq!(phase("answering", 45_000), Some(CallPhase::Slow));
        assert_eq!(phase("answering", 600_001), None);
        assert_eq!(phase("failed", 600_001), Some(CallPhase::Failed));
        let next = |ms| call_changes_at(&call("answering"), Timestamp(ms)).map(|at| at.0);
        assert_eq!((next(0), next(45_000), next(600_001)), (Some(45_000), Some(600_001), None));
    }

    #[test]
    fn quiet_hours_follow_their_own_time_zone_over_midnight() {
        let zone = |name: &str| QuietHours {
            from: "22:00".into(),
            to: "07:00".into(),
            time_zone: name.into(),
        };
        let at = Timestamp::parse("2026-01-10T21:30:00Z").unwrap();
        assert!(!is_quiet(Some(&zone("UTC")), at));
        assert!(is_quiet(Some(&zone("Europe/Berlin")), at));
        assert!(!is_quiet(Some(&zone("Nowhere/Land")), at));
        assert!(!is_quiet(None, at));
    }

    #[test]
    fn a_brief_shows_until_seen_or_answered() {
        let run = |outcome: &str| Run {
            run_id: "b".into(),
            trigger: "brief".into(),
            outcome: outcome.into(),
            ..Run::default()
        };
        let shows = |outcome: &str, latest, seen, now| {
            unseen_brief(&[run(outcome)], Some(latest), seen, Timestamp(now)).map(|b| b.ready)
        };
        assert_eq!(shows("replied", "b", None, 0), Some(true));
        assert_eq!(shows("running", "b", None, 0), Some(false));
        assert_eq!(shows("failed", "b", None, 0), None);
        assert_eq!(shows("replied", "later", None, 0), None);
        assert_eq!(shows("replied", "b", Some("b"), 0), None);
        assert_eq!(shows("replied", "b", None, 13 * 3_600_000), None);
    }
}
