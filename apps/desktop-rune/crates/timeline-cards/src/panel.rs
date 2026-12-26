//! The subagents panel: every agent a thread started, requests first.

mod stop;

use rune::{Color, Cx, El, GrowthSpec, ScrollSpec, Tx, col, el, row, text};
use rune_kit::Placement;
use t3_core::intent::Navigate;
use t3_core::{App, Route, ThreadRef};
use t3_prefs::{next_ago_change, now_ms, t, t_in, tr};
use t3_store::{DetailState, Status, Store, Thread};
use t3_ui::{
    Button, ButtonSize, Empty, Icon, busy, disclosure_chevron, font, hover_card, icon, motion,
    separator, status_dot,
};

use crate::overview::{self, Agent, AgentStatus, Counts, Member, Overview, Phase};
use crate::subagent::{self, About};
use crate::{clock, names, state, text as plain};

const INDENT: f32 = 20.0;
const ROW: f32 = 44.0;
const TINY: rune::TextStyle = font::TINY.features("'tnum' 1");

/// Every agent `thread` started and what each is doing. Fills its parent.
pub fn subagents_panel(app: &App, _: &mut Cx<App>, thread: &ThreadRef, opened: &[ThreadRef]) -> El {
    let store = app.get::<Store>();
    let detail = store.detail(thread);
    let shell = store.shell(&thread.environment);
    let runs = detail.map_or(&[][..], |detail| &detail.runs);
    let records = detail.map_or(&[][..], |detail| &detail.subagents);
    let threads = shell.into_iter().flat_map(|shell| shell.threads());
    let overview = overview::overview(store, &thread.thread, runs, records, threads);
    if overview.agents.is_empty() {
        return nothing(app, thread);
    }

    let view = View {
        app,
        parent: thread,
        opened,
        thread: store.thread(thread).map(|t| &**t),
        overview: &overview,
    };
    let mut rows = Vec::new();
    for agent in &overview.agents {
        view.agent(agent, agent.depth, &mut rows);
    }
    let list = col()
        .key("subagents-list")
        .role("list")
        .focus_group()
        .label(t(app, "Subagents", &[]))
        .w_full()
        .padding(6.0)
        .growth(GrowthSpec { spring: motion::LAYOUT, ..GrowthSpec::default() })
        .virtualize(ROW)
        .children(rows);
    let scroller = col()
        .key("subagents-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list);
    col().w_full().h_full().min_h(0.0).child(scroller).child(separator(app)).child(
        row().w_full().h(28.0).px(10.0).items_center().child(
            text(summary(app, &overview.counts))
                .font(TINY)
                .color(app.colors.text_muted)
                .truncate()
                .shrink(),
        ),
    )
}

fn nothing(app: &App, thread: &ThreadRef) -> El {
    let store = app.get::<Store>();
    let whole = || col().w_full().h_full().center();
    let state = store.detail(thread).map(|detail| (&detail.state, detail.is_loaded()));
    let expected = store.thread(thread).is_some_and(|t| t.running_subagent_count.unwrap_or(0) > 0);
    match state {
        Some((DetailState::Failed(reason), false)) => {
            let retried = thread.clone();
            let retry = Button::new(t(app, "Retry", &[])).key("subagents-retry").on_press(
                move |app, tx| {
                    t3_store::close_thread(app, &retried);
                    t3_store::open_thread(app, &retried);
                    tx.animated();
                },
            );
            Empty::new(t(app, "Could not load subagents", &[]))
                .description(reason.clone())
                .compact()
                .action(retry)
                .build(app)
        }
        Some((_, true)) if !expected => {
            Empty::new(t(app, "No subagents yet", &[])).icon(Icon::Bot).compact().build(app)
        }
        _ => whole().child(busy(app, t(app, "Loading\u{2026}", &[]))),
    }
}

/// `1 working · 3 done · 4 subagents`
fn summary(app: &App, counts: &Counts) -> String {
    let parts = [
        (counts.waiting, "{count} waiting on you"),
        (counts.working, "{count} working"),
        (counts.done, "{count} done"),
        (counts.failed, "{count} failed"),
        (counts.stopped, "{count} stopped"),
        (counts.idle, "{count} idle"),
    ];
    let parts = parts.into_iter().filter(|(count, _)| *count > 0);
    let mut parts: Vec<String> =
        parts.map(|(count, words)| t(app, words, &[("count", count.into())])).collect();
    let total = counts.total();
    let all = if total == 1 { "{count} subagent" } else { "{count} subagents" };
    parts.push(t(app, all, &[("count", total.into())]));
    parts.join(" \u{b7} ")
}

fn short_status(app: &App, status: AgentStatus) -> String {
    let AgentStatus::Run(run) = status else { return subagent::status_label(app, status) };
    let word = match overview::plain_status(run) {
        Status::Pending => "Queued",
        Status::Running => "Running",
        Status::Waiting => "Waiting",
        Status::Completed => "Done",
        Status::Failed => "Failed",
        Status::Idle => "Idle",
        _ => "Stopped",
    };
    t_in(app, "agent status", word, &[])
}

/// Two lines about an agent, whoever it belongs to.
struct Row {
    key: String,
    depth: usize,
    avatar: El,
    title: String,
    beside_title: Vec<El>,
    end: Option<El>,
    second: Vec<El>,
    updated: Option<String>,
    open: Option<ThreadRef>,
    actions: Vec<El>,
    chevron: Option<El>,
}

struct View<'a> {
    app: &'a App,
    parent: &'a ThreadRef,
    opened: &'a [ThreadRef],
    thread: Option<&'a Thread>,
    overview: &'a Overview<'a>,
}

