//! What a bot is doing, what is new and what its chat leaves out. Follows `bots.ts`,
//! `botStatus.ts` and `botChatActivity.ts` in the TypeScript packages.

use std::collections::HashSet;

use t3_core::{App, ThreadRef};
use t3_store::{
    Id, Item, ItemBody, Status, Store, Thread, ThreadDetail, ThreadStatus, UserMessage,
};

use crate::data::{self, BotRef, bots, thread_of};
use crate::model::{Bot, BotSession, HiddenRuns};

/// What a working bot does now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Thinking,
    Reading,
    Searching,
    Editing,
    Running,
    Browsing,
    Writing,
    /// The subagent or session it waits on, by title or by thread.
    Waiting {
        name: Option<String>,
        thread: Option<Id>,
    },
}

const LOOKING: [&str; 18] = [
    "cat", "cd", "echo", "fd", "file", "find", "grep", "head", "jq", "less", "ls", "pwd", "rg",
    "sed", "stat", "tail", "tree", "wc",
];
const LOOKING_GIT: [&str; 6] = ["blame", "diff", "log", "ls-files", "show", "status"];

/// Whether a command is made only of programs that look around.
fn only_looks(command: &str) -> bool {
    unwrap_shell(command).split(['&', '|', ';', '\n']).all(|part| {
        let mut words = part.split_whitespace();
        let program = words.next().unwrap_or("").rsplit('/').next().unwrap_or("");
        match program {
            "" => true,
            "git" => LOOKING_GIT.contains(&words.next().unwrap_or("")),
            program => LOOKING.contains(&program),
        }
    })
}

/// `bash -lc '...'` and the like wrap the command that matters.
fn unwrap_shell(command: &str) -> &str {
    let trimmed = command.trim();
    let mut parts = trimmed.splitn(3, char::is_whitespace);
    let (shell, flag, body) = (parts.next(), parts.next(), parts.next());
    let name = shell.and_then(|shell| shell.rsplit('/').next());
    if !matches!(name, Some("sh" | "bash" | "zsh")) || !matches!(flag, Some("-c" | "-lc")) {
        return command;
    }
    let body = body.unwrap_or("").trim();
    let quoted = ['\'', '"'].iter().find_map(|q| body.strip_prefix(*q)?.strip_suffix(*q));
    quoted.unwrap_or(command)
}

fn tool_step(tool: &str, input: &serde_json::Value) -> Step {
    let name = tool.rsplit("__").next().unwrap_or(tool).to_lowercase().replace([' ', '-'], "_");
    let words: Vec<&str> = name.split('_').collect();
    let starts = |prefixes: &[&str]| prefixes.iter().any(|prefix| name.starts_with(prefix));
    let later = |word: &str| words.iter().skip(1).any(|part| *part == word);
    let flat = name.replace('_', "");
    if flat.contains("webfetch") || flat.contains("websearch") {
        Step::Searching
    } else if ["browser", "preview_", "playwright", "computer"].iter().any(|it| name.contains(it)) {
        Step::Browsing
    } else if words.contains(&"wait") {
        Step::Waiting { name: None, thread: input["threadId"].as_str().map(Into::into) }
    } else if starts(&["read", "grep", "glob", "ls", "list", "search", "find"])
        || ["read", "search", "list"].into_iter().any(later)
    {
        Step::Reading
    } else if matches!(&*flat, "edit" | "multiedit" | "write" | "notebookedit" | "applypatch")
        || ["write", "edit"].into_iter().any(later)
    {
        Step::Editing
    } else if starts(&["bash", "shell", "terminal", "exec", "run"]) {
        Step::Running
    } else {
        Step::Thinking
    }
}

