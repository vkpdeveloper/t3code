//! A run's steps as the story of the run: what took time or involved someone is a beat, quick
//! steps between two beats fold together, and beats that overlapped stand side by side.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;
use t3_prefs::Translator;

use crate::run::{Detail, Node, Run, Status, Step, StepKind, StepStatus, text_of};

/// A step this short is bookkeeping between the parts of a run that take time.
const QUICK: i64 = 1_000;

#[derive(Clone, Debug)]
pub struct Beat {
    pub step: Step,
    pub start: i64,
    /// When it ended, or now while it is under way.
    pub end: i64,
    /// The run this step invoked and waited for.
    pub child: Option<Arc<Run>>,
    /// Another beat was under way at the same time.
    pub parallel: bool,
}

impl Beat {
    pub fn running(&self) -> bool {
        self.step.status == StepStatus::Running
    }

    /// When it stops overlapping what starts after it: one still under way never does.
    fn open_end(&self) -> i64 {
        if self.running() { i64::MAX } else { self.end }
    }
}

#[derive(Clone, Debug)]
pub enum Row {
    Quick(Vec<Step>),
    Beat(Box<Beat>),
    /// Steps that were under way at the same time.
    Together(Vec<Beat>),
}

impl Row {
    pub fn beats(&self) -> &[Beat] {
        match self {
            Self::Quick(_) => &[],
            Self::Beat(beat) => std::slice::from_ref(beat),
            Self::Together(beats) => beats,
        }
    }

    fn start(&self) -> i64 {
        match self {
            Self::Quick(steps) => steps[0].started_at.0,
            _ => self.beats()[0].start,
        }
    }
}

/// The rows of a run, in the order they started. An invoked run takes the place of the two steps
/// that started and awaited it.
pub fn story(detail: &Detail, children: &[Arc<Run>], now: i64) -> Vec<Row> {
    let run = &detail.run;
    let invoked: HashMap<&str, &Arc<Run>> = children
        .iter()
        .filter(|child| child.parent_run_id.as_ref() == Some(&run.run_id))
        .filter_map(|child| Some((child.parent_step.as_deref()?, child)))
        .collect();
    // This clock can be behind the server's. Now is never before anything the run has done.
    let done = detail.steps.iter().map(|step| step.ended_at.unwrap_or(step.started_at).0);
    let now = done.chain([now, run.started_at.0]).max().unwrap_or(now);

    let mut rows = Vec::new();
    let mut quick = Vec::new();
    for step in &detail.steps {
        // The step that started an invoked run is told by the wait that follows it.
        let started = step.name.strip_suffix("/start").filter(|_| step.kind == StepKind::Step);
        if started.is_some_and(|name| invoked.contains_key(name)) {
            continue;
        }
        let start = step.started_at.0;
        let end = step.ended_at.map_or(now, |ended| ended.0).max(start);
        // A place given at once is bookkeeping too; a wait for one is a beat.
        let bookkeeping = matches!(step.kind, StepKind::Step | StepKind::Queue)
            && step.status == StepStatus::Completed
            && step.attempts <= 1
            && end - start < QUICK;
        if bookkeeping {
            quick.push(step.clone());
            continue;
        }
        if !quick.is_empty() {
            rows.push(Row::Quick(std::mem::take(&mut quick)));
        }
        let child = invoked.get(step.name.as_str()).filter(|_| step.kind == StepKind::Wait);
        let child = child.map(|child| Arc::clone(child));
        rows.push(Row::Beat(Box::new(Beat {
            step: step.clone(),
            start,
            end,
            child,
            parallel: false,
        })));
    }
    if !quick.is_empty() {
        rows.push(Row::Quick(quick));
    }
    side_by_side(rows)
}

