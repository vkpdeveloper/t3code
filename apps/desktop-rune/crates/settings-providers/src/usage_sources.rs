//! Places outside the providers that usage quotas are read from.

use rune::row;
use rune::{El, TextEdit, Tx, el};
use serde_json::{Map, Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::{server, t};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Confirm, Dialog, FieldSize, Icon, SettingsRow, SettingsSection,
    close, confirm, input, labelled, open,
};

use crate::address;
use crate::instances::unused;
use crate::page::environment_label;
use crate::secret::{SecretEdit, SecretInput, Typed};

#[derive(Default)]
pub struct Adding {
    env: Option<EnvironmentId>,
    is_http: bool,
    url: TextEdit,
    label: TextEdit,
    key: SecretEdit,
}

const DIALOG: &str = "usage-source";

fn kind(is_http: bool) -> &'static str {
    if is_http { "http" } else { "cliproxy" }
}

fn text<'a>(source: &'a Value, key: &str) -> &'a str {
    source.get(key).and_then(Value::as_str).unwrap_or_default()
}

pub fn view(app: &App, env: &EnvironmentId) -> El {
    dialog(app);
    let add = |label: &str, is_http: bool| {
        let to = env.clone();
        Button::new(t!(app, label))
            .key(format!("usage-add-{}", kind(is_http)))
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Sm)
            .lead(Icon::Plus)
            .on_press(move |app, tx| {
                *app.get_mut::<Adding>() =
                    Adding { env: Some(to.clone()), is_http, ..Adding::default() };
                open(app, tx, DIALOG);
            })
            .build(app)
    };
    let actions = row().gap(8.0).child(add("Add hub", false)).child(add("Add HTTP source", true));
    let sources = &server::settings(app, env).usage_limit_sources;
    let mut rows: Vec<El> = sources.iter().map(|(id, source)| line(app, env, id, source)).collect();
    if rows.is_empty() {
        let none = t!(app, "No usage sources configured.");
        rows.push(SettingsRow::new("usage-none", none).build(app));
    }
    let section = SettingsSection::new(t!(app, "Usage providers")).action(actions).rows(rows);
    el().key("usage-providers").w_full().child(section.build(app))
}

fn line(app: &App, env: &EnvironmentId, id: &str, source: &Value) -> El {
    let url = text(source, "url");
    let label = Some(text(source, "label").trim()).filter(|label| !label.is_empty());
    let label = label.unwrap_or(url).to_owned();
    let name = if text(source, "kind") == "http" {
        t!(app, "HTTP quota source")
    } else {
        "CLI Proxy".into()
    };
    let mut about =
        if source["enabled"] == false { t!(app, "{name} · Disabled", name = name) } else { name };
    if label != url {
        about = format!("{about} · {url}");
    }
    let (to, own, called) = (env.clone(), id.to_owned(), label.clone());
    let remove = Button::new(t!(app, "Remove"))
        .key(format!("usage-{id}-remove"))
        .size(ButtonSize::Xs)
        .kind(ButtonKind::Ghost)
        .on_press(move |app, tx| {
            let words =
                "The saved connection and its credentials are removed from this environment.";
            let (to, own) = (to.clone(), own.clone());
            let question = Confirm::new(t!(app, "Remove {label}?", label = &called))
                .body(t!(app, words))
                .action(t!(app, "Remove"))
                .danger()
                .on_confirm(move |app, tx| save(app, tx, &to, &own, Value::Null));
            confirm(app, tx, question);
        });
    SettingsRow::new(format!("usage-{id}"), label)
        .description(about)
        .control(remove.build(app))
        .build(app)
}

fn save(app: &mut App, tx: &mut Tx, env: &EnvironmentId, id: &str, source: Value) {
    let sources = Map::from_iter([(id.to_owned(), source)]);
    let patch = Map::from_iter([("usageLimitSources".to_owned(), sources.into())]);
    server::patch(app, tx, env, patch);
}

