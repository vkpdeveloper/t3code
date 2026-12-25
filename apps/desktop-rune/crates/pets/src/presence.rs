//! What a bot's pet does, from what its bot does. Ported from `packages/client-runtime/src/bots.ts`,
//! whose rolls are kept bit for bit so every client of a bot plays the same flourish.

use std::collections::HashMap;

use t3_store::{Status, Thread, ThreadStatus, Timestamp};

use crate::moments::{Event, Kind};
use crate::wire::{Bot, Mood};

pub const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;
/// How long a small motion plays from the start of its minute.
pub const FLOURISH_MS: i64 = 2_500;
const SLEEP_AFTER_MS: i64 = 30 * MINUTE_MS;
const TIRED_AFTER_MS: i64 = 2 * HOUR_MS;
const BORED_AFTER_MS: i64 = 48 * HOUR_MS;

/// The motions a pet learned, and how each feels where someone said so.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Learned {
    pub states: Vec<String>,
    pub moods: HashMap<String, Vec<Mood>>,
}

pub struct Input<'a> {
    pub bot: &'a Bot,
    /// The bot's own chat, once this app has it.
    pub thread: Option<(&'a Thread, ThreadStatus)>,
    pub reaction: Option<&'a str>,
    pub now: Timestamp,
    pub local_hour: i8,
    /// One of the bot's sessions waits on the person.
    pub sessions_need_you: bool,
    pub working_since: Option<Timestamp>,
    pub learned: &'a Learned,
    pub events: &'a [Event],
    /// The win or loss that plays now.
    pub moment: Option<Kind>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Presence {
    /// The state to draw.
    pub state: String,
    /// What the bot does, without what plays over it.
    pub status: &'static str,
    /// Something plays over the status for a moment.
    pub flourish: bool,
    pub unread: usize,
    pub celebrating: bool,
    pub last_active: Timestamp,
}

pub fn resolve(input: &Input) -> Presence {
    let Input { bot, thread, now, .. } = *input;
    let unread = thread.map_or(0, |(thread, _)| unread_count(bot, thread));
    let thread_status = if input.sessions_need_you || bot.pending_oks > 0 {
        ThreadStatus::Approval
    } else {
        thread.map_or(ThreadStatus::Ready, |(_, status)| status)
    };
    let last_active = last_active(bot, thread.map(|(thread, _)| thread));
    let replying = thread.is_some_and(|(thread, _)| is_replying(thread));
    let status = match thread_status {
        ThreadStatus::Approval | ThreadStatus::Input | ThreadStatus::Request => "needs-you",
        ThreadStatus::Failed | ThreadStatus::Limited => "oops",
        ThreadStatus::Preparing | ThreadStatus::Working | ThreadStatus::Waiting if replying => {
            "talking"
        }
        ThreadStatus::Preparing => "thinking",
        ThreadStatus::Working | ThreadStatus::Waiting => "working",
        _ if unread > 0 => "happy",
        _ if bot.paused || now.0 - last_active.0 > SLEEP_AFTER_MS => "sleeping",
        _ => "idle",
    };
    let shown = |state: &str, flourish, celebrating| Presence {
        state: state.to_owned(),
        status,
        flourish,
        unread,
        celebrating,
        last_active,
    };

    if matches!(status, "needs-you" | "oops") {
        return shown(status, false, false);
    }
    if let Some(reaction) = input.reaction {
        return shown(reaction, true, false);
    }
    if status == "talking" {
        return shown(status, false, false);
    }
    let slot = now.0.div_euclid(MINUTE_MS);
    match input.moment {
        Some(Kind::Loss) => return shown("oops", true, false),
        Some(Kind::Win) => {
            let moods = [Mood::Celebrating, Mood::Happy];
            let motion = learned_motion(input.learned, &moods, roll(&bot.id, slot, "win"));
            return shown(motion.unwrap_or("happy"), true, true);
        }
        None => {}
    }
    let moment = Moment {
        bot: &bot.id,
        status,
        slot,
        local_hour: input.local_hour,
        worked_long: input.working_since.is_some_and(|since| now.0 - since.0 >= TIRED_AFTER_MS),
        waiting_on_others: thread_status == ThreadStatus::Waiting,
        learned: input.learned,
        mood: lasting_mood(input, last_active),
    };
    // It plays from the start of its minute, so a pet that comes into view later stays calm.
    let playing = now.0.rem_euclid(MINUTE_MS) < FLOURISH_MS;
    match moment.flourish().filter(|_| playing) {
        Some(motion) => shown(motion, true, false),
        None => shown(status, false, false),
    }
}

/// How many minutes ahead to look for the next small motion.
const LOOK_AHEAD: i64 = 60;

/// When the clock alone next changes what `resolve` says.
pub fn changes_at(bot: &str, presence: &Presence, now: Timestamp) -> Option<Timestamp> {
    let slot = now.0.div_euclid(MINUTE_MS);
    let ends = Timestamp(slot * MINUTE_MS + FLOURISH_MS);
    let ends = (presence.flourish && now < ends).then_some(ends);
    let chance = play_chance(presence.status);
    let next = (slot + 1..=slot + LOOK_AHEAD)
        .find(|&slot| chance.is_some_and(|chance| plays(bot, slot, chance)))
        // Nothing within the hour: look again then.
        .unwrap_or(slot + LOOK_AHEAD);
    let next = chance.map(|_| Timestamp(next * MINUTE_MS));
    let sleeps = Timestamp(presence.last_active.0 + SLEEP_AFTER_MS + 1);
    let sleeps = (presence.status == "idle" && sleeps > now).then_some(sleeps);
    [ends, next, sleeps].into_iter().flatten().min()
}

/// How often a bot's pet breaks into a small motion, by the minute.
fn play_chance(status: &str) -> Option<f64> {
    match status {
        "thinking" | "working" | "searching" => Some(0.25),
        "idle" => Some(0.1),
        _ => None,
    }
}

/// Never in two minutes in a row.
fn plays(bot: &str, slot: i64, chance: f64) -> bool {
    let rolled = |slot| roll(bot, slot, "play") < chance;
    rolled(slot) && !rolled(slot - 1)
}

pub fn last_active(bot: &Bot, thread: Option<&Thread>) -> Timestamp {
    let thread = thread.map(|thread| thread.latest_run_completed_at.unwrap_or(thread.updated_at));
    bot.updated_at.max(thread.unwrap_or(bot.updated_at))
}

/// Whether its running turn has started to answer.
fn is_replying(thread: &Thread) -> bool {
    let (Some(message), Some(started)) =
        (&thread.latest_visible_message, thread.activity_run_started_at)
    else {
        return false;
    };
    thread.active_run_id.is_some() && &*message.role == "assistant" && message.updated_at >= started
}

fn unread_count(bot: &Bot, thread: &Thread) -> usize {
    let new = |at: Timestamp| thread.last_visited_at.is_none_or(|visited| at > visited);
    let latest = thread.latest_run_id.as_ref().zip(thread.latest_run_completed_at);
    let unattended = bot.recent_runs.iter().filter(|run| {
        // Older servers log an unattended run's end a moment late, which no visit reaches.
        let at = latest.filter(|(id, _)| **id == run.run_id).map_or(run.at, |(_, at)| at);
        let failed = || {
            let by_user = run.failure.as_ref().is_some_and(|failure| failure.by_user);
            run.outcome == "failed" && !by_user && at <= thread.updated_at
        };
        new(at) && (run.outcome == "replied" || failed())
    });
    let attended = latest.is_some_and(|(id, at)| {
        matches!(thread.status, Status::Completed | Status::Failed)
            && new(at)
            && !bot.recent_runs.iter().any(|run| run.run_id == *id)
    });
    unattended.count() + usize::from(attended)
}

fn lasting_mood(input: &Input, last_active: Timestamp) -> Option<Mood> {
    let (bot, now) = (input.bot, input.now.0);
    if (6..12).contains(&input.local_hour) {
        // Local hours can start at half past in UTC, so count back from now by whole hours.
        let since_six = i64::from(input.local_hour - 6) * HOUR_MS;
        let night_end = now - now.rem_euclid(HOUR_MS) - since_six;
        let mut hours: Vec<_> = bot
            .recent_runs
            .iter()
            .filter(|run| (night_end - 8 * HOUR_MS..night_end).contains(&run.at.0))
            .map(|run| run.at.0 / HOUR_MS)
            .collect();
        hours.sort_unstable();
        hours.dedup();
        if hours.len() >= 3 {
            return Some(Mood::Tired);
        }
    }
    if bot.thanks >= 3 {
        return Some(Mood::Happy);
    }
    let recent = |event: &&Event| event.kind == Kind::Win && now - event.at.0 < 24 * HOUR_MS;
    if input.events.iter().filter(recent).count() >= 3 {
        return Some(Mood::Playful);
    }
    (now - last_active.0 >= BORED_AFTER_MS).then_some(Mood::Bored)
}

struct Moment<'a> {
    bot: &'a str,
    status: &'a str,
    slot: i64,
    local_hour: i8,
    worked_long: bool,
    waiting_on_others: bool,
    learned: &'a Learned,
    mood: Option<Mood>,
}

