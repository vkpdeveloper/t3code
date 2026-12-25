//! Where devices come from: one row per machine or service, with how it stands on each server.

use rune::{El, Tx, col, row, text};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::{server, t, t_in};
use t3_settings_general::scope;
use t3_ui::{
    Brand, Button, ButtonKind, ButtonSize, Icon, MenuItem, Placement, Popover, SettingsSection,
    Toast, brand, font, hover_card, icon, menu, outline_badge, text_button, toast,
};

use super::model::{self, Availability, Eas, Group, Platform, Simlock, Ssh, State, Status};
use super::{Batch, answered, devices, devices_mut, expo, list, note, retry, simlock, ssh, state};
use crate::pages::scoped::Scoped;
use crate::pages::words;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tone {
    Pending,
    Warning,
    Error,
}

type Run = Box<dyn Fn(&mut App, &mut Tx)>;

/// Something in progress or in need of a fix. A source that works has none.
struct Trouble {
    tone: Tone,
    label: String,
    detail: Option<String>,
    fix: Option<(String, Run)>,
}

struct Place {
    environment: EnvironmentId,
    name: String,
    added: bool,
    trouble: Option<Trouble>,
    /// `None` until the server reached the source.
    platforms: Option<Vec<Availability>>,
}

struct Source {
    key: String,
    title: String,
    kind: Option<&'static str>,
    about: String,
    places: Vec<Place>,
    /// The same machine or account from every server, so its platforms are too.
    shared: bool,
    actions: Option<El>,
}

pub fn section(app: &App, scoped: &Scoped) -> El {
    let first = super::first(app, scoped);
    let first = first.as_ref().and_then(|id| state(app, id));
    let expo = first.is_some_and(|state| state.supports_eas_hosts);
    let pools = first.is_some_and(|state| state.supports_simlock_hosts);
    let mut section =
        SettingsSection::new(t(app, "Device sources", &[])).action(add(app, scoped, expo, pools));
    if scoped.in_project() {
        let words = "Environment-wide setting. Select All projects to change it.";
        section = section.row(note(app, words).px(16.0).py(10.0));
    }
    let members = scoped.environments();
    section = section.row(source(app, local(app, &members)));
    for group in groups(app, &members) {
        section = section.row(source(app, machine(app, scoped, &members, group)));
    }
    if expo {
        for host in distinct::<Eas>(app, &members) {
            section = section.row(source(app, cloud(app, scoped, &members, host)));
        }
    }
    if pools {
        for host in distinct::<Simlock>(app, &members) {
            section = section.row(source(app, pool(app, scoped, &members, host)));
        }
    }
    section.build(app).key("device-sources")
}

/// A list of hosts in a server's settings.
pub trait Kept: model::Listed {
    const WIRE: &'static str;
    fn saved<'a>(app: &'a App, environment: &str) -> &'a [Value];
}

macro_rules! kept {
    ($kind:ty, $field:ident, $wire:literal) => {
        impl Kept for $kind {
            const WIRE: &'static str = $wire;
            fn saved<'a>(app: &'a App, environment: &str) -> &'a [Value] {
                &server::settings(app, environment).$field
            }
        }
    };
}
kept!(Ssh, device_hosts, "deviceHosts");
kept!(Eas, eas_device_hosts, "easDeviceHosts");
kept!(Simlock, simlock_device_hosts, "simlockDeviceHosts");

pub fn hosts<T: Kept>(app: &App, environment: &str) -> Vec<T> {
    model::read(T::saved(app, environment))
}

/// Every host the servers list, each once.
fn distinct<T: Kept>(app: &App, members: &[EnvironmentId]) -> Vec<T> {
    let mut found: Vec<T> = Vec::new();
    for host in members.iter().flat_map(|id| hosts::<T>(app, id)) {
        if !found.iter().any(|other| other.id() == host.id()) {
            found.push(host);
        }
    }
    found
}

