//! The workflows page: its header, the list of runs or questions, and the keys that work it.

use std::time::Duration;

use rune::{Cx, El, Key, KeyEvent, Tx, col, el, row, text};
use t3_core::{App, Route, intent::Navigate};
use t3_prefs::{next_ago_change, now_ms, t, t_in, tr};
use t3_ui::{
    Button, ButtonKind, ButtonSize, ComboboxOption, Empty, FieldSize, Icon, SearchSelect,
    Segmented, Select, SelectOption, Tone, font, icon, motion, notice, search_input,
};

use crate::definitions;
use crate::marks::{hint, tone, track};
use crate::queue::{Item, Row};
use crate::run::{RunTone, question_kinds};
use crate::workflows::{self as page, FILTER, LIST, Place, REASON, Workflows, change, state};
use crate::{definitions_view, feed, question};

const PAGE: &str = "workflows-page";
const BODY: &str = "workflows-body";
const GUIDE: &str = "https://github.com/pingdotgg/t3code/blob/main/docs/user/workflows.md";
/// Under this width the list and the detail take turns.
const NARROW: f32 = 768.0;
/// Under this width a row has no room for its track.
const NO_TRACK: f32 = 440.0;

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    let list = state(app);
    list.visit.begin(app, page::visit);
    let place = page::place(app);
    let body = match (&list.definitions, &place) {
        (Some(open), _) => definitions_view::view(app, cx, open),
        (None, Place::Runs(_)) => runs(app, cx),
        (None, Place::Starting) => {
            let line = text(t(app, "Loading workflow runs…", &[])).font(font::ROW);
            col().padding(24.0).child(line.color(app.colors.text_muted))
        }
        (None, Place::Away(name)) => {
            let title = t(app, "{name} is not connected", &[("name", name.into())]);
            let about = "Its workflows show again when it reconnects. Pick another environment to see its runs.";
            nothing(Empty::new(title).description(t(app, about, &[])).build(app))
        }
        (None, Place::Off) => {
            let about = "Turn them on for this server in Settings → Labs.";
            let labs = Button::new(t(app, "Open settings", &[]))
                .key("labs")
                .size(ButtonSize::Sm)
                .on_press(|app, tx| app.emit(tx, Navigate(Route::Settings("labs"))));
            let title = t(app, "Workflows are off", &[]);
            nothing(Empty::new(title).description(t(app, about, &[])).action(labs).build(app))
        }
        (None, Place::Nowhere) => {
            let about = t(app, "Connect an environment to see its workflow runs.", &[]);
            let title = t(app, "No environment connected", &[]);
            nothing(Empty::new(title).description(about).build(app))
        }
    };
    col()
        .key(PAGE)
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(app.colors.canvas)
        .on_key(|app: &mut App, event: &KeyEvent, tx: &mut Tx| on_key(app, event, tx))
        .child(header(app, cx, &place))
        .child(body)
}

fn nothing(content: El) -> El {
    col().w_full().grow(1.0).center().child(content)
}

