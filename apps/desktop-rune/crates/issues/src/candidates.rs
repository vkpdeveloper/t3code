//! Choosing labels and people a tracker offers.

use std::time::Duration;

use rune::{El, Tx};
use t3_core::{App, EnvironmentId};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, Popover, after, is_open, status_dot};

use crate::detail_state::PickKind;
use crate::model::ScopeRef;
use crate::picker::{Choice, Picker, query};
use crate::state::{Offered, issues_mut, load_candidates, offered};
use crate::words::label_color;

const TYPING_PAUSE: Duration = Duration::from_millis(250);

/// The labels offered, after any picked one nothing offers any more, so it can be taken off.
pub fn label_choices(app: &App, offered: &Offered, picked: &[String]) -> Vec<Choice> {
    let known = &offered.known.labels;
    let choice = |name: &str, color, on| Choice {
        id: name.to_owned(),
        label: name.to_owned(),
        detail: None,
        lead: Some(status_dot(color, 8.0)),
        on,
    };
    let gone = picked.iter().filter(|name| known.iter().all(|label| label.name != **name));
    let gone = gone.map(|name| choice(name, app.colors.text_muted, true));
    let offers = known
        .iter()
        .map(|label| choice(&label.name, label_color(app, label), picked.contains(&label.name)));
    gone.chain(offers).collect()
}

/// [`label_choices`] for people, by login.
pub fn people_choices(app: &App, offered: &Offered, picked: &[String]) -> Vec<Choice> {
    let known = &offered.known.assignees;
    let choice = |login: &str, name: Option<&str>, picture: Option<&str>, on| Choice {
        id: login.to_owned(),
        label: name.unwrap_or(login).to_owned(),
        detail: name.filter(|name| *name != login).map(|_| login.to_owned()),
        lead: Some(t3_images::person(app, name.unwrap_or(login), picture, 16.0)),
        on,
    };
    let gone = picked.iter().filter(|login| known.iter().all(|person| person.login != **login));
    let gone = gone.map(|login| choice(login, None, None, true));
    let offers = known.iter().map(|person| {
        let picture = person.avatar_url.as_deref();
        choice(&person.login, person.name.as_deref(), picture, picked.contains(&person.login))
    });
    gone.chain(offers).collect()
}

/// Once typing rests, asks the trackers that have more people than they list.
pub fn search_people(
    app: &App,
    popup: &'static str,
    field: &'static str,
    scopes: impl Fn(&App) -> Vec<(EnvironmentId, ScopeRef)> + Send + 'static,
) {
    let typed = query(app, field);
    after(app, TYPING_PAUSE, move |app, tx| {
        if typed.is_empty() || query(app, field) != typed || !is_open(app, popup) {
            return;
        }
        for (environment, scope) in scopes(app) {
            let own = [(environment.clone(), scope.clone())];
            if offered(app, &own, "").known.assignee_search {
                load_candidates(app, tx, &environment, &scope, &typed);
            }
        }
    });
}

/// A small button that opens the labels or people of one scope to tick.
pub struct PickButton {
    pub key: &'static str,
    pub kind: PickKind,
    pub scope: (EnvironmentId, ScopeRef),
    pub picked: Vec<String>,
    /// Why it cannot be used.
    pub blocked: Option<String>,
}

impl PickButton {
    pub fn build(
        self,
        app: &App,
        pick: impl Fn(&mut App, &mut Tx, &str) + Clone + 'static,
        closed: impl Fn(&mut App, &mut Tx) + 'static,
    ) -> El {
        let Self { key, kind, scope, picked, blocked } = self;
        let labels = kind == PickKind::Labels;
        let name = if labels { "Change labels" } else { "Change assignees" };
        let mark = if labels { Icon::Tag } else { Icon::UserPlus };
        let name = t(app, name, &[]);
        let trigger = Button::icon(mark, name.clone())
            .key(key)
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .disabled(blocked.is_some())
            .tooltip(blocked.clone().unwrap_or_else(|| name.clone()))
            .build(app);
        if blocked.is_some() {
            return trigger;
        }
        Popover::new(key).label(name).padding(6.0).width(280.0).build(app, trigger, || {
            let scopes = [scope.clone()];
            let typed = if labels { String::new() } else { query(app, key) };
            let offered = offered(app, &scopes, &typed);
            let say = |labels_say: &str, people_say: &str| {
                t(app, if labels { labels_say } else { people_say }, &[])
            };
            let list = Picker {
                key: key.to_owned(),
                placeholder: say("Search labels", "Search people"),
                choices: if labels {
                    label_choices(app, &offered, &picked)
                } else {
                    people_choices(app, &offered, &picked)
                },
                loading: offered.loading.then(|| t(app, "Loading…", &[])),
                failed: offered
                    .failed
                    .then(|| say("The labels could not be read.", "The people could not be read.")),
                empty: say("This tracker has no labels.", "Nobody can be assigned here."),
                no_match: say("No label matches that.", "Nobody matches that."),
                footnote: offered.known.truncated.then(|| {
                    say(
                        "More labels exist than are listed here.",
                        "More people exist than are listed here.",
                    )
                }),
            };
            let (first, typing) = (scope.clone(), scope.clone());
            let typed = move |app: &mut App, _: &mut Tx| {
                let scope = typing.clone();
                if !labels {
                    search_people(app, key, key, move |_| vec![scope.clone()]);
                }
            };
            list.build(app, pick, typed)
                .on_mount(move |app: &mut App, tx: &mut Tx| {
                    issues_mut(app).fields.remove(key);
                    load_candidates(app, tx, &first.0, &first.1, "");
                })
                .on_unmount(closed)
        })
    }
}
