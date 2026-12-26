//! The year in review, built locally from each computer's event times.
mod cards;
mod history;
mod machines;
mod report;
mod view;

use cards::Card;
use report::{History, Report};
use rune::{Key, KeyEvent, Tx};
use serde_json::json;
use std::{
    cell::Cell,
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};
use t3_core::{
    App, EnvironmentId, Route, Slot,
    intent::{Connected, Disconnected, ModalChanged},
};
use t3_prefs::{now_ms, server, ui_state};
use t3_settings_connections::{environment_label, permission};

const PAGE: Route = Route::Page("wrapped");

#[derive(Default, Clone, Copy)]
struct Clock {
    index: usize,
    elapsed: i64,
    last: Option<i64>,
    paused: bool,
    held: bool,
    reduced: bool,
}

#[derive(Default)]
struct Story {
    generation: u64,
    revision: u64,
    since: i64,
    tried: bool,
    building: bool,
    hosts: BTreeMap<EnvironmentId, Host>,
    report: Option<Report>,
    scans: HashSet<EnvironmentId>,
    usage_since: i64,
    cards: Vec<Card>,
    machines: machines::Machines,
    clock: Cell<Clock>,
    hover: Option<[f32; 2]>,
    titles: HashMap<String, String>,
    light: bool,
    asked: HashSet<String>,
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Status {
    Ready,
    Loading,
    Configuring,
    Outdated,
    Denied,
    Failed,
    Offline,
}
struct Host {
    serial: u64,
    online: bool,
    label: String,
    status: Status,
    history: Option<Arc<History>>,
    usage: Option<t3_usage::Summary>,
    unread: bool,
}
impl Story {
    fn waiting(&self) -> bool {
        self.hosts.values().any(|h| matches!(h.status, Status::Loading | Status::Configuring))
    }
    fn deadline(&self) -> i64 {
        let mut end = 0;
        if self.waiting() {
            end = self.since + 5000
        }
        if !self.scans.is_empty() {
            end = end.max(self.usage_since + 8000)
        }
        end
    }
    fn can_start(&self, now: i64) -> bool {
        !self.building && now >= self.deadline() && self.hosts.values().any(|h| h.history.is_some())
    }
    fn playing(&self) -> bool {
        !self.cards.is_empty()
    }
    fn sources(&self) -> impl Iterator<Item = (&EnvironmentId, &Host)> {
        self.hosts.iter().filter(|(_, h)| h.history.is_some())
    }
}
fn open(app: &App) -> bool {
    app.modal == Some(PAGE) && app.window().is_none()
}
pub fn register(app: &mut App) {
    app.insert(Story::default());
    app.fill(Slot::Page("wrapped"), view::page);
    app.on::<ModalChanged>(|app, tx, changed| {
        let generation = app.get::<Story>().generation + 1;
        *app.get_mut::<Story>() = Story { generation, since: now_ms(), ..Default::default() };
        if changed.0 == Some(PAGE) {
            ui_state::set(app, "t3code:wrapped-2026-opened", &true);
            tx.focus("wrapped", false);
            t3_cloud::refresh(app, tx);
            sync(app, tx);
        }
    });
    app.on::<Connected>(|app, tx, _| sync(app, tx));
    app.on::<Disconnected>(|app, tx, _| sync(app, tx));
    app.on::<server::ServerConfigChanged>(|app, tx, _| sync(app, tx));
    app.on::<server::ServerSettingsChanged>(|app, tx, msg| {
        if open(app)
            && !app.get::<Story>().playing()
            && app.get::<Story>().hosts.get(&msg.environment).is_some_and(|h| h.unread)
        {
            machines::scan(app, tx);
        }
    });
}
fn sync(app: &mut App, tx: &mut Tx) {
    if !open(app) {
        return;
    }
    if !server::any_capability(app, "wrappedHistory") {
        app.close_modal(tx);
        return;
    }
    if app.get::<Story>().playing() {
        return;
    }
    let mut candidates = BTreeMap::new();
    for c in t3_backend::connections(app).filter(|c| c.enabled) {
        if let Some(id) = &c.environment {
            candidates.insert(id.clone(), c.label.clone());
        }
    }
    for (id, label, _) in t3_cloud::connections(app) {
        candidates.insert(Arc::from(id), label.to_owned());
    }
    for id in app.environments.keys() {
        candidates.insert(id.clone(), environment_label(app, id).to_owned());
    }
    let mut hosts = std::mem::take(&mut app.get_mut::<Story>().hosts);
    let generation = app.get::<Story>().generation;
    let serial = app.get::<Story>().revision + 1;
    let mut changed = hosts.keys().any(|id| !candidates.contains_key(id));
    hosts.retain(|id, _| candidates.contains_key(id));
    for (id, label) in candidates {
        let online = app.environments.contains_key(&id);
        let status = if online && server::config(app, &id).is_none() {
            Status::Configuring
        } else if online && !server::capability(app, &id, "wrappedHistory") {
            Status::Outdated
        } else if online
            && ["diagnostics:read", "orchestration:read"]
                .iter()
                .any(|scope| permission(app, &id, scope) == Some(false))
        {
            Status::Denied
        } else {
            Status::Loading
        };
        if let Some(h) = hosts.get_mut(&id)
            && h.online == online
            && (status == h.status
                || status == Status::Loading
                    && matches!(h.status, Status::Ready | Status::Failed | Status::Offline))
        {
            h.label = label;
            continue;
        }
        if status == Status::Loading {
            history::load(app, id.clone(), generation, serial, online)
        }
        hosts.insert(
            id,
            Host { serial, online, label, status, history: None, usage: None, unread: false },
        );
        changed = true;
    }
    let story = app.get_mut::<Story>();
    story.hosts = hosts;
    if !changed {
        return;
    }
    story.since = now_ms();
    story.tried = false;
    rebuild(app, tx)
}
fn rebuild(app: &mut App, tx: &mut Tx) {
    let Some(handle) = app.handle.clone() else { return };
    let s = app.get_mut::<Story>();
    s.revision += 1;
    s.scans.clear();
    let revision = s.revision;
    let generation = s.generation;
    let histories: Vec<_> = s.hosts.values().filter_map(|h| h.history.clone()).collect();
    s.report = None;
    s.building = !histories.is_empty();
    tx.animated();
    if !s.building {
        return;
    }
    let _ = rune::task::spawn("wrapped", move || {
        let histories: Vec<_> = histories.iter().map(Arc::as_ref).collect();
        let result = report::build(&histories, &jiff::tz::TimeZone::system());
        handle.update(move |app: &mut App, tx: &mut Tx| {
            let s = app.get_mut::<Story>();
            if generation != s.generation || revision != s.revision || s.playing() {
                return;
            }
            s.report = result;
            s.building = false;
            machines::scan(app, tx);
            tx.animated();
        });
    });
}
fn connecting(app: &App) -> bool {
    t3_backend::connections(app)
        .any(|c| c.enabled && c.status.phase == t3_backend::Phase::Connecting)
        || t3_cloud::connections(app)
            .iter()
            .any(|(_, _, phase)| matches!(phase, t3_cloud::Phase::Connecting))
}
fn start(app: &mut App, tx: &mut Tx) {
    if connecting(app) {
        return;
    }
    let s = app.get_mut::<Story>();
    if !s.can_start(now_ms()) {
        return;
    }
    s.tried = true;
    let Some(report) = s.report.as_ref() else { return };
    s.machines = machines::summarize(s);
    s.cards = Card::list(report, &s.machines);
    let mut ids = HashSet::new();
    if let Some(t) = &report.longest {
        ids.insert(&t.id);
    }
    if let Some(a) = &report.away {
        ids.extend(a.lanes.iter().flatten().map(|r| &r.id));
    }
    if let Some(w) = &report.workday {
        ids.extend(w.threads.iter().map(|t| &t.0));
    }
    let generation = s.generation;
    if !ids.is_empty() {
        let payload = json!({"threadIds":ids});
        let sources: Vec<_> = s.sources().map(|(id, _)| id.clone()).collect();
        for id in sources {
            app.call(
                &id,
                "orchestration.getThreadTitles",
                payload.clone(),
                move |app, _, reply| {
                    let s = app.get_mut::<Story>();
                    if generation == s.generation
                        && let Ok(v) = reply
                        && let Ok(map) = serde_json::from_value::<HashMap<String, String>>(v)
                    {
                        s.titles.extend(map)
                    }
                },
            );
        }
    }
    step(app, tx, 0)
}
fn step(app: &mut App, tx: &mut Tx, by: isize) {
    let s = app.get_mut::<Story>();
    let mut c = s.clock.get();
    let previous = c.index;
    c.index = if by == 0 { 0 } else { c.index.saturating_add_signed(by).min(s.cards.len() - 1) };
    if previous == c.index && by != 0 {
        return;
    }
    c.elapsed = 0;
    c.last = None;
    c.held = false;
    if by == 0 {
        c.paused = c.reduced
    }
    s.clock.set(c);
    s.hover = None;
    tx.focus("wrapped", false);
}
fn pause(app: &mut App, tx: &mut Tx) {
    let s = app.get::<Story>();
    let mut c = s.clock.get();
    if c.index + 1 == s.cards.len() {
        step(app, tx, 0)
    } else {
        c.paused = !c.paused;
        c.last = None;
        s.clock.set(c);
        tx.focus("wrapped", false);
    }
}
pub fn on_key(app: &mut App, key: &KeyEvent, tx: &mut Tx) -> bool {
    if !open(app)
        || key.mods.cmd
        || key.mods.ctrl
        || key.mods.alt
        || t3_ui::is_open(app, "usage-access")
    {
        return false;
    }
    let s = app.get::<Story>();
    let button = tx.focused().is_some_and(|key| key.starts_with("wrapped-"));
    match &key.key {
        Key::Escape => app.close_modal(tx),
        Key::Enter if !button && !s.playing() && !s.waiting() && s.scans.is_empty() => {
            start(app, tx)
        }
        Key::Right if s.playing() => step(app, tx, 1),
        Key::Left if s.playing() => step(app, tx, -1),
        Key::Text(k) if k == " " && !button && s.playing() => {
            if !tx.key_repeat() {
                pause(app, tx)
            }
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_waits_for_the_last_computer_and_then_its_usage_scan() {
        let mut s = Story { since: 100, ..Story::default() };
        let host = |status| Host {
            serial: 0,
            online: true,
            label: String::new(),
            status,
            history: None,
            usage: None,
            unread: false,
        };
        let mut ready = host(Status::Ready);
        ready.history = Some(Arc::new(
            serde_json::from_value(json!({
                "threads": [], "models": [], "prompts": [], "settled": [], "turns": [], "tasks": []
            }))
            .unwrap(),
        ));
        s.hosts.insert("first".into(), ready);
        s.hosts.insert("second".into(), host(Status::Configuring));
        assert!(!s.can_start(101));
        s.hosts.get_mut("second").unwrap().status = Status::Loading;
        assert!(!s.can_start(5099));
        assert!(s.can_start(5100) && s.waiting());
        s.hosts.get_mut("second").unwrap().status = Status::Ready;
        s.usage_since = 5300;
        s.scans.insert("first".into());
        assert!(!s.can_start(5301));
        s.scans.clear();
        assert!(s.can_start(5302) && !s.waiting());
    }
}
