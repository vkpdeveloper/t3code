//! What is news about a bot. Follows `packages/shared/src/botNotifications.ts`.

use std::collections::HashMap;

use t3_store::{Id, Timestamp};

use crate::model::{Bot, BotRun, RunFailure, RunNotice};

/// What one thing that happened tells the user, the most urgent first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Told<'a> {
    /// A session or the bot itself waits on something the bot may not give.
    NeedsYou(&'a RunNotice),
    Failed(Option<&'a RunFailure>),
    DailyLimit,
    /// It may not follow up on this session again today.
    FollowUpLimit(&'a RunNotice),
    GoalMet(&'a RunNotice),
    /// It spoke up on its own. What it said is the news.
    Spoke,
    /// Quiet hours ended with something in its chat the user has not seen.
    Waited,
}

impl Told<'_> {
    fn urgency(self) -> u8 {
        match self {
            Told::NeedsYou(_) => 0,
            Told::Failed(_) | Told::DailyLimit | Told::FollowUpLimit(_) => 1,
            Told::GoalMet(_) => 2,
            Told::Spoke => 3,
            Told::Waited => 4,
        }
    }
}

/// What was there the last time a bot was looked at.
#[derive(Default)]
pub struct Heard {
    /// How each run stood.
    runs: HashMap<Id, Id>,
    notice_at: Option<Timestamp>,
}

impl Heard {
    pub fn of(bot: &Bot) -> Self {
        let run = |run: &BotRun| (run.run_id.clone(), run.outcome.clone());
        Self {
            runs: bot.recent_runs.iter().map(run).collect(),
            notice_at: bot.notice.as_ref().map(|notice| notice.at),
        }
    }

    /// The one thing to tell of all that is new: the most urgent, then the newest. The run is the
    /// one that carries it.
    pub fn news<'a>(&self, bot: &'a Bot) -> Option<(Option<&'a Id>, Told<'a>)> {
        let notice = bot.notice.as_ref().filter(|it| Some(it.at) != self.notice_at);
        let notice = notice.and_then(|it| {
            let told = match &*it.notice.tag {
                "needs_you" => Told::NeedsYou(&it.notice),
                "waited" if !bot.muted => Told::Waited,
                _ => return None,
            };
            Some((it.run_id.as_ref(), told))
        });
        let ended = |run: &&BotRun| self.runs.get(&run.run_id).is_none_or(|it| &**it == "running");
        // Newest first.
        let runs = bot.recent_runs.iter().filter(ended).filter_map(|run| {
            let told = of_run(run, bot.muted || is_quiet(bot, run.at))?;
            Some((Some(&run.run_id), told))
        });
        notice.into_iter().chain(runs).min_by_key(|(_, told)| told.urgency())
    }
}

fn is_quiet(bot: &Bot, at: Timestamp) -> bool {
    bot.quiet_hours
        .as_ref()
        .is_some_and(|hours| t3_pets::in_quiet_hours(&hours.from, &hours.to, &hours.time_zone, at))
}

/// Quiet runs, answers for another bot and runs the user stopped say nothing. `muted` silences
/// everything but what needs the user. A card waits on them however its run ended, while a bot
/// that answered a session itself stays quiet.
fn of_run(run: &BotRun, muted: bool) -> Option<Told<'_>> {
    let outcome = &*run.outcome;
    let notice = run.notice.as_ref();
    let tag = notice.map_or("", |notice| &*notice.tag);
    if outcome == "running" {
        return None;
    }
    if let Some(notice) = notice.filter(|it| &*it.tag == "needs_you")
        && (outcome == "replied" || &*notice.request == "card")
    {
        return Some(Told::NeedsYou(notice));
    }
    if outcome == "answered" || muted {
        return None;
    }
    if outcome == "failed" {
        let failure = run.failure.as_ref();
        let by_user = failure.is_some_and(|failure| failure.by_user == Some(true));
        return (!by_user).then_some(Told::Failed(failure));
    }
    match (tag, notice) {
        ("daily_limit", _) => Some(Told::DailyLimit),
        ("follow_up_limit", Some(notice)) => Some(Told::FollowUpLimit(notice)),
        ("goal_met", Some(notice)) => Some(Told::GoalMet(notice)),
        _ => (outcome == "replied").then_some(Told::Spoke),
    }
}

