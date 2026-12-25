//! One run as it went: what it is, a line per step that took time or involved someone, and what
//! came of the step beside it.

use rune::{Color, Cx, El, Tx, col, el, row, text};
use t3_core::{App, EnvironmentId, ThreadRef};
use t3_prefs::{now_ms, server, t, t_in, tr};
use t3_store::{RequestKind, Status as ThreadStatus, Store};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, agent_icon, font, icon, keycaps, motion};

use crate::common::scroller;
use crate::marks::{chip, external, reference, state_word};
use crate::queue::Links;
use crate::run::{Node, Question, Reference, Status, Step, StepKind, StepStatus};
use crate::story::{self, Beat, Row};
use crate::workflows::{self as page, Workflows, change};
use crate::{cards, question};

/// Under this width the steps stand above what happened, not beside it.
const BESIDE: f32 = 672.0;
const STEPS: f32 = 360.0;

/// The picked run, or what one of its links opens, filling its parent.
pub fn layer(app: &App, cx: &mut Cx<App>, list: &Workflows, narrow: bool, width: f32) -> El {
    let run_under =
        list.run_open || list.other_run.is_some() || list.row().is_some_and(|r| r.ask.is_none());
    if let Some(linked) = question::linked(app, cx, list, run_under) {
        return linked;
    }
    let Some((node, read)) = page::run_of(list) else {
        let known = list.runs().is_some();
        let failed = list.read.as_ref().is_some_and(|read| read.error.is_some());
        let line = match known && failed {
            true => "This environment has no run with that link.",
            false => "Loading steps…",
        };
        let line = text(t(app, line, &[])).font(font::SMALL).color(app.colors.text_muted);
        return col().padding(20.0).child(line);
    };
    let content = view(app, cx, list, node, read, narrow, width);
    scroller(&format!("run-{}", node.run.run_id)).child(content.transition(motion::rise()))
}

/// What the parts of one run are drawn from.
pub struct Shown<'a> {
    pub list: &'a Workflows,
    pub environment: &'a EnvironmentId,
    pub node: &'a Node,
    pub now: i64,
    pub rows: &'a [Row],
    /// The part shown beside the steps.
    pub focus: Option<String>,
}

impl Shown<'_> {
    /// The open question `beat` waits on.
    pub fn asks(&self, beat: &Beat) -> bool {
        let mut open = self.node.questions.iter();
        beat.step.kind == StepKind::Ask
            && beat.running()
            && open.any(|asked| asked.name == beat.step.name)
    }

    pub fn child(&self, beat: &Beat) -> Option<&Node> {
        self.node.find(&beat.child.as_ref()?.run_id)
    }
}

fn view(
    app: &App,
    cx: &mut Cx<App>,
    list: &Workflows,
    node: &Node,
    read: Option<&page::Read>,
    narrow: bool,
    width: f32,
) -> El {
    let c = &app.colors;
    let now = now_ms();
    let content = col()
        .key(format!("feed-{}", node.run.run_id))
        .w_full()
        .px(20.0)
        .pt(16.0)
        .pb(40.0)
        .child(header(app, list, node, narrow, now));
    let content = content.children(elsewhere(app, list, node, now));
    let note = |words: String, color| text(words).font(font::SMALL).color(color).wrap().mt(16.0);
    let detail = read.and_then(|read| read.detail.as_ref());
    let Some(detail) = detail else {
        let error = read.and_then(|read| read.error.clone());
        let content = match error {
            Some(error) => content.child(note(error, c.error)),
            None => content.child(note(t(app, "Loading steps…", &[]), c.text_muted)),
        };
        let paused = node.run.status == Status::Paused;
        return content.children(paused.then(|| {
            col().w_full().mt(16.0).child(cards::pause(app, list, node, None, false, now))
        }));
    };
    let children = story::children_of(Some(node), detail);
    let rows = story::story(detail, &children, now);
    let Some(server) = &list.server else { return content };
    let mut shown = Shown { list, environment: &server.id, node, now, rows: &rows, focus: None };
    shown.focus = focus(&shown, &detail.run.result);
    let beside = width >= BESIDE;
    let steps = timeline(app, &shown);
    let steps = if beside { steps.w(STEPS.max(width * 0.4)) } else { steps.w_full() };
    let panel = cards::panel(app, cx, &shown, detail);
    let body = if beside {
        let panel = col()
            .grow(1.0)
            .w(0.0)
            .pl(24.0)
            .border_sides([0.0, 0.0, 0.0, 1.0], c.hairline)
            .child(panel);
        row().w_full().mt(16.0).child(steps).child(panel)
    } else {
        let under = col().w_full().mt(16.0).pt(16.0).border_sides([1.0, 0.0, 0.0, 0.0], c.hairline);
        col().w_full().mt(16.0).child(steps).child(under.child(panel))
    };
    content.child(body)
}