fn is_grouped(app: &App, members: &[EnvironmentId]) -> Option<Vec<Group>> {
    let lists: Vec<_> = members.iter().map(|id| (id.clone(), hosts::<Ssh>(app, id))).collect();
    model::group(&lists)
}

fn groups(app: &App, members: &[EnvironmentId]) -> Vec<Group> {
    is_grouped(app, members).unwrap_or_else(|| {
        let alone = |id: &EnvironmentId| {
            let id = id.clone();
            hosts::<Ssh>(app, &id)
                .into_iter()
                .map(move |host| Group { members: vec![(id.clone(), host.clone())], host })
        };
        members.iter().flat_map(alone).collect()
    })
}

/// Saves each server's list. The editor closes once every server has it.
pub fn write<T: Kept>(
    app: &mut App,
    tx: &mut Tx,
    lists: Vec<(EnvironmentId, Vec<T>)>,
    failed_title: &'static str,
) {
    if lists.is_empty() || devices(app).batch.is_some() {
        return;
    }
    devices_mut(app).batch = Some(Batch { waiting: lists.len(), failed: Vec::new() });
    tx.animated();
    for (environment, hosts) in lists {
        let name = scope::environment_label(app, &environment);
        let mut patch = serde_json::Map::new();
        patch.insert(T::WIRE.into(), json!(hosts));
        let payload = json!({"patch": patch});
        app.call(&environment, "server.updateSettings", payload, move |app, tx, result| {
            let error = result.err().map(|error| format!("{name}: {}", words::why(app, &error)));
            let Some(failed) = answered(app, error) else { return };
            if failed.is_empty() {
                super::devices_mut(app).editing = None;
                for dialog in [ssh::DIALOG, expo::DIALOG, simlock::DIALOG] {
                    t3_ui::close(app, tx, dialog);
                }
            } else {
                let title = t(app, failed_title, &[]);
                toast(app, tx, Toast::error(title).description(failed.join("\n")));
            }
            tx.animated();
        });
    }
}

fn is_locked(app: &App, scoped: &Scoped) -> bool {
    scoped.in_project() || devices(app).batch.is_some() || scoped.targets.is_empty()
}

/// Servers whose organization does not manage the pools itself.
pub fn open_to_pools(app: &App, members: &[EnvironmentId]) -> Vec<EnvironmentId> {
    let locked = |id: &EnvironmentId| {
        let policy = server::config(app, id).and_then(|config| config.get("managedPolicy"));
        let paths = policy.and_then(|policy| policy["lockedSettings"].as_array());
        let covers = |path: &Value| path.as_str() == Some("simlockDeviceHosts");
        paths.is_some_and(|paths| paths.iter().any(covers))
    };
    members.iter().filter(|id| !locked(id)).cloned().collect()
}

fn add(app: &App, scoped: &Scoped, expo: bool, pools: bool) -> El {
    let trigger = Button::new(t(app, "Add source", &[]))
        .key("device-source-add")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .lead(Icon::Plus)
        .trail(Icon::ChevronDown)
        .disabled(is_locked(app, scoped))
        .build(app);
    let pools = pools && !open_to_pools(app, &scoped.environments()).is_empty();
    menu(app, "device-source-menu", trigger, |menu| {
        let machine = MenuItem::new(t(app, "Machine over SSH", &[]));
        menu.placement(Placement::BottomEnd)
            .item(machine.on_select(|app, tx| ssh::open(app, tx, None, None)))
            .maybe(expo.then(|| {
                let item = MenuItem::new(t(app, "Expo Simulators", &[]));
                item.on_select(|app, tx| {
                    if let Some(at) = super::first(app, &Scoped::new(app)) {
                        expo::open(app, tx, at, None);
                    }
                })
            }))
            .maybe(pools.then(|| {
                let item = MenuItem::new(t(app, "Simlock pool", &[]));
                item.on_select(|app, tx| simlock::open(app, tx, None))
            }))
    })
}

