//! The headline and the agents of the welcome page: one agent open for setup at a time.

use rune::{Cx, El, Tx, col, el, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, EnvironmentId, Route};
use t3_prefs::server::{self, ServerProvider};
use t3_prefs::{t, t_in};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, agent_icon, disclosure_chevron, font, icon, motion,
};

use crate::agents::{self, AgentState, Groups};
use crate::setup::{self, Agent};
use crate::steps::{Install, Phase, steps};
use crate::steps_view::{self, Open};
use crate::welcome::Welcome;
use crate::welcome_view::{HEADLINE, band, row_icon};

/// What stands in for the ACP registry's own mark.
const REGISTRY: &str = "acpRegistry";
const LOGOS: usize = 6;

pub fn headline(app: &App, home: &EnvironmentId, groups: &Groups) -> El {
    let c = &app.colors;
    let primary = server::primary_environment(app).as_ref() == Some(home);
    let (bright, muted) = if groups.ready > 0 {
        let count = i64::try_from(groups.ready).unwrap_or(i64::MAX);
        let ready = "{count, plural, one {{count} agent ready.} other {{count} agents ready.}}";
        (t(app, "You're set.", &[]), t(app, ready, &[("count", count.into())]))
    } else {
        let bright = match app.environments.get(home).filter(|_| !primary) {
            Some(it) => {
                let computer = [("computer", it.label.as_str().into())];
                t(app, "Set up your agents on {computer}.", &computer)
            }
            None => t(app, "Set up your agents.", &[]),
        };
        (bright, t(app, "Install, sign in, paste a code.", &[]))
    };
    row()
        .key("headline")
        .w_full()
        .gap(7.0)
        .flex_wrap()
        .items_baseline()
        .role("heading")
        .child(motion::label(bright, HEADLINE, c.text))
        .child(motion::label(muted, HEADLINE, c.text_muted))
}

/// Starts every agent that is not set up yet, one after the other.
fn set_up_all(app: &App, home: &EnvironmentId, groups: &Groups) -> Option<El> {
    let to_set_up: Vec<String> = groups
        .first_class
        .iter()
        .filter(|provider| setup::phase_of(app, home, provider) != Phase::Done)
        .map(|provider| provider.instance_id.clone())
        .collect();
    let queue = &app.get::<Welcome>().setup.queue;
    let queued = to_set_up.iter().all(|id| queue.contains(id));
    (to_set_up.len() > 1).then(|| {
        Button::new(t(app, "Set up all", &[]))
            .key("set-up-all")
            .size(ButtonSize::Sm)
            .kind(ButtonKind::Secondary)
            .disabled(queued || !server::is_loaded(app, home))
            .on_press(move |app, tx| {
                setup::start(app, tx, &to_set_up);
                tx.animated();
            })
            .build(app)
            .transition(motion::swap())
    })
}

pub fn section(app: &App, cx: &mut Cx<App>, home: &EnvironmentId, groups: &Groups) -> El {
    let c = &app.colors;
    let open = setup::open_agent(app);
    let first = groups
        .first_class
        .iter()
        .find(|provider| setup::phase_of(app, home, provider) != Phase::Done)
        // Starting is the main action once an agent is ready.
        .filter(|_| open.is_none() && groups.ready == 0)
        .map(|provider| &provider.instance_id);
    let mut rows = col().key("agents").w_full();
    for provider in &groups.first_class {
        let primary = first == Some(&provider.instance_id);
        let is_open = open.as_ref() == Some(&provider.instance_id);
        rows = rows.child(setup_row(app, home, provider, is_open, primary));
    }
    for provider in &groups.found {
        rows = rows.child(agent_row(app, home, provider, false));
    }
    let lists = !groups.first_class.is_empty() || !groups.found.is_empty();
    if groups.checking && !lists {
        let label = app.environments.get(home).map(|environment| environment.label.clone());
        let label = label.unwrap_or_else(|| t(app, "this computer", &[]));
        let line = t(app, "Checking {label}…", &[("label", label.as_str().into())]);
        rows = rows.child(
            row()
                .key("checking")
                .h(40.0)
                .items_center()
                .child(text(line).font(font::BODY).color(c.text_muted)),
        );
    }
    rows = rows.child(more(app, cx, home, groups, lists));
    band(app, t(app, "Agents", &[]), set_up_all(app, home, groups), rows)
}

