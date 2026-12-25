//! Which replies stay in view when a finished turn folds, besides its last one.
//! The server and the other clients choose the same ones: `packages/shared/src/turnFoldReplies.ts`.

use t3_store::ItemBody;

use super::entry::{Entry, Kind};

const MAX_HOUSEKEEPING_TOOLS: usize = 4;
/// A long answer stays visible across one real call before the sign-off, such as an edit to notes.
const MAX_WORK_AFTER_LONG_ANSWER: usize = 1;
const MIN_ANSWER: usize = 180;
const LONG_ANSWER: usize = 400;

/// Calls an agent makes to wait or tidy up once it has answered.
const HOUSEKEEPING: [&str; 12] = [
    "watch_pull_request",
    "unwatch_pull_request",
    "link_pull_request",
    "link_pull_requests",
    "link_issue",
    "t3_background_wait",
    "taskstop",
    "manage_task",
    "t3_preview_close",
    "preview_close",
    "device_close",
    "t3_thread_organize",
];
const QUESTIONS: [&str; 2] = ["askuserquestion", "ask_question"];

/// One step of a turn, as the rules see it.
#[derive(Clone, Copy)]
pub enum Step<'a> {
    Entry(usize, &'a Entry<'a>),
    Steer,
    /// A subagent's news started another run in the same turn.
    Wake,
}

/// Indexes of the entries to keep. `terminal` is the turn's last reply.
pub fn retained(steps: &[Step], terminal: Option<usize>) -> Vec<usize> {
    let mut kept = Vec::new();
    for (at, step) in steps.iter().enumerate() {
        match step {
            Step::Entry(index, entry) if entry.is_async_reply() => kept.push(*index),
            Step::Entry(_, entry) if entry.is_question_answer() => {
                kept.extend(
                    before(
                        steps,
                        at,
                        |step| matches!(step, Step::Entry(_, entry) if calls(entry, &QUESTIONS)),
                    )
                    .map(|(index, _)| index),
                );
            }
            Step::Steer => {
                let mut paused = false;
                let reply = before(steps, at, |step| {
                    let pause = matches!(step, Step::Entry(_, entry) if is_pause(entry));
                    paused |= pause;
                    pause
                });
                kept.extend(
                    reply
                        .filter(|(_, reply)| paused || is_substantive(reply))
                        .map(|(index, _)| index),
                );
            }
            Step::Wake => kept.extend(
                before(steps, at, |_| false)
                    .filter(|(_, reply)| is_substantive(reply))
                    .map(|(index, _)| index),
            ),
            Step::Entry(..) => {}
        }
    }
    kept.extend(answer_before_sign_off(steps, terminal));
    kept
}

/// The reply reached by walking back past thoughts, side notes and whatever `skip` accepts.
fn before<'a>(
    steps: &[Step<'a>],
    at: usize,
    mut skip: impl FnMut(&Step<'a>) -> bool,
) -> Option<(usize, &'a str)> {
    for step in steps[..at].iter().rev() {
        match step {
            Step::Entry(_, entry) if entry.is_reasoning() || entry.is_async_reply() => {}
            step if skip(step) => {}
            Step::Entry(index, entry) if entry.kind == Kind::Assistant => {
                let commentary = entry.phase() == Some("commentary");
                return (!commentary).then(|| (*index, text(entry)));
            }
            _ => return None,
        }
    }
    None
}

fn answer_before_sign_off(steps: &[Step], terminal: Option<usize>) -> Option<usize> {
    let at = steps
        .iter()
        .position(|step| matches!(step, Step::Entry(index, _) if Some(*index) == terminal))?;
    let Step::Entry(_, sign_off) = steps[at] else { return None };
    let sign_off = text(sign_off);
    if !is_thin(sign_off) {
        return None;
    }
    let (mut chores, mut work) = (0, 0);
    let (index, reply) = before(steps, at, |step| match step {
        Step::Wake => true,
        Step::Steer => false,
        Step::Entry(_, entry) if entry.kind == Kind::Assistant => length(text(entry)) < MIN_ANSWER,
        Step::Entry(_, entry) if calls(entry, &HOUSEKEEPING) => {
            chores += 1;
            chores <= MAX_HOUSEKEEPING_TOOLS
        }
        Step::Entry(_, entry) if is_pause(entry) => false,
        Step::Entry(..) => {
            work += 1;
            work <= MAX_WORK_AFTER_LONG_ANSWER
        }
    })?;
    let phased = steps.iter().any(
        |step| matches!(step, Step::Entry(at, entry) if *at == index && entry.phase().is_some()),
    );
    let long = length(reply);
    let kept = !phased
        && (work == 0 || long >= LONG_ANSWER)
        && long * 2 >= length(sign_off) * 3
        && !is_narration(reply);
    kept.then_some(index)
}

fn text<'a>(entry: &Entry<'a>) -> &'a str {
    entry.item.text().unwrap_or_default().trim()
}

