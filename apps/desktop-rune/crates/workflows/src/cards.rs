//! What became of the step picked in a run: an agent's reply, an answer, a pause, a result.

use rune::{Cx, El, col, row, text};
use t3_core::App;
use t3_core::Route;
use t3_core::intent::Navigate;
use t3_prefs::{t, t_in, tr};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, agent_icon, font, icon, motion};

use crate::common::environment_label;
use crate::feed::{self, Live, Shown, agent, elapsed, live_word, queued, wakes, whole};
use crate::marks::{chip, lines, reference, state_word};
use crate::run::{Detail, Node, Status, Step, StepKind, StepStatus};
use crate::story::{self, Beat, Row};
use crate::workflows::{self as page, Workflows, change};

/// How much of a reply is shown before "Show more", in characters.
const SAID: usize = 320;

pub fn panel(app: &App, cx: &mut Cx<App>, shown: &Shown, detail: &Detail) -> El {
    let Some(focus) = shown.focus.as_deref() else { return nothing(app) };
    let card = content(app, cx, shown, detail, focus);
    col()
        .key(format!("panel-{focus}"))
        .w_full()
        .label(t(app, "What happened", &[]))
        .child(card)
        .transition(motion::swap())
}

fn nothing(app: &App) -> El {
    text(t(app, "Nothing yet.", &[])).font(font::SMALL).color(app.colors.text_muted)
}

fn content(app: &App, cx: &mut Cx<App>, shown: &Shown, detail: &Detail, focus: &str) -> El {
    let run = &shown.node.run;
    let beats = || shown.rows.iter().flat_map(Row::beats);
    let kept = beats().any(|beat| beat.step.status == StepStatus::Completed);
    if focus == "pause" {
        return pause(app, shown.list, shown.node, None, kept, shown.now);
    }
    if focus == "end" {
        return end(app, shown, detail);
    }
    if focus.starts_with("quick:") {
        let steps = shown.rows.iter().find_map(|row| match row {
            Row::Quick(steps) if feed::quick_key(row).as_deref() == Some(focus) => Some(steps),
            _ => None,
        });
        return steps.map_or_else(|| nothing(app), |steps| quick(app, steps));
    }
    if let Some(first) = focus.strip_prefix("together:") {
        let mut together = shown.rows.iter().map(Row::beats);
        let together = together.find(|beats| beats.first().is_some_and(|b| b.step.name == first));
        let cards = together.unwrap_or_default().iter();
        let cards: Vec<_> = cards.map(|beat| step(app, cx, shown, beat)).collect();
        return col().w_full().gap(24.0).children(cards);
    }
    let name = focus.strip_prefix("step:").unwrap_or(focus);
    let Some(beat) = beats().find(|beat| beat.step.name == name) else { return nothing(app) };
    let mut card = col().w_full().gap(16.0);
    let stopped = story::paused_at(shown.rows, run.status);
    if stopped.is_some_and(|stopped| std::ptr::eq(stopped, beat)) {
        // The step's own card stays, so its transcript can be read before resuming.
        card = card.child(pause(app, shown.list, shown.node, Some(&beat.step), kept, shown.now));
    }
    card = card.child(step(app, cx, shown, beat));
    // With one reference, the header already says it.
    if detail.references.len() > 1 {
        let touched =
            detail.references.iter().filter(|found| found.steps.contains(&beat.step.name));
        let chips: Vec<_> = touched.map(|found| reference(app, found, false, true)).collect();
        if !chips.is_empty() {
            card = card.child(row().w_full().gap(6.0).flex_wrap().children(chips));
        }
    }
    card
}

fn head(app: &App, mark: Option<El>, name: &str, sub: Option<String>, action: Option<El>) -> El {
    let c = &app.colors;
    let name = text(name.to_owned()).font(font::BODY_MEDIUM).color(c.text_strong).truncate();
    let line = row()
        .w_full()
        .min_h(28.0)
        .gap(8.0)
        .items_center()
        .children(mark)
        .child(col().grow(1.0).w(0.0).child(name))
        .children(action);
    let sub = sub.filter(|sub| !sub.is_empty());
    let sub = sub.map(|sub| text(sub).font(font::SMALL).color(c.text_muted).wrap());
    col().w_full().gap(2.0).child(line).children(sub)
}

