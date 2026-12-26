//! Finding an agent in the ACP registry, and getting it ready on the environment.

use std::time::Duration;

use rune::{El, Key, ScrollSpec, TextEdit, Tx, col, el, row, text};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::{server, t, t_in};
use t3_ui::{
    Button, ButtonKind, ButtonSize, FieldSize, Icon, Tone, after, agent_icon, font, notice,
    open_link, search_input,
};

use crate::add;
use crate::address;
use crate::catalog::{ACP_REGISTRY, is_built_in_agent};
use crate::form::Config;
use crate::instances::registry_agent;

const PAUSE: Duration = Duration::from_millis(300);
const LONGEST_QUERY: usize = 120;
const MOST_AGENTS: usize = 512;

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub distribution: String,
    pub website: Option<String>,
    pub repository: Option<String>,
    icon: Option<String>,
}

#[derive(Default)]
pub struct Search {
    query: TextEdit,
    /// What the last request asked for. `None` before the first one.
    asked: Option<String>,
    /// Drops the answers to requests that another one has replaced.
    number: u64,
    edits: u64,
    results: Option<Vec<Agent>>,
    pending: bool,
    problem: Option<String>,
    pub preparing: Option<String>,
}

fn now(app: &mut App, draft: u64) -> Option<&mut Search> {
    Some(&mut add::draft_mut(app, draft)?.search)
}

fn query(search: &Search) -> String {
    search.query.text.trim().chars().take(LONGEST_QUERY).collect()
}

/// Asks unless this was the last question already.
pub fn search(app: &mut App, env: &EnvironmentId, draft: u64, again: bool) {
    let Some(search) = now(app, draft) else { return };
    let query = query(search);
    if !again && search.asked.as_ref() == Some(&query) {
        return;
    }
    search.asked = Some(query.clone());
    search.number += 1;
    search.pending = true;
    search.problem = None;
    let number = search.number;
    let payload = if query.is_empty() {
        json!({ "query": "", "limit": MOST_AGENTS })
    } else {
        json!({ "query": query })
    };
    app.call(env, "server.searchAcpRegistry", payload, move |app, _, reply| {
        let Some(search) = now(app, draft).filter(|search| search.number == number) else { return };
        search.pending = false;
        match reply {
            Ok(mut found) => {
                let agents: Vec<Agent> =
                    serde_json::from_value(found["agents"].take()).unwrap_or_default();
                let agents = agents.into_iter().filter(|agent| !is_built_in_agent(&agent.id));
                search.results = Some(agents.collect());
            }
            Err(why) => search.problem = Some(why.to_string()),
        }
    });
}

fn typed(app: &mut App, env: &EnvironmentId, draft: u64) {
    let Some(typing) = now(app, draft) else { return };
    typing.edits += 1;
    let (edits, env) = (typing.edits, env.clone());
    after(app, PAUSE, move |app, _| {
        if now(app, draft).is_some_and(|now| now.edits == edits) {
            search(app, &env, draft, false);
        }
    });
}

/// The settings an agent from the registry is saved with.
pub fn config(agent: &Agent) -> Config {
    let mut config = Config::new();
    config.insert("agentId".into(), agent.id.as_str().into());
    config.insert("distribution".into(), "auto".into());
    if let Some(icon) = agent.icon.as_ref().filter(|icon| is_official_icon(icon)) {
        config.insert("registryIconUrl".into(), icon.as_str().into());
    }
    config
}

fn is_official_icon(url: &str) -> bool {
    url.starts_with("https://")
        && address::parse(url)
            .is_some_and(|url| url.host == "cdn.agentclientprotocol.com" && !url.has_login)
}

/// Downloads or checks the agent on the environment, then moves on to naming it.
fn prepare(app: &mut App, env: &EnvironmentId, draft: u64, mut agent: Agent) {
    let Some(search) = now(app, draft).filter(|search| search.preparing.is_none()) else { return };
    search.problem = None;
    search.preparing = Some(agent.id.clone());
    let payload = json!({ "agentId": agent.id });
    app.call(env, "server.prepareAcpRegistryAgent", payload, move |app, tx, reply| {
        let Some(search) = now(app, draft) else { return };
        search.preparing = None;
        match reply {
            Ok(ready) => {
                let read = |key: &str| ready[key].as_str().unwrap_or_default().to_owned();
                agent.id = read("agentId");
                agent.version = read("version");
                agent.distribution = read("distribution");
                add::use_agent(app, tx, draft, agent);
            }
            Err(why) => {
                let why = why.to_string();
                let none = why.trim().is_empty();
                let why = if none { t!(app, "The ACP could not be prepared.") } else { why };
                if let Some(search) = now(app, draft) {
                    search.problem = Some(why);
                }
            }
        }
    });
}

