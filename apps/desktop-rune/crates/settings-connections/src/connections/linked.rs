//! The machines one environment is linked with, so that its agents can work there.

use std::collections::{HashMap, HashSet};

use rune::{Color, El, Tx, col, row, text};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::{now_ms, parse_time, server, t, t_in};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Confirm, Icon, SettingsRow, SettingsSection, Toast, font,
    motion,
};

use super::{Connections, link_dialog, state};
use crate::machine;

const DAY: i64 = 86_400_000;
/// Days before its end at which a link starts to say so.
const WARN_DAYS: i64 = 5;

/// By environment, as it last answered.
#[derive(Default)]
pub struct Links {
    by_id: HashMap<EnvironmentId, Result<Vec<Link>, String>>,
    /// Links being forgotten, by both ends.
    forgetting: HashSet<(EnvironmentId, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub environment: String,
    label: String,
    urls: Vec<String>,
    access: String,
    expires_at: i64,
    status: String,
    last_error: Option<String>,
}

impl Link {
    fn read(value: &Value) -> Option<Self> {
        let field = |key: &str| value[key].as_str().map(str::to_owned);
        Some(Self {
            environment: field("environmentId")?,
            label: field("label")?,
            urls: value["urls"]
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            access: field("access")?,
            expires_at: parse_time(value["expiresAt"].as_str()?)?,
            status: field("status")?,
            last_error: field("lastError"),
        })
    }

    fn health(&self, now: i64) -> Health<'_> {
        if self.status == "expired" || self.expires_at <= now {
            return Health::Expired;
        }
        let error = self.last_error.as_deref();
        if self.status == "unreachable" {
            return Health::Unreachable(error);
        }
        if let Some(error) = error {
            return Health::Failing(error);
        }
        let days = (self.expires_at - now + DAY - 1) / DAY;
        if days <= WARN_DAYS { Health::Expiring(days) } else { Health::Reachable }
    }
}

#[derive(Debug, PartialEq)]
enum Health<'a> {
    Reachable,
    Expiring(i64),
    Expired,
    Failing(&'a str),
    Unreachable(Option<&'a str>),
}

impl Health<'_> {
    fn color(&self, app: &App) -> Color {
        let c = &app.colors;
        match self {
            Self::Reachable => c.success,
            Self::Expiring(_) => c.attention,
            Self::Expired | Self::Failing(_) => c.error,
            Self::Unreachable(_) => c.text_faint,
        }
    }

    fn words(&self, app: &App) -> String {
        match self {
            Self::Reachable => t(app, "Reachable", &[]),
            Self::Expired => t(app, "Expired. Link it again with a new pairing code.", &[]),
            Self::Failing(error) | Self::Unreachable(Some(error)) => (*error).to_owned(),
            Self::Unreachable(None) => t(app, "Not answering right now.", &[]),
            Self::Expiring(days) => t(
                app,
                "{days, plural, one {Expires in {days} day. Link it again to renew.} other {Expires in {days} days. Link it again to renew.}}",
                &[("days", (*days).into())],
            ),
        }
    }
}

pub struct Host {
    pub id: EnvironmentId,
    may_link: bool,
}

/// Connected environments that can link with others and let this app see it.
pub fn hosts(app: &App) -> Vec<Host> {
    let ids = machine::ordered(app).into_iter();
    ids.filter(|id| {
        server::capability(app, id, "peerLinks")
            && machine::policy_denies(app, id, "linkedEnvironments").is_none()
            && machine::may(app, id, "access:read")
    })
    .map(|id| Host { may_link: machine::may(app, &id, "access:write"), id })
    .collect()
}

pub fn is_linked(app: &App, host: &str, environment: &str) -> bool {
    let known = app.get::<Connections>().links.by_id.get(host);
    known
        .and_then(|links| links.as_ref().ok())
        .is_some_and(|links| links.iter().any(|link| link.environment == environment))
}