impl View<'_> {
    fn agent(&self, agent: &Agent, depth: usize, rows: &mut Vec<El>) {
        let app = self.app;
        let c = &app.colors;
        let environment = &self.parent.environment;
        let key = format!("subagent-{}", agent.key);
        let record = agent.record;
        let remote = record.and_then(|record| record.remote_child.as_ref());
        let title = subagent::title(
            app,
            record,
            &[
                agent.thread.map(|thread| thread.title.as_str()),
                remote.and_then(|remote| remote.title.as_deref()),
            ],
        );
        let own = agent
            .thread_id
            .map(|id| ThreadRef { environment: environment.clone(), thread: id.into() });
        let opens = match record {
            Some(record) => subagent::thread_of(app, self.parent, record).or(own.clone()),
            None => own.clone(),
        };

        let place = remote.map_or(environment, |remote| &remote.environment_id);
        let known = record.and_then(|record| record.model.as_deref()).filter(|m| !m.is_empty());
        let selection = record
            .and_then(|record| record.model_selection.as_ref())
            .or(agent.thread.filter(|_| known.is_none()).map(|thread| &thread.model_selection));
        let instance = selection
            .map(|selection| &selection.instance_id)
            .or(record.map(|record| &record.provider_instance_id))
            .or(agent.thread.map(|thread| &thread.provider_instance_id));
        let instance = instance.map_or("", |instance| instance);
        let driver = record.map(|record| &*record.driver);
        let model =
            known.or(selection.map(|selection| &*selection.model)).filter(|m| !m.is_empty());

        let parked = agent.status == AgentStatus::Run(Status::Idle)
            && record.is_some_and(|record| record.parked == Some(true));
        let status = if parked { AgentStatus::Run(Status::Waiting) } else { agent.status };
        let spent =
            |compact| clock::elapsed(app, agent.started, agent.ended, agent.active, compact);

        let report = record.filter(|_| !agent.restarted).and_then(|record| {
            let AgentStatus::Run(run) = agent.status else { return None };
            plain::report(run, record.result.as_deref(), record.progress.as_deref())
        });
        let said = agent.thread.and_then(|thread| thread.latest_visible_message.as_ref());
        let said = said.filter(|message| &*message.role == "assistant").map(|m| m.text.as_str());
        let preview = preview(report.or(said));

        let mut second = Vec::new();
        let small = |value: String, ink: Color| text(value).font(TINY).color(ink);
        let mut lead = false;
        if remote.is_none() {
            if let Some(model) = model {
                let name = names::model(app, place, instance, model);
                second.push(small(name, c.text_muted).max_w(120.0).truncate().shrink());
                lead = true;
            }
            let branch = agent.thread.and_then(|thread| thread.branch.as_ref());
            let same = self.thread.and_then(|thread| thread.branch.as_ref());
            if let Some(branch) = branch.filter(|branch| Some(*branch) != same) {
                second.push(
                    row()
                        .gap(2.0)
                        .max_w(112.0)
                        .items_center()
                        .child(icon(Icon::GitBranch, 10.0).color(c.text_muted))
                        .child(small(branch.clone(), c.text_muted).elide_middle().shrink()),
                );
                lead = true;
            }
        }
        if let Some(preview) = preview {
            let ink = if agent.status == AgentStatus::Run(Status::Failed) {
                c.error
            } else {
                c.text_muted
            };
            let words = if lead { format!("\u{b7} {preview}") } else { preview };
            second.push(small(words, ink).truncate().shrink());
        }

        let mut beside_title = Vec::new();
        if let Some(remote) = remote {
            let on = t(app, "on {environment}", &[("environment", (&remote.label).into())]);
            beside_title.push(small(on, c.text_muted).max_w(100.0).shrink().truncate());
        }
        if agent.child_count > 0 {
            beside_title.push(
                row()
                    .gap(2.0)
                    .items_center()
                    .child(icon(Icon::GitFork, 12.0).color(c.text_muted))
                    .child(small(agent.child_count.to_string(), c.text_muted)),
            );
        }

        let mut actions = Vec::new();
        actions.extend(stop::button(app, self.parent, agent, &key, &title));
        if let Some(own) = opens.clone() {
            let label = t(app, "Open in main view", &[]);
            actions.push(
                Button::icon(Icon::ArrowUpRight, label.clone())
                    .key(format!("{key}-main"))
                    .ghost()
                    .size(ButtonSize::Micro)
                    .tooltip(label)
                    .on_press(move |app, tx| app.emit(tx, Navigate(Route::Thread(own.clone()))))
                    .build(app),
            );
        }
        let fold_key = format!("{key}-members");
        let members = agent.workflow().zip(record);
        let unfolded = members.is_some() && state::is_open(app, &fold_key, agent.subtree_active);
        let chevron = members.is_some().then(|| {
            let args = &[("label", (&title).into())];
            let label = if unfolded {
                t(app, "Collapse {label}", args)
            } else {
                t(app, "Expand {label}", args)
            };
            let toggled = fold_key.clone();
            Button::icon(Icon::ChevronDown, label)
                .key(format!("{key}-fold"))
                .ghost()
                .size(ButtonSize::Micro)
                .lead_el(disclosure_chevron(app, unfolded, 12.0))
                .expanded(unfolded)
                .on_press(move |app, tx| state::set_open(app, tx, &toggled, !unfolded))
                .build(app)
        });

        let updated = agent.updated.filter(|_| !agent.active).map(|at| {
            let now = now_ms();
            clock::redraw_at(app, next_ago_change(at.0, now));
            tr(app).ago_short(at.0, now)
        });
        let line = self.row(Row {
            key: key.clone(),
            depth,
            avatar: avatar(app, place, instance, driver, agent.status),
            title: title.clone(),
            beside_title,
            end: Some(trailing(app, status, agent.active, spent(true))),
            second,
            updated,
            open: opens,
            actions,
            chevron,
        });
        rows.push(hover_card(app, &key, line, Placement::LeftStart, || {
            subagent::about(
                app,
                About {
                    title: &title,
                    environment: place,
                    instance,
                    driver,
                    model,
                    selection,
                    status,
                    elapsed: spent(false),
                    report,
                    parent: self.thread,
                    child: agent.thread,
                },
            )
        }));

        let Some((workflow, record)) = members.filter(|_| unfolded) else { return };
        for phase in overview::phases(record, workflow) {
            let Some(index) = phase.index else {
                self.members(&phase, &key, depth, instance, driver, rows);
                continue;
            };
            let phase_key = format!("{key}-phase-{index}");
            let open = state::is_open(app, &phase_key, phase.is_running());
            rows.push(phase_row(app, &phase, index, &phase_key, depth + 1, open));
            if open {
                self.members(&phase, &key, depth, instance, driver, rows);
            }
        }
    }

    fn members(
        &self,
        phase: &Phase,
        workflow: &str,
        depth: usize,
        instance: &str,
        driver: Option<&str>,
        rows: &mut Vec<El>,
    ) {
        for member in &phase.members {
            rows.push(self.member(member, workflow, depth + 1, instance, driver));
            let thread = member.agent.child_thread_id.as_deref();
            let below = thread.and_then(|thread| self.overview.under_members.get(thread));
            for agent in below.into_iter().flatten() {
                self.agent(agent, depth + 1 + agent.depth, rows);
            }
        }
    }

    fn member(
        &self,
        member: &Member,
        workflow: &str,
        depth: usize,
        instance: &str,
        driver: Option<&str>,
    ) -> El {
        let app = self.app;
        let c = &app.colors;
        let agent = member.agent;
        let key = format!("{workflow}-member-{}", agent.index);
        let failed = member.status == Status::Failed;
        let active = member.status.is_active();
        let spent = |compact| clock::elapsed(app, member.started, member.ended, active, compact);
        let child = agent
            .child_thread_id
            .clone()
            .map(|thread| ThreadRef { environment: self.parent.environment.clone(), thread });
        let thread =
            child.as_ref().and_then(|child| app.get::<Store>().thread(child)).map(|it| &**it);
        let status = AgentStatus::of(thread, member.status);
        let end = match agent.cached {
            _ if status.needs_user() => short_status(app, status),
            Some(true) => t(app, "Cached", &[]),
            _ => spent(true).unwrap_or_else(|| short_status(app, status)),
        };
        let ink = if status.needs_user() {
            c.attention
        } else if failed {
            c.error
        } else {
            c.text_muted
        };
        let report = agent.result.as_deref().filter(|_| !active);
        let detail = plain::card_detail(report);
        let second = detail.map(|detail| text(detail).font(TINY).color(ink).truncate().shrink());
        let line = self.row(Row {
            key: key.clone(),
            depth,
            avatar: avatar(app, &self.parent.environment, instance, driver, status),
            title: agent.label.clone(),
            beside_title: Vec::new(),
            end: Some(text(end).font(TINY).color(ink)),
            second: second.into_iter().collect(),
            updated: None,
            open: child,
            actions: Vec::new(),
            chevron: None,
        });
        hover_card(app, &key, line, Placement::LeftStart, || {
            let selection = agent.effort.as_ref().map(|effort| t3_store::ModelSelection {
                instance_id: instance.into(),
                model: agent.model.clone().unwrap_or_default(),
                options: serde_json::json!({ "effort": effort }),
            });
            subagent::about(
                app,
                About {
                    title: &agent.label,
                    environment: &self.parent.environment,
                    instance,
                    driver,
                    model: agent.model.as_deref(),
                    selection: selection.as_ref(),
                    status,
                    elapsed: spent(false),
                    report,
                    parent: None,
                    child: None,
                },
            )
        })
    }

    fn row(&self, line: Row) -> El {
        let app = self.app;
        let c = &app.colors;
        let opened = line.open.as_ref().is_some_and(|child| self.opened.contains(child));
        let steps = line.depth.min(3);
        // The actions take the place of the times while the pointer is on the row.
        let times = |content: El| {
            if line.actions.is_empty() { content } else { content.group_opacity(1.0, 0.0) }
        };
        let first = row()
            .w_full()
            .h(18.0)
            .gap(6.0)
            .items_center()
            .child(
                text(line.title.clone()).font(font::ROW_MEDIUM).color(c.text).truncate().shrink(),
            )
            .children(
                opened.then(|| {
                    icon(Icon::PanelRight, 12.0).color(c.accent).help(t(app, "Open", &[]))
                }),
            )
            .children(line.beside_title)
            .children(line.chevron)
            .child(el().grow(1.0))
            .children(line.end.map(times));
        let has_second = !line.second.is_empty() || line.updated.is_some();
        let height = if has_second { ROW } else { 36.0 };
        let second = has_second.then(|| {
            let updated = line.updated.map(|at| text(at).font(TINY).color(c.text_muted));
            row()
                .w_full()
                .h(16.0)
                .gap(4.0)
                .items_center()
                .children(line.second)
                .child(el().grow(1.0))
                .children(updated.map(times))
        });
        let words = col().grow(1.0).w(0.0).child(first).children(second);
        let mut whole = row()
            .key(line.key.clone())
            .role("listitem")
            .label(line.title.clone())
            .w_full()
            .min_h(height)
            .pl(8.0 + steps as f32 * INDENT)
            .pr(6.0)
            .gap(10.0)
            .items_center()
            .radius(8.0)
            .hover_group()
            .hover_fill(c.hover());
        whole = whole.child(line.avatar).child(words);
        if !line.actions.is_empty() {
            let actions = row()
                .gap(2.0)
                .items_center()
                .children(line.actions)
                .group_opacity(0.0, 1.0)
                .group_focus_within(format!("{}-trigger", line.key));
            whole = whole.child(actions.pin(None, Some(height / 2.0 - 10.0), Some(6.0), None));
        }
        if let Some(child) = line.open {
            let parent = self.parent.clone();
            whole =
                whole.focusable(true).press_on_return().focus_ring(1.5, -1.5, c.focus).on_press(
                    move |app: &mut App, tx: &mut Tx| {
                        subagent::open(app, tx, &parent, &child);
                    },
                );
        }
        whole
    }
}

