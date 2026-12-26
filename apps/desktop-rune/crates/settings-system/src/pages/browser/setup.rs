//! Browser Use and Computer Use: agents on the person's own browser and Mac, and their setup.

use rune::{El, Tx, col, row};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, RpcError};
use t3_prefs::{server, t, t_in};
use t3_settings_general::scope;
use t3_ui::{
    Button, ButtonKind, ButtonSize, CONTROL_WIDTH, Dialog, FieldSize, Select, Toggle, copy_marked,
    is_copied,
};

use super::steps::{self, Machine, list, step, warning};
use crate::pages::scoped::{Field, Scoped, field};
use crate::pages::words;

const BROWSER: &str = "browser-use-setup";
const COMPUTER: &str = "computer-use-setup";
const AUTOMATIC: &str = "automatic";
const INSTALL: &str = "CUA_DRIVER_RS_TELEMETRY_ENABLED=0 /bin/bash -c \
                       \"$(curl -fsSL https://cua.ai/driver/install.sh)\" -- --no-connect \
                       --no-test --no-modify-path";

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Browser {
    id: String,
    name: String,
    running: bool,
    extension: bool,
    extensions_url: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Browsers {
    browsers: Vec<Browser>,
    active: Option<String>,
    extension_folder: String,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Mac {
    /// None on servers from before there was anything to install.
    installed: Option<bool>,
    accessibility: Option<bool>,
    screen_recording: Option<bool>,
}

/// A dialog's machine and how far it got.
struct Setup<T> {
    machines: Vec<Machine>,
    chosen: EnvironmentId,
    status: Option<T>,
    running: Option<&'static str>,
    worked: bool,
    error: Option<String>,
}

impl<T> Setup<T> {
    fn new(machines: Vec<Machine>) -> Option<Self> {
        let chosen = machines.first()?.0.clone();
        Some(Self { machines, chosen, status: None, running: None, worked: false, error: None })
    }

    fn name(&self) -> String {
        let chosen = self.machines.iter().find(|(id, _)| *id == self.chosen);
        chosen.map(|(_, name)| name.clone()).unwrap_or_default()
    }

    fn choose(&mut self, id: &str) {
        if let Some((id, _)) = self.machines.iter().find(|(other, _)| &**other == id) {
            self.chosen = id.clone();
            self.status = None;
            self.worked = false;
            self.error = None;
        }
    }
}

#[derive(Default)]
struct Setups {
    browser: Option<Setup<Browsers>>,
    computer: Option<Setup<Mac>>,
    /// The first Mac's state, for the row.
    mac: Option<(EnvironmentId, Mac)>,
}

pub fn register(app: &mut App) {
    app.insert(Setups::default());
}

fn browser(app: &mut App) -> Option<&mut Setup<Browsers>> {
    app.get_mut::<Setups>().browser.as_mut()
}

fn computer(app: &mut App) -> Option<&mut Setup<Mac>> {
    app.get_mut::<Setups>().computer.as_mut()
}

const BROWSER_USE: &str = "enableBrowserUse";
const COMPUTER_USE: &str = "enableAgentComputerUse";

/// The chosen servers that have the setting `key`.
fn machines(app: &App, key: &str, only_macs: bool) -> Vec<Machine> {
    let is_mac = |id: &EnvironmentId| {
        let environment = server::config(app, id).and_then(|config| config.get("environment"));
        environment.is_some_and(|environment| environment["platform"]["os"] == "darwin")
    };
    let connected = Scoped::new(app).having(app, key).map(|scoped| scoped.environments());
    let connected = connected.unwrap_or_default();
    let wanted = connected.into_iter().filter(|id| !only_macs || is_mac(id));
    wanted.map(|id| (id.clone(), scope::environment_label(app, &id))).collect()
}

/// A row with a switch, and a button that opens its setup while it is on.
fn switch_row(
    app: &App,
    (id, wire): (&'static str, &'static str),
    title: &str,
    about: &str,
    field: Field<bool>,
    unfinished: bool,
    open: fn(&mut App, &mut Tx),
) -> Option<El> {
    let scoped = Scoped::new(app).having(app, wire)?;
    let shown = scoped.shown(app, field.get);
    let title = t(app, title, &[]);
    let setup = (shown.value && !scoped.targets.is_empty()).then(|| {
        let word =
            if unfinished { t(app, "Finish setup", &[]) } else { t_in(app, "verb", "Set up", &[]) };
        let kind = if unfinished { ButtonKind::Primary } else { ButtonKind::Outline };
        let button = Button::new(word).key(format!("{id}-open")).kind(kind).size(ButtonSize::Xs);
        button.on_press(open).build(app)
    });
    let targets = scoped.clone();
    let toggle = Toggle::new(format!("{id}-switch"), title.clone(), shown.value)
        .mixed(shown.mixed)
        .hide_label()
        .on_change(move |app, on, tx| {
            targets.set(app, tx, field, on);
            if on {
                open(app, tx);
            }
        });
    let control = row().gap(8.0).items_center().children(setup).child(toggle.switch(app));
    let row = scoped.row(app, id, &title, wire, field);
    Some(row.description(t(app, about, &[])).control(control).build(app))
}

pub fn browser_use(app: &App) -> Option<El> {
    if Scoped::new(app).in_project() {
        return None;
    }
    switch_row(
        app,
        ("browser-use", BROWSER_USE),
        "Browser Use",
        "When you ask, agents use your own browser.",
        field!(enable_browser_use),
        false,
        open_browser,
    )
}

/// It runs only on a Mac, so the row shows only when a Mac is among the chosen servers.
pub fn computer_use(app: &App) -> Option<El> {
    if Scoped::new(app).in_project() || machines(app, COMPUTER_USE, true).is_empty() {
        return None;
    }
    let mac = app.get::<Setups>().mac.as_ref().map(|(_, mac)| mac);
    let unfinished = mac.is_some_and(|mac| {
        [mac.installed, mac.accessibility, mac.screen_recording].contains(&Some(false))
    });
    let about = if unfinished {
        "Finish setup before agents can use it."
    } else {
        "When you ask, agents see and use the apps on your Mac."
    };
    switch_row(
        app,
        ("agent-computer-use", COMPUTER_USE),
        "Computer Use",
        about,
        field!(enable_agent_computer_use),
        unfinished,
        open_computer,
    )
}

/// Asks the first Mac whether Computer Use is ready, for the row.
pub fn check_mac(app: &mut App, _: &mut Tx) {
    let on = Scoped::new(app).shown(app, |settings| settings.enable_agent_computer_use).value;
    let Some((mac, _)) = machines(app, COMPUTER_USE, true).into_iter().next().filter(|_| on) else {
        return;
    };
    app.call(&mac.clone(), "computerUse.status", json!({}), move |app, _, answer| {
        let state = answer.ok().and_then(|answer| Mac::deserialize(answer).ok());
        app.get_mut::<Setups>().mac = state.map(|state| (mac, state));
    });
}

fn open_browser(app: &mut App, tx: &mut Tx) {
    app.get_mut::<Setups>().browser = Setup::new(machines(app, BROWSER_USE, false));
    if browser(app).is_some() {
        t3_ui::open(app, tx, BROWSER);
        read_browsers(app);
    }
}

fn open_computer(app: &mut App, tx: &mut Tx) {
    app.get_mut::<Setups>().computer = Setup::new(machines(app, COMPUTER_USE, true));
    if computer(app).is_some() {
        t3_ui::open(app, tx, COMPUTER);
        read_mac(app);
    }
}

fn unreachable(app: &App, machine: &str) -> String {
    t(app, "Could not reach {machine}.", &[("machine", machine.to_owned().into())])
}

fn read_browsers(app: &mut App) {
    let Some(setup) = browser(app) else { return };
    let asked = setup.chosen.clone();
    app.call(&asked.clone(), "browserUse.status", json!({}), move |app, _, answer| {
        let answer = answer.map_err(|error| words::why(app, &error));
        let Some(setup) = browser(app).filter(|setup| setup.chosen == asked) else { return };
        match answer {
            Ok(answer) => setup.status = Browsers::deserialize(answer).ok(),
            Err(error) => setup.error = Some(error),
        }
    });
}

fn read_mac(app: &mut App) {
    let Some(setup) = computer(app) else { return };
    let asked = setup.chosen.clone();
    app.call(&asked.clone(), "computerUse.status", json!({}), move |app, _, answer| {
        let answer = answer.map_err(|error| words::why(app, &error));
        let state = answer.and_then(|it| Mac::deserialize(it).map_err(|error| error.to_string()));
        if let (Ok(state), Some((mac, _))) = (&state, machines(app, COMPUTER_USE, true).first())
            && *mac == asked
        {
            app.get_mut::<Setups>().mac = Some((asked.clone(), *state));
        }
        let Some(setup) = computer(app).filter(|setup| setup.chosen == asked) else { return };
        match state {
            Ok(state) => setup.status = Some(state),
            Err(error) => setup.error = Some(error),
        }
    });
}

/// What went wrong, in the server's words when it answered.
fn detail(app: &App, error: &RpcError, machine: &str) -> String {
    match error {
        RpcError::Failed(value) if value["detail"].is_string() => {
            value["detail"].as_str().unwrap_or_default().to_owned()
        }
        _ => unreachable(app, machine),
    }
}

fn check_browser(app: &mut App, _: &mut Tx) {
    let Some(setup) = browser(app) else { return };
    setup.error = None;
    setup.running = Some("check");
    let asked = setup.chosen.clone();
    let name = setup.name();
    app.call(&asked.clone(), "browserUse.check", json!({}), move |app, _, answer| {
        let error = answer.as_ref().err().and_then(|error| {
            // A step above already shows these.
            let shown = matches!(error, RpcError::Failed(value) if ["notRunning", "noExtension",
                "noBrowser"].iter().any(|reason| value["reason"] == *reason));
            (!shown).then(|| detail(app, error, &name))
        });
        let Some(setup) = browser(app).filter(|setup| setup.chosen == asked) else { return };
        setup.running = None;
        setup.worked = answer.is_ok();
        setup.error = error;
        read_browsers(app);
    });
}

fn open_extensions(app: &mut App, chosen: Browser) {
    let Some(setup) = browser(app) else { return };
    setup.error = None;
    let asked = setup.chosen.clone();
    let payload = json!({ "browser": chosen.id });
    app.call(&asked.clone(), "browserUse.openExtensions", payload, move |app, _, answer| {
        if answer.is_ok() {
            return;
        }
        let words = "Could not open it. Open {url} in {browser}.";
        let args = [("url", chosen.extensions_url.into()), ("browser", chosen.name.into())];
        let words = t(app, words, &args);
        if let Some(setup) = browser(app).filter(|setup| setup.chosen == asked) {
            setup.error = Some(words);
        }
    });
}

fn run_on_mac(app: &mut App, name: &'static str, method: &'static str) {
    let Some(setup) = computer(app) else { return };
    setup.error = None;
    setup.running = Some(name);
    let (asked, machine) = (setup.chosen.clone(), setup.name());
    app.call(&asked.clone(), method, json!({}), move |app, _, answer| {
        let error = answer.as_ref().err().map(|error| detail(app, error, &machine));
        let Some(setup) = computer(app).filter(|setup| setup.chosen == asked) else { return };
        setup.running = None;
        setup.error = error;
        if name == "check" {
            setup.worked = answer.is_ok();
        }
        read_mac(app);
    });
}

fn copy(app: &App, key: &'static str, value: String, off: bool) -> Button {
    let word = if is_copied(app, key) {
        t_in(app, "clipboard state", "Copied", &[])
    } else {
        t_in(app, "verb", "Copy", &[])
    };
    Button::new(word)
        .key(key)
        .disabled(off)
        .on_press(move |app, tx| copy_marked(app, tx, key, value.clone()))
}

pub fn dialogs(app: &App) {
    let setups = app.get::<Setups>();
    if let Some(setup) = &setups.browser {
        browser_dialog(app, setup);
    }
    if let Some(setup) = &setups.computer {
        computer_dialog(app, setup);
    }
}

fn done(app: &App, key: &'static str, dialog: &'static str) -> Button {
    Button::new(t(app, "Done", &[]))
        .key(key)
        .primary()
        .on_press(move |app, tx| t3_ui::close(app, tx, dialog))
}

fn browser_dialog(app: &App, setup: &Setup<Browsers>) {
    let machine = setup.name();
    let about = "Agents work in your own browser on {machine}. They open their own tabs in the \
                 background and leave yours alone.";
    let about = t(app, about, &[("machine", machine.clone().into())]);
    let dialog = Dialog::new(BROWSER, t(app, "Set up Browser Use", &[]));
    dialog.description(about).width(512.0).build(app, |dialog| {
        let picker = steps::machines(
            app,
            "browser-use-machine",
            &setup.machines,
            &setup.chosen,
            |app, id, _| {
                if let Some(setup) = browser(app) {
                    setup.choose(id);
                }
                read_browsers(app);
            },
        );
        let none = setup.status.as_ref().is_some_and(|status| status.browsers.is_empty());
        let body = if none {
            let words = "No Chrome, Edge, Brave, Vivaldi or Chromium was found on {machine}. \
                         Install one, then reopen this.";
            warning(app, t(app, words, &[("machine", machine.into())]))
        } else {
            list(app, browser_steps(app, setup))
        };
        let error = setup.error.clone().map(|words| warning(app, words));
        let body = col().w_full().gap(12.0).children(picker).child(body).children(error);
        dialog.child(body).action(done(app, "browser-use-done", BROWSER))
    });
}

fn browser_steps(app: &App, setup: &Setup<Browsers>) -> Vec<El> {
    let none = Vec::new();
    let status = setup.status.as_ref();
    let browsers = status.map_or(&none, |status| &status.browsers);
    let active = status.and_then(|status| status.active.as_ref());
    let current = browsers.iter().find(|browser| Some(&browser.id) == active).cloned();
    let name = current.as_ref().map_or_else(|| t(app, "your browser", &[]), |it| it.name.clone());
    let running = current.as_ref().is_some_and(|browser| browser.running);
    let connected = current.as_ref().is_some_and(|browser| browser.extension);
    let folder = status.map(|status| status.extension_folder.clone()).unwrap_or_default();
    let mut steps = Vec::new();
    if browsers.len() > 1 {
        steps.push(browser_choice(app, setup, browsers));
    }
    let title = t(app, "Open {browser}", &[("browser", name.into())]);
    let open = running.then(|| t_in(app, "browser state", "Open", &[]));
    steps.push(step(app, title, None, open, Vec::new()));

    let how = current.as_ref().filter(|it| !it.extension && !folder.is_empty()).map(|browser| {
        let url = browser.extensions_url.clone();
        let words = "In {url}, turn on Developer mode, click Load unpacked and choose {folder}.";
        t(app, words, &[("url", url.into()), ("folder", folder.clone().into())])
    });
    let page = Button::new(t_in(app, "verb, opens a settings page", "Open", &[]))
        .key("browser-use-extensions")
        .disabled(!running)
        .on_press(move |app, _| {
            if let Some(browser) = current.clone() {
                open_extensions(app, browser);
            }
        });
    let copy = copy(app, "browser-use-folder", folder.clone(), folder.is_empty());
    let installed = connected.then(|| t_in(app, "extension state", "Installed", &[]));
    let title = t(app, "Install the T3 Code extension", &[]);
    steps.push(step(app, title, how, installed, vec![copy, page]));

    let check = Button::new(t_in(app, "verb, runs a test", "Check", &[]))
        .key("browser-use-check")
        .disabled(setup.running.is_some() || !connected)
        .on_press(check_browser);
    let about = t(app, "Opens a tab in the background, reads it and closes it.", &[]);
    let works = setup.worked.then(|| t_in(app, "check result", "Works", &[]));
    steps.push(step(app, t(app, "Check it works", &[]), Some(about), works, vec![check]));
    steps
}

fn browser_choice(app: &App, setup: &Setup<Browsers>, browsers: &[Browser]) -> El {
    let label = t(app, "Browser", &[]);
    let saved = server::settings(app, &setup.chosen).browser_use_browser.clone();
    let saved = saved.as_ref().and_then(Value::as_str).unwrap_or(AUTOMATIC).to_owned();
    let mut select = Select::new("browser-use-browser", label.clone())
        .size(FieldSize::Sm)
        .width(CONTROL_WIDTH)
        .option(AUTOMATIC, t_in(app, "browser choice", "Automatic", &[]))
        .current(saved);
    for browser in browsers {
        select = select.option(&browser.id, &browser.name);
    }
    let environment = setup.chosen.clone();
    let select = select.on_change(move |app, chosen, tx| {
        let chosen = (chosen != AUTOMATIC).then(|| json!(chosen));
        server::update(app, tx, &environment, |settings| {
            settings.browser_use_browser = chosen.clone()
        });
        read_browsers(app);
    });
    let c = &app.colors;
    row()
        .w_full()
        .min_h(52.0)
        .px(12.0)
        .gap(16.0)
        .items_center()
        .child(rune::text(label).font(t3_ui::font::BODY_MEDIUM).color(c.text).grow(1.0))
        .child(select.build(app))
}

fn computer_dialog(app: &App, setup: &Setup<Mac>) {
    let machine = setup.name();
    let about = "Agents use the apps on {machine} through Cua Driver, a free, open source app. It \
                 works in the background, even with apps on other Spaces.";
    let about = t(app, about, &[("machine", machine.clone().into())]);
    let dialog = Dialog::new(COMPUTER, t(app, "Set up Computer Use", &[]));
    dialog.description(about).width(512.0).build(app, |dialog| {
        let picker = steps::machines(
            app,
            "computer-use-machine",
            &setup.machines,
            &setup.chosen,
            |app, id, _| {
                if let Some(setup) = computer(app) {
                    setup.choose(id);
                }
                read_mac(app);
            },
        );
        let body = if setup.status.is_some_and(|status| status.installed.is_none()) {
            let words = "Update T3 Code on {machine} to set up Computer Use.";
            warning(app, t(app, words, &[("machine", machine.into())]))
        } else {
            list(app, computer_steps(app, setup, &machine))
        };
        let error = setup.error.clone().map(|words| warning(app, words));
        let body = col().w_full().gap(12.0).children(picker).child(body).children(error);
        dialog.child(body).action(done(app, "computer-use-done", COMPUTER))
    });
}

fn computer_steps(app: &App, setup: &Setup<Mac>, machine: &str) -> Vec<El> {
    let status = setup.status;
    let installed = status.is_some_and(|status| status.installed == Some(true));
    let allowed = status.is_some_and(|status| {
        status.accessibility == Some(true) && status.screen_recording == Some(true)
    });
    let busy = setup.running.is_some();
    let detail = (!installed).then(|| match setup.running {
        Some("install") => t(app, "Installing. This can take a minute.", &[]),
        _ => t(app, "Or copy the command to run it in Terminal.", &[]),
    });
    let install = Button::new(t(app, "Install", &[]))
        .key("computer-use-install")
        .disabled(busy || status.is_none())
        .on_press(|app, _| run_on_mac(app, "install", "computerUse.install"));
    let copy = copy(app, "computer-use-command", INSTALL.to_owned(), false);
    let is_in = installed.then(|| t_in(app, "install state", "Installed", &[]));
    let first = step(app, t(app, "Install Cua Driver", &[]), detail, is_in, vec![copy, install]);

    let guide = (installed && !allowed).then(|| {
        let words = "Opens a guide on {machine} through both switches in System Settings.";
        t(app, words, &[("machine", machine.to_owned().into())])
    });
    let allow = Button::new(t_in(app, "verb, grant a permission", "Allow", &[]))
        .key("computer-use-allow")
        .disabled(busy || !installed)
        .on_press(|app, _| run_on_mac(app, "allow", "computerUse.allow"));
    let is_allowed = allowed.then(|| t_in(app, "permission status", "Allowed", &[]));
    let title = t(app, "Allow Accessibility and Screen Recording", &[]);
    let second = step(app, title, guide, is_allowed, vec![allow]);

    let about = "Reads the screen and types in a test TextEdit window in the background.";
    let check = Button::new(t_in(app, "verb, runs a test", "Check", &[]))
        .key("computer-use-check")
        .disabled(busy || !allowed)
        .on_press(|app, _| run_on_mac(app, "check", "computerUse.check"));
    let works = setup.worked.then(|| t_in(app, "check result", "Works", &[]));
    let title = t(app, "Check it works", &[]);
    vec![first, second, step(app, title, Some(t(app, about, &[])), works, vec![check])]
}