pub fn view(app: &App, env: &EnvironmentId, draft: u64, search_now: &Search) -> El {
    let c = &app.colors;
    let busy = search_now.preparing.is_some();
    let (to, again, clear) = (env.clone(), env.clone(), env.clone());
    let field = search_input(&search_now.query, t!(app, "Search ACP Registry"), FieldSize::Sm)
        .placeholder(t!(app, "Search agents…"))
        .disabled(busy)
        .on_edit(move |app: &mut App| {
            typed(app, &to, draft);
            &mut now(app, draft).expect("the dialog keeps its draft").query
        })
        .on_submit(move |app: &mut App, _: &mut Tx| search(app, &again, draft, true))
        .on_key(move |app: &mut App, key, _: &mut Tx| {
            let typed = now(app, draft).filter(|search| !search.query.text.is_empty());
            let Some(typed) = typed.filter(|_| key.key == Key::Escape) else { return false };
            typed.query = TextEdit::default();
            search(app, &clear, draft, false);
            true
        })
        .build(&app.kit)
        .key("registry-query");
    let button = |key: &str, label: &str, kind, local: bool| {
        Button::new(t!(app, label))
            .key(key)
            .size(ButtonSize::Sm)
            .kind(kind)
            .disabled(busy)
            .on_press(move |app, tx| add::type_agent(app, tx, draft, local))
            .build(app)
    };
    let bar = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .child(el().grow(1.0).min_w(160.0).child(field))
        .child(button("registry-manual", "Enter a registry ID", ButtonKind::GhostMuted, false))
        .child(button("registry-local", "Run a local command", ButtonKind::Outline, true));
    let first = env.clone();
    let mut parts = col()
        .key("registry")
        .w_full()
        .gap(12.0)
        .on_mount(move |app: &mut App, _: &mut Tx| search(app, &first, draft, false))
        .child(bar);
    if let Some(problem) = &search_now.problem {
        parts = parts.child(notice(app, Tone::Error, problem.as_str(), None));
    }
    let muted = |words: String| text(words).font(font::ROW).color(c.text_muted);
    match &search_now.results {
        None if search_now.pending => parts.child(
            row().w_full().h(80.0).center().child(muted(t!(app, "Searching the registry..."))),
        ),
        None => parts,
        Some(agents) if agents.is_empty() => {
            let none = text(t!(app, "No compatible agents found")).font(font::BODY_MEDIUM);
            let more = text(t!(app, "Try a broader search.")).font(font::SMALL).color(c.text_muted);
            let card = col().w_full().h(112.0).center().gap(4.0).radius(12.0);
            parts.child(card.border(1.0, c.hairline).child(none.color(c.text)).child(more))
        }
        Some(agents) => {
            let added: Vec<&str> = server::settings(app, env)
                .provider_instances
                .values()
                .filter_map(registry_agent)
                .collect();
            let rows = agents.iter().map(|agent| {
                let added = added.contains(&agent.id.as_str());
                agent_row(app, env, draft, search_now, agent, added)
            });
            let list = col().w_full().pr(8.0).children(rows);
            let scroller = col().key("registry-results").w_full().max_h(256.0);
            parts.child(scroller.scroll(ScrollSpec::default()).child(list))
        }
    }
}

fn agent_row(
    app: &App,
    env: &EnvironmentId,
    draft: u64,
    search_now: &Search,
    agent: &Agent,
    added: bool,
) -> El {
    let c = &app.colors;
    let name = agent.name.as_str();
    let preparing = search_now.preparing.as_ref() == Some(&agent.id);
    let about = agent.website.as_ref().or(agent.repository.as_ref()).filter(|url| !url.is_empty());
    let about = about.map(|url| {
        let url = url.clone();
        let label = t!(app, "About {name}", name = name);
        Button::icon(Icon::ExternalLink, label.clone())
            .key(format!("registry-{}-about", agent.id))
            .size(ButtonSize::Xs)
            .kind(ButtonKind::GhostMuted)
            .tooltip(label)
            .on_press(move |app, tx| open_link(app, tx, &url))
            .build(app)
    });
    let label = if added {
        t!(app, "Added")
    } else if preparing && agent.distribution == "binary" {
        t!(app, "Downloading")
    } else if preparing {
        t!(app, "Preparing")
    } else {
        t_in(app, "verb, adds an agent", "Add", &[])
    };
    let (to, own) = (env.clone(), agent.clone());
    let button = Button::new(label)
        .key(format!("registry-{}-add", agent.id))
        .size(ButtonSize::Xs)
        .kind(if preparing { ButtonKind::Secondary } else { ButtonKind::Outline })
        .disabled(added || search_now.preparing.is_some())
        .on_press(move |app, _| prepare(app, &to, draft, own.clone()));
    let words = (!agent.description.is_empty())
        .then(|| text(agent.description.as_str()).font(font::SMALL).color(c.text_muted).truncate());
    let words = col()
        .grow(1.0)
        .w(0.0)
        .gap(2.0)
        .child(text(name).font(font::ROW_MEDIUM).color(c.text).truncate())
        .children(words);
    row()
        .key(format!("registry-{}", agent.id))
        .w_full()
        .py(10.0)
        .gap(12.0)
        .items_center()
        .child(agent_icon(app, ACP_REGISTRY, 24.0))
        .child(words)
        .children(about)
        .child(button.build(app))
}

pub fn text_of<'a>(config: Option<&'a Config>, key: &str) -> &'a str {
    config.and_then(|config| config.get(key)).and_then(Value::as_str).map_or("", str::trim)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_icons_from_the_registry_are_saved() {
        let config = |icon: &str| {
            config(&Agent { id: "a".into(), icon: Some(icon.into()), ..Agent::default() })
        };
        assert!(
            config("https://cdn.agentclientprotocol.com/a.svg").contains_key("registryIconUrl")
        );
        assert!(
            !config("http://cdn.agentclientprotocol.com/a.svg").contains_key("registryIconUrl")
        );
        assert!(!config("https://example.com/a.svg").contains_key("registryIconUrl"));
    }
}