fn phase_row(app: &App, phase: &Phase, index: u32, key: &str, depth: usize, open: bool) -> El {
    let c = &app.colors;
    let title = match phase.title {
        Some(title) => title.to_owned(),
        None => t(app, "Phase {index}", &[("index", (index + 1).into())]),
    };
    let small = |value: String| text(value).font(TINY).color(c.text_muted);
    let running = phase.is_running();
    let ended = phase.ended().filter(|_| !running);
    let spent = clock::elapsed(app, phase.started(), ended, running, true);
    let toggled = key.to_owned();
    row()
        .key(key.to_owned())
        .role("button")
        .label(title.clone())
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .w_full()
        .h(28.0)
        .pl(8.0 + depth.min(3) as f32 * INDENT)
        .pr(6.0)
        .gap(6.0)
        .items_center()
        .radius(8.0)
        .hover_fill(c.hover())
        .on_press(move |app: &mut App, tx: &mut Tx| state::set_open(app, tx, &toggled, !open))
        .child(disclosure_chevron(app, open, 12.0))
        .child(
            text(title).font(font::TINY_MEDIUM).color(c.text_muted).truncate().shrink().grow(1.0),
        )
        .child(small(format!("{}/{}", phase.settled(), phase.members.len())))
        .children(spent.map(small))
}