/// What a host is doing on one server when it is not simply working.
fn trouble(app: &App, state: Option<&State>, host: &str) -> Option<Trouble> {
    let plain =
        |tone, label, detail: Option<String>| Some(Trouble { tone, label, detail, fix: None });
    let Some(state) = state else {
        return plain(Tone::Pending, t(app, "Loading", &[]), None);
    };
    let now = state.host_statuses.get(host)?;
    let detail = now.detail.clone();
    match now.status {
        Status::Ready => {
            let words = match now.incomplete()[..] {
                [] => return None,
                [Platform::Ios] => "iOS list may be incomplete",
                [Platform::Android] => "Android list may be incomplete",
                _ => "Device list may be incomplete",
            };
            plain(Tone::Warning, t(app, words, &[]), detail)
        }
        Status::Installing | Status::Starting => {
            plain(Tone::Pending, t(app, "Starting", &[]), detail)
        }
        Status::Failed => {
            plain(Tone::Error, t_in(app, "device host status", "Failed", &[]), detail)
        }
        Status::Disabled | Status::Idle => None,
    }
}

/// A row's part for each server that offers devices. `held` gives the host's id on it.
fn places(
    app: &App,
    members: &[EnvironmentId],
    held: impl Fn(&EnvironmentId) -> Option<String>,
) -> Vec<Place> {
    // Servers with devices off are left out: the switch above already says so.
    let on = |id: &&EnvironmentId| server::settings(app, id).enable_device_support;
    let place = |id: &EnvironmentId| {
        let state = state(app, id);
        let host = held(id);
        let known = host.as_ref().and_then(|host| state?.host(host));
        Place {
            environment: id.clone(),
            name: scope::environment_label(app, id),
            added: host.is_some(),
            trouble: host.as_ref().and_then(|host| trouble(app, state, host)),
            platforms: known.map(|host| host.platforms.clone()),
        }
    };
    members.iter().filter(on).map(place).collect()
}

fn local(app: &App, members: &[EnvironmentId]) -> Source {
    let own = |id: &EnvironmentId| {
        let local = state(app, id).and_then(State::local);
        Some(local.map_or(String::new(), |host| host.id.clone()))
    };
    let mut places = places(app, members, own);
    for place in &mut places {
        let to = place.environment.clone();
        if let Some(trouble) = place.trouble.as_mut().filter(|it| it.tone == Tone::Error) {
            let again: Run = Box::new(move |app, _| list(app, &to, json!({}), |_, _| {}));
            trouble.fix = Some((t(app, "Refresh", &[]), again));
        }
    }
    let about = if members.len() > 1 {
        "Simulators and emulators installed on each environment's own machine."
    } else {
        "Simulators and emulators installed on this environment's machine."
    };
    Source {
        key: "local".into(),
        title: t(app, "Local simulators", &[]),
        kind: None,
        about: t(app, about, &[]),
        places,
        shared: false,
        actions: None,
    }
}