fn side_by_side(mut rows: Vec<Row>) -> Vec<Row> {
    let spans: Vec<_> =
        rows.iter().flat_map(Row::beats).map(|beat| (beat.start, beat.open_end())).collect();
    let mut at = 0;
    for row in &mut rows {
        if let Row::Beat(beat) = row {
            let (start, end) = spans[at];
            let overlaps =
                |(other, span): (usize, &(i64, i64))| other != at && start < span.1 && span.0 < end;
            beat.parallel = spans.iter().enumerate().any(overlaps);
            at += 1;
        }
    }
    let mut told: Vec<Row> = Vec::new();
    let mut until = 0;
    for row in rows {
        let Row::Beat(beat) = row else {
            told.push(row);
            continue;
        };
        let end = beat.open_end();
        let joins = beat.parallel && beat.start < until;
        match told.last_mut() {
            Some(Row::Together(beats)) if joins => {
                beats.push(*beat);
                until = until.max(end);
            }
            Some(last @ Row::Beat(_)) if joins => {
                let mut beats = last.beats().to_vec();
                beats.push(*beat);
                *last = Row::Together(beats);
                until = until.max(end);
            }
            _ => {
                told.push(Row::Beat(beat));
                until = end;
            }
        }
    }
    told
}

/// The step a paused run stopped at: the last that failed, unless the run went on after it, since
/// then the workflow caught that failure.
pub fn paused_at(rows: &[Row], status: Status) -> Option<&Beat> {
    if status != Status::Paused {
        return None;
    }
    let mut beats = rows.iter().flat_map(Row::beats);
    let failed = beats.rfind(|beat| beat.step.status == StepStatus::Failed)?;
    let after = |row: &Row| match row {
        Row::Quick(_) => row.start() >= failed.end,
        _ => row.beats().iter().any(|beat| !std::ptr::eq(beat, failed) && beat.start >= failed.end),
    };
    (!rows.iter().any(after)).then_some(failed)
}

/// The part to open on: what waits on a person, then where it failed, then how it ended, then
/// what is under way. Keys are `step:<name>`, `question:<name>`, `pause` and `end`.
pub fn focus(rows: &[Row], run: &Run, questions: &[String]) -> Option<String> {
    let beats: Vec<_> = rows.iter().flat_map(Row::beats).collect();
    let step = |beat: &Beat| format!("step:{}", beat.step.name);
    if let Some(asked) = questions.first() {
        let asks = |beat: &&&Beat| {
            beat.step.kind == StepKind::Ask && beat.running() && questions.contains(&beat.step.name)
        };
        return Some(
            beats.iter().find(asks).map_or_else(|| format!("question:{asked}"), |beat| step(beat)),
        );
    }
    if run.status == Status::Paused {
        return Some(paused_at(rows, run.status).map_or_else(|| "pause".into(), step));
    }
    if run.ended_at.is_some() {
        return Some("end".into());
    }
    beats.iter().rfind(|beat| beat.running()).or(beats.last()).map(|beat| step(beat))
}

/// What a person answered with, when a step's result is such an answer.
#[derive(Debug, PartialEq)]
pub struct Answer {
    pub choice: String,
    pub reason: Option<String>,
    /// The client, tool or agent thread that answered, by name.
    pub by: Option<String>,
}

pub fn answer(result: &Value) -> Option<Answer> {
    Some(Answer {
        choice: result["choice"].as_str()?.to_owned(),
        reason: text_of(&result["reason"]),
        by: text_of(&result["answeredBy"]),
    })
}

/// Who withdrew a question unanswered, and why.
pub fn withdrawal(result: &Value) -> Option<(String, Option<String>)> {
    let withdrawn = &result["withdrawn"];
    Some((withdrawn["by"].as_str()?.to_owned(), text_of(&withdrawn["reason"])))
}

/// A result as lines a person can read: a sentence, or the fields of an object.
pub fn result_lines(result: &Value) -> Vec<(Option<String>, String)> {
    let words = |value: &Value| value.as_str().map_or_else(|| value.to_string(), str::to_owned);
    match result {
        Value::Null => Vec::new(),
        Value::Object(fields) => {
            fields.iter().map(|(label, value)| (Some(label.clone()), words(value))).collect()
        }
        other => vec![(None, words(other))],
    }
}