fn header(app: &App, cx: &Cx<App>, place: &Place) -> El {
    let c = &app.colors;
    let list = state(app);
    let crumb = |key: &'static str, label: String, press: Option<fn(&mut App, &mut Tx)>| {
        let words = text(label.clone()).font(font::HEADING);
        match press {
            None => words.color(c.text_strong).role("heading").truncate().shrink(),
            Some(press) => row()
                .key(key)
                .role("button")
                .label(label)
                .focusable(true)
                .press_on_return()
                .focus_ring(1.5, 2.0, c.focus)
                .on_press(press)
                .child(words.color(c.text_muted)),
        }
    };
    let slash = || text("/").font(font::HEADING).color(c.text_faint);
    let files = || t_in(app, "workflow definition files", "Definitions", &[]);
    let name = t(app, "Workflows", &[]);
    let mut bar = row()
        .w_full()
        .h(48.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline);
    bar = t3_sidebar_chrome::fit_bar(app, cx, "workflows-header", [20.0; 2], bar);
    bar = match &list.definitions {
        None => bar.child(crumb("runs", name, None)),
        Some(open) => {
            let leave: fn(&mut App, &mut Tx) =
                |app, tx| definitions::leave(app, tx, definitions::close);
            let bar = bar.child(crumb("runs", name, Some(leave))).child(slash());
            match &open.open {
                None => bar.child(crumb("files", files(), None)),
                Some(draft) => {
                    let up: fn(&mut App, &mut Tx) =
                        |app, tx| definitions::leave(app, tx, definitions::close_file);
                    let file = text(&draft.name).font(font::MONO).color(c.text_strong);
                    bar.child(crumb("files", files(), Some(up)))
                        .child(slash())
                        .child(file.role("heading").truncate().shrink())
                }
            }
        }
    };
    bar = bar.child(row().grow(1.0));
    let usable = page::usable(app);
    let shown = match &list.definitions {
        Some(open) => Some(open.environment.clone()),
        None => match place {
            Place::Runs(id) => Some(id.clone()),
            _ => list.asked.clone(),
        },
    };
    let lost = shown.as_ref().is_some_and(|id| !usable.iter().any(|(other, _)| other == id));
    if usable.len() > 1 || (lost && !usable.is_empty()) {
        let label = t_in(app, "a T3 Code server to pick", "Environment", &[]);
        let options = usable.iter().map(|(id, name)| SelectOption::new(id.to_string(), name));
        let mut select = Select::new("workflows-server", label)
            .items(options)
            .size(FieldSize::Sm)
            .on_change(|app, id: &str, tx| {
                let id = t3_core::EnvironmentId::from(id);
                if state(app).definitions.is_none() {
                    return page::show_server(app, tx, id);
                }
                definitions::leave(app, tx, move |app, tx| {
                    definitions::show(app, tx, id.clone());
                    page::show_server(app, tx, id.clone());
                });
            });
        if let Some(id) = &shown {
            select = select.current(id.to_string());
        }
        bar = bar.child(select.build(app));
    }
    if let Some(open) = &list.definitions {
        return bar.children(definitions_view::actions(app, open));
    }
    let Place::Runs(id) = place else { return bar };
    let queue = t_in(
        app,
        "workflow runs that wait on the user, worked through one by one",
        "Needs you",
        &[],
    );
    let all = t_in(app, "every workflow run", "All runs", &[]);
    let views = Segmented::new("workflows-view", &[&queue, &all], usize::from(!list.queue))
        .on_change(|app, index, tx| page::show_queue(app, tx, index == 0))
        .build(app);
    let id = id.clone();
    let files = Button::new(files())
        .key("definitions")
        .lead(Icon::FileCode2)
        .size(ButtonSize::Sm)
        .on_press(move |app, tx| definitions::show(app, tx, id.clone()))
        .build(app);
    bar.child(views).child(files)
}

/// Asks to be drawn again when a time on screen reads differently: each second while the run on
/// screen is under way, else with the next age that changes.
fn tick(app: &App, list: &Workflows, now: i64) {
    let ages = list.rows.iter().filter_map(|row| {
        let asked = row.ask.as_ref().map(|ask| ask.question.asked_at);
        asked.or_else(|| row.run.as_ref().map(|run| run.updated_at))
    });
    let next = ages.map(|at| next_ago_change(at.0, now) - now).min().unwrap_or(60_000);
    let delay = if page::is_live(list) { 1_000 } else { next.clamp(1_000, 60_000) };
    list.clock.tick(app, Duration::from_millis(delay.unsigned_abs()), |app| &state(app).clock);
}

