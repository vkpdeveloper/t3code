//! "Add environment": a host with a pairing code, or a machine reached over SSH.

use rune::{El, ScrollSpec, TextEdit, Tx, col, row, text};
use t3_backend::{Failure, PairingTarget, SshHost, SshTarget};
use t3_core::{App, EnvironmentId};
use t3_prefs::t;
use t3_ui::{Button, Dialog, Icon, Toast, font, motion};

use super::{Connections, field, problem, state};

const DIALOG: &str = "add-environment-dialog";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Remote,
    Ssh,
}

#[derive(Default)]
pub struct Add {
    mode: Mode,
    host: TextEdit,
    code: TextEdit,
    ssh_host: TextEdit,
    username: TextEdit,
    port: TextEdit,
    /// From the SSH configuration, once read.
    hosts: Option<Vec<SshHost>>,
    busy: bool,
    problem: Option<String>,
}

pub fn open(app: &mut App, tx: &mut Tx) {
    state(app).add = Add::default();
    t3_ui::open(app, tx, DIALOG);
}

fn at(app: &mut App) -> &mut Add {
    &mut state(app).add
}

pub fn dialog(app: &App) {
    let add = &app.get::<Connections>().add;
    let title = t(app, "Add Environment", &[]);
    Dialog::new(DIALOG, title).width(640.0).locked(add.busy).build(app, |dialog| {
        let link = "Enter a backend host and pairing code.";
        let ssh = "Use local SSH config, agent, and tunnels for the backend.";
        let modes = row()
            .w_full()
            .gap(12.0)
            .role("radiogroup")
            .child(mode(app, Mode::Remote, Icon::Link, t(app, "Remote link", &[]), link))
            .child(mode(app, Mode::Ssh, Icon::Terminal, "SSH".to_owned(), ssh));
        let fields = match add.mode {
            Mode::Remote => remote_fields(app, add).key("remote-fields"),
            Mode::Ssh => ssh_fields(app, add).key("ssh-fields"),
        };
        let ready = match add.mode {
            Mode::Remote => !add.host.text.trim().is_empty(),
            Mode::Ssh => !add.ssh_host.text.trim().is_empty(),
        };
        let label = if add.busy { "Adding…" } else { "Add environment" };
        let submit = Button::new(t(app, label, &[]))
            .key("add-submit")
            .primary()
            .busy(add.busy)
            .disabled(!ready)
            .on_press(submit);
        let body = col()
            .w_full()
            .gap(16.0)
            .child(modes)
            .child(fields.transition(motion::swap()))
            .children(problem(app, add.problem.as_ref()));
        dialog
            .description(t(app, "Pair another environment to this client.", &[]))
            .child(body)
            .cancel(t(app, "Cancel", &[]))
            .action(submit)
    });
}

fn mode(app: &App, mode: Mode, mark: Icon, title: String, words: &str) -> El {
    let c = &app.colors;
    let add = &app.get::<Connections>().add;
    let on = add.mode == mode;
    let ink = if on { c.text } else { c.text_muted };
    let words = col()
        .grow(1.0)
        .shrink()
        .gap(3.0)
        .child(text(title.clone()).font(font::BODY_MEDIUM).color(c.text))
        .child(crate::note(app, t(app, words, &[])));
    row()
        .key(format!("mode-{title}"))
        .w(0.0)
        .grow(1.0)
        .padding(14.0)
        .gap(10.0)
        .items_start()
        .radius(10.0)
        .border(1.0, if on { c.accent } else { c.hairline })
        .fill(if on { c.accent_soft() } else { c.text.alpha(0.0) })
        .hover_fill(if on { c.accent_soft() } else { c.hover() })
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, c.focus)
        .role("radio")
        .label(title)
        .checked(on)
        .disabled(add.busy)
        .on_press(move |app: &mut App, tx: &mut Tx| choose(app, tx, mode))
        .child(row().pt(1.0).child(t3_ui::icon(mark, 16.0).color(ink)))
        .child(words)
}