/// What a run is doing now, or what became of it, in one line.
pub fn doing(node: &Node, tr: &Translator) -> String {
    const NOW: &str = "what a workflow run is doing now";
    let run = &node.run;
    let detail = run.detail.as_deref().map(str::trim).unwrap_or_default();
    let first = |text: &str| text.lines().next().unwrap_or_default().to_owned();
    if let Some(asked) = node.questions.first() {
        let more = node.questions.len() - 1;
        let question = asked.view().title;
        if more == 0 {
            return tr.t("Asks: {question}", &[("question", question.into())]);
        }
        let args = [("question", question.into()), ("more", more.into())];
        return tr.t("Asks: {question} and {more} more", &args);
    }
    let below = || node.children.iter().flat_map(Node::all);
    let step = |words, rest: &str| tr.t(words, &[("step", rest.into())]);
    match run.status {
        Status::Paused if detail.is_empty() => tr.t("A step failed", &[]),
        Status::Stopped | Status::Skipped | Status::Cancelled if detail.is_empty() => {
            tr.t("Ended early", &[])
        }
        Status::Paused | Status::Stopped | Status::Skipped | Status::Cancelled => first(detail),
        Status::Completed => match result_lines(&run.result).into_iter().next() {
            None => tr.t_in(NOW, "Finished", &[]),
            Some((None, value)) => first(&value),
            Some((Some(label), value)) => first(&format!("{label}: {value}")),
        },
        Status::Running | Status::Waiting => {
            let holds =
                |child: &&Node| !child.questions.is_empty() || child.run.status == Status::Paused;
            if let Some(child) = below().find(holds) {
                return format!("{}: {}", child.run.title, doing(child, tr));
            }
            let open: Vec<_> = below().filter(|child| child.run.ended_at.is_none()).collect();
            let kind = detail.split_once(' ');
            match (kind, open.as_slice()) {
                _ if run.status == Status::Running => tr.t("Running its own steps", &[]),
                (Some(("agent", name)), _) => step("{step} is working", name),
                (Some(("sleep", name)), _) => step("Sleeping at {step}", name),
                (Some(("queue", name)), _) => tr.t("Queued for {pool}", &[("pool", name.into())]),
                (_, [child]) => tr.t("Runs {run}", &[("run", (&child.run.title).into())]),
                (_, [_, ..]) => {
                    let words = "{count, plural, one {{count} run under way} other {{count} runs under way}}";
                    tr.t(words, &[("count", open.len().into())])
                }
                _ if detail.is_empty() => tr.t_in(NOW, "Waiting", &[]),
                _ => step("Waiting for {step}", detail),
            }
        }
    }
}

/// `openPullRequest` and `open_pull_request` as "open pull request".
fn spaced(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);
    let mut small = false;
    for letter in key.chars() {
        if matches!(letter, '_' | '-') {
            if !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            if small && letter.is_ascii_uppercase() {
                out.push(' ');
            }
            out.extend(letter.to_lowercase());
        }
        small = letter.is_ascii_lowercase() || letter.is_ascii_digit();
    }
    out
}

const FACT_LENGTH: usize = 48;
const FACTS_SHOWN: usize = 6;
/// A string this long is the agent talking, not a fact about its work.
const PROSE_LENGTH: usize = 80;

fn fact(value: &Value) -> Option<String> {
    let short = |text: &str| text.chars().count() <= FACT_LENGTH;
    match value {
        Value::Bool(yes) => Some(if *yes { "yes" } else { "no" }.to_owned()),
        Value::Number(number) => Some(number.to_string()),
        Value::String(text) => {
            let text = text.trim();
            (!text.is_empty() && short(text) && !text.contains('\n')).then(|| text.to_owned())
        }
        Value::Array(parts) if (1..=4).contains(&parts.len()) => {
            let parts: Option<Vec<_>> = parts.iter().map(fact).collect();
            Some(parts?.join(", ")).filter(|joined| short(joined))
        }
        _ => None,
    }
}

/// An agent step's words and the short facts of its result. With no closing words kept, the
/// longest prose in the result stands in for them.
pub fn agent_summary(step: &Step) -> (Option<String>, Vec<(String, String)>) {
    let kept = step.said.as_deref().map(str::trim).filter(|said| !said.is_empty());
    let kept = kept.map(str::to_owned);
    match &step.result {
        Value::String(result) => {
            let result = result.trim();
            (kept.or_else(|| (!result.is_empty()).then(|| result.to_owned())), Vec::new())
        }
        Value::Object(fields) => {
            let prose = || {
                let texts = fields.values().filter_map(Value::as_str).map(str::trim);
                let long = texts.filter(|text| text.chars().count() >= PROSE_LENGTH);
                long.max_by_key(|text| text.len()).map(str::to_owned)
            };
            let facts = fields.iter().filter_map(|(key, value)| Some((spaced(key), fact(value)?)));
            (kept.or_else(prose), facts.take(FACTS_SHOWN).collect())
        }
        _ => (kept, Vec::new()),
    }
}