/// The provider's mark with the agent's state on its corner.
fn avatar(
    app: &App,
    environment: &str,
    instance: &str,
    driver: Option<&str>,
    status: AgentStatus,
) -> El {
    let c = &app.colors;
    let ink = color(app, status);

    // The ring keeps the dot apart from the mark.
    let dot = row().absolute(16.0, 16.0).size(10.0, 10.0).center().radius(5.0).fill(c.canvas);
    row()
        .size(24.0, 24.0)
        .center()
        .radius(12.0)
        .fill(c.raised)
        .a11y_hidden()
        .child(names::mark(app, environment, instance, driver, 14.0))
        .child(dot.child(status_dot(ink, 6.0)))
}

/// `Running · 2m` at the end of a row.
fn trailing(app: &App, status: AgentStatus, active: bool, spent: Option<String>) -> El {
    let c = &app.colors;
    let failed = status == AgentStatus::Run(Status::Failed);
    let ink = if status.needs_user() || failed { color(app, status) } else { c.text_muted };
    let named = active
        || failed
        || status == AgentStatus::Run(Status::Waiting)
        || status.needs_user()
        || spent.is_none();
    let word = named.then(|| short_status(app, status));
    let spent = spent.map(|spent| if named { format!("\u{b7} {spent}") } else { spent });
    row()
        .gap(4.0)
        .items_center()
        .children(word.map(|word| text(word).font(TINY).color(ink)))
        .children(spent.map(|spent| text(spent).font(TINY).color(c.text_muted)))
}