impl<'a> Moment<'a> {
    /// The small motion for this minute, if the pet breaks into one.
    fn flourish(&self) -> Option<&'a str> {
        if !plays(self.bot, self.slot, play_chance(self.status)?) {
            return None;
        }
        let weights = self.moods();
        let total: f64 = weights.iter().map(|(_, weight)| weight).sum();
        let mut left = roll(self.bot, self.slot, "mood") * total;
        let mood = weights.iter().find(|(_, weight)| {
            left -= weight;
            left < 0.0
        });
        let mood = mood.unwrap_or(&weights[0]).0;
        let picked = learned_motion(self.learned, &[mood], roll(self.bot, self.slot, "motion"));
        Some(picked.unwrap_or(match mood {
            Mood::Tired => "sleeping",
            Mood::Waiting => "thinking",
            _ if self.status == "idle" => "idle",
            _ => "searching",
        }))
    }

    fn moods(&self) -> Vec<(Mood, f64)> {
        let night = self.local_hour >= 22 || self.local_hour < 6;
        let mut weights = match (self.status, self.waiting_on_others, self.worked_long) {
            ("idle", ..) if night => vec![(Mood::Tired, 3.0), (Mood::Bored, 1.0)],
            ("idle", ..) => vec![(Mood::Playful, 2.0), (Mood::Bored, 2.0), (Mood::Happy, 1.0)],
            (_, true, _) => vec![(Mood::Waiting, 3.0), (Mood::Bored, 2.0)],
            (_, _, true) => vec![(Mood::Tired, 4.0), (Mood::Bored, 1.0)],
            _ => vec![(Mood::Playful, 2.0), (Mood::Bored, 2.0), (Mood::Waiting, 1.0)],
        };
        if let Some(lasting) = self.mood {
            let now = weights.iter().position(|(mood, _)| *mood == lasting);
            let own = now.map_or(0.0, |at| weights.remove(at).1);
            weights.push((lasting, 4.0 + own));
        }
        weights
    }
}

