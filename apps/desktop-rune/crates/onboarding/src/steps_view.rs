//! The numbered steps of the open agent, with one main action on the current step.

use rune::{Current, El, col, el, row, text};
use t3_core::{App, EnvironmentId};
use t3_prefs::server::ServerProvider;
use t3_prefs::{t, t_in};
use t3_ui::{Button, ButtonSize, Icon, copy_button, font, icon, motion, text_button};

mod sign_in;

use crate::agents;
use crate::setup::{self, Agent};
use crate::steps::{Install, Step};

/// The open agent, shared by everything its steps draw.
#[derive(Clone, Copy)]
pub struct Open<'a> {
    pub app: &'a App,
    pub home: &'a EnvironmentId,
    pub provider: &'a ServerProvider,
    pub agent: &'a Agent,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum At {
    Done,
    Current,
    Todo,
}

impl Step {
    fn key(&self) -> &'static str {
        match self {
            Step::Install | Step::TerminalInstall => "install",
            Step::TerminalSignIn => "terminal-sign-in",
            Step::SignIn { .. } => "sign-in",
            Step::OpenPage { .. } => "open-page",
            Step::PasteCode { .. } => "paste-code",
            Step::CopyCode { .. } => "copy-code",
            Step::EnterCode { .. } => "enter-code",
            Step::Credentials { .. } => "credentials",
            Step::Plaintext { .. } => "plaintext",
        }
    }
}

/// "Step 2 of 3" with a segment for each step.
pub fn position(app: &App, total: usize, current: usize) -> El {
    let c = &app.colors;
    let shown = current.min(total.saturating_sub(1)) + 1;
    let args = [("step", (shown as i64).into()), ("total", (total as i64).into())];
    let segments = (0..total).map(|index| {
        let fill = match index.cmp(&current) {
            std::cmp::Ordering::Greater => c.border,
            _ => c.accent,
        };
        el().key(format!("segment-{index}"))
            .size(16.0, 2.0)
            .radius(1.0)
            .fill(fill)
            .motion(motion::CONTROL)
    });
    row()
        .gap(8.0)
        .items_center()
        .child(text(t(app, "Step {step} of {total}", &args)).font(font::SMALL).color(c.text_muted))
        .child(row().gap(2.0).a11y_hidden().children(segments))
}

pub fn list(open: Open, steps: &[Step], current: usize) -> El {
    let c = &open.app.colors;
    let items = steps.iter().enumerate().map(|(index, step)| {
        let at = match index.cmp(&current) {
            std::cmp::Ordering::Less => At::Done,
            std::cmp::Ordering::Equal => At::Current,
            std::cmp::Ordering::Greater => At::Todo,
        };
        let mark = match at {
            At::Done => icon(Icon::Check, 14.0).key("done").color(c.success),
            _ => text((index + 1).to_string())
                .key("number")
                .font(if at == At::Current { font::SMALL_MEDIUM } else { font::SMALL })
                .color(if at == At::Current { c.canvas } else { c.text_muted }),
        };
        let circle = el().size(20.0, 20.0).radius(10.0).center().motion(motion::CONTROL);
        let circle = match at {
            At::Done => circle,
            At::Current => circle.fill(c.text),
            At::Todo => circle.border(1.0, c.border),
        };
        let item = row()
            .key(step.key())
            .w_full()
            .gap(12.0)
            .items_start()
            .role("listitem")
            .opacity(if at == At::Todo { 0.45 } else { 1.0 })
            .transition(motion::rise())
            .enter_delay(motion::stagger(index))
            .animate_layout()
            .child(circle.child(mark.transition(motion::pop())))
            .child(col().grow(1.0).min_w(0.0).child(body(open, step, at)));
        if at == At::Current { item.current(Current::Step) } else { item }
    });
    col().w_full().pt(4.0).pb(12.0).pl(32.0).gap(12.0).role("list").children(items)
}

/// Keeps what changes inside a step together: the title stays, the rest follows it in.
struct Body<'a> {
    open: Open<'a>,
    at: At,
    column: El,
}

impl<'a> Body<'a> {
    fn new(open: Open<'a>, at: At, title: String) -> Self {
        let style = if at == At::Done { font::BODY } else { font::BODY_MEDIUM };
        let title = text(title).font(style).color(open.app.colors.text).wrap();
        Self { open, at, column: col().w_full().child(title) }
    }