/// The step picked by hand, else the one that says most about where the run stands.
fn focus(shown: &Shown, result: &serde_json::Value) -> Option<String> {
    let run = &shown.node.run;
    let beats = || shown.rows.iter().flat_map(Row::beats);
    if let Some(picked) = &shown.list.step {
        return Some(picked.clone());
    }
    let last_agent = || {
        let done = beats().filter(|beat| {
            beat.step.kind == StepKind::Agent && beat.step.status == StepStatus::Completed
        });
        done.max_by_key(|beat| beat.end)
    };
    if run.ended_at.is_some() {
        // A finished run opens on what it came to: its result when that says more than the last
        // answer, else the last agent's reply. The header already says it is done.
        let lines = story::result_lines(result);
        let answered = beats().filter(|beat| beat.step.kind == StepKind::Ask).last();
        let answered = answered.and_then(|beat| story::answer(&beat.step.result));
        let repeats =
            answered.is_some_and(|said| matches!(&*lines, [(_, line)] if *line == said.choice));
        let says_more = !lines.is_empty() && !repeats;
        return Some(
            match last_agent().filter(|_| run.status == Status::Completed && !says_more) {
                Some(beat) => format!("step:{}", beat.step.name),
                None => "end".into(),
            },
        );
    }
    let asked: Vec<_> = shown.node.questions.iter().map(|asked| asked.name.clone()).collect();
    let found = story::focus(shown.rows, run, &asked);
    if asked.is_empty() {
        return found;
    }
    // While a question waits, the panel shows what led up to it: the latest agent's reply, else
    // the last step that left something behind.
    let left = |beat: &&Beat| {
        let quiet = [StepKind::Ask, StepKind::Sleep, StepKind::Wait, StepKind::Queue];
        !beat.running() && !quiet.contains(&beat.step.kind)
    };
    let before = last_agent().or_else(|| beats().filter(left).last());
    let quick = || shown.rows.iter().rev().find_map(quick_key);
    before.map(|beat| format!("step:{}", beat.step.name)).or_else(quick)
}

pub fn quick_key(row: &Row) -> Option<String> {
    match row {
        Row::Quick(steps) => Some(format!("quick:{}", steps[0].name)),
        _ => None,
    }
}

