//! The devices to pick from, and what shows while there are none yet.

use rune::{El, ScrollSpec, col, el, row, text};
use t3_core::{App, ThreadRef, motion};
use t3_prefs::{t, t_in};
use t3_ui::{Button, ButtonSize, Icon, busy_mark, font, icon};

use crate::model::{Device, HostStatus, Platform, ServiceState};
use crate::state::{self, Environment};

pub fn host_label(app: &App, state: &ServiceState, id: &str) -> String {
    state.host(id).map_or_else(|| t(app, "Device host", &[]), |host| host.label.clone())
}

/// `None` once there is a list to show.
pub fn loading(app: &App, thread: &ThreadRef, environment: &Environment) -> Option<El> {
    let state = &environment.state;
    let opening = state::thread(app, thread).and_then(|state| state.opening.as_ref());
    if opening.is_none() && environment.loaded && !state.busy() {
        return None;
    }
    let message = match (&environment.error, opening) {
        (Some(error), _) => error.clone(),
        (None, Some(device)) if device.booted => t(app, "Opening device…", &[]),
        (None, Some(_)) => t(app, "Starting device…", &[]),
        (None, None) if state.host_status == HostStatus::Installing => {
            let detail = state.host_status_detail.clone();
            detail.unwrap_or_else(|| t(app, "Installing device support…", &[]))
        }
        (None, None) => t(app, "Finding devices…", &[]),
    };
    let retry = environment.error.is_some().then(|| {
        let id = thread.environment.clone();
        Button::new(t(app, "Retry", &[]))
            .key("retry-devices")
            .size(ButtonSize::Sm)
            .on_press(move |app, _| state::follow(app, &id))
    });
    let waiting = Waiting {
        name: opening.map_or_else(|| t(app, "Devices", &[]), |device| device.name.clone()),
        about: opening.map(|device| {
            format!("{} · {}", host_label(app, state, &device.host_id), device.version)
        }),
        message,
        video: false,
        failed: environment.error.is_some(),
        action: retry,
    };
    Some(waiting.view(app))
}

/// A device on its way: opened first, then its video.
pub struct Waiting {
    pub name: String,
    pub about: Option<String>,
    pub message: String,
    pub video: bool,
    pub failed: bool,
    pub action: Option<Button>,
}

impl Waiting {
    pub fn view(self, app: &App) -> El {
        let c = &app.colors;
        let small = |line: String| {
            text(line).font(font::SMALL).color(c.text_muted).wrap().align(rune::Align::Center)
        };
        let tile = el()
            .size(48.0, 48.0)
            .radius(12.0)
            .border(1.0, c.border)
            .fill(c.surface)
            .center()
            .child(icon(Icon::Smartphone, 24.0).color(c.text_muted));
        let names = col()
            .items_center()
            .gap(4.0)
            .child(text(self.name).font(font::BODY_MEDIUM).color(c.text_strong).wrap())
            .children(self.about.map(small));
        let message = row()
            .gap(8.0)
            .items_center()
            .children((!self.failed).then(|| busy_mark(app, 12.0)))
            .child(small(self.message).shrink());
        let steps = (!self.failed).then(|| {
            let label =
                if self.video { "Step 2 of 2: connect video" } else { "Step 1 of 2: open device" };
            let bar = |done: bool| {
                let ink = if done { c.text_muted } else { c.border };
                el().grow(1.0).h(4.0).radius(2.0).fill(ink)
            };
            row()
                .w(96.0)
                .gap(4.0)
                .role("img")
                .label(t(app, label, &[]))
                .child(bar(true))
                .child(bar(self.video))
        });
        let content = col()
            .max_w(384.0)
            .shrink()
            .gap(12.0)
            .items_center()
            .child(tile)
            .child(names)
            .child(message)
            .children(self.action.map(|button| button.build(app)))
            .children(steps);
        col()
            .key("device-waiting")
            .w_full()
            .h_full()
            .center()
            .px(24.0)
            .py(40.0)
            .fill(c.canvas)
            .role(if self.failed { "alert" } else { "status" })
            .child(content)
    }
}

pub fn view(app: &App, thread: &ThreadRef, environment: &Environment) -> El {
    let c = &app.colors;
    let state = &environment.state;
    let groups = Platform::ALL.map(|platform| (platform, state.devices_on(platform)));
    let empty = state.devices.is_empty();
    let mut content = col().w_full().max_w(576.0).gap(24.0);
    if empty {
        content = content.items_center().children(nothing(app, state));
    } else if state.ready() {
        let groups = groups.iter().filter(|(_, devices)| !devices.is_empty());
        content =
            content
                .children(groups.map(|(platform, devices)| {
                    group(app, thread, environment, *platform, devices)
                }));
    }
    let offers_no_android = state.hosts.iter().any(|host| {
        host.platforms.iter().any(|it| it.platform == Platform::Android && !it.available)
    });
    if state.ready()
        && !state.android_uncertain()
        && state.devices_on(Platform::Android).is_empty()
        && !offers_no_android
    {
        let line = "No Android virtual devices found. Create one in Android Studio's Device Manager, then refresh.";
        let line = text(t(app, line, &[])).font(font::SMALL).color(c.text_muted).wrap();
        content = content.child(line.max_w(384.0));
    }
    let content = content.child(actions(app, thread, environment));
    let room = col().w_full().px(20.0).py(32.0).items_center().child(content);
    let list = col().key("device-list").min_h(0.0).scroll(ScrollSpec::default());
    if empty { list.center().child(room) } else { list.child(room) }
}

