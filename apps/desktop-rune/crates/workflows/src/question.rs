//! The picked question: what it asks, what the run did before it, and the decision.

use rune::{Cx, El, Key, KeyEvent, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::{now_ms, t, tr};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font, icon, keycaps, motion, text_area};

use crate::common::scroller;
use crate::feed;
use crate::inbox::kind_label;
use crate::marks::{external, reference};
use crate::queue::{Ask, Row};
use crate::run::{Choice, ReferenceKind, Step, StepKind, StepStatus};
use crate::story;
use crate::workflows::{self as page, Deciding, REASON, Workflows, change, state};

pub fn view(
    app: &App,
    cx: &mut Cx<App>,
    list: &Workflows,
    row: &Row,
    ask: &Ask,
    narrow: bool,
    width: f32,
) -> El {
    let run = list.run_open || list.other_run.is_some();
    let body = if list.linked.is_some() || run {
        feed::layer(app, cx, list, narrow, width)
    } else {
        about(app, cx, list, ask)
    };
    let head = (!run).then(|| header(app, list, row, ask, narrow));
    col()
        .key(format!("question-{}", ask.key))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .children(head)
        .child(body)
        .child(decision(app, list, ask))
}

fn header(app: &App, list: &Workflows, row_: &Row, ask: &Ask, narrow: bool) -> El {
    let c = &app.colors;
    let small = |line: String, color| text(line).font(font::SMALL).color(color);
    let asked = tr(app).ago(ask.question.asked_at.0, now_ms());
    let workflow = row_.run.as_ref().map(|run| small(run.workflow.clone(), c.text_muted));
    let facts = row()
        .gap(8.0)
        .items_center()
        .child(small(kind_label(app, list, &ask.kind), c.text))
        .children(workflow)
        .child(small(t(app, "asked {ago}", &[("ago", asked.into())]), c.text_muted));
    let links = list.links();
    let chips = (!links.in_app.is_empty() || !links.external.is_empty()).then(|| {
        let shown = |found: &_| list.linked.as_ref().is_some_and(|open| open.same(found));
        let inner = links.in_app.iter().enumerate().flat_map(|(index, found)| {
            let key = (index == 0).then(|| keycaps(app, "l"));
            std::iter::once(reference(app, found, shown(found), false)).chain(key)
        });
        let web = links.external.iter().map(|(label, url)| external(app, label, url));
        row().w_full().mt(6.0).gap(6.0).items_center().flex_wrap().children(inner).children(web)
    });
    let back = narrow.then(|| {
        Button::icon(Icon::ArrowLeft, t(app, "Back to the list", &[]))
            .key("back")
            .size(ButtonSize::Sm)
            .on_press(|app, tx| {
                page::back(app, tx);
            })
            .build(app)
    });
    let title = text(row_.title().to_owned()).font(font::BODY_MEDIUM).color(c.text_strong).wrap();
    let open = Button::new(t(app, "Open run", &[]))
        .key("open-run")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .trail_el(keycaps(app, "o"))
        .on_press(page::open_run)
        .build(app);
    let words =
        col().grow(1.0).w(0.0).gap(3.0).child(title.role("heading")).child(facts).children(chips);
    row()
        .key("question-header")
        .w_full()
        .px(16.0)
        .py(10.0)
        .gap(8.0)
        .items_start()
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
        .children(back)
        .child(words)
        .child(open)
}

fn about(app: &App, cx: &mut Cx<App>, list: &Workflows, ask: &Ask) -> El {
    let c = &app.colors;
    let mut content =
        col().w_full().max_w(680.0).px(16.0).py(14.0).gap(8.0).child(
            text(&ask.view.title).font(font::BODY_MEDIUM).color(c.text).wrap().selectable(true),
        );
    if let Some(body) = &ask.view.body {
        let key = format!("workflow-ask-{}", ask.key);
        content = content.child(t3_markdown::markdown(app, cx, &key, body, false, None));
    }
    let steps = list.detail().map(|detail| detail.steps.as_slice()).unwrap_or_default();
    let steps: Vec<_> = steps.iter().filter(|step| step.kind != StepKind::Ask).collect();
    if !steps.is_empty() {
        let title = text(t(app, "What the run did", &[])).font(font::SMALL_MEDIUM);
        let evidence = col()
            .w_full()
            .mt(10.0)
            .pt(12.0)
            .gap(5.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], c.hairline)
            .child(title.color(c.text_muted))
            .children(steps.into_iter().map(|step| evidence(app, step)));
        content = content.child(evidence.transition(motion::rise()));
    }
    scroller("question-body").child(content)
}