fn machine(app: &App, scoped: &Scoped, members: &[EnvironmentId], group: Group) -> Source {
    let id_on = |environment: &EnvironmentId| {
        let held = group.members.iter().find(|(id, _)| id == environment);
        held.map(|(_, host)| host.id.clone())
    };
    let testing = ssh::is_testing(app, &group.host);
    let mut places = places(app, members, id_on);
    for place in places.iter_mut().filter(|place| place.added) {
        if testing {
            place.trouble = Some(Trouble {
                tone: Tone::Pending,
                label: t(app, "Testing connection", &[]),
                detail: None,
                fix: None,
            });
            continue;
        }
        let can = state(app, &place.environment).is_some_and(|state| state.supports_host_retry);
        let (to, host) = (place.environment.clone(), id_on(&place.environment));
        if let Some(trouble) = place.trouble.as_mut().filter(|it| can && it.tone == Tone::Error) {
            trouble.label = t(app, "Can't connect", &[]);
            let again: Run =
                Box::new(move |app, _| retry(app, &to, host.clone().unwrap_or_default()));
            trouble.fix = Some((t(app, "Retry", &[]), again));
        }
    }
    let holders: Vec<EnvironmentId> = group.members.iter().map(|(id, _)| id.clone()).collect();
    // A machine the servers disagree about is changed only where it was found.
    let only = is_grouped(app, members).is_none().then(|| holders.clone());
    let key = format!("ssh:{}:{}", group.host.id, holders.join(","));
    let (edited, removed, tested) = (group.host.clone(), group.host.clone(), group.host.clone());
    let test = MenuItem::new(t(app, "Test connection", &[]))
        .disabled(testing)
        .on_select(move |app, tx| ssh::test(app, tx, &tested, true));
    let actions = actions(
        app,
        scoped,
        &key,
        Some(test),
        move |app, tx| ssh::open(app, tx, Some(edited.clone()), only.clone()),
        move |app, tx| ssh::remove(app, tx, &removed, &holders),
    );
    Source {
        key,
        title: group.host.label.clone(),
        kind: Some("SSH"),
        about: group.host.target.clone(),
        places,
        shared: true,
        actions: Some(actions),
    }
}

fn holder<T: Kept>(app: &App, id: &str) -> impl Fn(&EnvironmentId) -> Option<String> {
    move |environment| {
        hosts::<T>(app, environment).iter().any(|host| host.id() == id).then(|| id.to_owned())
    }
}

fn cloud(app: &App, scoped: &Scoped, members: &[EnvironmentId], host: Eas) -> Source {
    let limits = [
        ("sessions", host.max_concurrent_sessions.into()),
        ("maxMinutes", host.max_session_minutes.into()),
        ("idleMinutes", host.idle_minutes.into()),
    ];
    let about = "Up to {sessions, plural, one {{sessions} session} other {{sessions} sessions}} at once, each stopped after {maxMinutes} min or {idleMinutes} idle min";
    let key = format!("eas:{}", host.id);
    let is_on = holder::<Eas>(app, &host.id);
    let holders: Vec<_> = members.iter().filter(|id| is_on(id).is_some()).cloned().collect();
    // Checks the account on a server that has the host.
    let shown = super::first(app, scoped).filter(|id| holders.contains(id));
    let at = shown.or_else(|| holders.first().cloned());
    let (edited, removed) = (host.clone(), host.id.clone());
    let edit = move |app: &mut App, tx: &mut Tx| {
        if let Some(at) = at.clone() {
            expo::open(app, tx, at, Some(edited.clone()));
        }
    };
    let remove = move |app: &mut App, tx: &mut Tx| {
        remove::<Eas>(app, tx, &removed, "Expo host not removed everywhere");
    };
    Source {
        title: host.label.clone(),
        kind: Some("Expo"),
        about: t(app, about, &limits),
        places: places(app, members, &is_on),
        shared: true,
        actions: Some(actions(app, scoped, &key, None, edit, remove)),
        key,
    }
}

fn pool(app: &App, scoped: &Scoped, members: &[EnvironmentId], host: Simlock) -> Source {
    let limits = [("count", host.max_leases.into()), ("minutes", host.max_lease_minutes.into())];
    let limits = t(
        app,
        "{count, plural, one {Up to {count} device at once, each released after {minutes} min} other {Up to {count} devices at once, each released after {minutes} min}}",
        &limits,
    );
    let gateway = host.gateway_url.split_once("://").map_or(&*host.gateway_url, |(_, at)| at);
    let key = format!("simlock:{}", host.id);
    let is_on = holder::<Simlock>(app, &host.id);
    let editable = open_to_pools(app, members).iter().any(|id| is_on(id).is_some());
    let (edited, removed) = (host.clone(), host.id.clone());
    let actions = editable.then(|| {
        let edit = move |app: &mut App, tx: &mut Tx| simlock::open(app, tx, Some(edited.clone()));
        let remove = move |app: &mut App, tx: &mut Tx| {
            remove::<Simlock>(app, tx, &removed, "Simlock host not removed everywhere");
        };
        actions(app, scoped, &key, None, edit, remove)
    });
    Source {
        title: host.label.clone(),
        kind: Some("Simlock"),
        about: format!("{gateway} \u{b7} {limits}"),
        places: places(app, members, &is_on),
        shared: true,
        actions,
        key,
    }
}

