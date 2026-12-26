//! Places outside the providers that usage quotas are read from.

use rune::{El, TextEdit, Tx, el, row};
use serde_json::{Map, Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::{server, t};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Confirm, Dialog, FieldSize, Icon, MenuItem, SettingsRow,
    SettingsSection, close, confirm, input, labelled, menu, open, switch,
};

use crate::address;
use crate::instances::unused;
use crate::page::environment_label;
use crate::secret::{SecretEdit, SecretInput, Typed};

#[derive(Default)]
pub struct Adding {
    env: Option<EnvironmentId>,
    is_http: bool,
    editing: Option<String>,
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
    let add = Button::new(t!(app, "Add source"))
        .key("usage-add")
        .size(ButtonSize::Sm)
        .lead(Icon::Plus)
        .build(app);
    let actions = menu(app, "usage-add-menu", add, |menu| {
        menu.items([false, true].map(|is_http| {
            let to = env.clone();
            let detail =
                if is_http { "Limits from a JSON endpoint" } else { "Limits for pooled accounts" };
            MenuItem::new(kind_label(app, is_http)).detail(t!(app, detail)).on_select(
                move |app, tx| {
                    *app.get_mut::<Adding>() =
                        Adding { env: Some(to.clone()), is_http, ..Adding::default() };
                    open(app, tx, DIALOG);
                },
            )
        }))
    });
    let sources = &server::settings(app, env).usage_limit_sources;
    let mut rows: Vec<El> = sources.iter().map(|(id, source)| line(app, env, id, source)).collect();
    if rows.is_empty() {
        rows.push(SettingsRow::new("usage-none", t!(app, "No usage sources yet")).build(app));
    }
    let section = SettingsSection::new(t!(app, "Usage sources"))
        .description(t!(
            app,
            "Other places to read subscription limits from. They show in Usage → Limits."
        ))
        .action(actions)
        .rows(rows);
    el().key("usage-providers").w_full().child(section.build(app))
}

fn kind_label(app: &App, http: bool) -> String {
    if http { t!(app, "HTTP quota source") } else { t!(app, "CLIProxyAPI hub") }
}

fn name(source: &Value) -> String {
    let url = text(source, "url");
    let label = text(source, "label").trim();
    if label.is_empty() {
        address::parse(url).map_or_else(|| url.to_owned(), |url| url.host)
    } else {
        label.to_owned()
    }
}

fn line(app: &App, env: &EnvironmentId, id: &str, source: &Value) -> El {
    let label = name(source);
    let enabled = source["enabled"] != false;
    let about =
        format!("{} · {}", kind_label(app, text(source, "kind") == "http"), text(source, "url"));
    let (to, own) = (env.clone(), id.to_owned());
    let toggle =
        switch(app, format!("usage-{id}-on"), label.clone(), enabled, move |app, on, tx| {
            if let Some(mut source) =
                server::settings(app, &to).usage_limit_sources.get(&own).cloned()
            {
                source["enabled"] = on.into();
                save(app, tx, &to, &own, source);
            }
        });
    let (to, own) = (env.clone(), id.to_owned());
    let edit = Button::icon(Icon::Pencil, t!(app, "Edit {name}", name = &label))
        .key(format!("usage-{id}-edit"))
        .size(ButtonSize::Sm)
        .kind(ButtonKind::GhostMuted)
        .on_press(move |app, tx| {
            let Some(saved) = server::settings(app, &to).usage_limit_sources.get(&own) else {
                return;
            };
            let draft = Adding {
                env: Some(to.clone()),
                editing: Some(own.clone()),
                is_http: text(saved, "kind") == "http",
                url: TextEdit::new(text(saved, "url")),
                label: TextEdit::new(text(saved, "label")),
                key: SecretEdit::of(&saved["managementKey"]),
            };
            *app.get_mut::<Adding>() = draft;
            open(app, tx, DIALOG);
        });
    let (to, own, called) = (env.clone(), id.to_owned(), label.clone());
    let remove = Button::icon(Icon::Trash2, t!(app, "Remove {name}", name = &label))
        .key(format!("usage-{id}-remove")).size(ButtonSize::Sm).kind(ButtonKind::GhostDanger)
        .on_press(move |app, tx| {
            let words = "Its limits no longer show in Usage. Any key stored on {environmentLabel} is deleted.";
            let (to, own) = (to.clone(), own.clone());
            let question = Confirm::new(t!(app, "Remove {label}?", label = &called))
                .body(t!(app, words, environmentLabel = environment_label(app, &to)))
                .action(t!(app, "Remove"))
                .danger()
                .on_confirm(move |app, tx| save(app, tx, &to, &own, Value::Null));
            confirm(app, tx, question);
        });
    let mut setting = SettingsRow::new(format!("usage-{id}"), label).description(about).control(
        row().gap(6.0).items_center().child(edit.build(app)).child(remove.build(app)).child(toggle),
    );
    if enabled
        && let Some(error) = server::config(app, env)
            .and_then(|c| c.get("usageLimitSources")?.as_array())
            .and_then(|sources| sources.iter().find(|s| s["id"] == id))
            .and_then(|reading| reading["error"].as_str())
    {
        setting = setting.status(crate::fields::error_line(app, error));
    }
    setting.build(app)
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
    fn source(&self, sources: &Map<String, Value>) -> Result<Value, &'static str> {
        let url = self.url.text.trim();
        if address::parse(url).is_none_or(|url| url.has_login) {
            return Err("Enter an http:// or https:// URL without a user name or password.");
        }
        let saved = match &self.editing {
            Some(id) => Some(sources.get(id).ok_or("This usage source no longer exists.")?),
            None => None,
        };
        if sources.iter().any(|(id, source)| {
            Some(id) != self.editing.as_ref()
                && source["kind"] == kind(self.is_http)
                && source["url"] == url
        }) {
            return Err("Another source already uses this URL.");
        }
        let moved = saved.is_some_and(|source| source["url"] != url);
        let key = match self.key.typed() {
            Typed::InvalidReference => return Err("Enter a valid secret reference."),
            Typed::Value(value) => value,
            Typed::Unchanged if moved => {
                if self.key.value().is_object() {
                    return Err(
                        "This secret was saved for the old URL. Pick another one, or remove this source and add it again.",
                    );
                }
                if !self.is_http {
                    return Err("The saved key isn't sent to a new URL. Enter it again.");
                }
                "".into()
            }
            Typed::Unchanged => {
                saved.map(|s| s["managementKey"].clone()).unwrap_or_else(|| "".into())
            }
        };
        if !self.is_http && !crate::secret::is_stored(&key) {
            return Err("Enter the management key.");
        }
        Ok(json!({
            "kind": kind(self.is_http), "url": url, "managementKey": key,
            "enabled": saved.is_none_or(|s| s["enabled"] != false),
        }))
    }
}