fn runs(app: &App, cx: &mut Cx<App>) -> El {
    let c = &app.colors;
    let list = state(app);
    let now = now_ms();
    tick(app, list, now);
    let room = cx.layout_with(BODY, |[_, _, width, _]| width).unwrap_or(cx.window_width());
    let narrow = room < NARROW;
    let Some(server) = &list.server else { return nothing(el()) };
    if let (Some(error), None) = (&server.error, &server.runs) {
        let title = t(app, "Could not load workflow runs", &[]);
        return nothing(Empty::new(title).description(error.clone()).build(app));
    }
    let empty = server.runs.as_ref().is_some_and(|runs| {
        runs.runs.is_empty() && runs.workflows.is_empty() && list.answered() == 0
    });
    if empty {
        let id = server.id.clone();
        let files = Button::new(t_in(app, "workflow definition files", "Definitions", &[]))
            .key("make")
            .lead(Icon::FileCode2)
            .size(ButtonSize::Sm)
            .on_press(move |app, tx| definitions::show(app, tx, id.clone()));
        let title = t(app, "No workflow runs yet", &[]);
        let guide = t3_ui::link(app, &t(app, "Read the guide", &[]), GUIDE);
        let empty = Empty::new(title).icon(Icon::Workflow).action(files).build(app);
        return nothing(col().gap(12.0).items_center().child(empty).child(guide));
    }
    let broken = server.runs.as_ref().and_then(|runs| runs.definition.as_ref()?.problem.as_ref());
    let broken = broken.map(|problem| {
        let id = server.id.clone();
        let file = problem["file"].as_str().map(str::to_owned);
        let open = Button::new(t(app, "Open the file", &[])).key("broken-file").on_press(
            move |app, tx| {
                definitions::show(app, tx, id.clone());
                if let Some(file) = file.clone() {
                    definitions::open_when_read(app, file);
                }
            },
        );
        let line = "A workflow file has a problem. The last version that did keeps running.";
        let line = notice(app, Tone::Warning, &t(app, line, &[]), Some(open));
        col().key("broken").w_full().px(12.0).py(8.0).child(line)
    });
    let width = if narrow { room } else { (room * 0.42).clamp(340.0, 620.0) };
    let mut body = row().key(BODY).w_full().grow(1.0).min_h(0.0);
    if !narrow || !list.reading {
        let side = if narrow { 0.0 } else { 1.0 };
        let pane = rows(app, list, width, now).w(width).h_full();
        body = body.child(pane.border_sides([0.0, side, 0.0, 0.0], c.hairline));
    }
    if !narrow || list.reading {
        body = body.child(detail(app, cx, narrow, room - width));
    }
    let keys = (!narrow).then(|| legend(app, list));
    col().w_full().grow(1.0).min_h(0.0).children(broken).child(body).children(keys)
}

fn detail(app: &App, cx: &mut Cx<App>, narrow: bool, width: f32) -> El {
    let list = state(app);
    let pane = col().key("workflow-detail").grow(1.0).w(0.0).h_full().min_h(0.0);
    let Some(row) = list.row() else {
        return if list.queue && list.runs().is_some() {
            pane.child(clear(app, list))
        } else {
            pane
        };
    };
    let show = match &row.ask {
        Some(ask) => question::view(app, cx, list, row, ask, narrow, width),
        None => feed::layer(app, cx, list, narrow, width),
    };
    pane.child(show)
}

fn rows(app: &App, list: &Workflows, width: f32, now: i64) -> El {
    let c = &app.colors;
    let pane = col().key("workflow-list").min_h(0.0).child(filters(app, list));
    let Some(runs) = list.runs() else {
        let line = text(t(app, "Loading workflow runs…", &[])).font(font::SMALL);
        return pane.child(col().padding(16.0).child(line.color(c.text_faint)));
    };
    let count = list.rows.len();
    let body = if count == 0 {
        let ran = |name: &str| runs.runs.iter().any(|run| run.workflow == name);
        let line = match (&list.workflow, list.queue) {
            (Some(name), false) if !ran(name) => "Has not run yet.",
            (_, false) => "No run matches the filter.",
            (_, true) if runs.questions.is_empty() => "Nothing waits on you.",
            (_, true) => "No question matches the filter.",
        };
        let line = text(t(app, line, &[])).font(font::SMALL).color(c.text_muted);
        // Keys still work from here, so the list keeps the focus it had.
        col().key(LIST).w_full().grow(1.0).py(32.0).items_center().focusable(true).child(line)
    } else {
        let at = list.row().map(|row| row.key.clone());
        let selected = at.clone();
        let wide = width >= NO_TRACK;
        let label = if list.queue { "Questions" } else { "Runs" };
        let content = col()
            .key("workflow-list-rows")
            .w_full()
            .growth(rune::GrowthSpec::default())
            .virtual_rows(
                count,
                32.0,
                |app: &App, index| {
                    state(app).rows.get(index).map_or("", |row| row.key.as_str()).into()
                },
                move |app: &App, index| {
                    let list = state(app);
                    let Some(row) = list.rows.get(index) else { return el() };
                    let picked = at.as_deref() == Some(row.key.as_str());
                    line(app, list, row, picked, wide, now)
                },
            )
            .reveal_selected(true)
            .virtual_selected_row(selected.as_deref());
        col()
            .key(LIST)
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .role("listbox")
            .label(t(app, label, &[]))
            .focusable(true)
            .scroll(rune::ScrollSpec::default())
            .child(content)
    };
    let waiting = runs.questions.len();
    let mut line = if list.queue {
        let shown = list.rows.iter().filter(|row| list.is_open(&row.key)).count();
        t(app, "{count} waiting", &[("count", shown.into())])
    } else {
        let runs = "{count, plural, one {{count} run} other {{count} runs}}";
        let runs = t(app, runs, &[("count", count.into())]);
        let waiting = t(app, "{count} waiting on you", &[("count", waiting.into())]);
        format!("{runs} · {waiting}")
    };
    if list.answered() > 0 {
        let answered = t(app, "{count} answered", &[("count", list.answered().into())]);
        line = format!("{line} · {answered}");
    }
    let skipped = (!list.queue && list.skipped > 0).then(|| {
        let label = match list.show_skipped {
            true => t(app, "Hide skipped", &[]),
            false => t(app, "Show {count} skipped", &[("count", list.skipped.into())]),
        };
        Button::new(label)
            .key("skipped")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .on_press(|app, tx| page::refilter(app, tx, |l| l.show_skipped = !l.show_skipped))
            .build(app)
    });
    let foot = row()
        .w_full()
        .h(32.0)
        .px(12.0)
        .gap(12.0)
        .items_center()
        .border_sides([1.0, 0.0, 0.0, 0.0], c.hairline)
        .child(text(line).font(font::SMALL).color(c.text_muted).truncate().shrink())
        .child(row().grow(1.0))
        .children(skipped);
    pane.child(body).child(foot)
}