struct Line {
    detail: Option<El>,
    trailing: Option<El>,
    compact: bool,
}

/// One agent: its mark, name and state on the left, and what to do about it on the right.
fn layout(app: &App, provider: &ServerProvider, line: Line) -> El {
    let c = &app.colors;
    let size = if line.compact { 16.0 } else { 18.0 };
    let style = if line.compact { font::BODY } else { font::BODY_MEDIUM };
    let name = text(agents::name(provider)).font(style).color(c.text).truncate();
    row()
        .key(provider.instance_id.clone())
        .w_full()
        .min_h(if line.compact { 36.0 } else { 48.0 })
        .py(4.0)
        .gap(12.0)
        .items_center()
        .child(row_icon(agent_icon(app, &provider.driver, size)))
        .child(col().grow(1.0).min_w(0.0).child(name).children(line.detail))
        .children(line.trailing.map(|trailing| trailing))
}

fn detail(app: &App, value: impl Into<String>) -> El {
    text(value.into()).font(font::SMALL).color(app.colors.text_muted).max_lines(2)
}

fn ready_mark(app: &App) -> El {
    let c = &app.colors;
    row()
        .key("ready")
        .gap(4.0)
        .items_center()
        .child(icon(Icon::Check, 14.0).color(c.success))
        .child(
            text(t_in(app, "agent status", "Ready", &[])).font(font::SMALL_MEDIUM).color(c.success),
        )
        .transition(motion::pop())
}

/// An action that Settings finishes. The label is read with the agent's name.
fn settings_button(app: &App, provider: &ServerProvider, label: String) -> El {
    let name = agents::name(provider);
    let args = [("action", label.as_str().into()), ("agent", name.as_str().into())];
    let spoken = t(app, "{action}: {agent}", &args);
    Button::new(label)
        .key(format!("settings-{}", provider.instance_id))
        .size(ButtonSize::Sm)
        .kind(ButtonKind::Secondary)
        .on_press(|app: &mut App, tx: &mut Tx| {
            app.emit(tx, Navigate(Route::Settings("providers")));
        })
        .build(app)
        .label(spoken)
}

fn setup_row(
    app: &App,
    home: &EnvironmentId,
    provider: &ServerProvider,
    open: bool,
    primary: bool,
) -> El {
    let idle = Agent::default();
    let welcome = app.get::<Welcome>();
    let agent = welcome.setup.agents.get(&provider.instance_id).unwrap_or(&idle);
    let phase = setup::phase_of(app, home, provider);
    let (line, body) = if open {
        let can_sign_in = agents::can(provider, "canAuthenticate") == Some(true);
        let (steps, current) = steps(phase, agent.auth.as_ref(), agent.form.marks, can_sign_in);
        let (id, name) = (provider.instance_id.clone(), agents::name(provider));
        let spoken = t(app, "Cancel setup: {agent}", &[("agent", name.as_str().into())]);
        let cancel = Button::new(t(app, "Cancel", &[]))
            .key(format!("cancel-{id}"))
            .size(ButtonSize::Sm)
            .kind(ButtonKind::Secondary)
            .on_press(move |app, tx| {
                setup::cancel(app, tx, &id);
                tx.animated();
            })
            .build(app)
            .label(spoken);
        let detail = Some(steps_view::position(app, steps.len(), current));
        let list = steps_view::list(Open { app, home, provider, agent }, &steps, current);
        (Line { detail, trailing: Some(cancel), compact: false }, list)
    } else {
        (closed_line(app, home, provider, agent, phase, primary), el())
    };
    col()
        .key(format!("setup-{}", provider.instance_id))
        .w_full()
        .animate_layout()
        .child(layout(app, provider, line))
        .child(motion::expand("steps", open, body))
}

