//! Installing the program a provider runs, then signing in to it.

use rune::{El, Tx, col, row, text};
use t3_core::App;
use t3_prefs::server::ServerProvider;
use t3_prefs::{t, tr};
use t3_ui::{Button, ButtonSize, Confirm, Icon, SettingsRow, confirm, error_state, font, progress};

use crate::accounts::{self, Account, Auth, Install};
use crate::fields::error_line;
use crate::instances::{self, Row, Target, config_text, is_enabled, is_managed_codex};
use crate::page::environment_label;
use crate::sign_in::{can_manage, setup_flag};
use crate::status::is_check_pending;
use crate::{codex, sign_in};

/// What a provider's setup section holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// A program the server can install, and an account.
    Program,
    Codex,
    Account,
    None,
}

pub fn kind(row: &Row, provider: Option<&ServerProvider>) -> Kind {
    if row.driver() == "antigravity" {
        return Kind::Program;
    }
    if is_managed_codex(&row.instance) {
        return Kind::Codex;
    }
    match provider {
        Some(provider) if setup_flag(provider, "canInstall") == Some(true) => Kind::Program,
        Some(provider) if can_manage(provider) => Kind::Account,
        _ => Kind::None,
    }
}

pub fn view(
    app: &App,
    target: &Target,
    row: &Row,
    provider: Option<&ServerProvider>,
    name: &str,
) -> Vec<El> {
    match (kind(row, provider), provider) {
        (Kind::Codex, _) => codex::view(app, target, provider),
        (Kind::Account, Some(provider)) => vec![sign_in::view(app, target, provider)],
        (Kind::Program, _) => program(app, target, row, provider, name),
        _ if row.driver() == "cursor"
            && provider.is_some_and(|p| setup_flag(p, "canAuthenticate") == Some(false)) =>
        {
            let words = "Using CURSOR_API_KEY. Remove it from this provider's environment to use \
                         browser sign-in.";
            let account = SettingsRow::new(target.key("grok"), t!(app, "Grok Build account"));
            vec![account.description(t!(app, words)).build(app)]
        }
        _ => Vec::new(),
    }
}

fn program(
    app: &App,
    target: &Target,
    row_now: &Row,
    provider: Option<&ServerProvider>,
    name: &str,
) -> Vec<El> {
    let c = &app.colors;
    let enabled = is_enabled(&row_now.instance);
    let label = environment_label(app, &target.env);
    let enable = (!enabled).then(|| {
        let to = target.clone();
        Button::new(t!(app, "Enable {name}", name = name))
            .key(target.key("enable"))
            .size(ButtonSize::Sm)
            .on_press(move |app, tx| instances::toggle(app, tx, &to, true))
            .build(app)
    });
    let device = text(label).font(font::ROW).color(c.text_muted).truncate();
    let mut rows = vec![
        SettingsRow::new(target.key("environment"), t!(app, "Environment"))
            .description(t!(app, "Device that runs this provider."))
            .control(row().gap(10.0).items_center().child(device).children(enable))
            .build(app),
    ];
    let Some(provider) = provider.filter(|provider| provider.rest.contains_key("setup")) else {
        let words = t!(app, "Update this environment to manage {name}.", name = name);
        let update = SettingsRow::new(target.key("setup-update"), t!(app, "Update required"));
        rows.push(update.description(words).build(app));
        return rows;
    };
    let none = Account::default();
    let account = accounts::account(app, target).unwrap_or(&none);
    let custom = !config_text(&row_now.instance, "binaryPath").trim().is_empty();
    let runtime = Runtime::new(app, provider, account.install.as_ref(), name, enabled, custom);
    rows.push(runtime_row(app, target, provider, account, &runtime, name, custom));
    rows.push(sign_in::view(app, target, provider));
    if account.lost {
        rows.push(retry(app, target));
    }
    rows
}

