//! Turning devices on for an environment, in three steps.

use rune::{El, col, el, row, text};
use serde_json::json;
use t3_core::{App, EnvironmentId, motion};
use t3_prefs::t;
use t3_ui::{Button, ButtonSize, Dialog, Icon, Toggle, busy_mark, font, icon};

use crate::model::{HostKind, HostStatus, Platform};
use crate::notices;
use crate::state::{self, Environment, SETUP, SetupWork};

pub fn dialog(app: &App, id: &EnvironmentId, environment: &Environment) {
    let title = t(app, "Set up devices", &[]);
    let about = "Review what runs on this environment before using simulators and emulators.";
    let dialog = Dialog::new(SETUP, title).description(t(app, about, &[])).width(576.0);
    dialog.build(app, |dialog| Setup { app, id, environment }.fill(dialog));
}

struct Setup<'a> {
    app: &'a App,
    id: &'a EnvironmentId,
    environment: &'a Environment,
}

impl Setup<'_> {
    fn enabled(&self) -> bool {
        self.environment.state.host_status != HostStatus::Disabled
    }

    fn working(&self) -> bool {
        self.environment.setup_work.is_some()
    }

    fn locked(&self) -> bool {
        self.working() || self.environment.state.busy()
    }

    fn go(&self, step: usize) -> impl Fn(&mut App, &mut rune::Tx) + 'static {
        let id = self.id.clone();
        move |app, tx| {
            state::environment_mut(app, &id).setup_step = step;
            tx.animated();
        }
    }

    fn fill(self, mut dialog: Dialog) -> Dialog {
        let app = self.app;
        let state = &self.environment.state;
        let step = self.environment.setup_step;
        dialog = dialog.child(self.steps());
        let updates = notices::host_updates(app, self.id, self.environment);
        if !updates.is_empty() {
            dialog = dialog.child(col().w_full().children(updates));
        }
        let no_local_platform = state.hosts.iter().any(|host| {
            host.kind == HostKind::Local && !host.platforms.iter().any(|it| it.available)
        });
        if step == 0 {
            dialog = dialog.child(self.hub());
        }
        if step == 1 || (step == 0 && self.enabled() && no_local_platform) {
            dialog = dialog.child(self.support());
        }
        if step == 2 {
            dialog = dialog.child(self.agents());
        }
        if let (HostStatus::Failed, Some(detail)) = (state.host_status, &state.host_status_detail) {
            let line = text(detail.clone()).font(font::SMALL).color(app.colors.error).wrap();
            dialog = dialog.child(line.role("alert"));
        }
        dialog = if step == 0 {
            dialog.cancel(t(app, "Cancel", &[]))
        } else {
            dialog.action(
                Button::new(t(app, "Back", &[]))
                    .key("setup-back")
                    .disabled(self.locked())
                    .on_press(self.go(step - 1)),
            )
        };
        let next = if step < 2 {
            Button::new(t(app, "Continue", &[])).key("setup-continue").on_press(self.go(step + 1))
        } else {
            let saving = self.environment.setup_work == Some(SetupWork::Complete);
            let id = self.id.clone();
            Button::new(t(app, if saving { "Saving…" } else { "Done" }, &[]))
                .key("setup-done")
                .on_press(move |app, _| {
                    let done = json!({ "onboardingCompleted": true });
                    state::configure(app, &id, SetupWork::Complete, done);
                })
        };
        dialog.action(next.primary().disabled(!state.ready() || self.working()))
    }

    fn steps(&self) -> El {
        let c = &self.app.colors;
        let current = self.environment.setup_step;
        let names = ["Device hub", "Simulators", "Agent access"];
        let step = |(index, name): (usize, &str)| {
            let name = t(self.app, name, &[]);
            let (done, here) = (index < current, index == current);
            let mark = if done {
                icon(Icon::Check, 12.0).color(c.text_strong)
            } else {
                let ink = if here { c.focus } else { c.text_muted };
                text((index + 1).to_string()).font(font::TINY_MEDIUM).color(ink)
            };
            let disc = el().size(20.0, 20.0).radius(10.0).center().child(mark);
            let disc = if done {
                disc.fill(c.accent)
            } else {
                disc.border(1.0, if here { c.accent } else { c.border })
            };
            let ink = if here { c.text_strong } else { c.text_muted };
            let mut el = row()
                .key(format!("setup-step-{index}"))
                .grow(1.0)
                .w(0.0)
                .px(10.0)
                .py(8.0)
                .gap(8.0)
                .items_center()
                .radius(8.0)
                .label(t!(
                    self.app,
                    "{step}, step {number}",
                    step = name.as_str(),
                    number = index + 1
                ))
                .focus_ring(1.5, -1.5, c.focus);
            if here {
                el = el.child(t3_ui::motion::selection(self.app, "device-setup", 8.0));
            }
            el = el.child(disc.key("mark")).child(
                text(name).key("name").font(font::ROW_MEDIUM).color(ink).truncate().shrink(),
            );
            if index > current || self.locked() {
                return el;
            }
            el.role("button")
                .focusable(true)
                .press_on_return()
                .hover_fill(c.hover())
                .on_press(self.go(index))
        };
        row()
            .w_full()
            .padding(4.0)
            .gap(4.0)
            .radius(12.0)
            .fill(c.surface)
            .children(names.into_iter().enumerate().map(step))
    }

    fn section(&self, key: &str, title: &str) -> El {
        let title = text(t(self.app, title, &[]));
        col()
            .key(key.to_owned())
            .w_full()
            .gap(12.0)
            .transition(motion::rise())
            .child(title.font(font::BODY_MEDIUM).color(self.app.colors.text_strong).wrap())
    }

    fn choice(&self, about: &str, toggle: Toggle) -> El {
        let about = text(t(self.app, about, &[])).font(font::BODY);
        row()
            .w_full()
            .gap(16.0)
            .items_start()
            .child(about.color(self.app.colors.text_muted).wrap().grow(1.0).w(0.0))
            .child(toggle.hide_label().switch(self.app))
    }

    fn status(&self, line: &str, working: bool) -> El {
        let c = &self.app.colors;
        let mark = if working {
            busy_mark(self.app, 12.0)
        } else {
            icon(Icon::Check, 12.0).color(c.success)
        };
        let line = text(t(self.app, line, &[])).font(font::SMALL).color(c.text_muted).wrap();
        row().gap(8.0).items_center().role("status").child(mark).child(line.shrink())
    }

    fn hub(&self) -> El {
        let (state, id) = (&self.environment.state, self.id.clone());
        let toggle =
            Toggle::new("enable-device-hub", t(self.app, "Enable device hub", &[]), self.enabled())
                .disabled(self.locked())
                .on_change(move |app, on, _| {
                    let change = if on {
                        json!({ "enabled": true })
                    } else {
                        json!({ "enabled": false, "agentAccessEnabled": false })
                    };
                    state::configure(app, &id, SetupWork::Hub, change);
                });
        let work = self.environment.setup_work;
        let working =
            work == Some(SetupWork::Hub) || (state.busy() && work != Some(SetupWork::Agent));
        let status = match state.host_status {
            HostStatus::Installing if working => Some("Installing device hub…"),
            HostStatus::Starting if working => Some("Starting device hub…"),
            _ if working => Some("Updating device hub…"),
            _ => state.ready().then_some("Device hub is ready."),
        };
        let about = "Enable this environment to open simulators and emulators, whether they run here or on a remote device host.";
        self.section("setup-hub", "Enable the device hub")
            .child(self.choice(about, toggle))
            .children(status.map(|line| self.status(line, working)))
    }

    fn support(&self) -> El {
        let c = &self.app.colors;
        let state = &self.environment.state;
        let small = |line: String| text(line).font(font::SMALL).color(c.text_muted).wrap();
        let platform = |platform: Platform| {
            let (ready, message) = state.platform_setup(self.app, platform);
            let mark = if ready {
                icon(Icon::Check, 16.0).color(c.success)
            } else {
                icon(Icon::CircleAlert, 16.0).color(c.text_muted)
            };
            let name = text(platform.name()).font(font::BODY_MEDIUM).color(c.text_strong);
            row()
                .w_full()
                .px(12.0)
                .py(8.0)
                .gap(8.0)
                .items_start()
                .radius(8.0)
                .fill(c.raised)
                .child(el().pt(2.0).child(mark))
                .child(col().grow(1.0).w(0.0).gap(2.0).child(name).child(small(message)))
        };
        let found = state.diagnostics();
        let found = found.iter().map(|it| small(format!("{}: {}", it.label, it.detail)));
        let checking = self.environment.setup_work == Some(SetupWork::Check);
        let id = self.id.clone();
        let check =
            Button::new(t(self.app, if checking { "Checking…" } else { "Check again" }, &[]))
                .key("check-device-support")
                .size(ButtonSize::Compact)
                .disabled(!self.enabled() || self.locked())
                .on_press(move |app, _| state::check_support(app, &id));
        let either =
            "You can use either platform. Fixing a missing platform does not block the other one.";
        self.section("setup-support", "Check simulator support")
            .children(Platform::ALL.map(platform))
            .children(found)
            .child(small(t(self.app, either, &[])))
            .child(row().child(check.build(self.app)))
    }

    fn agents(&self) -> El {
        let (state, id) = (&self.environment.state, self.id.clone());
        let label = t(self.app, "Allow agents to control devices", &[]);
        let toggle = Toggle::new("allow-agent-devices", label, state.agent_access_enabled)
            .disabled(!self.enabled() || self.locked())
            .on_change(move |app, on, _| {
                let change = json!({ "agentAccessEnabled": on });
                state::configure(app, &id, SetupWork::Agent, change);
            });
        let working = self.environment.setup_work == Some(SetupWork::Agent);
        let status = match state.host_status {
            HostStatus::Installing if working => Some("Installing agent tools…"),
            HostStatus::Starting if working => Some("Starting agent tools…"),
            _ if working => Some("Updating agent access…"),
            _ => {
                let installed = state.hosts.iter().any(|host| host.agent_device_installed);
                (state.agent_access_enabled && state.ready() && installed)
                    .then_some("Agent tools are ready.")
            }
        };
        let about = "Allow new agent sessions in this environment to start and control local and remote devices, with required tools set up automatically.";
        let off = "Leave this off to keep manual device controls without giving agents access.";
        let off = text(t(self.app, off, &[])).font(font::SMALL).color(self.app.colors.text_muted);
        self.section("setup-agents", "Allow agent control")
            .child(self.choice(about, toggle))
            .children(status.map(|line| self.status(line, working)))
            .child(off.wrap())
    }
}