fn filters(app: &App, list: &Workflows) -> El {
    let c = &app.colors;
    let field = search_input(&list.filter, t(app, "Filter", &[]), FieldSize::Sm)
        .on_edit(|app: &mut App| &mut change(app).filter)
        .on_change(|app: &mut App, tx: &mut Tx| page::refilter(app, tx, |_| {}))
        .on_key_preview(|app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            let leaves = matches!(event.key, Key::Down | Key::Enter | Key::Escape);
            if leaves {
                if event.key == Key::Escape && !state(app).filter.text.is_empty() {
                    page::refilter(app, tx, |list| list.filter = rune::TextEdit::default());
                }
                tx.focus(LIST, false);
            }
            leaves
        })
        .build(&app.kit)
        .key(FILTER);
    let bar = row()
        .w_full()
        .px(10.0)
        .py(7.0)
        .gap(6.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
        .child(col().grow(1.0).w(0.0).min_w(110.0).child(field.w_full()));
    let Some(runs) = list.runs() else { return bar };
    if !list.queue {
        let mut names: Vec<_> = runs.workflows.iter().map(|found| found.name.clone()).collect();
        names.extend(runs.runs.iter().map(|run| run.workflow.clone()));
        names.sort();
        names.dedup();
        if names.len() < 2 {
            return bar;
        }
        let every = ComboboxOption::new("", t(app, "All workflows", &[]));
        let options = std::iter::once(every)
            .chain(names.into_iter().map(|name| ComboboxOption::new(name.clone(), name)));
        let label = t_in(app, "picker that filters runs by workflow", "Workflow", &[]);
        let picker = SearchSelect::new("workflow-filter-name", label)
            .options(options.collect())
            .current(list.workflow.clone().unwrap_or_default())
            .width(150.0)
            .list_width(240.0)
            .on_change(|app, name: &str, tx| {
                let name = Some(name.to_owned()).filter(|name| !name.is_empty());
                page::refilter(app, tx, |list| list.workflow = name);
            })
            .build(app);
        return bar.child(picker);
    }
    let kinds = question_kinds(runs, list.kind.as_deref());
    let picker = (!kinds.is_empty()).then(|| {
        let options = kinds.iter().map(|(kind, label, count)| {
            let label = label.clone().unwrap_or_else(|| other(app));
            // A kind can be the empty string, so ids carry a mark in front.
            SelectOption::new(format!("={kind}"), format!("{label} ({count})"))
        });
        let current = list.kind.as_ref().map_or_else(String::new, |kind| format!("={kind}"));
        Select::new("workflow-filter-kind", t(app, "Kind of question", &[]))
            .option("", t(app, "All kinds", &[]))
            .items(options)
            .current(current)
            .size(FieldSize::Sm)
            .width(120.0)
            .on_change(|app, kind: &str, tx| {
                let kind = kind.strip_prefix('=').map(str::to_owned);
                page::refilter(app, tx, |list| list.kind = kind);
            })
            .build(app)
    });
    let order = Select::new("workflow-filter-order", t(app, "Order", &[]))
        .option("oldest", t(app, "Oldest first", &[]))
        .option("newest", t(app, "Newest first", &[]))
        .current(if list.newest_first { "newest" } else { "oldest" })
        .size(FieldSize::Sm)
        .width(118.0)
        .on_change(|app, order: &str, tx| {
            let newest = order == "newest";
            page::refilter(app, tx, |list| list.newest_first = newest);
        })
        .build(app);
    bar.children(picker).child(order)
}