pub fn retry(app: &App, target: &Target) -> El {
    let to = target.clone();
    let title = t!(app, "Could not read setup status");
    error_state(app, title, "", move |app: &mut App, _: &mut Tx| {
        accounts::forget(app, &to.env);
        crate::page::sync(app);
    })
}

struct Runtime {
    status: String,
    installed: bool,
    /// What a press on the install button does, when installing is offered.
    install: Option<String>,
}

impl Runtime {
    fn new(
        app: &App,
        provider: &ServerProvider,
        install: Option<&Install>,
        name: &str,
        enabled: bool,
        custom: bool,
    ) -> Self {
        let own = install.and_then(|install| install.installed_version.as_ref()).is_some();
        let installed = provider.installed || (!custom && own);
        let checking = !installed && is_check_pending(provider);
        let progress = install.and_then(|install| install_progress(app, install, name));
        let active = install.is_some_and(Install::is_active);
        let total = install.and_then(|install| install.total_bytes).filter(|total| *total > 0);
        let status = if let Some(progress) = progress {
            progress
        } else if install.is_none() || checking {
            t!(app, "Checking {name}.", name = name)
        } else if own && install.is_some_and(Install::has_update) {
            t!(app, "Update available")
        } else if installed {
            t!(app, "Installed.")
        } else if custom && enabled {
            t!(app, "The configured {name} command is unavailable.", name = name)
        } else if custom {
            t!(app, "The configured {name} command has not been checked.", name = name)
        } else if let Some(total) = total {
            t!(app, "{size} MB download.", size = total.div_ceil(1_000_000))
        } else {
            t!(app, "Not installed.")
        };
        let can_replace = own && !["claudeAgent", "codex"].contains(&provider.driver.as_str());
        let managed = provider.driver == "antigravity";
        let offered = !active
            && !checking
            && !custom
            && setup_flag(provider, "canInstall") == Some(true)
            && (managed || !installed || can_replace);
        let stopped = install
            .is_some_and(|install| ["failed", "cancelled"].contains(&install.phase.as_str()));
        let action = if own && install.is_some_and(Install::has_update) {
            t!(app, "Update {name}", name = name)
        } else if own {
            t!(app, "Reinstall {name}", name = name)
        } else if stopped {
            t!(app, "Retry installation")
        } else if installed {
            t!(app, "Install managed runtime")
        } else {
            t!(app, "Install {name}", name = name)
        };
        Self { status, installed, install: offered.then_some(action) }
    }
}

fn megabytes(app: &App, bytes: u64) -> String {
    tr(app).decimal(bytes as f64 / 1_000_000.0, 1)
}

fn install_progress(app: &App, install: &Install, name: &str) -> Option<String> {
    match install.phase.as_str() {
        "downloading" => Some(downloaded(app, install)),
        "extracting" => Some(t!(app, "Extracting {name}.", name = name)),
        "verifying" => Some(t!(app, "Checking {name}.", name = name)),
        _ => None,
    }
}

pub fn downloaded(app: &App, install: &Install) -> String {
    let downloaded = megabytes(app, install.downloaded_bytes);
    match install.total_bytes {
        Some(total) => {
            let total = megabytes(app, total);
            t!(
                app,
                "Downloading {downloaded} of {total} MB.",
                downloaded = downloaded,
                total = total
            )
        }
        None => t!(app, "Downloading {downloaded} MB.", downloaded = downloaded),
    }
}

/// Whose own installer would run, when T3 Code does not download the program itself.
fn vendor(provider: &ServerProvider, install: Option<&Install>) -> Option<&'static str> {
    let own_copy = provider.installed
        || provider.rest.contains_key("runtimePaths")
        || install.is_some_and(|install| install.can_remove);
    match provider.driver.as_str() {
        _ if own_copy => None,
        "antigravity" => Some("Google"),
        "claudeAgent" => Some("Anthropic"),
        "codex" => Some("OpenAI"),
        _ => None,
    }
}