/// What an agent said last, without the line that names the model it got.
fn preview(said: Option<&str>) -> Option<String> {
    let said = said?.trim_start();
    let asked = said.get(..16).is_some_and(|head| head.eq_ignore_ascii_case("requested model "));
    let rest = asked.then(|| {
        let (_, rest) = said.split_once("the provider reported running ")?;
        rest.split_once(". ").or_else(|| rest.split_once(".\n")).map(|(_, rest)| rest)
    });
    plain::card_detail(rest.flatten().or(Some(said)))
}

fn color(app: &App, status: AgentStatus) -> Color {
    let c = &app.colors;
    let AgentStatus::Run(run) = status else { return c.attention };
    match run {
        Status::Completed => c.success,
        Status::Failed => c.error,
        status if status.is_active() => c.accent,
        _ => c.text_muted,
    }
}

fn facts(app: &App, agent: &Agent) -> El {
    let status = agent.status;
    let elapsed = if agent.active {
        clock::elapsed(app, agent.started, None, true, false)
    } else {
        agent.started.zip(agent.ended).map(|(start, end)| tr(app).duration(end.0 - start.0))
    };
    row()
        .gap(4.0)
        .items_center()
        .child(text(short_status(app, status)).font(TINY).color(color(app, status)))
        .children(
            elapsed.map(|time| text(format!("· {time}")).font(TINY).color(app.colors.text_muted)),
        )
}