/// What a bot does now, from the newest item of its running run. Reads only what kind of step it
/// is, never thinking or output.
pub fn step(detail: &ThreadDetail) -> Option<Step> {
    let run = &detail.active_run()?.id;
    let own = detail
        .items()
        .rev()
        .skip_while(|item| item.run_id.as_ref() != Some(run))
        .take_while(|item| item.run_id.as_ref() == Some(run))
        .filter(|it| !matches!(it.body, ItemBody::UserMessage(_) | ItemBody::Notification(_)));
    let mut latest: Option<&Item> = None;
    let mut helper: Option<&Item> = None;
    for item in own {
        latest.get_or_insert(item);
        if matches!(item.body, ItemBody::Subagent(_)) && item.status.is_active() {
            helper = Some(item);
            break;
        }
    }
    let Some(latest) = latest else { return Some(Step::Thinking) };
    if let ItemBody::AssistantMessage(message) = &latest.body
        && message.streaming
    {
        let silent = message.text.trim().is_empty();
        return Some(if silent { Step::Thinking } else { Step::Writing });
    }
    if let Some(helper) = helper
        && (!latest.status.is_active() || latest.id == helper.id)
        && let ItemBody::Subagent(body) = &helper.body
    {
        let name = helper.title.as_deref().map(str::trim).filter(|name| !name.is_empty());
        let thread = body.child_thread_id.clone();
        return Some(Step::Waiting { name: name.map(Into::into), thread });
    }
    Some(match &latest.body {
        ItemBody::WebSearch(_) => Step::Searching,
        _ if latest.tool_surface.as_deref() == Some("browser") => Step::Browsing,
        ItemBody::FileSearch(_) => Step::Reading,
        ItemBody::FileChange(_) => Step::Editing,
        ItemBody::CommandExecution(run) if only_looks(&run.input) => Step::Reading,
        ItemBody::CommandExecution(_) => Step::Running,
        ItemBody::DynamicTool(tool) => {
            tool_step(tool.tool_name.as_deref().unwrap_or(""), &tool.input)
        }
        _ => Step::Thinking,
    })
}

/// A session's `activity` as a step.
pub fn session_step(activity: &str) -> Step {
    match activity {
        "exploring" => Step::Reading,
        "building" => Step::Editing,
        "running" => Step::Running,
        "browsing" => Step::Browsing,
        "waiting" => Step::Waiting { name: None, thread: None },
        _ => Step::Thinking,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum BotStatus {
    NeedsYou,
    Offline,
    Working { step: Option<Step>, since: Option<i64> },
    Paused,
    Ready,
}

/// A bot's session in `thread`.
pub fn session_of<'a>(at: &BotRef, bot: &'a Bot, thread: &ThreadRef) -> Option<&'a BotSession> {
    bot.sessions.iter().find(|session| session_ref(at, session) == *thread)
}

