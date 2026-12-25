//! Servers that did not start in some agent's session.

use rune::{El, row};
use t3_core::{App, Route, ThreadRef, intent};
use t3_prefs::server;
use t3_store::Store;
use t3_ui::{
    Button, ButtonSize, Icon, SettingsRow, SettingsSection, font, status_dot, text_button,
};

use super::logic::{Failure, Removal, failures};
use super::servers::edit_blocked;
use super::sign_in::{self, Target};
use super::{Tools, actions};
use crate::common::{explained, muted, policy_lock, t};
use crate::scope;

pub fn section(app: &App, environment: &str) -> Option<El> {
    let failures = failures(app, environment, scope::project(app).as_deref());
    if failures.is_empty() || !server::is_loaded(app, environment) {
        return None;
    }
    let rows = failures.iter().enumerate().map(|(index, f)| row_for(app, environment, index, f));
    Some(SettingsSection::new(t(app, "Needs attention", &[])).rows(rows).build(app))
}

fn row_for(app: &App, environment: &str, index: usize, failure: &Failure) -> El {
    let c = &app.colors;
    let provider = [("provider", failure.provider.as_str())];
    let store = app.get::<Store>();
    let project = failure.project.as_ref().map(|id| {
        let title = store.project(environment, id).map(|project| project.title.to_string());
        rune::text(title.unwrap_or_else(|| id.clone())).font(font::SMALL).color(c.text_muted)
    });
    let mark = row().gap(8.0).items_center().child(status_dot(c.attention, 8.0)).children(project);
    let key = format!("mcp-failure-{index}");
    let mut row_el = SettingsRow::new(&key, &failure.name).after_title(mark);
    let mut controls = row().gap(8.0).items_center();
    if let Some((thread, session)) = &failure.sign_in {
        let to = ThreadRef { environment: environment.into(), thread: thread.as_str().into() };
        let open = text_button(app, format!("{key}-open"), t(app, "Open thread", &[]), {
            move |app, tx| app.emit(tx, intent::Navigate(Route::Thread(to.clone())))
        });
        let line = muted(app, t(app, "{provider} needs a sign-in", &provider));
        row_el = row_el.status(row().gap(8.0).items_center().flex_wrap().child(line).child(open));
        let (environment, name) = (environment.to_owned(), failure.name.clone());
        let target = Target::Session { thread: thread.clone(), session: session.clone() };
        let sign_in = Button::new(t(app, "Sign in", &[]))
            .key(format!("{key}-sign-in"))
            .size(ButtonSize::Sm)
            .primary()
            .on_press(move |app, tx| {
                sign_in::begin(app, tx, environment.as_str().into(), name.clone(), target.clone());
            });
        controls = controls.child(sign_in.build(app));
    } else {
        row_el = row_el.description(t(app, "Failed to start in {provider}", &provider));
    }
    if failure.from != Removal::Unknown {
        let name = &failure.name;
        let path = match (&failure.from, &failure.project) {
            (Removal::Agent, _) => "disabledAgentMcpServers".to_owned(),
            (_, Some(project)) => format!("projectSettingsOverrides.{project}.mcpServers.{name}"),
            (_, None) => format!("mcpServers.{name}"),
        };
        let blocked = || failure.project.is_none().then(|| edit_blocked(app)).flatten();
        let locked = policy_lock(app, environment, &path).or_else(blocked);
        let busy = app.get::<Tools>().busy.contains(&(failure.project.clone(), name.clone()));
        let (environment, failure) = (environment.to_owned(), failure.clone());
        let remove = Button::new(t(app, "Remove", &[]))
            .key(format!("{key}-remove"))
            .size(ButtonSize::Sm)
            .lead(Icon::Trash2)
            .disabled(busy)
            .on_press(move |app, tx| {
                let Failure { name, project, from, .. } = failure.clone();
                actions::ask_to_remove(app, tx, &environment, project, &name, from);
            });
        controls = controls.child(explained(app, locked, remove.build(app)));
    }
    row_el.control(controls).build(app)
}