/// A routine, a webhook or another bot started this run, not the user.
pub fn runs_alone(bot: &Bot, run: Option<&str>) -> bool {
    run.is_some_and(|run| bot.recent_runs.iter().any(|it| &*it.run_id == run))
}

/// Whether the reply to something the user asked in the bot's chat is news.
pub fn reply_is_news(bot: &Bot, run: Option<&str>, completed_at: Option<Timestamp>) -> bool {
    let told_already = bot.notice.as_ref().and_then(|notice| notice.run_id.as_deref());
    !bot.muted
        && !runs_alone(bot, run)
        && (run.is_none() || told_already != run)
        && !completed_at.is_some_and(|at| is_quiet(bot, at))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::model::read;

    fn bot(fields: Value) -> Bot {
        read(fields).expect("the bot is readable")
    }

    fn run(id: &str, outcome: &str, notice: Value) -> Value {
        let at = "2026-12-26T12:00:00.000Z";
        json!({ "runId": id, "outcome": outcome, "at": at, "notice": notice })
    }

    #[test]
    fn only_what_is_new_and_most_urgent_is_told() {
        let asks =
            json!({ "_tag": "needs_you", "threadId": "t", "title": "Fix", "request": "card" });
        let before = bot(json!({ "recentRuns": [run("a", "running", Value::Null)] }));
        let heard = Heard::of(&before);
        assert_eq!(heard.news(&before), None);

        let runs = [
            run("c", "replied", Value::Null),
            run("b", "answered", asks.clone()),
            run("a", "failed", Value::Null),
        ];
        let after = bot(json!({ "recentRuns": runs }));
        let (id, told) = heard.news(&after).expect("three runs ended");
        assert!(matches!(told, Told::NeedsYou(_)) && id.is_some_and(|id| &**id == "b"));
        assert_eq!(Heard::of(&after).news(&after), None);

        // Muted, only what needs the user is left. The bot answered this session itself.
        let session = json!({ "_tag": "needs_you", "threadId": "t", "request": "approval" });
        let muted = |outcome: &str| {
            let runs = [run("b", "replied", Value::Null), run("a", outcome, session.clone())];
            bot(json!({ "muted": true, "recentRuns": runs }))
        };
        assert!(matches!(heard.news(&muted("replied")), Some((_, Told::NeedsYou(_)))));
        assert_eq!(heard.news(&muted("answered")), None);
    }

    #[test]
    fn quiet_hours_hold_back_news_until_they_end() {
        let hours = json!({ "from": "11:00", "to": "13:00", "timeZone": "UTC" });
        let run = run("a", "replied", Value::Null);
        let mut bot = bot(json!({ "quietHours": hours, "recentRuns": [run] }));
        assert_eq!(Heard::default().news(&bot), None);
        assert!(!reply_is_news(&bot, Some("mine"), Some(bot.recent_runs[0].at)));
        bot.notice = read(json!({
            "at": "2026-12-26T13:00:00.000Z",
            "notice": { "_tag": "waited" },
        }));
        assert_eq!(Heard::default().news(&bot), Some((None, Told::Waited)));
    }

    #[test]
    fn a_reply_is_told_once() {
        let mut bot = bot(json!({ "recentRuns": [run("alone", "replied", Value::Null)] }));
        assert!(reply_is_news(&bot, Some("mine"), None));
        assert!(!reply_is_news(&bot, Some("alone"), None));
        bot.notice = read(json!({
            "at": "2026-12-26T12:00:00.000Z",
            "runId": "mine",
            "notice": { "_tag": "needs_you", "request": "question" },
        }));
        assert!(!reply_is_news(&bot, Some("mine"), None));
    }
}
