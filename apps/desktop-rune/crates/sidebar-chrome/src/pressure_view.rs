//! The warning triangle in the footer and what it opens: which machine is short of what, the
//! agents using most of it, and ways to put the notice away.

use std::collections::HashSet;

use rune::{El, Side, Tx, col, el, row, text};
use rune_kit::Placement;
use t3_core::intent::Navigate;
use t3_core::{App, EnvironmentId, Route, ThreadRef};
use t3_prefs::{server, t, tr};
use t3_store::Store;
use t3_ui::{Button, ButtonSize, Icon, Popover, Toast, close, font, icon, text_button};

use crate::host_pressure::{
    Agent, HideFor, Kind, MacMemory, Pressure, Strained, can_hide_until_clear, dismiss, strained,
};
use crate::scope::environments;

const MENU: &str = "sidebar-pressure";

/// Threads a force stop has been asked for and not answered yet.
#[derive(Default)]
struct Stopping(HashSet<ThreadRef>);

pub fn register(app: &mut App) {
    app.insert(Stopping::default());
}

pub fn button(app: &App) -> Option<El> {
    let machines = strained(app);
    let summary = match machines.as_slice() {
        [] => return None,
        [only] => title(app, only.kinds[0], Some(&label(app, only.environment))),
        several => summary(app, several),
    };
    let trigger = Button::icon(Icon::TriangleAlert, summary.clone())
        .size(ButtonSize::Sm)
        .tooltip_side(Side::Top)
        .lead_el(icon(Icon::TriangleAlert, 16.0).color(app.colors.attention))
        .build(app);
    let popover = Popover::new(MENU).label(summary).placement(Placement::TopEnd).padding(12.0);
    Some(popover.width(300.0).build(app, trigger, || details(app, &machines)))
}

fn label(app: &App, environment: &EnvironmentId) -> String {
    let known = environments(app).into_iter().find(|known| known.id == *environment);
    known.map_or_else(|| environment.to_string(), |known| known.label)
}

fn summary(app: &App, machines: &[Strained]) -> String {
    let first = machines[0].kinds[0];
    let same = machines.iter().all(|machine| machine.kinds == [first]);
    let source = match first {
        _ if !same => "{count} machines need attention",
        Kind::Memory => "{count} machines are low on memory",
        Kind::Disk => "{count} machines are almost out of disk space",
        Kind::Io => "{count} machines have disk I/O waits",
        Kind::Cpu => "{count} machines are overloaded",
    };
    t(app, source, &[("count", (machines.len() as i64).into())])
}

fn title(app: &App, kind: Kind, machine: Option<&str>) -> String {
    let (alone, named) = match kind {
        Kind::Memory => ("Low on memory", "{name} is low on memory"),
        Kind::Disk => ("Almost out of disk space", "{name} is almost out of disk space"),
        Kind::Io => ("Disk I/O waits", "Disk I/O waits on {name}"),
        Kind::Cpu => ("Machine overloaded", "{name} is overloaded"),
    };
    match machine {
        Some(name) => t(app, named, &[("name", name.into())]),
        None => t(app, alone, &[]),
    }
}

/// `pressure` is None where the words are about several machines.
fn explanation(app: &App, kind: Kind, pressure: Option<&Pressure>) -> String {
    let source = match kind {
        Kind::Memory => match pressure.and_then(mac_memory) {
            Some(memory) => return mac_words(app, memory),
            None => {
                "Agents keep waiting while the system frees up memory, so they may stop responding. Stopping the largest agent helps the rest."
            }
        },
        Kind::Disk => match pressure.and_then(|pressure| pressure.disk_free_bytes) {
            Some(free) => {
                let source = "{free} left where T3 Code keeps its data and worktrees. Agents fail once it is full. Remove worktrees you no longer need.";
                return t(app, source, &[("free", tr(app).bytes(free).into())]);
            }
            None => "Agents fail once the disk is full. Remove worktrees you no longer need.",
        },
        Kind::Cpu => "Some tasks are waiting for a free CPU.",
        Kind::Io => "Some tasks are waiting for disk reads or writes.",
    };
    t(app, source, &[])
}

fn mac_memory(pressure: &Pressure) -> Option<&MacMemory> {
    pressure.mac_memory.as_ref()?.as_ref()
}

fn mac_words(app: &App, memory: &MacMemory) -> String {
    match memory.agent_bytes {
        Some(bytes) => {
            let source = "Local agents and their tools use about {usage}. macOS can include this in T3 Code’s memory total.";
            t(app, source, &[("usage", tr(app).bytes(bytes).into())])
        }
        None => {
            t(app, "macOS can include local agents and their tools in T3 Code’s memory total.", &[])
        }
    }
}