    fn child(mut self, child: El) -> Self {
        self.column = self.column.child(child);
        self
    }

    fn note(self, note: String) -> Self {
        let line =
            text(note.clone()).font(font::BODY).color(self.open.app.colors.text_muted).wrap();
        self.child(line.key(note).mt(2.0).transition(motion::swap()))
    }

    fn error(self, error: String) -> Self {
        let line = text(error).font(font::BODY).color(self.open.app.colors.error).wrap();
        self.child(line.mt(2.0).role("alert").transition(motion::rise()))
    }

    fn actions(self, actions: impl IntoIterator<Item = El>) -> Self {
        let mut actions = actions.into_iter().peekable();
        if actions.peek().is_none() {
            return self;
        }
        self.child(row().w_full().mt(8.0).flex_wrap().items_center().gap(12.0).children(actions))
    }

    fn done(self) -> El {
        self.column.animate_layout()
    }
}

fn button(key: &str, label: String) -> Button {
    Button::new(label).key(key).size(ButtonSize::Sm)
}

fn body(open: Open, step: &Step, at: At) -> El {
    let Open { app, provider, .. } = open;
    let name = agents::name(provider);
    let agent = [("agent", name.as_str().into())];
    let is_current = at == At::Current;
    match step {
        Step::Install | Step::TerminalInstall if at == At::Done => {
            let title = match provider.version.as_deref() {
                Some(version) => t(app, "Installed · {version}", &[("version", version.into())]),
                None => t_in(app, "agent setup step", "Installed", &[]),
            };
            Body::new(open, at, title).done()
        }
        Step::Install | Step::TerminalInstall => {
            let body = Body::new(open, at, t(app, "Install {agent}", &agent));
            match step {
                _ if !is_current => body.done(),
                Step::Install => install(open, body),
                _ => {
                    let note = t(
                        app,
                        "This server cannot install it for you. Install it in a terminal here.",
                        &[],
                    );
                    terminal(open, body.note(note))
                }
            }
        }
        Step::TerminalSignIn => {
            let body = Body::new(open, at, t(app, "Sign in to {agent}", &agent));
            if !is_current {
                return body.done();
            }
            let note = "Sign in from a terminal here. This page updates when you are done.";
            terminal(open, body.note(t(app, note, &[])))
        }
        Step::SignIn { status, message } => {
            let body = Body::new(open, at, t(app, "Sign in to {agent}", &agent));
            if is_current {
                sign_in::sign_in(open, body, *status, message.clone())
            } else {
                body.done()
            }
        }
        Step::OpenPage { url, host } => sign_in::open_page(open, at, url, host.as_deref()),
        Step::EnterCode { url, host } => sign_in::enter_code(open, at, url, host.as_deref()),
        Step::CopyCode { code } => sign_in::copy_code(open, at, code),
        Step::PasteCode { host, via } => {
            let body = Body::new(open, at, t(app, "Paste the code", &[]));
            if is_current {
                sign_in::paste_code(open, body, host.as_deref(), via)
            } else {
                body.done()
            }
        }
        Step::Credentials { interaction, fields } => {
            let body = Body::new(open, at, t(app, "Sign in to {agent}", &agent));
            if !is_current {
                return body.done();
            }
            let body = body.child(sign_in::credentials(open, interaction, fields));
            sign_in::finish(open, body.actions(sign_in::other_ways(open)))
        }
        Step::Plaintext { interaction } => {
            let body = Body::new(open, at, t(app, "Save your sign-in", &[]));
            if is_current { sign_in::plaintext(open, body, interaction) } else { body.done() }
        }
    }
}

/// The installer changes more than the agent when the vendor's own script runs.
fn installer_note(
    app: &App,
    provider: &ServerProvider,
    install: Option<&Install>,
) -> Option<String> {
    let can_remove = install.is_some_and(|install| install.can_remove);
    if provider.installed || provider.rest.contains_key("runtimePaths") || can_remove {
        return None;
    }
    let vendor = match provider.driver.as_str() {
        "antigravity" => "Google",
        "claudeAgent" => "Anthropic",
        "codex" => "OpenAI",
        _ => return None,
    };
    let note = "Runs {vendor}'s installer, which may also change your shell profile.";
    Some(t(app, note, &[("vendor", vendor.into())]))
}