fn said(app: &App, words: String) -> El {
    text(words).font(font::ROW).color(app.colors.text).wrap().selectable(true).mt(12.0)
}

fn nth_try(app: &App, count: u32) -> String {
    // The catalogs' `selectordinal` form of this is one the translator cannot read.
    let words = match (count % 10, count % 100) {
        (_, 11..=13) => "{count}th try",
        (1, _) => "{count}st try",
        (2, _) => "{count}nd try",
        (3, _) => "{count}rd try",
        _ => "{count}th try",
    };
    t(app, words, &[("count", count.into())])
}

fn quick(app: &App, steps: &[Step]) -> El {
    let c = &app.colors;
    let step = |step: &Step| {
        let name = text(&step.name).font(font::ROW_MEDIUM).color(c.text).wrap();
        let left = lines(app, &story::result_lines(&step.result));
        col().w_full().child(name).children(left)
    };
    col().w_full().gap(10.0).children(steps.iter().map(step))
}

fn end(app: &App, shown: &Shown, detail: &Detail) -> El {
    let run = &shown.node.run;
    let done = run.status == Status::Completed;
    let mark = done.then(|| icon(Icon::Check, 14.0).color(app.colors.success));
    let at = run.ended_at.unwrap_or(run.updated_at);
    let ago = tr(app).ago(at.0, shown.now);
    let why = run.detail.clone().filter(|why| !done && !why.is_empty());
    col()
        .w_full()
        .child(head(app, mark, &feed::end_word(app, run.status), Some(ago), None))
        .children(why.map(|why| said(app, why)))
        // The list may cut a large result short; the run read on its own has all of it.
        .children(lines(app, &story::result_lines(&detail.run.result)))
}

pub fn pause(
    app: &App,
    list: &Workflows,
    node: &Node,
    at: Option<&Step>,
    kept: bool,
    now: i64,
) -> El {
    let c = &app.colors;
    let run = &node.run;
    let next = match run.resumes_at {
        _ if run.retired => {
            t(app, "cannot go on until its workflow version is registered again", &[])
        }
        None => t(app, "waits for you to resume it", &[]),
        Some(at) if at.0 > now => {
            let left = tr(app).duration(whole(at.0 - now).max(1_000));
            t(app, "tries again by itself in {duration}", &[("duration", left.into())])
        }
        Some(_) => t(app, "about to try again by itself", &[]),
    };
    let title = match at {
        Some(step) => t(app, "Paused at {step}", &[("step", (&step.name).into())]),
        None => t_in(app, "a workflow run is paused", "Paused", &[]),
    };
    let tries = at.map(|step| step.attempts).filter(|tries| *tries > 0);
    let mut sub: Vec<_> = tries.map(|tries| nth_try(app, tries)).into_iter().collect();
    sub.push(tr(app).ago(run.updated_at.0, now));
    sub.push(next);
    let id = run.run_id.clone();
    let resume = Button::new(t(app, "Resume", &[]))
        .key("resume")
        .primary()
        .size(ButtonSize::Sm)
        .disabled(run.retired || list.resuming)
        .on_press(move |app, tx| page::resume(app, tx, id.clone()))
        .build(app);
    let mark = icon(Icon::CircleAlert, 14.0).color(c.error);
    let why = at.and_then(|step| step.detail.clone()).or_else(|| run.detail.clone());
    let kept = kept.then(|| {
        let line = "Only the failed step runs again; what finished before it is kept.";
        text(t(app, line, &[])).font(font::SMALL).color(c.text_muted).wrap().mt(8.0)
    });
    col()
        .key("pause")
        .w_full()
        .child(head(app, Some(mark), &title, Some(sub.join(" · ")), Some(resume)))
        .children(why.filter(|why| !why.is_empty()).map(|why| said(app, why)))
        .children(kept)
}