fn runtime_row(
    app: &App,
    target: &Target,
    provider: &ServerProvider,
    account: &Account,
    runtime: &Runtime,
    name: &str,
    custom: bool,
) -> El {
    let c = &app.colors;
    let install = account.install.as_ref();
    let active = install.is_some_and(Install::is_active);
    let signing_in = account.auth.as_ref().is_some_and(Auth::is_active);
    let disabled = account.pending || account.lost;
    let small = |words: String| text(words).font(font::SMALL).color(c.text_muted).wrap();
    let mut notes = Vec::new();
    if let Some(vendor) = vendor(provider, install).filter(|_| runtime.install.is_some()) {
        let note = "Runs {vendor}'s installer, which may also change your shell profile.";
        notes.push(small(t!(app, note, vendor = vendor)));
    }
    if custom {
        let note = "Uses the custom command below.";
        notes.push(small(t!(app, note)));
    } else if !runtime.installed && setup_flag(provider, "canInstall") != Some(true) {
        let note = "Automatic installation unavailable. Set a command or use another environment.";
        notes.push(small(t!(app, note)));
    }
    let message = install.filter(|_| !active).and_then(|install| install.message.clone());
    if let Some(message) = message.filter(|message| *message != runtime.status) {
        let failed = install.is_some_and(|install| install.phase == "failed");
        notes.push(small(message).color(if failed { c.error } else { c.text_muted }));
    }

    let to = target.clone();
    let main = if active {
        let can_cancel = install.is_some_and(|install| install.operation_id.is_some());
        can_cancel.then(|| {
            Button::new(t!(app, "Cancel installation"))
                .key(target.key("cancel-install"))
                .disabled(disabled)
                .on_press(move |app, _| accounts::cancel_install(app, &to))
        })
    } else {
        runtime.install.clone().map(|label| {
            Button::new(label)
                .key(target.key("install"))
                .disabled(disabled || signing_in)
                .on_press(move |app, _| accounts::install(app, &to))
        })
    };
    let removable = !active && install.is_some_and(|install| install.can_remove);
    let remove = removable.then(|| {
        let to = target.clone();
        let label = t!(app, "Remove downloaded runtime");
        Button::icon(Icon::Trash2, label.clone())
            .key(target.key("remove-install"))
            .size(ButtonSize::Sm)
            .tooltip(label)
            .disabled(disabled || signing_in)
            .on_press(move |app, tx| ask_remove(app, tx, &to))
            .build(app)
    });
    let status = text(runtime.status.clone())
        .font(font::SMALL.features("'tnum' 1"))
        .color(c.text_muted)
        .role("status");
    let buttons = row()
        .gap(6.0)
        .items_center()
        .children(remove)
        .children(main.map(|button| button.size(ButtonSize::Sm).build(app)));
    let mut setting = SettingsRow::new(target.key("runtime"), t!(app, "Program"))
        .description(t!(app, "Install and manage {name}.", name = name))
        .control(row().gap(12.0).items_center().child(status).child(buttons));
    if !notes.is_empty() {
        setting = setting.status(col().gap(2.0).children(notes));
    }
    if let Some(fraction) = install.and_then(Install::fraction) {
        let label = t!(app, "{name} download", name = name);
        setting = setting.below(progress(app, label, fraction));
    }
    setting.build(app)
}

fn ask_remove(app: &mut App, tx: &mut Tx, target: &Target) {
    let environment = environment_label(app, &target.env);
    let to = target.clone();
    let title = t!(
        app,
        "Remove the downloaded Antigravity runtime from {environment}?",
        environment = environment
    );
    let question = Confirm::new(title)
        .body(t!(app, "Google sign-in and thread history are kept."))
        .action(t!(app, "Remove"))
        .danger()
        .on_confirm(move |app, _| accounts::remove_install(app, &to));
    confirm(app, tx, question);
}

pub fn failure(app: &App, message: impl Into<String>) -> El {
    col().px(16.0).py(8.0).child(error_line(app, message))
}
