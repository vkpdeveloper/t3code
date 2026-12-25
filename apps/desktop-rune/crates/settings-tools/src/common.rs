//! Small pieces the pages share.

use rune::{El, Tx, col, row, text};
use serde_json::{Value, json};
use t3_core::{App, RpcError};
use t3_prefs::server;
use t3_ui::{Icon, Toast, font, icon, status_dot, toast};

/// A row for a thing with an icon and a state: what it is, a line on how it is doing, and controls.
pub struct Item {
    pub key: String,
    pub mark: El,
    /// The state's color, as a dot on the mark.
    pub dot: Option<rune::Color>,
    pub title: String,
    pub after: Vec<El>,
    pub about: El,
    pub control: Option<El>,
}

impl Item {
    pub fn build(self, app: &App) -> El {
        let c = &app.colors;
        let dot = self.dot.map(|dot| {
            let ring = row().padding(2.0).radius(5.0).fill(c.overlay).child(status_dot(dot, 6.0));
            ring.pin(None, None, Some(-3.0), Some(-3.0))
        });
        let mark = row().size(20.0, 20.0).items_center().justify_center().child(self.mark);
        let title = text(self.title).font(font::BODY_MEDIUM).color(c.text).truncate().shrink();
        let head = row()
            .w_full()
            .min_h(20.0)
            .gap(8.0)
            .items_center()
            .child(mark.children(dot))
            .child(title)
            .children(self.after);
        row()
            .key(self.key)
            .w_full()
            .min_h(44.0)
            .px(16.0)
            .py(10.0)
            .gap(16.0)
            .items_center()
            .child(col().grow(1.0).min_w(0.0).shrink().gap(4.0).child(head).child(self.about))
            .children(self.control)
    }
}

/// Something fetched from the server for one page.
#[derive(Clone, Debug, Default)]
pub enum Load<T> {
    #[default]
    Loading,
    Ready(T),
    Failed(String),
}

impl<T> Load<T> {
    pub fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(value) => Some(value),
            _ => None,
        }
    }

    /// Keeps what is on screen when only the refresh failed.
    pub fn settle(&mut self, result: Result<T, RpcError>) {
        match result {
            Ok(value) => *self = Self::Ready(value),
            Err(_) if self.ready().is_some() => {}
            Err(why) => *self = Self::Failed(why.to_string()),
        }
    }
}