/// Whether `line` opens or closes a fenced code block, given the fence that is open.
fn fence(line: &str, open: Option<&str>) -> Option<Option<String>> {
    let content = line.trim_start_matches(' ');
    let mark = content.chars().next().filter(|mark| matches!(mark, '`' | '~'))?;
    let length = content.chars().take_while(|letter| *letter == mark).count();
    if line.len() - content.len() > 3 || length < 3 {
        return None;
    }
    let (marker, rest) = content.split_at(length);
    match open {
        None => (mark != '`' || !rest.contains('`')).then(|| Some(marker.to_owned())),
        Some(open) => (marker.starts_with(open) && rest.trim().is_empty()).then_some(None),
    }
}

/// The start of what an agent said, cut where a paragraph ends so no markup is left half open.
/// None when all of it fits.
pub fn said_start(said: &str, limit: usize) -> Option<String> {
    let said = said.replace("\r\n", "\n").replace('\r', "\n");
    if said.chars().count() <= limit {
        return None;
    }
    // Where a paragraph ends, in bytes. A blank line inside a code block does not end one.
    let mut ends = Vec::new();
    let (mut open, mut at, mut blank) = (None::<String>, 0, false);
    for line in said.split_inclusive('\n') {
        let empty = line.trim_end_matches('\n').is_empty();
        if empty && !blank && open.is_none() && at > 0 {
            ends.push(at - 1);
        }
        if let Some(now) = fence(line.trim_end_matches('\n'), open.as_deref()) {
            open = now;
        }
        blank = empty;
        at += line.len();
    }
    ends.push(said.len());
    let length = |end: usize| said[..end].chars().count();
    let end = ends.iter().copied().take_while(|end| length(*end) <= limit).last();
    let kept = &said[..end.unwrap_or(ends[0])];
    if kept.chars().count() > limit * 2 {
        // One paragraph that runs on is cut at a word, or at the limit where there are no spaces.
        let start: String = kept.chars().take(limit).collect();
        let cut = start.rfind(' ').filter(|space| *space > 0).unwrap_or(start.len());
        return Some(format!("{}…", &start[..cut]));
    }
    (kept.len() < said.len()).then(|| kept.to_owned())
}

/// The first prose sentence of a reply as plain text: headings, tables and code are skipped.
pub fn one_line(said: &str) -> String {
    let mut open = None::<String>;
    let mut line = "";
    for candidate in said.lines() {
        if let Some(now) = fence(candidate, open.as_deref()) {
            open = now;
            continue;
        }
        let text = candidate.trim();
        if open.is_none() && !text.is_empty() && !text.starts_with(['#', '|']) {
            line = text;
            break;
        }
    }
    let line = line.trim_start_matches(['>', ' ']);
    let numbered = line.split_once(". ").filter(|(number, _)| number.parse::<u32>().is_ok());
    let line = match numbered {
        Some((_, rest)) => rest,
        None => line.strip_prefix("- ").or(line.strip_prefix("* ")).unwrap_or(line),
    };
    let plain = plain(line);
    let mut letters = plain.char_indices().peekable();
    while let Some((at, letter)) = letters.next() {
        let next = letters.peek().map(|(_, next)| *next);
        let ends = matches!(letter, '.' | '!' | '?') && next.is_none_or(char::is_whitespace);
        if ends || matches!(letter, '。' | '！' | '？') {
            return plain[..at + letter.len_utf8()].to_owned();
        }
    }
    plain
}