fn step(app: &App, cx: &mut Cx<App>, shown: &Shown, beat: &Beat) -> El {
    let c = &app.colors;
    let step = &beat.step;
    let running = beat.running();
    let length = tr(app).duration(elapsed(beat));
    let timed = |words: String| Some(format!("{words} · {length}"));
    let plain = |sub| head(app, None, &step.name, sub, None);
    let quiet = |mark, sub| {
        let mark = icon(mark, 14.0).color(c.text_muted);
        head(app, Some(mark), &step.name, sub, None)
    };
    match step.kind {
        StepKind::Agent => reply(app, cx, shown, beat, length),
        StepKind::Ask if running => {
            let sub = shown.asks(beat).then(|| live_word(app, Live::Asks));
            plain(sub.or(Some(length)))
        }
        StepKind::Ask => decided(app, step, plain, length),
        StepKind::Sleep if running => quiet(Icon::Moon, Some(wakes(app, step, shown.now))),
        StepKind::Sleep => plain(timed(t(app, "slept", &[]))),
        StepKind::Queue if running => quiet(Icon::Hourglass, timed(queued(app, step))),
        StepKind::Queue => plain(timed(t(app, "queued", &[]))),
        StepKind::Wait => match &beat.child {
            Some(child) => {
                let node = shown.child(beat);
                let doing = node.map_or(length, |node| story::doing(node, &tr(app)));
                let id = child.run_id.clone();
                let open = Button::new(t(app, "Open run", &[]))
                    .key("open-child")
                    .size(ButtonSize::Sm)
                    .on_press(move |app, tx| page::show_run(app, tx, id.clone()))
                    .build(app);
                let word = node.map(|node| state_word(app, node));
                let action = row().gap(10.0).items_center().children(word).child(open);
                let sub = Some(format!("{} · {doing}", child.workflow));
                head(app, Some(chip(&child.workflow)), &child.title, sub, Some(action))
            }
            None if running => {
                let sub = t(app, "{duration} so far", &[("duration", length.into())]);
                quiet(Icon::Hourglass, Some(sub))
            }
            None => plain(timed(t(app, "waited", &[]))),
        },
        StepKind::Step => {
            let mut sub = match step.status {
                StepStatus::Running => {
                    t(app, "running for {duration}", &[("duration", length.into())])
                }
                StepStatus::Failed => format!("{} · {length}", t(app, "failed", &[])),
                StepStatus::Completed => length,
            };
            if step.attempts > 1 {
                sub = format!("{sub} · {}", nth_try(app, step.attempts));
            }
            let failed = step.status == StepStatus::Failed;
            let why = step.detail.clone().filter(|why| failed && !why.is_empty());
            col()
                .w_full()
                .child(plain(Some(sub)))
                .children(why.map(|why| said(app, why).color(c.error)))
                .children(lines(app, &story::result_lines(&step.result)))
        }
    }
}

fn decided(app: &App, step: &Step, plain: impl Fn(Option<String>) -> El, length: String) -> El {
    let timed = |words: &str| Some(format!("{} · {length}", t(app, words, &[])));
    if let Some(answer) = story::answer(&step.result) {
        let mut args = vec![("choice", answer.choice.into())];
        let words = match (answer.by, answer.reason) {
            (None, None) => "You said {choice}.",
            (None, Some(reason)) => {
                args.push(("reason", reason.into()));
                "You said {choice}: {reason}"
            }
            (Some(who), None) => {
                args.push(("who", who.into()));
                "{who} said {choice}."
            }
            (Some(who), Some(reason)) => {
                args.extend([("who", who.into()), ("reason", reason.into())]);
                "{who} said {choice}: {reason}"
            }
        };
        return col().w_full().child(plain(Some(length))).child(said(app, t(app, words, &args)));
    }
    let Some((by, reason)) = story::withdrawal(&step.result) else {
        return plain(timed("nobody answered"));
    };
    let words = match reason {
        None => t(app, "Withdrawn by {by}.", &[("by", by.into())]),
        Some(reason) => {
            let args = [("by", by.into()), ("reason", reason.into())];
            t(app, "Withdrawn by {by}: {reason}", &args)
        }
    };
    col().w_full().child(plain(timed("withdrawn"))).child(said(app, words))
}