fn learned_motion<'a>(learned: &'a Learned, moods: &[Mood], roll: f64) -> Option<&'a str> {
    let fits = |state: &&String| motion_moods(learned, state).iter().any(|m| moods.contains(m));
    let fitting: Vec<_> = learned.states.iter().filter(fits).collect();
    fitting.get((roll * fitting.len() as f64) as usize).map(|state| state.as_str())
}

/// How a learned motion feels, read from its own words where nobody said.
fn motion_moods(learned: &Learned, state: &str) -> Vec<Mood> {
    const WORDS: [(Mood, [&str; 3]); 6] = [
        (Mood::Tired, ["stretch", "yawn", "nap"]),
        (Mood::Bored, ["eat", "groom", "lick"]),
        (Mood::Playful, ["zoomies", "pounce", "chase"]),
        (Mood::Celebrating, ["dance", "jump", "spin"]),
        (Mood::Waiting, ["tap", "pace", "peek"]),
        (Mood::Happy, ["purr", "wag", "wag"]),
    ];
    if let Some(own) = learned.moods.get(state).filter(|moods| !moods.is_empty()) {
        return own.clone();
    }
    let found = WORDS.iter().find(|(_, words)| words.iter().any(|word| state.contains(word)));
    vec![found.map_or(Mood::Playful, |(mood, _)| *mood)]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Care {
    Feed,
    Stroke,
}

/// What a pet plays when it is fed or petted.
pub fn care_motion(care: Care, learned: &Learned) -> &str {
    const EATING: [&str; 8] = ["eat", "munch", "chew", "nibbl", "snack", "food", "feed", "treat"];
    let feels =
        |mood| learned.states.iter().find(|state| motion_moods(learned, state).contains(&mood));
    let eats =
        |state: &&String| state.split('-').any(|word| EATING.iter().any(|e| word.starts_with(e)));
    let picked = match care {
        Care::Feed => learned.states.iter().find(eats),
        Care::Stroke => feels(Mood::Happy).or_else(|| feels(Mood::Playful)),
    };
    picked.map_or("happy", String::as_str)
}

fn roll(bot: &str, slot: i64, salt: &str) -> f64 {
    let mut hash = 0x811c_9dc5_u32;
    for unit in format!("{bot}:{slot}:{salt}").encode_utf16() {
        hash = (hash ^ u32::from(unit)).wrapping_mul(0x0100_0193);
    }
    hash = (hash ^ (hash >> 16)).wrapping_mul(0x85eb_ca6b);
    hash = (hash ^ (hash >> 13)).wrapping_mul(0xc2b2_ae35);
    f64::from(hash ^ (hash >> 16)) / 2f64.powi(32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Run;

    fn at(minutes: i64) -> Timestamp {
        Timestamp(1_800_000_000_000 + minutes * MINUTE_MS)
    }

    fn thread() -> Thread {
        Thread {
            latest_run_id: Some("run".into()),
            latest_run_completed_at: Some(at(5)),
            status: Status::Completed,
            updated_at: at(5),
            last_visited_at: Some(at(0)),
            ..Thread::default()
        }
    }

    fn state(bot: &Bot, thread: &Thread, status: ThreadStatus, now: Timestamp) -> Presence {
        resolve(&Input {
            bot,
            thread: Some((thread, status)),
            reaction: None,
            now,
            local_hour: 14,
            sessions_need_you: false,
            working_since: None,
            learned: &Learned::default(),
            events: &[],
            moment: None,
        })
    }

    #[test]
    fn rolls_match_the_other_clients() {
        // Computed with `botAmbientRoll` in the web app.
        assert_eq!((roll("bot-1", 30_000_000, "play") * 1e6).round(), 747_816.0);
        assert_eq!((roll("bot-1", 30_000_000, "mood") * 1e6).round(), 433_647.0);
    }

    #[test]
    fn counts_what_the_person_has_not_seen() {
        let run = |id: &str, outcome: &str, minute| Run {
            run_id: id.into(),
            outcome: outcome.into(),
            at: at(minute),
            ..Run::default()
        };
        let runs = vec![run("a", "replied", 2), run("b", "stayed_quiet", 3), run("c", "failed", 9)];
        let bot = Bot { recent_runs: runs, ..Bot::default() };
        // The reply and the attended run; the quiet one says nothing, and no visit could reach
        // the failure, which is later than the thread.
        assert_eq!(unread_count(&bot, &thread()), 2);
        let seen = Thread { last_visited_at: Some(at(5)), ..thread() };
        assert_eq!(unread_count(&bot, &seen), 0);
    }

    #[test]
    fn what_needs_the_person_comes_before_everything_else() {
        let bot = Bot { id: "b".into(), updated_at: at(0), ..Bot::default() };
        let seen = Thread { last_visited_at: Some(at(5)), ..thread() };
        assert_eq!(state(&bot, &thread(), ThreadStatus::Ready, at(6)).state, "happy");
        assert_eq!(state(&bot, &seen, ThreadStatus::Working, at(6)).status, "working");
        assert_eq!(state(&bot, &seen, ThreadStatus::Ready, at(6)).status, "idle");
        assert_eq!(state(&bot, &seen, ThreadStatus::Ready, at(40)).state, "sleeping");
        let asks = Bot { pending_oks: 1, ..bot };
        assert_eq!(state(&asks, &seen, ThreadStatus::Working, at(6)).state, "needs-you");
    }

    #[test]
    fn the_clock_wakes_a_pet_exactly_when_its_state_changes() {
        let bot = Bot { id: "b".into(), updated_at: at(0), ..Bot::default() };
        let seen = Thread { last_visited_at: Some(at(5)), ..thread() };
        let look = |now| state(&bot, &seen, ThreadStatus::Ready, now);
        let shows = |now| (look(now).state, look(now).flourish);
        let mut now = at(6);
        while let Some(next) = changes_at(&bot.id, &look(now), now) {
            assert!(next > now);
            // Nothing changes in between, so nothing has to run in between.
            assert_eq!(shows(now), shows(Timestamp(next.0 - 1)), "from {now:?} to {next:?}");
            now = next;
        }
        // Asleep, it needs no clock at all.
        assert_eq!((look(now).state.as_str(), now < at(60)), ("sleeping", true));
    }

    #[test]
    fn care_plays_a_motion_that_fits() {
        let states = vec!["tail-wag".to_owned(), "munching".to_owned()];
        let learned = Learned { states, ..Learned::default() };
        assert_eq!(care_motion(Care::Feed, &learned), "munching");
        assert_eq!(care_motion(Care::Stroke, &learned), "tail-wag");
        assert_eq!(care_motion(Care::Feed, &Learned::default()), "happy");
    }
}