/// "Installing · 12 of 80 MB", or without the numbers when the size is not known.
pub fn install_progress(app: &App, install: Option<&Install>) -> String {
    let megabytes = |bytes: u64| ((bytes as f64 / 1e6).round() as i64).into();
    match install.and_then(|install| Some((install.downloaded_bytes, install.total_bytes?))) {
        None => t(app, "Installing…", &[]),
        Some((downloaded, total)) => {
            let args = [("downloaded", megabytes(downloaded)), ("total", megabytes(total))];
            t(app, "Installing · {downloaded} of {total} MB", &args)
        }
    }
}

fn install(open: Open, mut body: Body) -> El {
    let Open { app, provider, agent, home } = open;
    let c = &app.colors;
    let id = provider.instance_id.clone();
    let install = agent.install.as_ref();
    let running = install.is_some_and(Install::is_running);
    let failure = agent.install_error.clone().or_else(|| {
        let failed = install.filter(|install| install.outcome() == Some(false))?;
        Some(failed.message.clone().unwrap_or_else(|| t(app, "Could not install.", &[])))
    });
    let total = install.and_then(|it| it.total_bytes).filter(|total| running && *total > 0);
    if let (Some(total), Some(install)) = (total, install) {
        let done = (install.downloaded_bytes as f32 / total as f32).min(1.0);
        let bar = el().h_full().w(192.0 * done).radius(1.0).fill(c.accent).motion(motion::LAYOUT);
        body = body.child(
            el().mt(8.0).size(192.0, 2.0).radius(1.0).fill(c.border).a11y_hidden().child(bar),
        );
    }
    let failed = failure.is_some();
    body = match failure {
        Some(failure) => body.error(failure),
        // One key for every number, so progress does not flicker.
        None if running => body.child(
            text(install_progress(app, install))
                .key("progress")
                .font(font::BODY)
                .color(c.text_muted)
                .mt(2.0),
        ),
        None if agent.preparing => body.note(t(app, "Starting the official installer…", &[])),
        None => body,
    };
    if let Some(note) = installer_note(app, provider, install) {
        body = body.note(note);
    }
    let mut actions = Vec::new();
    if !running && !agent.preparing {
        let label = if failed {
            t(app, "Retry", &[])
        } else {
            t_in(app, "verb, installs an agent CLI", "Install", &[])
        };
        let id = id.clone();
        let retry = button("retry-install", label).primary();
        actions.push(retry.on_press(move |app, tx| setup::retry_install(app, tx, &id)).build(app));
    }
    let command = agents::install_command(&provider.driver, agents::platform(app, home));
    if command.is_some() {
        let label = if agent.show_command { "Hide command" } else { "Show command" };
        let toggle = text_button(app, "show-command", t(app, label, &[]), move |app, tx| {
            let agent = setup::agent(app, &id);
            agent.show_command = !agent.show_command;
            tx.animated();
        });
        actions.push(toggle.expanded(agent.show_command));
    }
    body = body.actions(actions);
    if let Some(command) = command {
        let block = el().w_full().pt(8.0).child(command_block(app, command));
        body = body.child(motion::expand("command", agent.show_command, block));
    }
    body.done()
}

/// A step this app cannot take itself: the command to run in a terminal on that computer.
fn terminal(open: Open, body: Body) -> El {
    match setup::command_for(open.app, open.home, open.provider) {
        Some(command) => body.child(el().w_full().pt(8.0).child(command_block(open.app, &command))),
        None => body,
    }
    .done()
}

pub fn command_block(app: &App, command: &str) -> El {
    let c = &app.colors;
    let owned = command.to_owned();
    let copy = copy_button(app, "copy-command", &t(app, "Copy command", &[]), ButtonSize::Xs, {
        move |_| owned.clone()
    });
    row()
        .w_full()
        .gap(8.0)
        .items_start()
        .pl(10.0)
        .pr(4.0)
        .py(4.0)
        .radius(8.0)
        .fill(c.text.alpha(0.05))
        .child(
            text(command)
                .font(font::MONO)
                .color(c.text_prose)
                .grow(1.0)
                .min_w(0.0)
                .py(3.0)
                .wrap()
                .selectable(true),
        )
        .child(copy)
}