fn reply(app: &App, cx: &mut Cx<App>, shown: &Shown, beat: &Beat, length: String) -> El {
    let c = &app.colors;
    let step = &beat.step;
    let running = beat.running();
    let agent = agent(app, shown.environment, step);
    let driver = agent.as_ref().and_then(|agent| agent.driver.as_deref());
    let mark = match driver {
        Some(driver) => agent_icon(app, driver, 16.0),
        None => icon(Icon::Bot, 16.0).color(if running { c.link } else { c.text_muted }),
    };
    let mut sub: Vec<String> = Vec::new();
    sub.extend(agent.as_ref().and_then(|agent| agent.model.clone()));
    if running {
        let live = agent.as_ref().map_or(Live::Working, |agent| agent.live);
        sub.push(live_word(app, live));
    }
    sub.push(length);
    if step.attempts > 1 {
        sub.push(nth_try(app, step.attempts));
    }
    if let Some(on) = &step.environment_id {
        let label = environment_label(app, on);
        let label = if label.is_empty() { on.to_string() } else { label };
        sub.push(t(app, "on {environment}", &[("environment", label.into())]));
    }
    let action = agent.map(|agent| {
        let thread = agent.thread;
        if !app.environments.contains_key(&thread.environment) {
            let on = [("environment", thread.environment.to_string().into())];
            let line = t(app, "Thread on {environment}", &on);
            return text(line).font(font::SMALL).color(c.text_muted);
        }
        let words = match running {
            true => t(app, "Watch live", &[]),
            false => t_in(app, "button that opens an agent's thread", "Transcript", &[]),
        };
        Button::new(words)
            .key("transcript")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Sm)
            .trail(Icon::ArrowRight)
            .on_press(move |app, tx| app.emit(tx, Navigate(Route::Thread(thread.clone()))))
            .build(app)
    });
    let mut card = col().key(format!("agent-{}", step.name)).w_full().child(head(
        app,
        Some(mark),
        &step.name,
        Some(sub.join(" · ")),
        action,
    ));
    if step.status == StepStatus::Failed {
        card = card.children(step.detail.clone().map(|why| said(app, why).color(c.error)));
    }
    let (words, facts) = story::agent_summary(step);
    if let Some(words) = words {
        let key = format!("{}:{}", shown.node.run.run_id, step.name);
        let all = shown.list.whole.contains(&key);
        let start = story::said_start(&words, SAID);
        let shows = start.as_ref().filter(|_| !all).unwrap_or(&words);
        // The key says which text it is, so the shorter one is not read as the longer cut off.
        let id = format!("workflow-said-{key}-{all}");
        let mut body = col()
            .w_full()
            .mt(12.0)
            .pt(12.0)
            .gap(6.0)
            .items_start()
            .border_sides([1.0, 0.0, 0.0, 0.0], c.hairline)
            .child(col().w_full().child(t3_markdown::markdown(app, cx, &id, shows, false, None)));
        if start.is_some() {
            let label = t(app, if all { "Show less" } else { "Show more" }, &[]);
            body = body.child(t3_ui::text_button(app, "more", &label, move |app, tx| {
                let whole = &mut change(app).whole;
                if !whole.remove(&key) {
                    whole.insert(key.clone());
                }
                tx.animated();
            }));
        }
        card = card.child(body);
    }
    let facts: Vec<_> = facts.into_iter().map(|(label, value)| (Some(label), value)).collect();
    card.children(lines(app, &facts))
}