/// Drops links' addresses, code ticks and bold or italic stars.
fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(letter) = rest.chars().next() {
        if letter == '[' {
            let link = rest.split_once("](").and_then(|(label, tail)| {
                let (_, after) = tail.split_once(')')?;
                (!label[1..].contains(['[', ']'])).then_some((&label[1..], after))
            });
            if let Some((label, after)) = link {
                out.push_str(&plain(label));
                rest = after;
                continue;
            }
        }
        if letter == '`' {
            // Code keeps its text as it is, stars and all.
            if let Some((code, after)) = rest[1..].split_once('`') {
                out.push_str(code);
                rest = after;
                continue;
            }
        }
        if letter == '*' {
            let stars = &rest[..rest.len() - rest.trim_start_matches('*').len()];
            let after = &rest[stars.len()..];
            let inner = after.split_once(stars).map(|(inner, _)| inner);
            let words = |inner: &&str| {
                !inner.is_empty()
                    && !inner.starts_with([' ', '/', '.'])
                    && !inner.ends_with([' ', '/'])
            };
            if let Some(inner) = inner.filter(words).filter(|_| !out.ends_with('/')) {
                out.push_str(&plain(inner));
                rest = &after[inner.len() + stars.len()..];
                continue;
            }
        }
        out.push(letter);
        rest = &rest[letter.len_utf8()..];
    }
    out
}

/// A step's time in one shape down a column: 0.3s, 9.7s, 12s, then minutes.
pub fn step_time(tr: &Translator, ms: i64) -> String {
    if ms < 9_950 && ms % 1000 != 0 {
        let seconds = tr.decimal(ms.max(100) as f64 / 1000.0, 1);
        return tr.t("{seconds}s", &[("seconds", seconds.into())]);
    }
    let seconds = (ms as f64 / 1000.0).round() as i64;
    if seconds < 60 {
        return tr.t("{seconds}s", &[("seconds", seconds.into())]);
    }
    tr.duration(ms)
}

/// A workflow's mark: two letters and one of `tones` colours, the same every time.
pub fn chip(name: &str, tones: u32) -> (String, u32) {
    let mut words = name.split(|letter: char| !letter.is_alphanumeric()).filter(|w| !w.is_empty());
    let first = words.next().unwrap_or(name);
    let letters: String = match words.next() {
        Some(second) => first.chars().take(1).chain(second.chars().take(1)).collect(),
        None => first.chars().take(2).collect(),
    };
    let hash = name.chars().fold(0, |hash, letter| (hash * 31 + letter as u32) % 9973);
    (letters.to_uppercase(), hash % tones)
}