/// The id of the same source, or one no other source uses: settings merge by id.
fn id_for(is_http: bool, url: &str, sources: &Map<String, Value>) -> String {
    let kind = kind(is_http);
    let same = |source: &Value| text(source, "kind") == kind && text(source, "url") == url;
    if let Some((id, _)) = sources.iter().find(|(_, source)| same(source)) {
        return id.clone();
    }
    let host = address::parse(url).map_or_else(|| url.to_lowercase(), |url| url.host);
    let mut slug = String::new();
    for c in host.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-' {
            slug.push(c);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-');
    let slug = if slug.is_empty() { "source" } else { slug };
    unused(&format!("{kind}-{slug}"), "-", &sources.keys().cloned().collect())
}

impl Adding {
    fn is_ready(&self) -> bool {
        let url = self.url.text.trim();
        let url_ok = if self.is_http {
            address::parse(url).is_some_and(|url| !url.has_login)
        } else {
            !url.is_empty()
        };
        let key_ok = self.key.typed() != Typed::InvalidReference;
        url_ok && key_ok && (self.is_http || !self.key.is_empty())
    }
}

fn add(app: &mut App, tx: &mut Tx) {
    let now = app.get::<Adding>();
    let Some(env) = now.env.clone().filter(|_| now.is_ready()) else { return };
    let url = now.url.text.trim();
    let id = id_for(now.is_http, url, &server::settings(app, &env).usage_limit_sources);
    let key = now.key.value();
    let mut source = json!({
        "kind": kind(now.is_http),
        "url": url,
        "managementKey": if key.is_null() { "".into() } else { key },
        "enabled": true,
    });
    let label = now.label.text.trim();
    if !label.is_empty() {
        source["label"] = label.into();
    }
    save(app, tx, &env, &id, source);
    close(app, tx, DIALOG);
}

fn dialog(app: &App) {
    let now = app.get::<Adding>();
    let Some(env) = &now.env else { return };
    let label = environment_label(app, env);
    let hub = "Show the quota of every Codex, Claude, and Grok account the hub pools, next to the \
               providers on {environmentLabel}. The key stays on that server.";
    let http = "Read quotas from an endpoint on {environmentLabel}.";
    let (title, words, url, key, add_label) = if now.is_http {
        ("Add an HTTP quota source", http, "Endpoint URL", "Bearer token (optional)", "Add source")
    } else {
        ("Add a CLIProxyAPI hub", hub, "Hub URL", "Management key", "Add hub")
    };
    let words = t!(app, words, environmentLabel = label);
    Dialog::new(DIALOG, t!(app, title)).description(words).width(448.0).build(app, |dialog| {
        let title = t!(app, url);
        let url = input(&now.url, title.clone(), FieldSize::Md)
            .placeholder("https://hub.example.ts.net:8318")
            .autofocus()
            .on_edit(|app: &mut App| &mut app.get_mut::<Adding>().url)
            .on_submit(add)
            .build(&app.kit)
            .key("usage-url");
        let name = t!(app, key);
        let secret = SecretInput {
            key: "usage-key".into(),
            label: name.clone(),
            env,
            placeholder: String::new(),
        };
        let secret =
            secret.build(app, &now.key, |app: &mut App| &mut app.get_mut::<Adding>().key, None);
        let label = t!(app, "Label (optional)");
        let own = input(&now.label, label.clone(), FieldSize::Md)
            .placeholder(t!(app, "Defaults to the hub's host name"))
            .on_edit(|app: &mut App| &mut app.get_mut::<Adding>().label)
            .on_submit(add)
            .build(&app.kit)
            .key("usage-label");
        let save = Button::new(t!(app, add_label))
            .key("usage-save")
            .primary()
            .disabled(!now.is_ready())
            .on_press(add);
        dialog
            .child(labelled(app, title, url, None))
            .child(labelled(app, name, secret, None))
            .child(labelled(app, label, own, None))
            .cancel(t!(app, "Cancel"))
            .action(save)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_keeps_its_id_and_never_takes_anothers() {
        let hub = json!({ "kind": "cliproxy", "url": "https://hub.example:8318" });
        let sources = Map::from_iter([("cliproxy-hub.example-8318".to_owned(), hub)]);
        let id = |http, url| id_for(http, url, &sources);
        assert_eq!(id(false, "https://hub.example:8318"), "cliproxy-hub.example-8318");
        assert_eq!(id(false, "https://hub.example:8318/v2"), "cliproxy-hub.example-8318-2");
        assert_eq!(id(true, "https://quota.example/x"), "http-quota.example");
        assert_eq!(id(false, "???"), "cliproxy-source");
    }
}