fn closed_line(
    app: &App,
    home: &EnvironmentId,
    provider: &ServerProvider,
    agent: &Agent,
    phase: Phase,
    primary: bool,
) -> Line {
    let state = agents::state(provider, agents::loaded_settings(app, home));
    let waiting =
        phase != Phase::Done && app.get::<Welcome>().setup.queue.contains(&provider.instance_id);
    let installing = agent.install.as_ref().filter(|install| Install::is_running(install));
    let words = if state == AgentState::Ready {
        provider.auth.label.clone()
    } else if installing.is_some() {
        Some(steps_view::install_progress(app, installing))
    } else {
        match phase {
            Phase::Done => {
                let advisory = agents::advisory(provider, "message").map(str::to_owned);
                advisory.or(provider.unavailable_reason.clone()).or(provider.message.clone())
            }
            Phase::Wait => Some(t(app, "Checking…", &[])),
            Phase::SignIn | Phase::TerminalSignIn if waiting => {
                Some(t(app, "Installed · up next", &[]))
            }
            _ if waiting => Some(t_in(app, "agent setup status", "Up next", &[])),
            _ => Some(t(app, "Not set up", &[])),
        }
    };
    let trailing = if state == AgentState::Ready {
        Some(ready_mark(app))
    } else if waiting || phase == Phase::Wait {
        None
    } else if phase == Phase::Done {
        let label = if agents::is_broken(provider) {
            t_in(app, "verb, updates an agent CLI", "Update", &[])
        } else {
            t(app, "Details", &[])
        };
        Some(settings_button(app, provider, label))
    } else {
        let (id, name) = (provider.instance_id.clone(), agents::name(provider));
        let spoken = t(app, "Set up {agent}", &[("agent", name.as_str().into())]);
        let button = Button::new(t(app, "Set up", &[]))
            .key(format!("set-up-{id}"))
            .size(ButtonSize::Sm)
            .kind(ButtonKind::Secondary)
            .disabled(!server::is_loaded(app, home))
            .on_press(move |app, tx| {
                setup::start(app, tx, std::slice::from_ref(&id));
                tx.animated();
            });
        let button = if primary { button.primary() } else { button };
        Some(button.build(app).label(spoken))
    };
    Line { detail: words.map(|words| detail(app, words)), trailing, compact: false }
}

/// An agent the page does not set up step by step.
fn agent_row(app: &App, home: &EnvironmentId, provider: &ServerProvider, compact: bool) -> El {
    let state = agents::state(provider, agents::loaded_settings(app, home));
    let broken = || {
        let message = agents::advisory(provider, "message").map(str::to_owned);
        message.filter(|_| agents::is_broken(provider))
    };
    let headline = || agents::headline(app, provider);
    let words = match state {
        _ if compact => None,
        AgentState::Ready | AgentState::Checking => None,
        AgentState::Attention => {
            let reason = provider.unavailable_reason.clone().or_else(broken);
            Some(reason.or_else(|| provider.message.clone()).unwrap_or_else(headline))
        }
        _ => Some(broken().unwrap_or_else(headline)),
    };
    let trailing = match state {
        AgentState::Ready => ready_mark(app),
        AgentState::Checking => detail(app, t(app, "Checking…", &[])),
        _ => action(app, home, provider, state),
    };
    let line = Line { detail: words.map(|it| detail(app, it)), trailing: Some(trailing), compact };
    layout(app, provider, line)
}