/// Asks again. The server tries every linked machine for this, so only when there is a reason to.
pub fn refresh(app: &mut App, host: &EnvironmentId) {
    let id = host.clone();
    app.call(host, "peerLinks.list", json!({}), move |app, tx, result| {
        let links = result.map_err(|error| error.to_string()).map(|reply| {
            reply["links"].as_array().into_iter().flatten().filter_map(Link::read).collect()
        });
        state(app).links.by_id.insert(id, links);
        tx.animated();
    });
}

/// A link as a map shows it.
pub struct LinkedMachine {
    pub environment: String,
    pub label: String,
    /// How it stands, in words and as a colour.
    pub words: String,
    pub color: Color,
}

/// What `environment` is linked with, as far as this app may see and has asked.
pub fn linked_machines(app: &App, environment: &str) -> Vec<LinkedMachine> {
    let links = app.get::<Connections>().links.by_id.get(environment);
    let links = links.and_then(|links| links.as_ref().ok()).into_iter().flatten();
    let now = now_ms();
    links
        .map(|link| {
            let health = link.health(now);
            let access = link_dialog::access_label(app, &link.access);
            LinkedMachine {
                environment: link.environment.clone(),
                label: link.label.clone(),
                words: format!("{access} · {}", health.words(app)),
                color: health.color(app),
            }
        })
        .collect()
}

pub fn refresh_links(app: &mut App) {
    for host in hosts(app) {
        refresh(app, &host.id);
    }
}

pub fn link_status(app: &App, host: &Host) -> Option<El> {
    match app.get::<Connections>().links.by_id.get(&host.id) {
        None => Some(crate::note(app, t(app, "Loading linked environments…", &[])).role("status")),
        Some(Err(reason)) => {
            let id = host.id.clone();
            let retry = Button::new(t(app, "Reload", &[]))
                .key("reload-links")
                .kind(ButtonKind::Outline)
                .size(ButtonSize::Sm)
                .on_press(move |app, _| refresh(app, &id));
            Some(
                row()
                    .w_full()
                    .gap(12.0)
                    .items_center()
                    .child(crate::note(app, reason).grow(1.0).shrink())
                    .child(retry.build(app)),
            )
        }
        Some(Ok(_)) => None,
    }
}

pub fn link_button(app: &App, host: &Host) -> Option<El> {
    if !host.may_link {
        return None;
    }
    let id = host.id.clone();
    Some(
        Button::new(t_in(app, "verb, links an environment", "Link", &[]))
            .key(format!("link-{id}"))
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Sm)
            .lead(Icon::Plus)
            .on_press(move |app, tx| link_dialog::open(app, tx, &id))
            .build(app),
    )
}

pub fn section(app: &App, host: &Host, several: bool) -> El {
    let title = t(app, "Linked environments", &[]);
    let title =
        if several { format!("{title} · {}", machine::label(app, &host.id)) } else { title };
    let mut section = SettingsSection::new(title);
    if let Some(link) = link_button(app, host) {
        section = section.action(link);
    }
    let said = |title: &str, words: Option<String>| {
        let row = SettingsRow::new(format!("links-state-{}", host.id), t(app, title, &[]));
        match words {
            Some(words) => row.description(words).build(app),
            None => row.build(app),
        }
    };
    section = match app.get::<Connections>().links.by_id.get(&host.id) {
        None => section.row(said("Loading linked environments…", None).role("status")),
        Some(Err(error)) => {
            section.row(said("Could not load linked environments", Some(error.clone())))
        }
        Some(Ok(links)) if links.is_empty() => {
            let words = "Link another machine running T3 Code, such as a VPS, so agents here can launch and drive threads there.";
            section.row(said("No linked environments", Some(t(app, words, &[]))))
        }
        Some(Ok(links)) => section.rows(links.iter().enumerate().map(|(index, link)| {
            let key = format!("link-{}-{}", host.id, link.environment);
            motion::list_item(entry(app, host, link), index).key(key)
        })),
    };
    let id = host.id.clone();
    section
        .build(app)
        .key(format!("linked-environments-{}", host.id))
        .on_mount(move |app: &mut App, _: &mut Tx| refresh(app, &id))
}