fn choose(app: &mut App, tx: &mut Tx, mode: Mode) {
    let add = at(app);
    if add.mode == mode {
        return;
    }
    add.mode = mode;
    add.problem = None;
    let unread = mode == Mode::Ssh && add.hosts.is_none();
    tx.animated();
    if unread {
        t3_backend::ssh_hosts(app, |app, tx, hosts| {
            at(app).hosts = Some(hosts);
            tx.animated();
        });
    }
}

fn remote_fields(app: &App, add: &Add) -> El {
    let host = field(
        app,
        "add-host",
        "Host",
        "backend.example.com".to_owned(),
        &add.host,
        add.busy,
        |app| &mut at(app).host,
        submit,
    );
    let code = field(
        app,
        "add-code",
        "Pairing code",
        t(app, "PAIRCODE", &[]),
        &add.code,
        add.busy,
        |app| &mut at(app).code,
        submit,
    );
    let hint = "Paste a full pairing URL here to fill both fields automatically.";
    col()
        .w_full()
        .gap(8.0)
        .child(pair(host, code, 176.0))
        .child(crate::note(app, t(app, hint, &[])))
}

fn pair(left: El, right: El, right_width: f32) -> El {
    row()
        .w_full()
        .gap(12.0)
        .items_start()
        .child(col().grow(1.0).shrink().min_w(0.0).child(left))
        .child(col().w(right_width).child(right))
}

fn ssh_fields(app: &App, add: &Add) -> El {
    let host = field(
        app,
        "add-ssh-host",
        "SSH host or alias",
        t(app, "Search hosts or type devbox", &[]),
        &add.ssh_host,
        add.busy,
        |app| &mut at(app).ssh_host,
        submit,
    );
    let username = field(
        app,
        "add-ssh-username",
        "Username",
        "root".to_owned(),
        &add.username,
        add.busy,
        |app| &mut at(app).username,
        submit,
    );
    let port = field(
        app,
        "add-ssh-port",
        "Port",
        "22".to_owned(),
        &add.port,
        add.busy,
        |app| &mut at(app).port,
        submit,
    );
    col()
        .w_full()
        .gap(12.0)
        .child(host)
        .children(suggestions(app, add))
        .child(pair(username, port, 112.0))
}

/// Hosts from the SSH configuration that match what is typed.
fn matching<'a>(add: &'a Add) -> Vec<&'a SshHost> {
    let typed = add.ssh_host.text.trim().to_lowercase();
    let fits = |host: &&SshHost| {
        let target = &host.target;
        target.alias.to_lowercase().contains(&typed)
            || target.hostname.to_lowercase().contains(&typed)
    };
    add.hosts.iter().flatten().filter(fits).collect()
}

fn suggestions(app: &App, add: &Add) -> Option<El> {
    let c = &app.colors;
    let hosts = matching(add);
    let typed = add.ssh_host.text.trim();
    let chosen = hosts.len() == 1 && hosts[0].target.alias == typed;
    if hosts.is_empty() || chosen || add.busy {
        return None;
    }
    let rows = hosts.into_iter().map(|host| {
        let target = host.target.clone();
        let address = address(&target);
        let detail = (address != target.alias)
            .then(|| text(address).font(font::SMALL).color(c.text_muted).truncate().shrink());
        row()
            .key(format!("ssh-{}-{}", target.alias, target.hostname))
            .w_full()
            .h(32.0)
            .px(10.0)
            .gap(10.0)
            .items_center()
            .radius(6.0)
            .hover_fill(c.hover())
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, 0.0, c.focus)
            .role("button")
            .label(target.alias.clone())
            .on_press(move |app: &mut App, tx: &mut Tx| {
                let add = at(app);
                add.ssh_host = TextEdit::new(&target.alias);
                add.username = TextEdit::new(target.username.as_deref().unwrap_or_default());
                let port = target.port.map(|port| port.to_string());
                add.port = TextEdit::new(port.as_deref().unwrap_or_default());
                submit(app, tx);
            })
            .child(text(host.target.alias.clone()).font(font::SMALL_MEDIUM).color(c.text))
            .children(detail)
    });
    let list = col().w_full().padding(4.0).children(rows);
    Some(
        t3_ui::settings_card(app)
            .key("ssh-suggestions")
            .max_h(172.0)
            .scroll(ScrollSpec::default())
            .child(list)
            .transition(motion::rise()),
    )
}