/// A settings page: its sections under one another. `load` runs each time the page opens.
pub fn page(
    key: &'static str,
    sections: impl IntoIterator<Item = (&'static str, El)>,
    load: fn(&mut App, &mut Tx),
) -> El {
    col()
        .key(key)
        .w_full()
        .gap(32.0)
        .on_mount(move |app: &mut App, tx: &mut Tx| {
            app.get_mut::<Revealed>().0.clear();
            load(app, tx);
        })
        .children(sections.into_iter().map(|(key, section)| section.key(key)))
}

/// [`t3_prefs::t`] for the usual case of names in the text. Counts take [`t3_prefs::t!`].
pub fn t(app: &App, source: &str, names: &[(&str, &str)]) -> String {
    let names: Vec<_> = names.iter().map(|(name, value)| (*name, (*value).into())).collect();
    t3_prefs::t(app, source, &names)
}

pub fn muted(app: &App, line: impl Into<String>) -> El {
    text(line.into()).font(font::SMALL).color(app.colors.text_muted).wrap()
}

pub fn problem(app: &App, line: impl Into<String>) -> El {
    text(line.into()).font(font::SMALL).color(app.colors.error).wrap()
}

/// A small icon and a line of text, for a state or a warning.
pub fn marked(mark: Icon, ink: rune::Color, line: El) -> El {
    row().gap(6.0).items_start().child(icon(mark, 14.0).color(ink).mt(1.5)).child(line.shrink())
}

pub fn failed(app: &mut App, tx: &mut Tx, title: impl Into<String>, why: impl Into<String>) {
    toast(app, tx, Toast::error(title).description(why));
}

/// Saves settings and says how it went, for forms that stay open until the server agrees.
/// `secrets` are cut out of whatever the server says, since it may quote what it refused.
pub fn save_settings(
    app: &App,
    environment: &str,
    patch: Value,
    secrets: Vec<String>,
    reply: impl FnOnce(&mut App, &mut Tx, Result<(), String>) + Send + 'static,
) {
    app.call(
        environment,
        "server.updateSettings",
        json!({"patch": patch}),
        move |app, tx, done| {
            reply(app, tx, done.map(drop).map_err(|why| without(&why.to_string(), &secrets)));
        },
    );
}

pub fn without(message: &str, secrets: &[String]) -> String {
    let shown = secrets.iter().filter(|secret| !secret.is_empty());
    shown.fold(message.to_owned(), |message, secret| {
        message.replace(secret.as_str(), "\u{2022}\u{2022}\u{2022}\u{2022}")
    })
}

pub fn string(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

/// Reads a text the server may have written as an Effect `Option`.
pub fn optional(value: &Value) -> Option<String> {
    let value = if value["_tag"] == "Some" { &value["value"] } else { value };
    value.as_str().filter(|text| !text.is_empty()).map(str::to_owned)
}

pub fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map_or(&[], Vec::as_slice)
}

/// Private texts the person chose to see, until the page closes.
#[derive(Default)]
struct Revealed(std::collections::HashSet<String>);

pub fn register(app: &mut App) {
    app.insert(Revealed::default());
}

pub fn is_revealed(app: &App, key: &str) -> bool {
    app.get::<Revealed>().0.contains(key)
}

pub fn toggle_revealed(app: &mut App, key: &str) {
    let revealed = &mut app.get_mut::<Revealed>().0;
    if !revealed.remove(key) {
        revealed.insert(key.to_owned());
    }
}

/// An account name shown as dots until pressed, so a shared screen does not give it away.
pub fn hidden(app: &App, key: &str, value: &str, reveal: &str, hide: &str) -> El {
    let c = &app.colors;
    let on = is_revealed(app, key);
    let shown = if on { value.to_owned() } else { "\u{2022}".repeat(8) };
    let what = t(app, if on { hide } else { reveal }, &[]);
    let owned = key.to_owned();
    row()
        .key(key.to_owned())
        .min_w(0.0)
        .shrink()
        .radius(3.0)
        .focusable(true)
        .focus_ring(1.5, 1.0, c.focus)
        .role("button")
        .label(what.clone())
        .help(what)
        .child(text(shown).font(font::SMALL).color(c.text_muted).truncate().shrink())
        .on_press(move |app: &mut App, _: &mut Tx| toggle_revealed(app, &owned))
}

/// Why a setting cannot be changed here, when an organization's policy sets it.
pub fn policy_lock(app: &App, environment: &str, path: &str) -> Option<String> {
    let policy = server::config(app, environment)?.get("managedPolicy")?;
    let locks = |locked: &str| {
        let inside = |outer: &str, inner: &str| {
            inner.strip_prefix(outer).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        };
        inside(locked, path) || inside(path, locked)
    };
    let locked = list(policy, "lockedSettings").iter().filter_map(Value::as_str).any(locks);
    let organization = policy["organization"].as_str()?;
    locked.then(|| t3_prefs::t!(app, "Managed by {organization}.", organization = organization))
}

/// Whether the element under `key` was narrower than `width` when last laid out.
pub fn narrow(key: &str, width: f32) -> bool {
    rune::memo::layout_with(key, move |rect| rect[2] > 0.0 && rect[2] < width).unwrap_or(false)
}

/// Turns a control off and says why on hover and focus, or leaves it as it is.
pub fn explained(app: &App, reason: Option<String>, control: El) -> El {
    let Some(reason) = reason else { return control };
    row()
        .items_center()
        .focusable(true)
        .radius(6.0)
        .focus_ring(1.5, 0.0, app.colors.focus)
        .role("group")
        .label(reason.clone())
        .help(reason)
        .child(row().items_center().disabled(true).opacity(0.5).child(control))
}

/// A small dot and a word, with the whole story on hover.
pub fn noted(
    app: &App,
    dot: rune::Color,
    label: impl Into<String>,
    detail: impl Into<String>,
) -> El {
    let c = &app.colors;
    row()
        .gap(6.0)
        .items_center()
        .focusable(true)
        .radius(3.0)
        .focus_ring(1.5, 0.0, c.focus)
        .help(detail.into())
        .child(status_dot(dot, 8.0))
        .child(text(label.into()).font(font::SMALL).color(c.text_muted).truncate().shrink())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_error_never_repeats_a_secret() {
        let said = without("Expected a token, got \"hunter2\"", &["hunter2".into(), String::new()]);
        assert_eq!(said, "Expected a token, got \"\u{2022}\u{2022}\u{2022}\u{2022}\"");
    }

    #[test]
    fn optional_text_reads_every_encoding() {
        assert_eq!(
            optional(&json!({"_id": "Option", "_tag": "Some", "value": "a"})),
            Some("a".into())
        );
        assert_eq!(optional(&json!({"_id": "Option", "_tag": "None"})), None);
        assert_eq!(optional(&json!("a")), Some("a".into()));
        assert_eq!(optional(&Value::Null), None);
    }
}