fn other(app: &App) -> String {
    t_in(app, "kind of question", "Other", &[])
}

pub fn kind_label(app: &App, list: &Workflows, kind: &str) -> String {
    let asks = list.runs().into_iter().flat_map(|runs| &runs.workflows).flat_map(|w| &w.asks);
    let label = asks.into_iter().find(|asks| asks.kind == kind).map(|asks| asks.label.clone());
    label.unwrap_or_else(|| if kind.is_empty() { other(app) } else { kind.to_owned() })
}

fn line(app: &App, list: &Workflows, line: &Row, picked: bool, wide: bool, now: i64) -> El {
    let c = &app.colors;
    let tr = tr(app);
    let ask = line.ask.as_ref();
    let deciding = ask.and_then(|ask| list.asks.get(&ask.key));
    let answered = deciding.and_then(|ask| match (&ask.answered, &ask.closed) {
        (Some((choice, _)), _) => Some(choice.clone()),
        (None, Some(_)) => Some(t(app, "Closed elsewhere", &[])),
        _ => None,
    });
    let pending = deciding.and_then(|ask| ask.pending.clone());
    let failed = deciding.is_some_and(|ask| ask.error.is_some());
    let node = line.run.as_ref().and_then(|run| list.server.as_ref()?.node(&run.run_id));
    let (mark, color) = match (line.item, &answered) {
        (_, Some(_)) => (Icon::Check, c.success),
        _ if pending.is_some() => (Icon::Send, c.text_muted),
        (Item::Issue, _) => (Icon::CircleDot, c.text_muted),
        (Item::PullRequest, _) => (Icon::GitPullRequestArrow, c.text_muted),
        (Item::Other, _) => (Icon::Workflow, c.text_muted),
    };
    let done = answered.is_some();
    let title = line.title();
    let mut name = text(title.to_owned()).font(font::ROW).truncate();
    name = name.color(if done { c.text_muted } else { c.text });
    if done {
        name = name.strike(0, title.len(), None);
    }
    let asks = ask.is_some_and(|ask| list.is_open(&ask.key));
    let own = answered.or(pending.clone());
    let (words, color_of, at) = match (own, node) {
        (Some(own), _) => {
            let color = if failed { c.error } else { c.text_muted };
            (own, color, ask.map(|ask| ask.question.asked_at))
        }
        (None, Some(node)) if !asks => {
            let (words, state, since) = node.phase(&tr, now);
            let color = match state {
                RunTone::Input | RunTone::Failed => tone(app, state),
                RunTone::Working => c.text,
                RunTone::Quiet | RunTone::Done => c.text_muted,
            };
            (words, color, Some(since))
        }
        _ => {
            let kind = kind_label(app, list, ask.map_or("", |ask| ask.kind.as_str()));
            let color = if failed { c.error } else { c.attention };
            (kind, color, ask.map(|ask| ask.question.asked_at))
        }
    };
    let age = at.map(|at| tr.ago(at.0, now)).unwrap_or_default();
    let key = line.key.clone();
    let mut content = row()
        .key(line.key.clone())
        .w_full()
        .h(32.0)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .role("option")
        .label(title.to_owned())
        .hover_fill(c.row_hover)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            page::pick(app, tx, &key);
            change(app).reading = true;
            tx.focus(LIST, false);
        });
    if picked {
        let bar = el().absolute(0.0, 6.0).size(2.0, 20.0).radius(1.0).fill(c.accent);
        content = content
            .fill(c.row_selected)
            .child(motion::selection(app, "workflow-rows", 0.0))
            .child(bar);
    }
    content
        .child(icon(mark, 14.0).color(color))
        .child(col().grow(1.0).w(0.0).child(name.help_when_truncated(title.to_owned())))
        .children(node.filter(|_| wide).map(|node| track(app, node)))
        .child(col().w(112.0).child(text(words).font(font::SMALL).color(color_of).truncate()))
        .child(col().w(58.0).items_end().child(text(age).font(font::SMALL).color(c.text_faint)))
}

