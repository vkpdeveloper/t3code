//! Workflow runs as a server lists them, and what can be read off them: the tree of runs that
//! invoked each other, a run's state in a word, and its open questions.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;
use t3_prefs::Translator;
use t3_store::{Id, Timestamp};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    #[default]
    Running,
    Waiting,
    Paused,
    Completed,
    Stopped,
    Skipped,
    Cancelled,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub run_id: Id,
    pub workflow: String,
    pub title: String,
    pub status: Status,
    /// What it waits for, or why it paused or ended.
    pub detail: Option<String>,
    #[serde(default)]
    pub result: Value,
    /// Its version is no longer registered, so it cannot go on.
    #[serde(default)]
    pub retired: bool,
    pub resumes_at: Option<Timestamp>,
    pub parent_run_id: Option<Id>,
    pub parent_step: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub subject: Option<Reference>,
    pub progress: Option<Progress>,
    pub started_at: Timestamp,
    pub updated_at: Timestamp,
    pub ended_at: Option<Timestamp>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Progress {
    #[serde(default)]
    pub done: usize,
    pub step: Option<ProgressStep>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressStep {
    pub name: String,
    pub started_at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StepKind {
    Step,
    Wait,
    Agent,
    Ask,
    Sleep,
    Queue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StepStatus {
    Running,
    Completed,
    Failed,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub name: String,
    pub kind: StepKind,
    pub status: StepStatus,
    #[serde(default)]
    pub attempts: u32,
    pub detail: Option<String>,
    pub thread_id: Option<Id>,
    pub environment_id: Option<Id>,
    #[serde(default)]
    pub result: Value,
    pub said: Option<String>,
    pub ahead: Option<u32>,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub run_id: Id,
    pub name: String,
    /// Whatever the workflow handed `ask`.
    #[serde(default)]
    pub request: Value,
    pub kind: Option<String>,
    pub asked_at: Timestamp,
}

/// Something a run is about or touched.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reference {
    pub kind: String,
    pub key: String,
    #[serde(default)]
    pub address: Value,
    #[serde(default)]
    pub title: String,
    pub url: Option<String>,
    pub state: Option<String>,
    #[serde(default)]
    pub steps: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Workflow {
    pub name: String,
    #[serde(default)]
    pub asks: Vec<AskKind>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct AskKind {
    pub kind: String,
    pub label: String,
}

/// One run read on its own.
#[derive(Clone, Debug, Deserialize)]
pub struct Detail {
    pub run: Arc<Run>,
    pub steps: Vec<Step>,
    #[serde(default)]
    pub references: Vec<Reference>,
    #[serde(default)]
    pub questions: Vec<Arc<Question>>,
    #[serde(default)]
    pub children: Vec<Arc<Run>>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Definition {
    pub revision: Value,
    pub problem: Option<Value>,
}

/// What one server runs, newest run first.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Runs {
    #[serde(default)]
    pub workflows: Vec<Workflow>,
    pub runs: Vec<Arc<Run>>,
    pub questions: Vec<Arc<Question>>,
    pub definition: Option<Definition>,
}

impl Runs {
    /// Takes in one update of the stream: everything, or what changed since the last.
    pub fn apply(before: Option<&Self>, update: Value) -> Option<Self> {
        #[derive(Deserialize)]
        struct Change {
            runs: Vec<Arc<Run>>,
            #[serde(default)]
            removed: Vec<Id>,
            questions: Vec<Arc<Question>>,
            #[serde(default)]
            closed: Vec<Closed>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Closed {
            run_id: Id,
            name: String,
        }
        if update["_tag"] != "changed" {
            let mut whole: Self = serde_json::from_value(update).ok()?;
            whole.sort();
            return Some(whole);
        }
        let change: Change = serde_json::from_value(update).ok()?;
        let mut now = before?.clone();
        let fresh: HashSet<_> = change.runs.iter().map(|run| &run.run_id).collect();
        now.runs
            .retain(|run| !fresh.contains(&run.run_id) && !change.removed.contains(&run.run_id));
        now.questions.retain(|old| {
            let gone = |closed: &Closed| closed.run_id == old.run_id && closed.name == old.name;
            let again = |new: &Arc<Question>| new.run_id == old.run_id && new.name == old.name;
            !change.closed.iter().any(gone) && !change.questions.iter().any(again)
        });
        now.runs.extend(change.runs);
        now.questions.extend(change.questions);
        now.sort();
        Some(now)
    }

    fn sort(&mut self) {
        self.runs.sort_by_key(|run| (std::cmp::Reverse(run.started_at), run.run_id.clone()));
        self.questions
            .sort_by_key(|asked| (asked.asked_at, asked.run_id.clone(), asked.name.clone()));
    }

    pub fn run(&self, id: &str) -> Option<&Arc<Run>> {
        self.runs.iter().find(|run| &*run.run_id == id)
    }

    /// Adds a run the list leaves out, so a link to an old one still opens and can be answered.
    pub fn with(&mut self, detail: &Detail) {
        if self.run(&detail.run.run_id).is_none() {
            self.runs.push(Arc::clone(&detail.run));
            self.questions.extend(detail.questions.iter().cloned());
        }
    }

    /// Every piece of work: a run with the runs it invoked under it.
    pub fn tree(&self) -> Vec<Node> {
        let listed: HashSet<_> = self.runs.iter().map(|run| &run.run_id).collect();
        let mut children: HashMap<&Id, Vec<&Arc<Run>>> = HashMap::new();
        let mut roots = Vec::new();
        for run in &self.runs {
            match run.parent_run_id.as_ref().filter(|parent| listed.contains(parent)) {
                Some(parent) => children.entry(parent).or_default().push(run),
                None => roots.push(run),
            }
        }
        roots.into_iter().map(|run| self.node(run, &children)).collect()
    }

    fn node(&self, run: &Arc<Run>, children: &HashMap<&Id, Vec<&Arc<Run>>>) -> Node {
        let mut below = children.get(&run.run_id).cloned().unwrap_or_default();
        below.sort_by_key(|run| run.started_at);
        let questions = self.questions.iter().filter(|asked| asked.run_id == run.run_id);
        Node {
            run: Arc::clone(run),
            children: below.into_iter().map(|run| self.node(run, children)).collect(),
            questions: questions.cloned().collect(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Node {
    pub run: Arc<Run>,
    /// The runs it invoked, in the order they started.
    pub children: Vec<Node>,
    /// Questions open on this run.
    pub questions: Vec<Arc<Question>>,
}

/// How a state reads: who has to act, if anyone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunTone {
    Input,
    Failed,
    Working,
    Quiet,
    Done,
}

impl Node {
    pub fn needs_person(&self) -> bool {
        !self.questions.is_empty()
            || self.run.status == Status::Paused
            || self.children.iter().any(Self::needs_person)
    }

    /// This run and all below it, parents first.
    pub fn all(&self) -> Vec<&Node> {
        let below = self.children.iter().flat_map(Self::all);
        std::iter::once(self).chain(below).collect()
    }

    pub fn find(&self, run: &str) -> Option<&Node> {
        self.all().into_iter().find(|node| &*node.run.run_id == run)
    }

    pub fn involves(&self, workflow: &str) -> bool {
        self.all().iter().any(|node| node.run.workflow == workflow)
    }

    /// The first question open here or below.
    pub fn first_question(&self) -> Option<&Arc<Question>> {
        self.all().into_iter().find_map(|node| node.questions.first())
    }

    /// The run's state as one word.
    pub fn state(&self, tr: &Translator) -> (String, RunTone) {
        const RUN: &str = "workflow run status";
        let word = |context, label, tone| (tr.t_in(context, label, &[]), tone);
        let input = word("workflow run status: it waits on a person", "Needs you", RunTone::Input);
        if !self.questions.is_empty() {
            return input;
        }
        let detail = self.run.detail.as_deref().unwrap_or_default();
        match self.run.status {
            Status::Paused => word(RUN, "Paused", RunTone::Failed),
            Status::Running | Status::Waiting if self.children.iter().any(Self::needs_person) => {
                input
            }
            Status::Running => word(RUN, "Working", RunTone::Working),
            Status::Waiting if detail.starts_with("agent ") => {
                word(RUN, "Working", RunTone::Working)
            }
            Status::Waiting if detail.starts_with("sleep ") => {
                word(RUN, "Sleeping", RunTone::Quiet)
            }
            Status::Waiting if detail.starts_with("queue ") => {
                word("workflow run status: it waits for a free place", "Queued", RunTone::Quiet)
            }
            Status::Waiting => word(RUN, "Waiting", RunTone::Quiet),
            Status::Completed => word(RUN, "Done", RunTone::Done),
            Status::Stopped => word(RUN, "Stopped", RunTone::Quiet),
            Status::Skipped => word(RUN, "Skipped", RunTone::Quiet),
            Status::Cancelled => word(RUN, "Cancelled", RunTone::Quiet),
        }
    }

    /// What it is doing in a few words, and since when: the step it is on while it works, else
    /// its state.
    pub fn phase(&self, tr: &Translator, now: i64) -> (String, RunTone, Timestamp) {
        // Past this long without a change, a run that says it is working is worth a second look.
        const QUIET: i64 = 15 * 60_000;
        let run = &self.run;
        let (word, tone) = self.state(tr);
        let step = run.progress.as_ref().and_then(|progress| progress.step.as_ref());
        let working = run.ended_at.is_none() && tone == RunTone::Working;
        let changed = step.map_or(run.updated_at, |step| step.started_at.max(run.updated_at));
        let since = match (run.ended_at, step) {
            (Some(ended), _) => ended,
            (None, Some(step)) if working => step.started_at,
            _ => run.updated_at,
        };
        let text = match step.filter(|_| working) {
            Some(step) => step.name.replace(['-', '_'], " "),
            None => word,
        };
        if working && now - changed.0 > QUIET {
            let stalled = tr.t("may be stalled", &[]);
            return (format!("{text} · {stalled}"), RunTone::Input, since);
        }
        (text, tone, since)
    }
}

/// What each list of the page holds: whole pieces of work, newest change first.
#[derive(Default)]
pub struct Lists {
    pub all: Vec<Node>,
    /// Runs left out because their workflow decided the work was not its to do.
    pub skipped: usize,
}

impl Lists {
    pub fn of(runs: &Runs, show_skipped: bool) -> Self {
        let mut nodes = runs.tree();
        let hidden =
            |node: &Node| node.run.status == Status::Skipped && node.run.parent_run_id.is_none();
        let skipped = nodes.iter().filter(|node| hidden(node)).count();
        if !show_skipped {
            nodes.retain(|node| !hidden(node));
        }
        let rank = |node: &Node| match node {
            node if node.needs_person() => 0,
            node if node.run.ended_at.is_none() => 1,
            _ => 2,
        };
        nodes.sort_by_key(|node| (rank(node), std::cmp::Reverse(node.run.updated_at)));
        Self { all: nodes, skipped }
    }
}

/// A question as it is shown. A part that is missing or of another shape is left out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuestionView {
    pub title: String,
    pub choices: Vec<Choice>,
    pub body: Option<String>,
    pub links: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub value: String,
    /// What picking it does.
    pub description: Option<String>,
    /// The server refuses it without a reason.
    pub needs_reason: bool,
}

pub fn text_of(value: &Value) -> Option<String> {
    value.as_str().filter(|text| !text.trim().is_empty()).map(str::to_owned)
}

pub fn is_web_url(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

impl Question {
    /// Tells it apart from every other question of the server.
    pub fn key(&self) -> String {
        format!("{}\n{}", self.run_id, self.name)
    }

    pub fn view(&self) -> QuestionView {
        let list = |name: &str| self.request[name].as_array().map(Vec::as_slice).unwrap_or(&[]);
        let details = list("choiceDetails");
        let choices = list("choices").iter().filter_map(Value::as_str).map(|value| {
            let detail = details.iter().find(|detail| detail["value"] == value);
            Choice {
                value: value.to_owned(),
                description: detail.and_then(|detail| text_of(&detail["description"])),
                needs_reason: detail.is_some_and(|detail| detail["requireReason"] == true),
            }
        });
        let links = list("links").iter().filter_map(|link| {
            let url = link["url"].as_str().filter(|url| is_web_url(url))?;
            Some((text_of(&link["label"])?, url.to_owned()))
        });
        QuestionView {
            title: text_of(&self.request["title"]).unwrap_or_else(|| self.name.clone()),
            choices: choices.collect(),
            body: text_of(&self.request["data"]["body"]),
            links: links.collect(),
        }
    }
}

/// What a reference opens in the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReferenceKind {
    Issue,
    PullRequest,
    Thread,
    Other,
}

impl Reference {
    pub fn what(&self) -> ReferenceKind {
        let has = |name: &str| !self.address[name].is_null();
        match &*self.kind {
            "issue" if has("key") => ReferenceKind::Issue,
            "pullRequest" if has("number") => ReferenceKind::PullRequest,
            "thread" if self.address["threadId"].is_string() => ReferenceKind::Thread,
            _ => ReferenceKind::Other,
        }
    }

    /// `#412` for an issue or pull request on a git host, a tracker's own key, else its title or
    /// the host of its address.
    pub fn label(&self) -> String {
        match self.what() {
            ReferenceKind::PullRequest => return format!("#{}", self.address["number"]),
            ReferenceKind::Issue => {
                let key = self.address["key"].as_str().unwrap_or(&self.key);
                let number = !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_digit());
                return if number { format!("#{key}") } else { key.to_owned() };
            }
            _ if !self.title.is_empty() => return self.title.clone(),
            _ => {}
        }
        let host = self.url.as_deref().and_then(|url| url.split('/').nth(2));
        host.map_or_else(|| self.kind.clone(), str::to_owned)
    }

    pub fn same(&self, other: &Self) -> bool {
        self.kind == other.kind && self.key == other.key
    }
}

/// The kinds of the open questions with how many there are of each, in the order the workflows
/// declare them, then every other question under "". Empty when none has a declared kind. `picked`
/// stays at zero, so a filter with nothing left can be undone.
pub fn question_kinds(runs: &Runs, picked: Option<&str>) -> Vec<(String, Option<String>, usize)> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for question in &runs.questions {
        *counts.entry(runs.listed_kind(question)).or_default() += 1;
    }
    if let Some(picked) = picked {
        counts.entry(picked.to_owned()).or_default();
    }
    let other = counts.remove("");
    if counts.is_empty() && picked.is_none() {
        return Vec::new();
    }
    let mut kinds = Vec::new();
    for asks in runs.workflows.iter().flat_map(|workflow| &workflow.asks) {
        if let Some(count) = counts.remove(&asks.kind) {
            kinds.push((asks.kind.clone(), Some(asks.label.clone()), count));
        }
    }
    let mut unknown: Vec<_> = counts.into_iter().collect();
    unknown.sort();
    kinds.extend(unknown.into_iter().map(|(kind, count)| (kind.clone(), Some(kind), count)));
    kinds.extend(other.map(|count| (String::new(), None, count)));
    kinds
}

impl Runs {
    /// The question's kind when its workflow declares it, else "".
    pub fn listed_kind(&self, question: &Question) -> String {
        let workflow = self.run(&question.run_id).map(|run| run.workflow.as_str());
        let declared = self.workflows.iter().find(|found| Some(found.name.as_str()) == workflow);
        let kind = question.kind.clone().unwrap_or_default();
        let known = declared.is_some_and(|found| found.asks.iter().any(|asks| asks.kind == kind));
        if known { kind } else { String::new() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(id: &str, at: i64, more: Value) -> Value {
        let mut run = json!({
            "runId": id, "workflow": "release", "version": 1, "title": id, "status": "running",
            "detail": null, "result": null, "pauses": 0, "retired": false, "resumesAt": null,
            "parentRunId": null, "parentStep": null, "startedAt": Timestamp(at).to_iso(),
            "updatedAt": Timestamp(at).to_iso(), "endedAt": null,
        });
        run.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        run
    }

    fn asked(run: &str, name: &str, at: i64) -> Value {
        json!({ "runId": run, "name": name, "request": {}, "askedAt": Timestamp(at).to_iso(), "thread": null })
    }

    fn ids(nodes: &[Node]) -> Vec<&str> {
        nodes.iter().map(|node| &*node.run.run_id).collect()
    }

    #[test]
    fn changes_replace_add_and_remove_what_the_list_holds() {
        let whole = json!({ "workflows": [], "runs": [run("a", 1, json!({})), run("b", 2, json!({}))],
            "questions": [asked("a", "ship", 5)] });
        let before = Runs::apply(None, whole).unwrap();
        let change = json!({ "_tag": "changed",
            "runs": [run("c", 3, json!({})), run("a", 1, json!({ "title": "renamed" }))],
            "removed": ["b"], "questions": [asked("c", "go", 6)],
            "closed": [{ "runId": "a", "name": "ship" }] });
        let now = Runs::apply(Some(&before), change).unwrap();
        let titles: Vec<_> = now.runs.iter().map(|run| run.title.as_str()).collect();
        assert_eq!(titles, ["c", "renamed"]);
        assert_eq!(now.questions.iter().map(|asked| &*asked.name).collect::<Vec<_>>(), ["go"]);
    }

    #[test]
    fn a_run_waits_on_a_person_when_one_below_it_does() {
        let runs = Runs::apply(None, json!({ "runs": [
            run("done", 1, json!({ "status": "completed", "endedAt": Timestamp(9).to_iso(), "updatedAt": Timestamp(9).to_iso() })),
            run("busy", 2, json!({ "status": "waiting", "detail": "sleep nap" })),
            run("parent", 3, json!({ "status": "waiting", "detail": "wait child" })),
            run("child", 4, json!({ "parentRunId": "parent", "parentStep": "child" })),
            run("skipped", 5, json!({ "status": "skipped", "endedAt": Timestamp(5).to_iso() })),
        ], "questions": [asked("child", "ok", 5)] })).unwrap();
        let lists = Lists::of(&runs, false);
        assert_eq!((ids(&lists.all), lists.skipped), (vec!["parent", "busy", "done"], 1));
        let tr = Translator::load("en", Default::default());
        assert_eq!(lists.all[0].state(&tr), ("Needs you".into(), RunTone::Input));
        assert_eq!(lists.all[1].state(&tr), ("Sleeping".into(), RunTone::Quiet));
        assert_eq!(lists.all[0].first_question().unwrap().name, "ok");
        assert_eq!(Lists::of(&runs, true).all.len(), 4);
    }

    #[test]
    fn a_working_run_names_its_step_until_it_goes_quiet() {
        let at = Timestamp(0).to_iso();
        let step =
            json!({ "progress": { "done": 2, "step": { "name": "run-tests", "startedAt": at } } });
        let runs =
            Runs::apply(None, json!({ "runs": [run("a", 0, step)], "questions": [] })).unwrap();
        let tr = Translator::load("en", Default::default());
        let phase = |now| runs.tree()[0].phase(&tr, now);
        assert_eq!(phase(60_000).0, "run tests");
        let (text, tone, _) = phase(16 * 60_000);
        assert_eq!((text.as_str(), tone), ("run tests · may be stalled", RunTone::Input));
    }

    #[test]
    fn a_question_leaves_out_what_it_cannot_read() {
        let question: Question = serde_json::from_value(json!({
            "runId": "a", "name": "ship", "askedAt": Timestamp(0).to_iso(), "thread": null,
            "request": { "choices": ["yes", 4, "no"],
                "choiceDetails": [{ "value": "no", "description": "Stops it", "requireReason": true }],
                "links": [{ "label": "CI", "url": "https://ci.test/1" }, { "label": "Bad", "url": "javascript:1" }] },
        })).unwrap();
        let view = question.view();
        assert_eq!(view.title, "ship");
        assert_eq!(
            view.choices.iter().map(|choice| &*choice.value).collect::<Vec<_>>(),
            ["yes", "no"]
        );
        assert!(view.choices[1].needs_reason && !view.choices[0].needs_reason);
        assert_eq!(view.links, [("CI".to_owned(), "https://ci.test/1".to_owned())]);
    }

    #[test]
    fn undeclared_kinds_count_as_other_and_a_picked_one_stays() {
        let mut question = asked("a", "one", 1);
        question["kind"] = "review".into();
        let mut stray = asked("a", "two", 2);
        stray["kind"] = "nobody-declared".into();
        let runs = Runs::apply(None, json!({
            "workflows": [{ "name": "release", "asks": [{ "kind": "ship", "label": "Ship" }, { "kind": "review", "label": "Review" }] }],
            "runs": [run("a", 1, json!({}))], "questions": [question, stray] })).unwrap();
        let kinds = |picked| {
            let kinds = question_kinds(&runs, picked).into_iter();
            kinds.map(|(kind, _, count)| (kind, count)).collect::<Vec<_>>()
        };
        assert_eq!(kinds(None), [("review".into(), 1), (String::new(), 1)]);
        assert_eq!(kinds(Some("ship"))[0], ("ship".to_owned(), 0));
    }
}