/// One step and what it left behind, on a line.
fn evidence(app: &App, step: &Step) -> El {
    let c = &app.colors;
    let lines = story::result_lines(&step.result).into_iter();
    let lines = lines.map(|(label, value)| match label {
        Some(label) => format!("{label}: {value}"),
        None => value,
    });
    let said = step.said.clone().unwrap_or_else(|| lines.collect::<Vec<_>>().join(", "));
    let failed = step.status == StepStatus::Failed;
    let said = match said.is_empty() {
        false => said.split_whitespace().take(60).collect::<Vec<_>>().join(" "),
        true if failed => t(app, "failed", &[]),
        true if step.status == StepStatus::Running => t(app, "running", &[]),
        true => t(app, "done", &[]),
    };
    let name = text(&step.name).font(font::SMALL_MEDIUM).truncate();
    let name = name.color(if failed { c.error } else { c.text }).help_when_truncated(&*step.name);
    row()
        .key(format!("evidence-{}", step.name))
        .w_full()
        .gap(10.0)
        .child(col().w(120.0).child(name))
        .child(
            col()
                .grow(1.0)
                .w(0.0)
                .child(text(said).font(font::SMALL).color(c.text_muted).truncate()),
        )
}

fn decision(app: &App, list: &Workflows, ask: &Ask) -> El {
    let c = &app.colors;
    let none = Deciding::default();
    let deciding = list.asks.get(&ask.key).unwrap_or(&none);
    let foot = col()
        .key("decision")
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(8.0)
        .fill(c.surface)
        .border_sides([1.0, 0.0, 0.0, 0.0], c.hairline);
    if let Some((choice, _)) = &deciding.answered {
        let line = "Answered {choice}. The run goes on without you.";
        let line = text(t(app, line, &[("choice", choice.into())])).font(font::ROW).color(c.text);
        let mark = icon(Icon::Check, 16.0).color(c.success);
        let line = row().key("answered").gap(8.0).items_center().child(mark).child(line);
        return foot.child(line.transition(motion::rise()));
    }
    if !list.is_open(&ask.key) {
        let line = "This question was closed somewhere else, so nothing here can answer it. Press J for the next one.";
        let line = text(t(app, line, &[])).font(font::ROW).color(c.text_muted).wrap();
        return foot.child(line.key("closed").transition(motion::rise()));
    }
    let count = ask.view.choices.len();
    let columns = count.clamp(1, 3);
    let numbered: Vec<_> = ask.view.choices.iter().enumerate().collect();
    let grid = numbered.chunks(columns).map(|line| {
        let cells = line.iter().map(|(at, found)| choice(app, list, deciding, *at, found));
        // An unfinished last line keeps the width of the others.
        let rest = (line.len()..columns).map(|_| el().grow(1.0).flex_basis(0.0));
        row().w_full().gap(8.0).children(cells).children(rest)
    });
    let title = t(app, "Reason for {title}", &[("title", (&ask.view.title).into())]);
    let key = ask.key.clone();
    let reason = text_area(&deciding.reason, title, 2, 6)
        .placeholder(t(app, "Reason (r). Goes with whichever answer you pick.", &[]))
        .on_edit(move |app: &mut App| &mut change(app).asks.entry(key.clone()).or_default().reason)
        .on_key_preview(|app: &mut App, event: &KeyEvent, tx: &mut Tx| match event.key {
            Key::Escape => {
                tx.focus(page::LIST, false);
                true
            }
            Key::Enter if event.mods.cmd || event.mods.ctrl => {
                let armed = state(app).armed.clone();
                if let Some(choice) = &armed {
                    page::answer(app, tx, choice);
                }
                armed.is_some()
            }
            _ => false,
        })
        .disabled(deciding.pending.is_some())
        .build(&app.kit)
        .key(REASON);
    foot.child(col().w_full().gap(8.0).children(grid))
        .child(reason.w_full())
        .child(status(app, list, ask, deciding))
}