fn details(app: &App, machines: &[Strained]) -> El {
    let c = &app.colors;
    let words = |words: String| text(words).font(font::TINY).color(c.text_muted).wrap();
    let explain = |kind: Kind, pressure: Option<&Pressure>, machine: Option<&str>| {
        let title = text(title(app, kind, machine)).font(font::ROW_MEDIUM).color(c.text_strong);
        col().w_full().gap(4.0).child(title.wrap()).child(words(explanation(app, kind, pressure)))
    };
    let mut body = col().w_full().gap(12.0);
    if let [only] = machines {
        let name = label(app, only.environment);
        for kind in &only.kinds {
            body = body.child(explain(*kind, Some(only.pressure), Some(&name)));
        }
        body = body.children(agents(app, only));
    } else {
        let mut kinds: Vec<Kind> = machines.iter().flat_map(|m| m.kinds.clone()).collect();
        kinds.sort();
        kinds.dedup();
        for kind in &kinds {
            body = body.child(explain(*kind, None, None));
        }
        for machine in machines {
            let name = text(label(app, machine.environment)).font(font::SMALL_MEDIUM);
            let mut part = col().w_full().gap(4.0).child(name.color(c.text).truncate());
            if kinds.len() > 1 {
                let titles: Vec<String> =
                    machine.kinds.iter().map(|kind| title(app, *kind, None)).collect();
                part = part.child(words(titles.join(" · ")));
            }
            if let Some(memory) =
                mac_memory(machine.pressure).filter(|_| machine.kinds.contains(&Kind::Memory))
            {
                part = part.child(words(mac_words(app, memory)));
            }
            body = body.child(rule(app)).child(part.children(agents(app, machine)));
        }
    }
    body.child(rule(app)).child(ways_to_hide(app, machines))
}

fn rule(app: &App) -> El {
    el().w_full().h(1.0).fill(app.colors.hairline)
}

fn ways_to_hide(app: &App, machines: &[Strained]) -> El {
    let way = |key: &str, mark: Icon, label: &str, hide: HideFor| {
        let c = &app.colors;
        let label = t(app, label, &[]);
        row()
            .key(format!("sidebar-pressure-{key}"))
            .w_full()
            .h(28.0)
            .px(8.0)
            .gap(8.0)
            .center_y()
            .radius(6.0)
            .hover_fill(c.row_hover)
            .role("button")
            .label(label.clone())
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, -1.5, c.focus)
            .on_press(move |app: &mut App, tx: &mut Tx| {
                close(app, tx, MENU);
                dismiss(app, tx, hide);
            })
            .child(icon(mark, 14.0).color(c.text_muted))
            .child(text(label).font(font::SMALL).color(c.text))
    };
    let heading = text(t(app, "Dismiss notice", &[])).font(font::SMALL);
    let clears = can_hide_until_clear(machines)
        .then(|| way("clear", Icon::CircleCheck, "Until it clears", HideFor::UntilClear));
    let ways = col()
        .mx(-8.0)
        .children(clears)
        .child(way("hour", Icon::Clock, "For 1 hour", HideFor::Hour))
        .child(way("tomorrow", Icon::CalendarClock, "Until tomorrow", HideFor::Tomorrow));
    col().w_full().gap(4.0).child(heading.color(app.colors.text_muted)).child(ways)
}

fn agents(app: &App, machine: &Strained) -> Option<El> {
    let rows = machine.pressure.heaviest_agents.iter().enumerate();
    let rows: Vec<El> = rows.map(|(index, agent)| agent_row(app, machine, agent, index)).collect();
    (!rows.is_empty()).then(|| col().w_full().gap(4.0).children(rows))
}

fn agent_row(app: &App, machine: &Strained, agent: &Agent, index: usize) -> El {
    let c = &app.colors;
    let usage = match agent.cpu_cores.filter(|_| !machine.pressure.is_ranked_by_memory()) {
        Some(cores) => {
            let source = "{count, plural, one {{count} core} other {{count} cores}}";
            t(app, source, &[("count", cores.into())])
        }
        None => tr(app).bytes(agent.memory_bytes),
    };
    let usage = text(usage).font(font::SMALL.features("'tnum' 1")).color(c.text_muted);
    let line = row().w_full().h(20.0).gap(8.0).center_y();
    let words = |words: String| text(words).font(font::SMALL).color(c.text).truncate().shrink();
    let Some(id) = &agent.thread_id else {
        let name = t(app, "{agent} (shared)", &[("agent", agent.agent.as_str().into())]);
        return line.child(row().grow(1.0).w(0.0).child(words(name))).child(usage);
    };
    let thread = ThreadRef { environment: machine.environment.clone(), thread: id.as_str().into() };
    let known = app.get::<Store>().thread(&thread);
    let name = known.map_or_else(|| agent.agent.clone(), |known| known.title.to_string());
    let open = thread.clone();
    let link = row()
        .key(format!("sidebar-pressure-agent-{}-{index}", machine.environment))
        .shrink()
        .radius(3.0)
        .role("link")
        .label(name.clone())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            close(app, tx, MENU);
            app.emit(tx, Navigate(Route::Thread(open.clone())));
        })
        .child(words(name));
    let line = line.child(row().grow(1.0).w(0.0).child(link)).child(usage);
    if !server::capability(app, machine.environment, "threadForceStop") {
        return line;
    }
    if app.get::<Stopping>().0.contains(&thread) {
        let words = t(app, "Force stopping...", &[]);
        return line.child(text(words).font(font::SMALL_MEDIUM).color(c.text_faint));
    }
    let key = format!("sidebar-pressure-stop-{}-{index}", machine.environment);
    line.child(text_button(app, key, t(app, "Force stop", &[]), move |app, tx| {
        force_stop(app, tx, &thread);
    }))
}

fn force_stop(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    app.get_mut::<Stopping>().0.insert(thread.clone());
    let asked = thread.clone();
    t3_store::force_stop(app, tx, thread, None, move |app: &mut App, tx: &mut Tx, result| {
        app.get_mut::<Stopping>().0.remove(&asked);
        if let Err(why) = result {
            let title = t(app, "Could not force stop the agent", &[]);
            t3_ui::toast(app, tx, Toast::error(title).description(why.to_string()));
        }
    });
}