fn action(app: &App, home: &EnvironmentId, provider: &ServerProvider, state: AgentState) -> El {
    if state == AgentState::Disabled {
        let name = agents::name(provider);
        let spoken = t(app, "Turn on: {agent}", &[("agent", name.as_str().into())]);
        let (home, provider) = (home.clone(), provider.clone());
        return Button::new(t(app, "Turn on", &[]))
            .key(format!("turn-on-{}", provider.instance_id))
            .size(ButtonSize::Sm)
            .kind(ButtonKind::Secondary)
            .disabled(!server::is_loaded(app, &home))
            .on_press(move |app, tx| {
                setup::turn_on(app, tx, &home, &provider, false, |_, _, _| {});
            })
            .build(app)
            .label(spoken);
    }
    let label = if agents::is_broken(provider) {
        t_in(app, "verb, updates an agent CLI", "Update", &[])
    } else {
        let label = match state {
            AgentState::SignIn => "Sign in",
            AgentState::Attention => "Details",
            _ => "Set up",
        };
        t(app, label, &[])
    };
    settings_button(app, provider, label)
}

/// The fold with the agents that are not on this computer yet.
fn more(app: &App, cx: &mut Cx<App>, home: &EnvironmentId, groups: &Groups, lists: bool) -> El {
    let c = &app.colors;
    let open = app.get::<Welcome>().more_open.unwrap_or(false);
    let registry = agents::is_allowed(app, home, REGISTRY);
    if groups.available.is_empty() && !registry {
        return el();
    }
    let label = if lists { "Add more agents" } else { "Set up an agent" };
    let drivers = groups.available.iter().take(LOGOS).map(|provider| provider.driver.as_str());
    let logos = drivers
        .chain(registry.then_some(REGISTRY))
        .map(|driver| el().grayscale(1.0).child(agent_icon(app, driver, 14.0)));
    let stack = (!open).then(|| {
        row()
            .key("logos")
            .gap(8.0)
            .items_center()
            .opacity(0.6)
            .a11y_hidden()
            .children(logos)
            .transition(motion::swap())
    });
    let header = row()
        .key("more-agents")
        .w_full()
        .min_h(40.0)
        .gap(12.0)
        .items_center()
        .radius(8.0)
        .hover_group()
        .role("button")
        .label(t(app, label, &[]))
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .child(row_icon(icon(Icon::Plus, 16.0).color(c.text_muted).group_color(c.text)))
        .child(
            text(t(app, label, &[]))
                .font(font::BODY)
                .color(if lists { c.text_muted } else { c.text })
                .group_color(c.text),
        )
        .children(stack)
        .child(el().grow(1.0))
        .child(disclosure_chevron(app, open, 16.0))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.get_mut::<Welcome>().more_open = Some(!open);
            tx.animated();
        });
    let rows = groups.available.iter().map(|provider| agent_row(app, home, provider, true));
    let grid = if cx.window_width() >= WIDE {
        let (mut left, mut right) = (col().w_frac(0.5).pr(16.0), col().w_frac(0.5).pl(16.0));
        for (index, row) in rows.enumerate() {
            if index % 2 == 0 { left = left.child(row) } else { right = right.child(row) }
        }
        row().w_full().items_start().child(left).child(right)
    } else {
        col().w_full().children(rows)
    };
    let browse = registry.then(|| {
        let label = text(t(app, "More agents in the ACP Registry", &[]));
        let browse = Button::new(t(app, "Browse", &[]))
            .key("browse-registry")
            .size(ButtonSize::Sm)
            .kind(ButtonKind::Secondary)
            .on_press(|app, tx| app.emit(tx, Navigate(Route::Settings("providers"))))
            .build(app);
        row()
            .key("registry")
            .w_full()
            .min_h(36.0)
            .gap(12.0)
            .items_center()
            .child(row_icon(agent_icon(app, REGISTRY, 16.0)))
            .child(label.font(font::BODY).color(c.text_muted).grow(1.0).min_w(0.0).truncate())
            .child(browse)
    });
    let content = col().w_full().child(grid).children(browse);
    col().w_full().child(header).child(motion::expand("more-agents-list", open, content))
}

/// Below this the sidebar and labels leave too little room for two columns.
const WIDE: f32 = 960.0;