pub fn session_ref(at: &BotRef, session: &BotSession) -> ThreadRef {
    ThreadRef {
        environment: session.environment_id.clone().unwrap_or_else(|| at.environment.clone()),
        thread: session.thread_id.clone(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionStatus {
    NeedsYou,
    Working,
    Done,
    Failed,
    Stopped,
    /// Before its first run.
    Starting,
}

pub fn session_status(app: &App, at: &BotRef, session: &BotSession) -> SessionStatus {
    let store = app.get::<Store>();
    let reference = session_ref(at, session);
    let Some(thread) = store.thread(&reference) else {
        // Known only by what the bot's server says of it.
        return if session.activity.is_some() || live_activity(app, at, session).is_some() {
            SessionStatus::Working
        } else {
            SessionStatus::Starting
        };
    };
    if thread.wants_approval() || thread.wants_input() {
        SessionStatus::NeedsYou
    } else if thread.active_run_id.is_some() || thread.is_working() {
        SessionStatus::Working
    } else if thread.latest_run_id.is_none() {
        SessionStatus::Starting
    } else {
        match thread.status {
            Status::Failed => SessionStatus::Failed,
            Status::Interrupted | Status::Cancelled => SessionStatus::Stopped,
            _ => SessionStatus::Done,
        }
    }
}

/// What a working session does, as its bot's server reports it.
pub fn live_activity<'a>(app: &'a App, at: &BotRef, session: &'a BotSession) -> Option<&'a Id> {
    let live = bots(app).machines.get(&at.environment)?.activities.get(&session.thread_id);
    live.or(session.activity.as_ref())
}

pub fn is_offline(app: &App, at: &BotRef) -> bool {
    !app.environments.contains_key(&at.environment)
}

pub fn status(app: &App, at: &BotRef, bot: &Bot) -> BotStatus {
    let store = app.get::<Store>();
    let thread = thread_of(at, bot);
    let own = store.status(&thread);
    let waits = |session: &BotSession| {
        session.watching && session_status(app, at, session) == SessionStatus::NeedsYou
    };
    if bot.pending_oks > 0 || own.needs_user() || bot.sessions.iter().any(waits) {
        return BotStatus::NeedsYou;
    }
    if is_offline(app, at) {
        return BotStatus::Offline;
    }
    if own.is_busy() {
        let since = store.thread(&thread).and_then(|it| it.working_since());
        let step = store.detail(&thread).and_then(step);
        return BotStatus::Working { step, since: since.map(|at| at.0) };
    }
    if bot.paused { BotStatus::Paused } else { BotStatus::Ready }
}

/// Replies to runs nobody asked for, failures, and how the user's own last message ended, since
/// the chat was last read.
pub fn unread(bot: &Bot, thread: Option<&Thread>) -> usize {
    let Some(thread) = thread else { return 0 };
    let visited = thread.last_visited_at.map_or(i64::MIN, |at| at.0);
    let latest = thread.latest_run_id.as_ref();
    let ended = thread.latest_run_completed_at.map(|at| at.0);
    let unattended = bot.recent_runs.iter().filter(|run| {
        let at = ended.filter(|_| latest == Some(&run.run_id)).unwrap_or(run.at.0);
        let by_user = run.failure.as_ref().is_some_and(|it| it.by_user == Some(true));
        at > visited
            && match &*run.outcome {
                "replied" => true,
                // A visit reaches no further than the thread, so a later one would count for ever.
                "failed" => !by_user && at <= thread.updated_at.0,
                _ => false,
            }
    });
    let own = matches!(thread.status, Status::Completed | Status::Failed)
        && ended.is_some_and(|at| at > visited)
        && !bot.recent_runs.iter().any(|run| latest == Some(&run.run_id));
    unattended.count() + usize::from(own)
}

pub fn unread_of(app: &App, at: &BotRef, bot: &Bot) -> usize {
    unread(bot, app.get::<Store>().thread(&thread_of(at, bot)).map(|it| &**it))
}

/// Bots as the list shows them: who needs the user, has news, works, and then by last reply.
/// Nothing moves while the pointer is in the list.
pub fn ordered(app: &App) -> Vec<BotRef> {
    let mut live: Vec<(u8, i64, BotRef)> = data::all(app)
        .map(|(at, bot)| {
            let status = status(app, &at, bot);
            let rank = match status {
                BotStatus::NeedsYou => 0,
                _ if unread_of(app, &at, bot) > 0 => 1,
                BotStatus::Working { .. } => 2,
                _ => 3,
            };
            let spoke = bots(app).last_reply(&at, bot).map_or(bot.created_at.0, |it| it.at.0);
            (rank, -spoke, at)
        })
        .collect();
    live.sort();
    let live = live.into_iter().map(|(_, _, at)| at).collect();
    match &bots(app).held {
        Some(held) => hold(held, live),
        None => live,
    }
}

/// `held` without what is gone and with what is new last.
pub fn hold<T: PartialEq + Clone>(held: &[T], live: Vec<T>) -> Vec<T> {
    let kept = held.iter().filter(|it| live.contains(it)).cloned();
    let new = live.iter().filter(|it| !held.contains(it)).cloned();
    kept.chain(new).collect()
}

const ASLEEP_AFTER: i64 = 30 * 60_000;

/// The motion of a bot's pet, by what the bot does.
pub fn pet_state(app: &App, at: &BotRef, bot: &Bot, hovered: bool) -> Id {
    if let Some(playing) =
        bots(app).machines.get(&at.environment).and_then(|it| it.playing.get(&bot.id))
    {
        return playing.clone();
    }
    let store = app.get::<Store>();
    let reference = thread_of(at, bot);
    let thread = store.thread(&reference);
    let state = match store.status(&reference) {
        status if status.needs_user() => "needs-you",
        ThreadStatus::Failed | ThreadStatus::Limited => "oops",
        ThreadStatus::Preparing => "thinking",
        status if status.is_busy() => match store.detail(&reference).and_then(step) {
            Some(step) => step_pet(&step),
            None => "working",
        },
        _ if hovered => "greeting",
        _ if unread(bot, thread.map(|it| &**it)) > 0 => "happy",
        _ if bot.paused => "sleeping",
        _ => {
            let acted = thread.map(|it| it.latest_run_completed_at.unwrap_or(it.updated_at));
            let last = acted.map_or(0, |at| at.0).max(bot.updated_at.0);
            if last > 0 && t3_prefs::now_ms() - last > ASLEEP_AFTER { "sleeping" } else { "idle" }
        }
    };
    state.into()
}

pub fn step_pet(step: &Step) -> &'static str {
    match step {
        Step::Reading | Step::Searching | Step::Browsing => "searching",
        Step::Thinking | Step::Waiting { .. } => "thinking",
        Step::Writing => "talking",
        Step::Editing | Step::Running => "working",
    }
}

/// From the bot's recent runs, for servers that do not send `bots.subscribeHiddenRuns`.
pub fn hidden_runs(bot: &Bot) -> HiddenRuns {
    let runs = |quiet: fn(&crate::model::BotRun) -> bool| {
        bot.recent_runs.iter().filter(|it| quiet(it)).map(|it| it.run_id.clone()).collect()
    };
    HiddenRuns {
        whole: runs(|run| &*run.outcome == "stayed_quiet" || run.trigger.as_deref() == Some("tag")),
        prompts: runs(|run| run.trigger.as_deref() == Some("task")),
    }
}

/// Woke the bot with nobody there: a routine, a watched session or a pull request.
pub fn is_wake(message: &UserMessage) -> bool {
    message.scheduled_task_id.is_some()
        || message.message_id.starts_with("bot-session:")
        || message.message_id.starts_with("message:pr-watch:")
}

/// Typed by the user into the bot's chat.
pub fn is_typed(message: &UserMessage) -> bool {
    message.created_by == t3_store::Actor::User && !is_wake(message)
}

pub fn is_shown(item: &Item, hidden: &HiddenRuns, typed: &HashSet<Id>) -> bool {
    let run = item.run_id.as_ref();
    if let ItemBody::UserMessage(message) = &item.body {
        if is_wake(message) {
            return false;
        }
        if is_typed(message) {
            return true;
        }
        if run.is_some_and(|run| hidden.prompts.contains(run)) {
            return false;
        }
    }
    run.is_none_or(|run| !hidden.whole.contains(run) || typed.contains(run))
}

const NAMES: [(&str, &[&str]); 8] = [
    ("cat", &["Miso", "Luna", "Olive", "Felix", "Willow"]),
    ("dog", &["Scout", "Buddy", "Maple", "Ziggy", "Cooper"]),
    ("guinea-pig", &["Peanut", "Clover", "Waffle", "Poppy"]),
    ("rabbit", &["Hazel", "Thumper", "Daisy", "Nibbles"]),
    ("hamster", &["Pip", "Nugget", "Biscuit", "Teddy"]),
    ("mouse", &["Remy", "Dot", "Pepper", "Crumb"]),
    ("parrot", &["Kiwi", "Rio", "Mango", "Sunny"]),
    ("goldfish", &["Bubbles", "Coral", "Finn", "Goldie"]),
];
const OTHER_NAMES: &[&str] = &["Robin", "Sage", "Milo", "Nova", "Juno"];

/// A name that suits the pet and no other bot has, after `current` when asked for another.
pub fn suggest_name(species: &str, taken: &[String], current: &str) -> String {
    let own = NAMES.iter().find(|(pet, _)| *pet == species).map_or(OTHER_NAMES, |(_, it)| *it);
    let from = own.iter().position(|name| *name == current).map_or(0, |index| index + 1);
    let turned = own.iter().cycle().skip(from).take(own.len());
    let free = |name: &&&str| **name != current && !taken.iter().any(|it| it == **name);
    turned.clone().find(free).or_else(|| turned.clone().next()).map_or("", |name| name).to_owned()
}

/// Whether a name was suggested rather than thought of.
pub fn is_ready_name(name: &str) -> bool {
    name.is_empty()
        || OTHER_NAMES.contains(&name)
        || NAMES.iter().any(|(_, names)| names.contains(&name))
}

/// The first thing its job tells the bot to do, short enough for a button and whole as a message.
pub fn job_example(instructions: &str) -> Option<String> {
    const LONGEST: usize = 60;
    let plain = instructions.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut sentences = Vec::new();
    let mut rest = plain.as_str();
    while let Some(end) = rest.find(['.', '!', '?']).map(|at| at + 1) {
        if rest[end..].starts_with(' ') {
            sentences.push(&rest[..end]);
            rest = rest[end..].trim_start();
        } else if let Some(next) = rest[end..].find(". ") {
            sentences.push(&rest[..end + next + 1]);
            rest = rest[end + next + 1..].trim_start();
        } else {
            break;
        }
    }
    sentences.push(rest);
    let first_word =
        |text: &str| text.split(|c: char| !c.is_alphanumeric()).next().unwrap_or("").to_lowercase();
    for sentence in sentences.into_iter().take(5) {
        // "You are .." describes the bot; sent as a message it asks for nothing.
        if matches!(&*first_word(sentence), "you" | "your" | "i" | "my") {
            continue;
        }
        let whole = sentence.trim_end_matches(['.', ':', ';', ',']).trim();
        if whole.is_empty() {
            continue;
        }
        if whole.chars().count() <= LONGEST {
            return Some(whole.to_owned());
        }
        let spaced = whole.replace(" and ", ",").replace(" then ", ",");
        let mut clauses = spaced.split([',', ';', ':', '(']).map(str::trim);
        let first = clauses.next().unwrap_or("");
        let is_when = matches!(
            &*first_word(first),
            "each" | "every" | "when" | "whenever" | "if" | "once" | "after" | "before"
        );
        let clause = if is_when { clauses.next().unwrap_or("") } else { first };
        if clause.chars().count() <= LONGEST && clause.split_whitespace().count() > 2 {
            let mut letters = clause.chars();
            let head = letters.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
            return Some(head + letters.as_str());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use t3_store::{Id, Timestamp};

    use super::*;

    #[test]
    fn a_command_that_only_looks_is_reading() {
        assert!(only_looks("cd /srv && rg -n foo src | head -20"));
        assert!(only_looks("/bin/bash -lc 'git status; ls'"));
        assert!(!only_looks("git commit -m x"));
        assert!(!only_looks("bash -lc 'cargo test'"));
    }

    #[test]
    fn tools_are_read_by_name() {
        let none = json!({});
        assert_eq!(tool_step("mcp__t3-code__preview_open", &none), Step::Browsing);
        assert_eq!(tool_step("WebFetch", &none), Step::Searching);
        assert_eq!(tool_step("thread_read", &none), Step::Reading);
        assert_eq!(tool_step("MultiEdit", &none), Step::Editing);
        let wait = tool_step("t3_thread_wait", &json!({ "threadId": "a" }));
        assert_eq!(wait, Step::Waiting { name: None, thread: Some("a".into()) });
    }

    #[test]
    fn unread_counts_runs_after_the_visit() {
        let run = |id: &str, outcome: &str, at: i64| crate::model::BotRun {
            run_id: id.into(),
            outcome: outcome.into(),
            at: Timestamp(at),
            ..Default::default()
        };
        let runs =
            vec![run("c", "stayed_quiet", 30), run("b", "replied", 20), run("a", "failed", 5)];
        let bot = Bot { recent_runs: runs, ..Default::default() };
        let mut thread = Thread {
            last_visited_at: Some(Timestamp(10)),
            updated_at: Timestamp(40),
            status: Status::Completed,
            latest_run_id: Some("own".into()),
            latest_run_completed_at: Some(Timestamp(35)),
            ..Default::default()
        };
        assert_eq!(unread(&bot, Some(&thread)), 2);
        thread.last_visited_at = Some(Timestamp(35));
        assert_eq!(unread(&bot, Some(&thread)), 0);
    }

    #[test]
    fn a_held_list_keeps_its_order() {
        assert_eq!(hold(&["a", "b", "c"], vec!["c", "d", "a"]), ["a", "c", "d"]);
    }

    #[test]
    fn names_are_not_given_twice() {
        assert_eq!(suggest_name("cat", &["Miso".into()], ""), "Luna");
        assert_eq!(suggest_name("cat", &[], "Willow"), "Miso");
    }

    #[test]
    fn a_starter_comes_from_the_job() {
        assert_eq!(
            job_example("You are Miso. Watch my pull requests."),
            Some("Watch my pull requests".into())
        );
        let long =
            "Each morning, sum up what changed in my projects yesterday, in a few bullet points.";
        let short = "Sum up what changed in my projects yesterday";
        assert_eq!(job_example(long).as_deref(), Some(short));
        assert_eq!(job_example("You are kind."), None);
    }

    #[test]
    fn quiet_runs_hide_unless_the_user_wrote_in_them() {
        let runs: Vec<Id> = vec!["r".into()];
        let hidden = HiddenRuns { whole: runs, prompts: Vec::new() };
        let mut item = Item::default();
        item.run_id = Some("r".into());
        assert!(!is_shown(&item, &hidden, &HashSet::new()));
        assert!(is_shown(&item, &hidden, &HashSet::from(["r".into()])));
    }
}