/// The runs `node` invoked: the detail reaches past the list, and the list's copies are live.
pub fn children_of(node: Option<&Node>, detail: &Detail) -> Vec<Arc<Run>> {
    let live = node.map(|node| node.children.as_slice()).unwrap_or_default();
    let fresh = |run: &Arc<Run>| {
        let found = live.iter().find(|child| child.run.run_id == run.run_id);
        found.map_or_else(|| Arc::clone(run), |child| Arc::clone(&child.run))
    };
    let mut children: Vec<_> = detail.children.iter().map(fresh).collect();
    for child in live {
        if !children.iter().any(|run| run.run_id == child.run.run_id) {
            children.push(Arc::clone(&child.run));
        }
    }
    children
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use t3_store::Timestamp;

    fn step(name: &str, kind: &str, from: i64, to: Option<i64>) -> Value {
        json!({ "name": name, "kind": kind, "status": if to.is_some() { "completed" } else { "running" },
            "attempts": 1, "detail": null, "threadId": null, "environmentId": null, "result": null, "said": null,
            "startedAt": Timestamp(from).to_iso(), "endedAt": to.map(|to| Timestamp(to).to_iso()) })
    }

    fn failed(name: &str, from: i64, to: i64) -> Value {
        let mut step = step(name, "agent", from, Some(to));
        step["status"] = "failed".into();
        step
    }

    fn run(id: &str, status: &str) -> Value {
        json!({ "runId": id, "workflow": "w", "title": id, "status": status, "detail": null,
            "startedAt": Timestamp(0).to_iso(), "updatedAt": Timestamp(0).to_iso(), "endedAt": null })
    }

    fn detail(status: &str, steps: Vec<Value>, children: Vec<Value>) -> Detail {
        let detail = json!({ "run": run("r", status), "steps": steps, "children": children });
        serde_json::from_value(detail).unwrap()
    }

    fn told(rows: &[Row]) -> Vec<String> {
        let row = |row: &Row| match row {
            Row::Quick(steps) => {
                format!("({})", steps.iter().map(|s| &*s.name).collect::<Vec<_>>().join(" "))
            }
            _ => row.beats().iter().map(|b| &*b.step.name).collect::<Vec<_>>().join("+"),
        };
        rows.iter().map(row).collect()
    }

    #[test]
    fn quick_steps_fold_and_overlapping_ones_stand_together() {
        let detail = detail(
            "running",
            vec![
                step("load", "step", 0, Some(10)),
                step("check", "step", 10, Some(20)),
                step("build", "step", 20, Some(5_000)),
                step("review-a", "agent", 5_000, Some(9_000)),
                step("review-b", "agent", 5_100, None),
                step("note", "step", 9_000, Some(9_010)),
            ],
            vec![],
        );
        let rows = story(&detail, &[], 10_000);
        assert_eq!(told(&rows), ["(load check)", "build", "review-a+review-b", "(note)"]);
        assert_eq!(focus(&rows, &detail.run, &[]).unwrap(), "step:review-b");
        assert_eq!(focus(&rows, &detail.run, &["ship".into()]).unwrap(), "question:ship");
    }

    #[test]
    fn an_invoked_run_replaces_the_steps_that_started_and_awaited_it() {
        let mut child = run("c", "completed");
        (child["parentRunId"], child["parentStep"]) = ("r".into(), "deploy".into());
        let steps = vec![step("deploy/start", "step", 0, Some(5)), step("deploy", "wait", 5, None)];
        let detail = detail("waiting", steps, vec![child]);
        let rows = story(&detail, &children_of(None, &detail), 50);
        assert_eq!(told(&rows), ["deploy"]);
        assert_eq!(&*rows[0].beats()[0].child.as_ref().unwrap().run_id, "c");
    }

    #[test]
    fn a_run_paused_at_the_failure_nothing_followed() {
        let at = |steps| {
            let detail = detail("paused", steps, vec![]);
            let rows = story(&detail, &[], 99);
            paused_at(&rows, Status::Paused).map(|beat| beat.step.name.clone())
        };
        assert_eq!(at(vec![failed("a", 0, 5)]).as_deref(), Some("a"));
        assert_eq!(at(vec![failed("a", 0, 5), step("b", "agent", 5, Some(9))]), None);
    }

    #[test]
    fn facts_are_short_and_long_prose_speaks_for_the_agent() {
        let prose = "The build failed because the lockfile names a version that was never published anywhere.";
        let mut agent = step("a", "agent", 0, Some(9));
        agent["result"] =
            json!({ "testsPassed": true, "files_changed": 3, "why": prose, "tags": ["a", "b"] });
        let (said, facts) = agent_summary(&serde_json::from_value(agent).unwrap());
        assert_eq!(said.as_deref(), Some(prose));
        let facts: Vec<_> = facts.iter().map(|(label, value)| format!("{label}={value}")).collect();
        assert!(facts.contains(&"tests passed=yes".into()) && facts.contains(&"tags=a, b".into()));
        assert_eq!(facts.len(), 3);
    }

    #[test]
    fn a_long_reply_is_cut_between_paragraphs_never_inside_code() {
        assert_eq!(said_start("short", 20), None);
        let said = "First part.\n\nSecond part is here.\n\nThird.";
        assert_eq!(said_start(said, 20).as_deref(), Some("First part."));
        let code = "```\na\n\nb\n```\n\nAfter the code there is more to say.";
        assert_eq!(said_start(code, 14).as_deref(), Some("```\na\n\nb\n```"));
        assert_eq!(said_start(&"word ".repeat(20), 12).as_deref(), Some("word word…"));
        assert_eq!(said_start(&"語".repeat(30), 5).as_deref(), Some("語語語語語…"));
    }

    #[test]
    fn one_line_reads_as_plain_words() {
        let said =
            "# Done\n\n```\ncode\n```\n- **Fixed** the [bug](https://x.test) in `a.rs`. More.";
        assert_eq!(one_line(said), "Fixed the bug in a.rs.");
        assert_eq!(one_line("Matches src/**/*.ts files"), "Matches src/**/*.ts files");
    }

    #[test]
    fn times_keep_one_shape_down_a_column() {
        let tr = Translator::load("en", Default::default());
        let times = [20, 9_720, 12_300, 61_000].map(|ms| step_time(&tr, ms));
        assert_eq!(&times[..3], ["0.1s", "9.7s", "12s"]);
        assert!(times[3].starts_with("1m"), "{}", times[3]);
        assert_eq!(chip("release-notes", 5).0, "RN");
    }
}