fn add(app: &mut App, tx: &mut Tx) {
    let now = app.get::<Adding>();
    let Some(env) = now.env.clone() else { return };
    let sources = &server::settings(app, &env).usage_limit_sources;
    let Ok(mut source) = now.source(sources) else { return };
    let id =
        now.editing.clone().unwrap_or_else(|| id_for(now.is_http, now.url.text.trim(), sources));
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
    let sources = &server::settings(app, env).usage_limit_sources;
    let saved = now.editing.as_ref().and_then(|id| sources.get(id));
    let hub = "Shows the limits of every Codex, Claude, and Grok account the hub pools. {environmentLabel} reads it and stores the key.";
    let http =
        "Shows the limits an endpoint reports. {environmentLabel} reads it and stores the token.";
    let (title, words, url, key) = if now.is_http {
        ("Add an HTTP quota source", http, "Endpoint URL", "Bearer token (optional)")
    } else {
        ("Add a CLIProxyAPI hub", hub, "Hub URL", "Management key")
    };
    let title = saved.map_or_else(|| t!(app, title), |s| t!(app, "Edit {name}", name = name(s)));
    let add_label = if now.editing.is_some() { "Save" } else { "Add source" };
    let problem = now.source(sources).err();
    let words = t!(app, words, environmentLabel = label);
    Dialog::new(DIALOG, title).description(words).width(448.0).build(app, |dialog| {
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
        let label = t!(app, "Name (optional)");
        let own = input(&now.label, label.clone(), FieldSize::Md)
            .placeholder(t!(app, "If empty, uses the host name"))
            .on_edit(|app: &mut App| &mut app.get_mut::<Adding>().label)
            .on_submit(add)
            .build(&app.kit)
            .key("usage-label");
        let save = Button::new(t!(app, add_label))
            .key("usage-save")
            .primary()
            .disabled(problem.is_some())
            .on_press(add);
        let dialog = if let Some(reason) = problem.filter(|_| !now.url.text.trim().is_empty()) {
            dialog.child(crate::fields::error_line(app, t!(app, reason)))
        } else if now.is_http
            && now.key.typed() == Typed::Unchanged
            && saved.is_some_and(|s| {
                s["url"] != now.url.text.trim() && crate::secret::is_stored(&s["managementKey"])
            })
        {
            let note =
                "The saved token isn't sent to a new URL. Enter it again if the new URL needs it.";
            dialog.child(
                rune::text(t!(app, note))
                    .font(t3_ui::font::SMALL)
                    .color(app.colors.text_muted)
                    .wrap(),
            )
        } else {
            dialog
        };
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
    fn moving_a_source_never_sends_its_old_key_to_the_new_url() {
        let source = json!({"kind":"http","url":"https://old.test","managementKey":"redacted","enabled":false});
        let sources = Map::from_iter([("one".into(), source)]);
        let mut draft = Adding {
            editing: Some("one".into()),
            is_http: true,
            url: TextEdit::new("https://old.test"),
            ..Default::default()
        };
        assert_eq!(draft.source(&sources).unwrap()["managementKey"], "redacted");
        draft.url = TextEdit::new("https://new.test");
        let changed = draft.source(&sources).unwrap();
        assert_eq!(changed["managementKey"], "");
        assert_eq!(changed["enabled"], false);
        draft.is_http = false;
        assert!(draft.source(&sources).is_err());
    }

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