fn entry(app: &App, host: &Host, link: &Link) -> El {
    let c = &app.colors;
    let health = link.health(now_ms());
    let dot = health.color(app);
    let access = link_dialog::access_label(app, &link.access);
    let name = text(link.label.clone()).font(font::BODY_MEDIUM).color(c.text).truncate().shrink();
    let name = row().gap(8.0).items_center().child(t3_ui::status_dot(dot, 7.0)).child(name);
    let urls = text(link.urls.join(", ")).font(font::SMALL).color(c.text_faint).truncate();
    let words = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(3.0)
        .child(name)
        .child(crate::note(app, format!("{access} · {}", health.words(app))))
        .child(urls);
    let forget = forget_button(app, host, &link.environment, &link.label);
    row().w_full().px(16.0).py(12.0).gap(16.0).items_center().child(words).children(forget)
}

pub fn forget_button(app: &App, host: &Host, target: &str, label: &str) -> Option<El> {
    host.may_link.then(|| {
        let ends = (host.id.clone(), target.to_owned());
        let busy = app.get::<Connections>().links.forgetting.contains(&ends);
        let label = label.to_owned();
        Button::new(t(app, if busy { "Forgetting…" } else { "Forget" }, &[]))
            .key(format!("forget-{target}"))
            .kind(ButtonKind::DangerOutline)
            .size(ButtonSize::Xs)
            .disabled(busy)
            .on_press(move |app, tx| ask_forget(app, tx, ends.clone(), label.clone()))
            .build(app)
    })
}

fn ask_forget(app: &mut App, tx: &mut Tx, ends: (EnvironmentId, String), label: String) {
    let title = t(app, "Forget {label}?", &[("label", label.as_str().into())]);
    let words =
        "Agents here stop working there, and their session on {label} ends too if it answers.";
    let question = Confirm::new(title)
        .body(t(app, words, &[("label", label.as_str().into())]))
        .action(t(app, "Forget", &[]))
        .cancel_label(t(app, "Cancel", &[]))
        .danger()
        .on_confirm(move |app, tx| forget(app, tx, ends.clone(), label.clone()));
    t3_ui::confirm(app, tx, question);
}

fn forget(app: &mut App, tx: &mut Tx, ends: (EnvironmentId, String), label: String) {
    if !state(app).links.forgetting.insert(ends.clone()) {
        return;
    }
    tx.animated();
    let payload = json!({ "environmentId": ends.1 });
    let host = ends.0.clone();
    app.call(&host, "peerLinks.unlink", payload, move |app, tx, result| {
        state(app).links.forgetting.remove(&ends);
        tx.animated();
        let toast = match result {
            Ok(reply) => {
                refresh(app, &ends.0);
                if reply["removed"] != true || reply["endedThere"] == true {
                    return;
                }
                let label = [("label", label.as_str().into())];
                let words = "Revoke \"T3 Code · …\" in {label}'s Sharing & access to end the session there too.";
                Toast::warning(t(app, "{label} did not answer", &label))
                    .description(t(app, words, &label))
            }
            Err(error) => Toast::error(t(app, "Could not forget the link", &[]))
                .description(error.to_string()),
        };
        t3_ui::toast(app, tx, toast);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_says_what_is_wrong_before_what_is_near() {
        let read = |status: &str, error: Value| {
            let value = json!({
                "environmentId": "e", "label": "Box", "urls": ["https://box"], "access": "auto",
                "expiresAt": "2026-01-11T00:00:00.000Z", "status": status, "lastError": error,
            });
            Link::read(&value).unwrap()
        };
        let ends = parse_time("2026-01-11T00:00:00.000Z").unwrap();
        let good = read("reachable", Value::Null);
        assert_eq!(good.health(ends - 10 * DAY), Health::Reachable);
        assert_eq!(good.health(ends - WARN_DAYS * DAY), Health::Expiring(5));
        assert_eq!(good.health(ends - 1), Health::Expiring(1));
        assert_eq!(good.health(ends), Health::Expired);
        assert_eq!(read("reachable", json!("no")).health(ends - 1), Health::Failing("no"));
        assert_eq!(read("unreachable", Value::Null).health(ends - 1), Health::Unreachable(None));
        assert_eq!(read("expired", json!("no")).health(0), Health::Expired);
    }
}