fn clear(app: &App, list: &Workflows) -> El {
    let answered = list.answered();
    let waiting = list.runs().map_or(0, |runs| runs.questions.len());
    let title = if answered == 0 { "Nothing here waits on you." } else { "Queue clear." };
    let mut about = Vec::new();
    if answered > 0 {
        let line = "{count} answered in this session.";
        about.push(t(app, line, &[("count", answered.into())]));
    }
    if waiting > 0 {
        let line = "{count, plural, one {{count} more waits outside this filter.} other {{count} more wait outside this filter.}}";
        about.push(t(app, line, &[("count", waiting.into())]));
    }
    let mut empty = Empty::new(t(app, title, &[])).icon(Icon::Check).tone(Tone::Success);
    if !about.is_empty() {
        empty = empty.description(about.join(" "));
    }
    if waiting > 0 {
        empty = empty.action(
            Button::new(t(app, "Show all", &[])).key("show-all").size(ButtonSize::Sm).on_press(
                |app, tx| {
                    page::refilter(app, tx, |list| {
                        (list.filter, list.kind) = (rune::TextEdit::default(), None);
                    });
                },
            ),
        );
    }
    nothing(empty.build(app))
}

/// The keys that work now, and only those.
fn legend(app: &App, list: &Workflows) -> El {
    let c = &app.colors;
    let tr = |words: &str| t(app, words, &[]);
    let row_ = list.row();
    let deciding = row_.and_then(|row| row.ask.as_ref()).is_some_and(|a| list.is_open(&a.key));
    let over = list.linked.is_some() || list.run_open || list.other_run.is_some();
    let mut keys = vec![hint(app, &["j", "k"], tr("move"))];
    if over {
        let back = match () {
            () if list.linked.is_some() && (list.run_open || !deciding) => "back to the run",
            () if deciding => "back to the decision",
            () => "back to the list",
        };
        keys.push(hint(app, &["escape"], tr(back)));
    } else if deciding {
        keys.push(hint(app, &["1-9"], tr("pick a choice")));
        keys.push(hint(app, &["enter"], tr("confirm")));
        keys.push(hint(app, &["r"], tr("reason")));
        keys.push(hint(app, &["o"], tr("open run")));
    }
    if !list.links().in_app.is_empty() && list.linked.is_none() {
        keys.push(hint(app, &["l"], tr("open linked item")));
    }
    keys.push(hint(app, &["/"], tr("filter")));
    row()
        .w_full()
        .h(32.0)
        .px(12.0)
        .gap(16.0)
        .items_center()
        .border_sides([1.0, 0.0, 0.0, 0.0], c.hairline)
        .children(keys)
}

fn on_key(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    let list = state(app);
    if list.definitions.is_some() || event.mods.cmd || event.mods.ctrl || event.mods.alt {
        return false;
    }
    match &event.key {
        Key::Down => page::step(app, tx, 1),
        Key::Up => page::step(app, tx, -1),
        Key::PageDown => page::step(app, tx, 8),
        Key::PageUp => page::step(app, tx, -8),
        Key::Escape => return page::back(app, tx),
        Key::Enter => match list.armed.clone() {
            Some(choice) => page::answer(app, tx, &choice),
            None => page::open_run(app, tx),
        },
        Key::Text(letter) => match letter.as_str() {
            "j" | "J" => page::step(app, tx, 1),
            "k" | "K" => page::step(app, tx, -1),
            "o" | "O" => page::open_run(app, tx),
            "l" | "L" => {
                let Some(first) = list.links().in_app.into_iter().next() else { return false };
                page::open_reference(app, tx, &first);
            }
            "r" | "R" => tx.focus(REASON, false),
            "/" => tx.focus(FILTER, true),
            digit => match digit.parse::<usize>() {
                Ok(number @ 1..=9) => return page::arm(app, tx, number - 1),
                _ => return false,
            },
        },
        _ => return false,
    }
    true
}