fn nothing(app: &App, state: &ServiceState) -> [El; 2] {
    let c = &app.colors;
    let why = match (state.host_status, &state.host_status_detail) {
        (HostStatus::Failed, Some(detail)) => detail.clone(),
        (HostStatus::Failed, None) => t(app, "The device hub failed to start.", &[]),
        _ => t(app, "No simulators or emulators were found on this environment.", &[]),
    };
    let why = text(why).font(font::BODY).color(c.text_muted).wrap().align(rune::Align::Center);
    [
        icon(Icon::Smartphone, 24.0).color(c.text_faint),
        col().key("why").max_w(384.0).max_h(128.0).scroll(ScrollSpec::default()).child(why),
    ]
}

fn group(
    app: &App,
    thread: &ThreadRef,
    environment: &Environment,
    platform: Platform,
    devices: &[&Device],
) -> El {
    let c = &app.colors;
    let title = match (platform, devices.iter().any(|device| device.physical)) {
        (Platform::Ios, false) => "iOS Simulators",
        (Platform::Android, false) => "Android Emulators",
        (Platform::Ios, true) => "iOS Devices",
        (Platform::Android, true) => "Android Devices",
    };
    let title = row()
        .gap(8.0)
        .items_center()
        .child(icon(Icon::Smartphone, 16.0).color(c.text_muted))
        .child(text(t(app, title, &[])).font(font::BODY_MEDIUM).color(c.text_muted));
    let mut card = t3_ui::card(app).w_full().role("list");
    for (index, device) in devices.iter().enumerate() {
        if index > 0 {
            card = card.child(t3_ui::separator(app));
        }
        card = card.child(entry(app, thread, environment, device));
    }
    col().key(format!("devices-{}", platform.wire())).w_full().gap(12.0).child(title).child(card)
}

fn entry(app: &App, thread: &ThreadRef, environment: &Environment, device: &Device) -> El {
    let c = &app.colors;
    let key = format!("{}-{}", device.host_id, device.id);
    let name = device.name.as_str();
    let stopping = environment.stopping.contains(&device.key());
    let host = host_label(app, &environment.state, &device.host_id);
    let mut about = format!("{host} · {}", device.version);
    if device.physical {
        about += " · ";
        about += &t_in(app, "physical device, not a simulator", "Physical", &[]);
    }
    let status = if device.booted { "Running" } else { "Stopped" };
    about = format!("{about} · {}", t_in(app, "device state", status, &[]));
    let words = col()
        .grow(1.0)
        .w(0.0)
        .child(text(name).font(font::BODY_MEDIUM).color(c.text_strong).truncate())
        .child(text(about).font(font::SMALL).color(c.text_muted).truncate());
    let stop = device.stoppable().then(|| {
        let (id, stopped) = (thread.environment.clone(), device.clone());
        Button::icon(
            if stopping { Icon::LoaderCircle } else { Icon::Square },
            t!(app, "Stop {name}", name = name),
        )
        .key(format!("stop-{key}"))
        .kind(t3_ui::ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .tooltip(t_in(app, "verb, powers off a running device", "Stop", &[]))
        .disabled(stopping)
        .on_press(move |app, _| state::stop(app, &id, vec![stopped.clone()]))
        .build(app)
    });
    let (label, context, says, mark) = if device.booted {
        ("Open", "verb, opens a running device", "Open {name}", Icon::ArrowUpRight)
    } else {
        ("Start", "verb, boots a device", "Start {name}", Icon::Play)
    };
    let (of, opened) = (thread.clone(), device.clone());
    let open = Button::new(t_in(app, context, label, &[]))
        .key(format!("open-{key}"))
        .size(ButtonSize::Sm)
        .lead(mark)
        .disabled(stopping)
        .on_press(move |app, tx| {
            state::open(app, &of, opened.clone());
            tx.animated();
        })
        .build(app)
        .label(t!(app, says, name = name));
    let tile = el()
        .size(32.0, 32.0)
        .radius(6.0)
        .border(1.0, c.border)
        .center()
        .child(icon(Icon::Smartphone, 16.0).color(c.text_muted));
    row()
        .key(key)
        .w_full()
        .padding(12.0)
        .gap(12.0)
        .items_center()
        .role("listitem")
        .transition(motion::rise())
        .child(tile)
        .child(words)
        .children(stop)
        .child(open)
}

fn actions(app: &App, thread: &ThreadRef, environment: &Environment) -> El {
    let id = thread.environment.clone();
    let refresh = Button::new(t(app, "Refresh devices", &[]))
        .key("refresh-devices")
        .size(ButtonSize::Sm)
        .on_press(move |app, _| state::refresh(app, &id));
    let running: Vec<Device> =
        environment.state.devices.iter().filter(|device| device.stoppable()).cloned().collect();
    let all_stopping = running.iter().all(|device| environment.stopping.contains(&device.key()));
    let id = thread.environment.clone();
    let stop_all = (!running.is_empty()).then(|| {
        Button::new(t(app, "Stop all devices", &[]))
            .key("stop-all-devices")
            .size(ButtonSize::Sm)
            .disabled(all_stopping)
            .on_press(move |app, _| state::stop(app, &id, running.clone()))
            .build(app)
    });
    row().gap(8.0).flex_wrap().child(refresh.build(app)).children(stop_all)
}