fn header(app: &App, list: &Workflows, node: &Node, narrow: bool, now: i64) -> El {
    let c = &app.colors;
    let tr = tr(app);
    let run = &node.run;
    let small = |line: String| text(line).font(font::SMALL).color(c.text_muted);
    let asking = list.row().is_some_and(|row| row.ask.is_some());
    let over = list.run_open || list.other_run.is_some();
    let back = (over || narrow).then(|| {
        let words = match () {
            () if list.other_run.is_some() => "Back to run",
            () if asking => "Back to decision",
            () => "Back to the list",
        };
        let button = Button::new(t(app, words, &[]))
            .key("back")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Sm)
            .lead(Icon::ArrowLeft)
            .trail_el(keycaps(app, "escape"))
            .on_press(|app, tx| {
                page::back(app, tx);
            })
            .build(app);
        row().w_full().pb(8.0).child(button)
    });
    let parent = page::parent_of(list, node).map(|parent| {
        let id = parent.run_id.clone();
        let words = t(app, "Part of {title}", &[("title", (&parent.title).into())]);
        t3_ui::text_button(app, "parent", &words, move |app, tx| {
            page::show_run(app, tx, id.clone());
        })
    });
    let ended = run.ended_at;
    let (id, title) = (run.run_id.clone(), run.title.clone());
    let stop = ended.is_none().then(|| {
        Button::new(t(app, "Stop", &[]))
            .key("stop-run")
            .kind(ButtonKind::GhostDanger)
            .size(ButtonSize::Sm)
            .tooltip(t(app, "Cancel run", &[]))
            .on_press(move |app, tx| page::cancel(app, tx, id.clone(), &title))
            .build(app)
    });
    let name = text(&run.title).font(font::HEADING).color(c.text_strong).wrap().role("heading");
    let title = row()
        .w_full()
        .gap(10.0)
        .items_center()
        .child(col().grow(1.0).w(0.0).child(name))
        .child(state_word(app, node))
        .children(stop);
    let ran = tr.duration(whole(ended.map_or(now, |ended| ended.0) - run.started_at.0));
    let ran = match ended {
        Some(_) => t(app, "took {duration}", &[("duration", ran.into())]),
        None => t(app, "{duration} so far", &[("duration", ran.into())]),
    };
    let started = tr.ago(run.started_at.0, now);
    let mut facts = vec![run.workflow.clone(), t(app, "started {ago}", &[("ago", started.into())])];
    if run.status != Status::Paused {
        facts.push(ran);
    }
    if run.retired {
        facts.push(t(app, "its version is no longer registered", &[]));
    }
    let facts = row()
        .gap(6.0)
        .items_center()
        .child(chip(&run.workflow))
        .child(small(facts.join(" · ")).truncate().shrink());
    let Links { in_app, external: web } = list.links();
    let own = list.other_run.is_none();
    let chips = in_app.iter().map(|found| {
        let told = !found.title.is_empty() && run.title.contains(&found.title);
        let bare = Reference { title: String::new(), ..found.clone() };
        reference(app, if told { &bare } else { found }, false, false)
    });
    let web = web.iter().map(|(label, url)| external(app, label, url));
    let any = own && (!in_app.is_empty() || !list.links().external.is_empty());
    let links = any.then(|| {
        row().w_full().pt(6.0).gap(6.0).flex_wrap().items_center().children(chips).children(web)
    });
    col()
        .w_full()
        .gap(4.0)
        .items_start()
        .children(back)
        .children(parent)
        .child(title)
        .child(facts)
        .children(links)
}

/// Questions open on this run besides the one being decided, with the way to them.
fn elsewhere(app: &App, list: &Workflows, node: &Node, now: i64) -> Vec<El> {
    let c = &app.colors;
    let deciding = list.row().and_then(|row| row.ask.as_ref()).map(|ask| ask.key.as_str());
    let others = node.questions.iter().filter(|asked| Some(asked.key().as_str()) != deciding);
    let card = |asked: &std::sync::Arc<Question>| {
        let key = asked.key();
        let to = key.clone();
        let go = Button::new(t(app, "Go to decision", &[]))
            .key("decide")
            .size(ButtonSize::Xs)
            .on_press(move |app, tx| {
                page::show_queue(app, tx, true);
                page::pick(app, tx, &to);
            })
            .build(app);
        let needs = t_in(app, "the workflow run waits on a person", "Needs you", &[]);
        let age = text(tr(app).ago(asked.asked_at.0, now)).font(font::SMALL).color(c.text_muted);
        let title = text(asked.view().title).font(font::ROW).color(c.text).truncate();
        row()
            .key(format!("asks-{key}"))
            .w_full()
            .mt(12.0)
            .px(12.0)
            .py(8.0)
            .gap(12.0)
            .items_center()
            .radius(8.0)
            .border(1.0, c.border)
            .child(text(needs).font(font::SMALL_MEDIUM).color(c.attention))
            .child(col().grow(1.0).w(0.0).child(title))
            .child(age)
            .child(go)
    };
    others.map(card).collect()
}

/// To the second, for something still under way.
pub fn whole(ms: i64) -> i64 {
    if ms < 1_000 { ms.max(0) } else { (ms as f64 / 1000.0).round() as i64 * 1000 }
}