fn remove<T: Kept>(app: &mut App, tx: &mut Tx, id: &str, failed: &'static str) {
    let mut members = Scoped::new(app).environments();
    if T::WIRE == Simlock::WIRE {
        members = open_to_pools(app, &members);
    }
    let lists = members.into_iter().filter_map(|environment| {
        let before = hosts::<T>(app, &environment);
        let count = before.len();
        let after = model::without(before, id);
        (after.len() < count).then_some((environment, after))
    });
    let lists = lists.collect();
    write(app, tx, lists, failed);
}

fn actions(
    app: &App,
    scoped: &Scoped,
    key: &str,
    extra: Option<MenuItem>,
    edit: impl Fn(&mut App, &mut Tx) + 'static,
    remove: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    let off = is_locked(app, scoped);
    let edit = Button::new(t(app, "Edit", &[]))
        .key(format!("{key}-edit"))
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .disabled(off)
        .on_press(edit);
    let more = Button::icon(Icon::Ellipsis, t(app, "More", &[]))
        .key(format!("{key}-more"))
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .disabled(off)
        .build(app);
    let more = menu(app, &format!("{key}-menu"), more, |menu| {
        let removes = t_in(app, "verb, removes a device source", "Remove", &[]);
        menu.placement(Placement::BottomEnd)
            .maybe(extra)
            .item(MenuItem::new(removes).danger().on_select(remove))
    });
    row().gap(4.0).items_center().child(edit.build(app)).child(more)
}

fn source(app: &App, source: Source) -> El {
    let c = &app.colors;
    let several = source.places.len() > 1;
    let title = row()
        .gap(8.0)
        .items_center()
        .child(text(source.title.clone()).font(font::BODY_MEDIUM).color(c.text).truncate().shrink())
        .children(source.kind.map(|kind| outline_badge(app, kind)));
    let small = |words: String| text(words).font(font::SMALL).color(c.text_muted).wrap();
    let mut said = col().grow(1.0).w(0.0).gap(2.0).child(title).child(small(source.about.clone()));
    let platforms = platforms(app, &source);
    let mut waiting = None;
    for place in source.places {
        let Some(trouble) = place.trouble else { continue };
        if trouble.tone == Tone::Pending {
            waiting.get_or_insert(trouble.label);
            continue;
        }
        let key = format!("{}-{}", source.key, place.environment);
        let (tone, detail) = (trouble.tone, trouble.detail);
        let ink = if tone == Tone::Error { c.error } else { c.attention };
        let in_full = detail.clone().filter(|_| tone == Tone::Error && !several);
        let folded = detail.filter(|_| in_full.is_none());
        let words = in_full.unwrap_or(trouble.label);
        let words = if several { format!("{}: {words}", place.name) } else { words };
        let details = folded.map(|detail| {
            let key = format!("{key}-details");
            let open = key.clone();
            let label = t(app, "Details", &[]);
            let show = text_button(app, format!("{key}-open"), label.clone(), move |app, tx| {
                t3_ui::toggle(app, tx, &open);
            });
            Popover::new(key)
                .label(label)
                .width(384.0)
                .build(app, show, || small(detail).w_full().selectable(true))
        });
        let fix = trouble.fix.map(|(label, run)| {
            text_button(app, format!("{key}-fix"), label, move |app, tx| run(app, tx))
        });
        said = said.child(
            row()
                .gap(8.0)
                .items_center()
                .flex_wrap()
                .role("status")
                .child(text(words).font(font::SMALL).color(ink).wrap().shrink())
                .children(details)
                .children(fix),
        );
    }
    let side = match waiting {
        Some(words) => row()
            .gap(6.0)
            .items_center()
            .role("status")
            .child(icon(Icon::Ellipsis, 14.0).color(c.text_faint))
            .child(text(words).font(font::SMALL).color(c.text_faint)),
        None => platforms,
    };
    row()
        .key(source.key)
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(16.0)
        .items_center()
        .child(said)
        .child(side)
        .children(source.actions)
}