pub fn agent_header(app: &App, owner: &ThreadRef, child: &ThreadRef, title: &str) -> El {
    let store = app.get::<Store>();
    let record = store
        .detail(owner)
        .into_iter()
        .flat_map(|d| &d.subagents)
        .filter(|it| subagent::thread_of(app, owner, it).as_ref() == Some(child))
        .reduce(|known, next| if overview::is_newer(next, known) { next } else { known });
    let thread = store
        .thread(child)
        .map(|it| &**it)
        .or_else(|| store.detail(child).filter(|it| it.is_loaded()).map(|it| &it.thread));
    let agent =
        overview::agent(format!("thread:{}", child.thread), 0, Some(&child.thread), thread, record);
    let instance = thread
        .map(|it| &*it.provider_instance_id)
        .or_else(|| record.map(|it| &*it.provider_instance_id))
        .unwrap_or_default();
    let icon =
        avatar(app, &child.environment, instance, record.map(|it| &*it.driver), agent.status);
    let stop = stop::button(app, owner, &agent, &format!("subagent-{}", agent.key), title);
    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .child(icon)
        .child(
            text(title.to_owned())
                .font(font::SMALL_MEDIUM)
                .color(app.colors.text)
                .truncate()
                .grow(1.0)
                .min_w(0.0)
                .help_when_truncated(title.to_owned()),
        )
        .child(facts(app, &agent))
        .children(stop)
}

pub fn provider_info(app: &App, child: &ThreadRef, thread: &Thread) -> El {
    let selection = &thread.model_selection;
    let env = &child.environment;
    let instance = &selection.instance_id;
    let model = names::model(app, env, instance, &selection.model);
    let effort = names::picked_effort(app, env, selection);
    let agent = overview::agent(String::new(), 0, Some(&child.thread), Some(thread), None);
    row()
        .gap(6.0)
        .items_center()
        .child(names::mark(app, env, instance, None, 16.0))
        .child(
            text(model.clone())
                .font(font::SMALL_MEDIUM)
                .color(app.colors.text)
                .truncate()
                .shrink()
                .help_when_truncated(model),
        )
        .children(effort.map(|label| text(label).font(font::SMALL).color(app.colors.text_muted)))
        .child(el().grow(1.0))
        .child(facts(app, &agent))
}