fn choice(app: &App, list: &Workflows, deciding: &Deciding, at: usize, choice: &Choice) -> El {
    let c = &app.colors;
    let armed = list.armed.as_ref() == Some(&choice.value);
    let sending = deciding.pending.as_ref() == Some(&choice.value);
    let locked = deciding.pending.is_some();
    let about = choice
        .description
        .as_ref()
        .map(|about| text(about).font(font::SMALL).color(c.text_muted).wrap().max_lines(2));
    let number = (at < 9).then(|| keycaps(app, &(at + 1).to_string()));
    let sent = sending.then(|| icon(Icon::Send, 14.0).color(c.text_muted));
    let title = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .children(number)
        .child(text(&choice.value).font(font::ROW_MEDIUM).color(c.text).truncate().shrink())
        .children(sent);
    let mut button = col()
        .key(format!("choice-{at}"))
        .grow(1.0)
        .flex_basis(0.0)
        .min_w(0.0)
        .px(10.0)
        .py(8.0)
        .gap(3.0)
        .radius(8.0)
        .border(1.0, if armed { c.accent } else { c.border })
        .role("button")
        .label(choice.value.clone())
        .child(title)
        .children(about);
    if armed {
        button = button.fill(c.row_selected);
    }
    if locked {
        return button.opacity(0.6);
    }
    let value = choice.value.clone();
    button
        .hover_fill(c.row_hover)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| page::answer(app, tx, &value))
}

fn status(app: &App, list: &Workflows, ask: &Ask, deciding: &Deciding) -> El {
    let c = &app.colors;
    let line = row().w_full().min_h(24.0).gap(8.0).items_center();
    let words = |words: String, color| text(words).font(font::SMALL).color(color).wrap().shrink();
    if let Some(pending) = &deciding.pending {
        let said = t(app, "Sending {choice}…", &[("choice", pending.into())]);
        return line.child(words(said, c.text_muted));
    }
    if let Some(error) = &deciding.error {
        let said = "Not answered: {error}. Nothing changed; try again.";
        return line.child(words(t(app, said, &[("error", error.into())]), c.error));
    }
    let armed = list.armed.as_ref();
    let armed = armed.and_then(|armed| ask.view.choices.iter().find(|found| found.value == *armed));
    let Some(armed) = armed else {
        let said = "Pick with a number, then confirm with Enter, or click a choice.";
        return line.child(words(t(app, said, &[]), c.text_faint));
    };
    let needs = armed.needs_reason && deciding.reason.text.trim().is_empty();
    let said = match needs {
        true => "{choice} needs a reason. Write it, then press",
        false => "Answer {choice}? Press",
    };
    let keys = keycaps(app, if needs { "mod+enter" } else { "enter" });
    let cancel = Button::new(t(app, "Cancel", &[]))
        .key("disarm")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .trail_el(keycaps(app, "escape"))
        .on_press(|app, tx| {
            change(app).armed = None;
            tx.animated();
            tx.focus(page::LIST, false);
        })
        .build(app);
    line.child(words(t(app, said, &[("choice", (&armed.value).into())]), c.text))
        .child(keys)
        .child(cancel)
}

/// An issue or pull request a run is about, in its own panel over the run or question.
pub fn linked(app: &App, cx: &mut Cx<App>, list: &Workflows, over_run: bool) -> Option<El> {
    let c = &app.colors;
    let open = list.linked.as_ref()?;
    let environment = &list.server.as_ref()?.id;
    let back = if over_run { "Back to run" } else { "Back to question" };
    let back = Button::new(t(app, back, &[]))
        .key("back-from-link")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .lead(Icon::ArrowLeft)
        .trail_el(keycaps(app, "escape"))
        .on_press(|app, tx| {
            page::back(app, tx);
        })
        .build(app);
    let web = open.url.clone().filter(|url| crate::run::is_web_url(url)).map(|url| {
        Button::icon(Icon::ExternalLink, t(app, "Open on the web", &[]))
            .key("link-web")
            .size(ButtonSize::Sm)
            .on_press(move |app, tx| t3_ui::open_link(app, tx, &url))
            .build(app)
    });
    let bar = row()
        .w_full()
        .h(40.0)
        .px(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
        .child(back)
        .child(row().grow(1.0))
        .children(web);
    let body = match (open.what(), &open.url) {
        (ReferenceKind::Issue, Some(url)) => t3_issues::panel(app, cx, environment, url),
        (ReferenceKind::PullRequest, Some(url)) => t3_pr_detail::panel(app, cx, environment, url),
        _ => {
            let title = if open.title.is_empty() { open.label() } else { open.title.clone() };
            let mut facts = open.kind.clone();
            if let Some(state) = &open.state {
                facts = format!("{facts} · {state}");
            }
            col()
                .padding(16.0)
                .gap(6.0)
                .child(text(title).font(font::HEADING).color(c.text_strong).wrap())
                .child(text(facts).font(font::SMALL).color(c.text_muted))
        }
    };
    let body = col().w_full().grow(1.0).min_h(0.0).child(body);
    let panel = col()
        .key(format!("linked-{}-{}", open.kind, open.key))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(c.canvas)
        .child(bar)
        .child(body);
    Some(panel.transition(motion::rise()))
}