fn length(text: &str) -> usize {
    // Nothing here depends on lengths past this, so a long answer is not counted out.
    text.chars().take(2 * LONG_ANSWER).count()
}

fn calls(entry: &Entry, names: &[&str]) -> bool {
    let ItemBody::DynamicTool(tool) = &entry.item.body else { return false };
    let name = tool.tool_name.as_deref().unwrap_or_default().to_ascii_lowercase();
    let is_edge = |c: char| c.is_whitespace() || "._:/-".contains(c);
    names.iter().any(|end| {
        name.strip_suffix(end).is_some_and(|before| before.is_empty() || before.ends_with(is_edge))
    })
}

fn is_pause(entry: &Entry) -> bool {
    matches!(
        entry.item.body,
        ItemBody::UserInputRequest(_)
            | ItemBody::ApprovalRequest(_)
            | ItemBody::SecretRequest(_)
            | ItemBody::LinkRequest(_)
            | ItemBody::FeedbackRequest(_)
            | ItemBody::HandoffRequest(_)
    ) || calls(entry, &QUESTIONS)
        || calls(entry, &["request_secret"])
}

/// Long enough to be an answer rather than a word between tool calls.
fn is_substantive(text: &str) -> bool {
    length(text) >= 120 && !is_narration(text)
}

/// A short sign-off with no headings, code, tables or real list.
fn is_thin(text: &str) -> bool {
    length(text) <= 260 && !is_structured(text) && list_items(text) < 2
}

fn is_structured(text: &str) -> bool {
    text.lines().any(|line| {
        let hashes = line.bytes().take_while(|byte| *byte == b'#').count();
        let heading = (1..=6).contains(&hashes) && line[hashes..].starts_with([' ', '\t']);
        let table =
            line.starts_with('|') && line.trim_end().len() > 2 && line.trim_end().ends_with('|');
        heading || table || line.starts_with("```")
    })
}

fn list_items(text: &str) -> usize {
    let is_item = |line: &&str| {
        let line = line.trim_start();
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        let after = match digits {
            0 => line.strip_prefix(['-', '*', '+']),
            _ => line[digits..].strip_prefix('.'),
        };
        after.is_some_and(|rest| rest.starts_with([' ', '\t']) && !rest.trim().is_empty())
    };
    text.lines().filter(is_item).count()
}

/// "Let me check" or "I'm running the tests". English only.
fn is_narration(text: &str) -> bool {
    const DOING: [&str; 32] = [
        "check",
        "read",
        "look",
        "inspect",
        "run",
        "search",
        "edit",
        "update",
        "fix",
        "test",
        "verify",
        "start",
        "open",
        "create",
        "write",
        "build",
        "investigate",
        "fetch",
        "pull",
        "push",
        "commit",
        "wait",
        "watch",
        "review",
        "compare",
        "trace",
        "find",
        "grep",
        "scan",
        "query",
        "try",
        "clean",
    ];
    const ANSWERS: [&str; 10] = [
        "know",
        "be",
        "summarize",
        "summarise",
        "explain",
        "clarify",
        "recap",
        "answer",
        "restate",
        "reiterate",
    ];
    if length(text) >= 320 || text.contains("\n\n") || is_structured(text) || list_items(text) > 0 {
        return false;
    }
    let start: String = text.chars().take(80).collect::<String>().to_lowercase().replace('’', "'");
    let mut words = start
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|word| !word.is_empty())
        .skip_while(|word| *word == "now");
    match words.next() {
        Some("let") if words.next() == Some("me") => {
            let mut words = words.skip_while(|word| matches!(*word, "just" | "briefly"));
            !words.next().is_some_and(|word| ANSWERS.contains(&word))
        }
        Some(who @ ("i'll" | "i'm" | "i")) => {
            if who == "i" && !matches!(words.next(), Some("will" | "am")) {
                return false;
            }
            let mut words =
                words.skip_while(|w| matches!(*w, "now" | "still" | "currently" | "going" | "to"));
            words.next().is_some_and(|word| {
                // "running" and "writing" are "run" and "write" with their endings changed.
                let stem = word.strip_suffix("ing").unwrap_or(word);
                DOING.iter().any(|verb| {
                    let bare = verb.strip_suffix('e').unwrap_or(verb);
                    stem == *verb
                        || stem == bare
                        || stem
                            .strip_prefix(verb)
                            .is_some_and(|rest| rest.len() == 1 && verb.ends_with(rest))
                }) || matches!(
                    word,
                    "continue"
                        | "continuing"
                        | "proceed"
                        | "proceeding"
                        | "kill"
                        | "killing"
                        | "stop"
                        | "stopping"
                )
            })
        }
        _ => false,
    }
}