pub fn elapsed(beat: &Beat) -> i64 {
    let ms = beat.end - beat.start;
    if beat.running() { whole(ms).max(1_000) } else { ms }
}

/// The agent a step runs, as far as this machine knows its thread.
pub struct Agent {
    pub thread: ThreadRef,
    pub driver: Option<String>,
    pub model: Option<String>,
    pub live: Live,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Live {
    Working,
    Starting,
    Asks,
    WantsApproval,
}

pub fn agent(app: &App, environment: &EnvironmentId, step: &Step) -> Option<Agent> {
    let on = step.environment_id.as_deref().map(EnvironmentId::from);
    let thread = ThreadRef {
        environment: on.unwrap_or_else(|| environment.clone()),
        thread: step.thread_id.clone()?,
    };
    let known = app.get::<Store>().thread(&thread);
    let selection = known.map(|known| &known.model_selection);
    let provider = selection
        .and_then(|picked| server::provider(app, &thread.environment, &picked.instance_id));
    let model = selection.map(|picked| {
        let models = provider.map(|provider| provider.models.as_slice()).unwrap_or_default();
        let named = models.iter().find(|model| model.slug == *picked.model);
        named.map_or_else(|| picked.model.to_string(), |model| model.name.clone())
    });
    let live = match known {
        Some(known) => match (&known.pending_runtime_request, &known.status) {
            (Some(asked), _) if asked.kind == RequestKind::UserInput => Live::Asks,
            (Some(_), _) => Live::WantsApproval,
            (None, ThreadStatus::Preparing | ThreadStatus::Starting) => Live::Starting,
            _ => Live::Working,
        },
        None => Live::Working,
    };
    let driver = provider.map(|provider| provider.driver.clone());
    Some(Agent { thread, driver, model, live })
}

pub fn live_word(app: &App, live: Live) -> String {
    match live {
        Live::Asks => t_in(app, "a workflow step waits on a person's answer", "Asks you", &[]),
        Live::WantsApproval => t(app, "waits for your approval", &[]),
        Live::Starting => t(app, "starting", &[]),
        Live::Working => t(app, "working", &[]),
    }
}

pub fn queued(app: &App, step: &Step) -> String {
    match step.ahead {
        None | Some(0) => {
            t_in(app, "a workflow step waits for a free place", "queued, next in line", &[])
        }
        Some(ahead) => {
            let words =
                "{count, plural, one {queued, {count} ahead} other {queued, {count} ahead}}";
            t(app, words, &[("count", ahead.into())])
        }
    }
}

pub fn wakes(app: &App, step: &Step, now: i64) -> String {
    let at = step.detail.as_deref().and_then(t3_prefs::parse_time).filter(|at| *at > now);
    match at {
        Some(at) => {
            let left = tr(app).duration(whole(at - now).max(1_000));
            t(app, "wakes in {duration}", &[("duration", left.into())])
        }
        None => t(app, "about to wake", &[]),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Working,
    Input,
    Quiet,
    Done,
    Failed,
    Ended,
}

impl Tone {
    fn color(self, app: &App) -> Color {
        let c = &app.colors;
        match self {
            Self::Working => c.link,
            Self::Input => c.attention,
            Self::Failed => c.error,
            Self::Quiet | Self::Done | Self::Ended => c.text_faint,
        }
    }
}

/// One line of the run: its mark on the rail, its name, what came of it and how long it took.
struct Line {
    key: String,
    tone: Tone,
    lead: Option<El>,
    name: String,
    aside: Option<String>,
    verb: Option<String>,
    duration: Option<String>,
    /// Hangs off a branch instead of the rail.
    sub: bool,
}

const LINE: f32 = 32.0;

fn line(app: &App, shown: &Shown, line: Line, first: bool, last: bool) -> El {
    let c = &app.colors;
    let picked = shown.list.step.as_ref() == Some(&line.key);
    let current = picked || shown.focus.as_ref() == Some(&line.key);
    let live = matches!(line.tone, Tone::Working | Tone::Input);
    let color = line.tone.color(app);
    let rail = |from: f32, to: f32| el().absolute(9.0, from).size(2.0, to - from).fill(c.border);
    let up = (!first).then(|| rail(0.0, LINE / 2.0));
    let down = (!last).then(|| rail(LINE / 2.0, LINE));
    let mark = if line.sub {
        let dot = el().size(9.0, 9.0).radius(4.5);
        match line.tone {
            Tone::Quiet => dot.fill(c.canvas).border(2.0, color),
            _ => dot.fill(color),
        }
    } else {
        mark(app, line.tone)
    };
    let mark = row().absolute(0.0, 6.0).size(20.0, 20.0).center().child(mark);
    let place = el().size(20.0, LINE).children(up).children(down).child(mark);
    let strong = live || current;
    let name = text(line.name.clone())
        .font(if strong { font::ROW_MEDIUM } else { font::ROW })
        .color(if strong { c.text } else { c.text_prose })
        .truncate()
        .help_when_truncated(line.name.clone());
    let aside = line.aside.map(|aside| {
        let color = if line.tone == Tone::Failed { c.error } else { c.text_muted };
        text(aside).font(font::SMALL).color(color).truncate().shrink()
    });
    let verb = line.verb.map(|verb| {
        let color = if line.tone == Tone::Quiet { c.text_muted } else { color };
        text(verb.clone()).key(verb).font(font::SMALL).color(color).truncate()
    });
    let took = text(line.duration.unwrap_or_default()).font(font::SMALL).color(c.text_muted);
    let points = current.then(|| {
        let color = if picked { c.text } else { c.text_faint };
        icon(Icon::ChevronRight, 12.0).color(color)
    });
    let words = row()
        .grow(1.0)
        .w(0.0)
        .gap(7.0)
        .items_center()
        .children(line.lead)
        .child(name.shrink())
        .children(aside.map(|aside| row().grow(1.0).w(0.0).child(aside)));
    let key = line.key;
    let mut body = row()
        .grow(1.0)
        .w(0.0)
        .h(LINE - 2.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(7.0)
        .hover_fill(c.row_hover);
    if picked {
        body = body.fill(c.row_selected);
    }
    let body = body
        .child(words)
        .children(verb)
        .child(row().min_w(40.0).justify_end().child(took))
        .child(row().w(12.0).children(points));
    row()
        .key(key.clone())
        .w_full()
        .h(LINE)
        .gap(2.0)
        .items_center()
        .role("button")
        .label(line.name)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            let list = change(app);
            // Pressing the picked step again goes back to following the run.
            list.step = (list.step.as_ref() != Some(&key)).then(|| key.clone());
            tx.animated();
        })
        .child(place)
        .child(body)
        .transition(motion::rise())
}

/// A ring on the rail: filled while live, ticked when done.
fn mark(app: &App, tone: Tone) -> El {
    let c = &app.colors;
    let color = tone.color(app);
    let mut ring = row().size(18.0, 18.0).radius(9.0).center().fill(c.canvas).border(1.5, color);
    if tone == Tone::Input {
        ring = ring.border_dash(2.6, 2.2);
    }
    ring.child(match tone {
        Tone::Working | Tone::Input | Tone::Quiet => el().size(7.0, 7.0).radius(3.5).fill(color),
        Tone::Done => icon(Icon::Check, 10.0).color(c.text_muted).transition(motion::pop()),
        Tone::Failed => text("!").font(font::MICRO).color(color),
        Tone::Ended => el().size(7.0, 1.5).fill(color),
    })
}

fn beat_line(app: &App, shown: &Shown, beat: &Beat, sub: bool) -> Line {
    let step = &beat.step;
    let failed = step.status == StepStatus::Failed;
    let running = beat.running();
    let agent =
        (step.kind == StepKind::Agent).then(|| agent(app, shown.environment, step)).flatten();
    let said = story::agent_summary(step).0;
    let wants = agent.as_ref().filter(|_| running).map(|agent| agent.live);
    let agent_asks = matches!(wants, Some(Live::Asks | Live::WantsApproval));
    let child = shown.child(beat);
    let doing = || child.map(|child| story::doing(child, &tr(app)));
    let verb = running.then(|| match step.kind {
        StepKind::Agent => live_word(app, wants.unwrap_or(Live::Working)),
        StepKind::Ask if shown.asks(beat) => live_word(app, Live::Asks),
        StepKind::Ask => String::new(),
        StepKind::Sleep => wakes(app, step, shown.now),
        StepKind::Wait if beat.child.is_none() => t(app, "waiting", &[]),
        StepKind::Queue => queued(app, step),
        StepKind::Wait | StepKind::Step => doing().unwrap_or_else(|| t(app, "running", &[])),
    });
    let aside = match step.kind {
        _ if failed => {
            let why = step.detail.clone().unwrap_or_else(|| t(app, "failed", &[]));
            Some(story::one_line(&why))
        }
        StepKind::Agent => {
            let model = || agent.as_ref().and_then(|agent| agent.model.clone());
            let said = said.filter(|_| !running).map(|said| story::one_line(&said));
            // The words that ask for something need the room more than the model does.
            said.or_else(|| model().filter(|_| !agent_asks))
        }
        _ if running => None,
        StepKind::Ask => {
            Some(match (story::answer(&step.result), story::withdrawal(&step.result)) {
                (Some(said), _) => match said.by {
                    Some(who) => t(
                        app,
                        "{who} said {choice}",
                        &[("who", who.into()), ("choice", said.choice.into())],
                    ),
                    None => t(app, "You said {choice}", &[("choice", said.choice.into())]),
                },
                (None, Some((by, _))) => t(app, "withdrawn by {by}", &[("by", by.into())]),
                (None, None) => t(app, "nobody answered", &[]),
            })
        }
        StepKind::Step => {
            let first = story::result_lines(&step.result).into_iter().next();
            first.map(|(label, value)| match label {
                Some(label) => format!("{label}: {value}"),
                None => value,
            })
        }
        _ => doing(),
    };
    let quiet = matches!(step.kind, StepKind::Sleep | StepKind::Queue)
        || (step.kind == StepKind::Wait && beat.child.is_none());
    let tone = match () {
        () if failed => Tone::Failed,
        () if running && (step.kind == StepKind::Ask || agent_asks) => Tone::Input,
        () if running && quiet => Tone::Quiet,
        () if running => Tone::Working,
        () => Tone::Done,
    };
    let driver = agent.as_ref().and_then(|agent| agent.driver.as_deref());
    let lead = match &beat.child {
        Some(child) => Some(chip(&child.workflow)),
        None => driver.map(|driver| agent_icon(app, driver, 14.0)),
    };
    Line {
        key: format!("step:{}", step.name),
        tone,
        lead,
        name: beat.child.as_ref().map_or_else(|| step.name.clone(), |child| child.title.clone()),
        aside: aside.map(|aside| aside.lines().next().unwrap_or_default().to_owned()),
        verb: verb.filter(|verb| !verb.is_empty()),
        duration: Some(story::step_time(&tr(app), elapsed(beat))),
        sub,
    }
}

fn timeline(app: &App, shown: &Shown) -> El {
    let c = &app.colors;
    let tr = tr(app);
    let run = &shown.node.run;
    let plain = |key: String, tone, name: String| Line {
        key,
        tone,
        lead: None,
        name,
        aside: None,
        verb: None,
        duration: None,
        sub: false,
    };
    // What each place on the rail holds: a line, or steps that ran at once under a line.
    let mut places: Vec<(Line, Vec<Line>)> = Vec::new();
    for row in shown.rows {
        match row {
            Row::Beat(beat) => places.push((beat_line(app, shown, beat, false), Vec::new())),
            Row::Quick(steps) => {
                let names: Vec<_> = steps.iter().take(2).map(|step| step.name.as_str()).collect();
                let names = names.join(" · ");
                let name = match steps.len() {
                    0..=2 => names,
                    all => t(
                        app,
                        "{names} and {count} more",
                        &[("names", names.into()), ("count", (all - 2).into())],
                    ),
                };
                let ended = steps.iter().filter_map(|step| step.ended_at).max();
                let started = steps[0].started_at;
                let took = ended.map_or(0, |ended| ended.0 - started.0);
                let key = format!("quick:{}", steps[0].name);
                let duration = Some(story::step_time(&tr, took));
                places.push((Line { duration, ..plain(key, Tone::Done, name) }, Vec::new()));
            }
            Row::Together(beats) => {
                let lines: Vec<_> =
                    beats.iter().map(|beat| beat_line(app, shown, beat, true)).collect();
                let has = |tone| lines.iter().any(|line| line.tone == tone);
                let running = beats.iter().filter(|beat| beat.running()).count();
                let tones = [Tone::Input, Tone::Working, Tone::Quiet, Tone::Failed];
                let tone = tones.into_iter().find(|tone| has(*tone)).unwrap_or(Tone::Done);
                let start = beats.iter().map(|beat| beat.start).min().unwrap_or_default();
                let end = beats.iter().map(|beat| beat.end).max().unwrap_or_default();
                let took = if running > 0 { whole(end - start) } else { end - start };
                let key = format!("together:{}", beats[0].step.name);
                let name = t(app, "{count} in parallel", &[("count", beats.len().into())]);
                let verb = (running > 0 && has(Tone::Working))
                    .then(|| t(app, "{count} running", &[("count", running.into())]));
                let duration = Some(story::step_time(&tr, took));
                places.push((Line { verb, duration, ..plain(key, tone, name) }, lines));
            }
        }
    }
    let told = |name: &str| {
        shown.rows.iter().flat_map(Row::beats).any(|beat| beat.step.name == name && beat.running())
    };
    for asked in shown.node.questions.iter().filter(|asked| !told(&asked.name)) {
        let key = format!("question:{}", asked.name);
        let verb = Some(live_word(app, Live::Asks));
        places.push((Line { verb, ..plain(key, Tone::Input, asked.name.clone()) }, Vec::new()));
    }
    if run.status == Status::Paused && story::paused_at(shown.rows, run.status).is_none() {
        let name = t_in(app, "a workflow run is paused", "Paused", &[]);
        places.push((plain("pause".into(), Tone::Failed, name), Vec::new()));
    }
    if run.ended_at.is_some() && run.status != Status::Completed {
        let line = plain("end".into(), Tone::Ended, end_word(app, run.status));
        places.push((Line { aside: run.detail.clone(), ..line }, Vec::new()));
    }
    let live = run.ended_at.is_none();
    let count = places.len();
    let mut steps = col().key("steps").w_full().pr(8.0).label(t(app, "Steps so far", &[]));
    for (index, (head, below)) in places.into_iter().enumerate() {
        let last = index + 1 == count && !live;
        let branches = !below.is_empty();
        steps = steps.child(line(app, shown, head, index == 0, last && !branches));
        let of = below.len();
        for (at, sub) in below.into_iter().enumerate() {
            // The rail runs on past the branch, with a short arm to each step on it.
            let ends = last && at + 1 == of;
            let rail = if ends { LINE / 2.0 } else { LINE };
            let place = el()
                .size(22.0, LINE)
                .child(el().absolute(9.0, 0.0).size(2.0, rail).fill(c.border))
                .child(el().absolute(9.0, LINE / 2.0 - 1.0).size(18.0, 2.0).fill(c.border));
            let key = format!("branch-{}", sub.key);
            let sub = line(app, shown, sub, true, true);
            let sub = col().grow(1.0).w(0.0).child(sub);
            steps = steps.child(row().key(key).w_full().child(place).child(sub));
        }
    }
    steps.children(live.then(|| {
        let tail = [0.0, 6.0, 12.0].map(|at| el().absolute(9.0, at).size(2.0, 3.0).fill(c.border));
        el().key("goes-on").size(20.0, 16.0).children(tail)
    }))
}

pub fn end_word(app: &App, status: Status) -> String {
    let word = match status {
        Status::Completed => "Finished",
        Status::Stopped => "Stopped",
        Status::Skipped => "Skipped",
        _ => "Cancelled",
    };
    t_in(app, "how a workflow run ended", word, &[])
}