fn address(target: &SshTarget) -> String {
    let host = match &target.username {
        Some(user) => format!("{user}@{}", target.hostname),
        None => target.hostname.clone(),
    };
    target.port.map_or(host.clone(), |port| format!("{host}:{port}"))
}

/// Reads `user@host:port`, with the separate fields filling in what it leaves out.
fn ssh_target(host: &str, username: &str, port: &str) -> Result<SshTarget, &'static str> {
    let (user, rest) = match host.trim().rsplit_once('@') {
        Some((user, rest)) => (user.trim(), rest),
        None => ("", host.trim()),
    };
    let (name, typed_port) = match rest.rsplit_once(':') {
        // More than one colon is an IPv6 address.
        Some((name, port)) if !name.contains(':') || name.ends_with(']') => (name, port),
        _ => (rest, ""),
    };
    let name = name.trim_matches(['[', ']']).trim();
    if name.is_empty() {
        return Err("SSH host or alias is required.");
    }
    let port = if port.trim().is_empty() { typed_port } else { port.trim() };
    let port = match port {
        "" => None,
        port => {
            let port = port.parse::<u16>().ok().filter(|port| *port > 0);
            Some(port.ok_or("SSH port must be between 1 and 65535.")?)
        }
    };
    let user = if username.trim().is_empty() { user } else { username.trim() };
    let mut target = SshTarget::new(name);
    target.username = (!user.is_empty()).then(|| user.to_owned());
    target.port = port;
    Ok(target)
}

fn submit(app: &mut App, tx: &mut Tx) {
    let add = at(app);
    if add.busy {
        return;
    }
    tx.animated();
    add.problem = None;
    match add.mode {
        Mode::Remote => {
            let (host, code) = (add.host.text.trim().to_owned(), add.code.text.clone());
            // A whole pairing link in the host field brings its own code.
            let target = PairingTarget::from_link(&host).ok().filter(|_| code.trim().is_empty());
            match target.map_or_else(|| PairingTarget::from_host(&host, &code), Ok) {
                Ok(target) => {
                    add.busy = true;
                    t3_backend::pair(app, target, done);
                }
                Err(message) => at(app).problem = Some(message.show(app)),
            }
        }
        Mode::Ssh => {
            let typed = add.ssh_host.text.trim();
            let known = add.hosts.iter().flatten().find(|host| host.target.alias == typed);
            let known = known.map(|host| host.target.hostname.clone());
            match ssh_target(typed, &add.username.text, &add.port.text) {
                Ok(mut target) => {
                    target.hostname = known.unwrap_or(target.hostname);
                    add.busy = true;
                    t3_backend::add_ssh(app, target, done);
                }
                Err(words) => at(app).problem = Some(t(app, words, &[])),
            }
        }
    }
}

fn done(app: &mut App, tx: &mut Tx, result: Result<EnvironmentId, Failure>) {
    at(app).busy = false;
    tx.animated();
    match result {
        Ok(_) => {
            t3_ui::close(app, tx, DIALOG);
            let words = "The environment is saved and will reconnect on app startup.";
            let toast = Toast::success(t(app, "Backend added", &[]));
            t3_ui::toast(app, tx, toast.description(t(app, words, &[])));
        }
        Err(failure) => at(app).problem = Some(failure.message.show(app)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ssh_host_can_carry_its_user_and_port() {
        let read = |host, user, port| {
            ssh_target(host, user, port).map(|t| (t.hostname, t.username, t.port))
        };
        assert_eq!(read(" devbox ", "", ""), Ok(("devbox".into(), None, None)));
        assert_eq!(read("me@box:2222", "", ""), Ok(("box".into(), Some("me".into()), Some(2222))));
        assert_eq!(
            read("me@box:2222", "root", "22"),
            Ok(("box".into(), Some("root".into()), Some(22)))
        );
        assert_eq!(read("fd00::1", "", ""), Ok(("fd00::1".into(), None, None)));
        assert_eq!(read("[fd00::1]:22", "", ""), Ok(("fd00::1".into(), None, Some(22))));
        assert!(read("me@", "", "").is_err());
        assert!(read("box", "", "70000").is_err());
    }
}