fn platforms(app: &App, source: &Source) -> El {
    let marks = Platform::ALL.into_iter().filter_map(|platform| {
        let answer = |place: &Place| {
            let all = place.platforms.as_ref()?;
            all.iter().find(|it| it.platform == platform).cloned()
        };
        let known: Vec<(&Place, Option<Availability>)> = source
            .places
            .iter()
            .filter(|place| place.added && place.platforms.is_some())
            .map(|place| (place, answer(place)))
            .collect();
        let any = known.iter().any(|(_, answer)| answer.is_some());
        any.then(|| mark(app, source, platform, &known))
    });
    row().gap(8.0).items_center().children(marks)
}

fn mark(
    app: &App,
    source: &Source,
    platform: Platform,
    known: &[(&Place, Option<Availability>)],
) -> El {
    let c = &app.colors;
    let is_there = |answer: &Option<Availability>| answer.as_ref().is_some_and(|it| it.available);
    let there = known.iter().filter(|(_, answer)| is_there(answer)).count();
    let words = match there {
        0 => "{platform} not available",
        some if some < known.len() => "{platform} available on some",
        _ => "{platform} available",
    };
    let words = t(app, words, &[("platform", platform.label().into())]);
    let logo = match platform {
        Platform::Ios => Brand::Apple,
        Platform::Android => Brand::Android,
    };
    let solid = if there == 0 { 0.35 } else { 1.0 };
    let key = format!("{}-{}", source.key, platform.label());
    let trigger = row()
        .size(20.0, 20.0)
        .center()
        .radius(4.0)
        .focusable(true)
        .focus_ring(1.5, 0.0, c.focus)
        .role("img")
        .label(format!("{}: {words}", source.title))
        .child(brand(app, logo, 14.0).opacity(solid));
    hover_card(app, &key, trigger, Placement::Top, || {
        let small = |words: String| text(words).font(font::SMALL).color(c.text_muted).wrap();
        let mut card = col().w(256.0).padding(12.0).gap(6.0);
        card = card.child(text(words).font(font::BODY_MEDIUM).color(c.text));
        let said = |answer: &Option<Availability>, there: bool| {
            let reason = answer.as_ref().and_then(|it| it.reason.clone());
            if there {
                t_in(app, "device platform status", "Available", &[])
            } else {
                reason.unwrap_or_else(|| t(app, "Not available", &[]))
            }
        };
        if source.places.len() < 2 {
            let reason = known.first().and_then(|(_, answer)| answer.as_ref()?.reason.clone());
            let fallback = || (!source.shared).then(|| t(app, "Not set up on this machine.", &[]));
            let why = (there == 0).then(|| reason.or_else(fallback)).flatten();
            return card.children(why.map(small));
        }
        for (place, answer) in known {
            let name = text(place.name.clone()).font(font::SMALL).color(c.text).wrap();
            card = card.child(
                col().w_full().gap(1.0).child(name).child(small(said(answer, is_there(answer)))),
            );
        }
        let missing = source.places.iter().filter(|place| source.shared && !place.added);
        card.children(missing.map(|place| {
            let name = text(place.name.clone()).font(font::SMALL).color(c.text).wrap();
            col().w_full().gap(1.0).child(name).child(small(t(app, "Not added", &[])))
        }))
    })
}
