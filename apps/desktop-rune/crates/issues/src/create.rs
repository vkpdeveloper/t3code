//! Filing a new issue: where, from which template, and what it says.

use rune::{El, Key, KeyEvent, TextEdit, Tx, col, row, text};
use serde::Deserialize;
use serde_json::json;
use t3_core::{App, EnvironmentId};
use t3_prefs::t;
use t3_ui::{
    Button, Dialog, FieldSize, Icon, Select, Tone, close, font, icon, input, is_open, labelled,
    link, notice, open as open_dialog, text_area,
};

use crate::candidates::PickButton;
use crate::detail_state::{PickKind, created, everyone};
use crate::model::{Capabilities, IssueRef, ScopeRef, Template, Templates};
use crate::parts::{chip, person};
use crate::state::{Load, ask, issues, issues_mut, offered, writable_scopes};

const DIALOG: &str = "new-issue";
const TITLE_MAX: usize = 1024;
/// Stands for no template in the template menu.
const BLANK: &str = "";

pub struct Draft {
    place: (EnvironmentId, ScopeRef),
    templates: Load<Templates>,
    template: Option<String>,
    title: TextEdit,
    body: TextEdit,
    labels: Vec<String>,
    assignees: Vec<String>,
    saving: bool,
    error: Option<String>,
}

impl Draft {
    fn new(place: (EnvironmentId, ScopeRef)) -> Self {
        Self {
            place,
            templates: Load::Loading,
            template: None,
            title: TextEdit::default(),
            body: TextEdit::default(),
            labels: Vec::new(),
            assignees: Vec::new(),
            saving: false,
            error: None,
        }
    }

    fn chosen(&self) -> Option<&Template> {
        let key = self.template.as_ref()?;
        self.templates.ready()?.templates.iter().find(|template| template.key == *key)
    }

    /// Fills in a template. What the person typed over the last one is kept.
    fn use_template(&mut self, key: Option<String>) {
        let was = self.chosen().cloned();
        self.template = key;
        let now = self.chosen().cloned();
        let title = |template: &Option<Template>| {
            template.as_ref().and_then(|it| it.title.clone()).unwrap_or_default()
        };
        let body = |template: &Option<Template>| {
            template.as_ref().map(|it| it.body.clone()).unwrap_or_default()
        };
        if self.title.text.trim().is_empty() || self.title.text == title(&was) {
            self.title.replace_text(title(&now));
        }
        if self.body.text.trim().is_empty() || self.body.text == body(&was) {
            self.body.replace_text(body(&now));
        }
        let lists = |template: &Option<Template>| {
            template
                .as_ref()
                .map(|it| (it.labels.clone(), it.assignees.clone()))
                .unwrap_or_default()
        };
        let ((old_labels, old_people), (labels, people)) = (lists(&was), lists(&now));
        swap(&mut self.labels, &old_labels, labels);
        swap(&mut self.assignees, &old_people, people);
    }
}

/// Takes one template's names out and puts another's in, leaving the ones picked by hand.
fn swap(names: &mut Vec<String>, old: &[String], new: Vec<String>) {
    names.retain(|name| !old.contains(name));
    for name in new {
        if !names.contains(&name) {
            names.push(name);
        }
    }
}

fn abilities(app: &App, (environment, scope): &(EnvironmentId, ScopeRef)) -> Capabilities {
    let page = issues(app).lists.get(environment).and_then(|list| list.page.as_ref());
    let trackers = page.into_iter().flat_map(|page| &page.trackers);
    let host = scope.host.as_deref().unwrap_or("");
    let mut same =
        trackers.filter(|it| it.tracker == scope.tracker && it.host.eq_ignore_ascii_case(host));
    same.next().and_then(|tracker| tracker.capabilities).unwrap_or_default()
}

/// Opens the dialog, on the draft left there before if there is one.
pub fn open(app: &mut App, tx: &mut Tx) {
    let places = writable_scopes(app);
    let kept = issues(app).draft.as_ref().is_some_and(|draft| places.contains(&draft.place));
    if !kept {
        let Some(first) = places.into_iter().next() else { return };
        choose_place(app, tx, first);
    }
    open_dialog(app, tx, DIALOG);
}

fn choose_place(app: &mut App, tx: &mut Tx, place: (EnvironmentId, ScopeRef)) {
    let can = abilities(app, &place);
    let mut draft = Draft::new(place.clone());
    if let Some(old) = issues_mut(app).draft.take() {
        // Labels, people and templates belong to the place; the words do not.
        let untouched = old.chosen().is_some_and(|template| template.body == old.body.text);
        draft.title = old.title;
        draft.body = if untouched { TextEdit::default() } else { old.body };
    }
    if !can.templates {
        let none = Templates {
            templates: Vec::new(),
            external_templates: Vec::new(),
            blank_issues_enabled: true,
        };
        draft.templates = Load::Ready(none);
    }
    issues_mut(app).draft = Some(draft);
    tx.animated();
    if can.templates {
        let (environment, input) = (place.0.clone(), json!(place.1));
        ask::<Templates>(app, &environment, "issues.templates", input, move |app, tx, answer| {
            let Some(draft) = &mut issues_mut(app).draft else { return };
            if draft.place != place {
                return;
            }
            tx.animated();
            match answer {
                Ok(templates) => {
                    // Without blank issues, one of the templates has to be used.
                    let first = templates.templates.first().map(|template| template.key.clone());
                    let must = !templates.blank_issues_enabled;
                    draft.templates = Load::Ready(templates);
                    if must {
                        draft.use_template(first);
                    }
                }
                Err(reason) => draft.templates = Load::Failed(reason),
            }
        });
    }
}

fn submit(app: &mut App, tx: &mut Tx) {
    let Some(draft) = &issues(app).draft else { return };
    let title = draft.title.text.trim().to_owned();
    if title.is_empty() || draft.saving {
        return;
    }
    let (environment, scope) = draft.place.clone();
    // Some trackers want a person's id back instead of the login.
    let people = everyone(app, &environment, &scope);
    let id = |login: &String| {
        let person = people.iter().find(|person| person.login == *login);
        person.and_then(|person| person.id.clone()).unwrap_or_else(|| login.clone())
    };
    let mut input = json!(scope);
    input["title"] = json!(title);
    input["body"] = json!(draft.body.text);
    input["labels"] = json!(draft.labels);
    input["assignees"] = json!(draft.assignees.iter().map(id).collect::<Vec<_>>());
    if let Some(draft) = &mut issues_mut(app).draft {
        draft.saving = true;
        draft.error = None;
    }
    tx.animated();
    #[derive(Deserialize)]
    struct Created {
        key: String,
        url: String,
    }
    let at = environment.clone();
    ask::<Created>(app, &environment, "issues.create", input, move |app, tx, answer| {
        tx.animated();
        match answer {
            Ok(Created { key, url }) => {
                issues_mut(app).draft = None;
                close(app, tx, DIALOG);
                let ScopeRef { project_id, tracker, host, scope, account_id } = scope;
                let reference = IssueRef { project_id, tracker, host, scope, key, account_id };
                created(app, tx, (at, url), reference);
            }
            Err(reason) => {
                if let Some(draft) = &mut issues_mut(app).draft {
                    draft.saving = false;
                    draft.error = Some(reason);
                }
            }
        }
    });
}

fn draft_mut(app: &mut App) -> Option<&mut Draft> {
    issues_mut(app).draft.as_mut()
}

pub fn dialog(app: &App) {
    if !is_open(app, DIALOG) {
        return;
    }
    let Some(draft) = &issues(app).draft else { return };
    let ready = !draft.title.text.trim().is_empty();
    let too_long = draft.title.text.trim().chars().count() > TITLE_MAX;
    Dialog::new(DIALOG, t(app, "New issue", &[])).width(620.0).locked(draft.saving).build(
        app,
        |dialog| {
            let create = Button::new(t(app, "Create issue", &[]))
                .key("create-issue")
                .primary()
                .disabled(!ready || too_long)
                .busy(draft.saving)
                .on_press(submit);
            dialog.child(form(app, draft)).cancel(t(app, "Cancel", &[])).action(create)
        },
    );
}

fn form(app: &App, draft: &Draft) -> El {
    let can = abilities(app, &draft.place);
    let name = t(app, "Title", &[]);
    let title = input(&draft.title, name.clone(), FieldSize::Md)
        .on_edit_opt(|app: &mut App| draft_mut(app).map(|draft| &mut draft.title))
        .on_submit(submit)
        .disabled(draft.saving)
        .autofocus()
        .build(&app.kit);
    let words = t(app, "Description", &[]);
    let body = text_area(&draft.body, words.clone(), 8, 14)
        .on_edit_opt(|app: &mut App| draft_mut(app).map(|draft| &mut draft.body))
        .on_key_preview(|app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            let sends = event.key == Key::Enter && (event.mods.cmd || event.mods.ctrl);
            if sends {
                submit(app, tx);
            }
            sends
        })
        .disabled(draft.saving)
        .build(&app.kit);
    let failure = draft.error.as_ref().map(|reason| notice(app, Tone::Error, reason.clone(), None));
    col()
        .w_full()
        .gap(16.0)
        .children(failure)
        .child(
            row()
                .w_full()
                .gap(12.0)
                .items_start()
                .child(col().grow(1.0).w(0.0).child(place_field(app, draft)))
                .children(
                    template_field(app, draft).map(|field| col().grow(1.0).w(0.0).child(field)),
                ),
        )
        .children(external(app, draft))
        .child(labelled(app, name, title, None))
        .child(labelled(app, words, body, None))
        .children(can.labels.then(|| picks(app, draft, PickKind::Labels)))
        .children(can.assignees.then(|| picks(app, draft, PickKind::Assignees)))
}

fn place_field(app: &App, draft: &Draft) -> El {
    let places = writable_scopes(app);
    let many = places.iter().any(|(environment, _)| *environment != draft.place.0);
    let current = places.iter().position(|place| *place == draft.place).unwrap_or(0);
    let label = t(app, "Repository or team", &[]);
    let mut select = Select::new("new-issue-place", label.clone()).fill_width();
    for (at, (environment, scope)) in places.iter().enumerate() {
        let server = app.environments.get(environment).filter(|_| many);
        let name = match server {
            Some(server) => format!("{} · {}", scope.scope, server.label),
            None => scope.scope.clone(),
        };
        select = select.option(at.to_string(), name);
    }
    let select = select
        .current(current.to_string())
        .disabled(draft.saving)
        .on_change(move |app, at, tx| {
            if let Some(place) = at.parse::<usize>().ok().and_then(|at| places.get(at)) {
                choose_place(app, tx, place.clone());
            }
        })
        .build(app);
    labelled(app, label, select, None)
}

fn template_field(app: &App, draft: &Draft) -> Option<El> {
    let label = t(app, "Template", &[]);
    let templates = match &draft.templates {
        Load::Loading => return None,
        Load::Failed(_) => {
            let words = t(app, "The templates could not be read.", &[]);
            let words = text(words).font(font::SMALL).color(app.colors.error).wrap();
            return Some(labelled(app, label, words, None));
        }
        Load::Ready(templates) if templates.templates.is_empty() => return None,
        Load::Ready(templates) => templates,
    };
    let mut select = Select::new("new-issue-template", label.clone()).fill_width();
    if templates.blank_issues_enabled {
        select = select.option(BLANK, t(app, "Blank issue", &[]));
    }
    for template in &templates.templates {
        select = select.option(template.key.clone(), template.name.clone());
    }
    let select = select
        .current(draft.template.clone().unwrap_or_else(|| BLANK.to_owned()))
        .disabled(draft.saving)
        .on_change(|app, key, tx| {
            if let Some(draft) = draft_mut(app) {
                draft.use_template((key != BLANK).then(|| key.to_owned()));
                tx.animated();
            }
        })
        .build(app);
    let about = draft
        .chosen()
        .and_then(|template| template.about.clone())
        .map(|about| text(about).font(font::SMALL).color(app.colors.text_muted).wrap());
    Some(labelled(app, label, col().w_full().gap(6.0).child(select).children(about), None))
}

/// Places the repository sends some questions to instead, such as a forum.
fn external(app: &App, draft: &Draft) -> Option<El> {
    let links = &draft.templates.ready()?.external_templates;
    (!links.is_empty()).then(|| {
        row().w_full().gap(16.0).flex_wrap().children(links.iter().map(|template| {
            let link = row()
                .gap(4.0)
                .items_center()
                .child(link(app, &template.name, template.url.clone()))
                .child(icon(Icon::ExternalLink, 11.0).color(app.colors.text_faint));
            match &template.about {
                Some(about) => link.help(about.clone()),
                None => link,
            }
        }))
    })
}

fn picks(app: &App, draft: &Draft, kind: PickKind) -> El {
    let labels = kind == PickKind::Labels;
    let picked = if labels { &draft.labels } else { &draft.assignees };
    let known = offered(app, std::slice::from_ref(&draft.place), "").known;
    let people = everyone(app, &draft.place.0, &draft.place.1);
    let chips = picked.iter().map(|name| {
        if labels {
            let label = known.labels.iter().find(|label| label.name == *name).cloned();
            let plain = || crate::model::Label { name: name.clone(), color: None };
            chip(app, &label.unwrap_or_else(plain))
        } else {
            let found = people.iter().find(|person| person.login == *name);
            let actor = crate::model::Actor {
                login: name.clone(),
                name: found.and_then(|person| person.name.clone()),
                avatar_url: found.and_then(|person| person.avatar_url.clone()),
            };
            person(app, Some(&actor), font::ROW, app.colors.text)
        }
    });
    let button = PickButton {
        key: if labels { "new-issue-labels" } else { "new-issue-assignees" },
        kind,
        scope: draft.place.clone(),
        picked: picked.clone(),
        blocked: None,
    };
    let button = button.build(
        app,
        move |app, tx, name| {
            let Some(draft) = draft_mut(app) else { return };
            let names = if labels { &mut draft.labels } else { &mut draft.assignees };
            match names.iter().position(|held| held == name) {
                Some(at) => drop(names.remove(at)),
                None => names.push(name.to_owned()),
            }
            tx.animated();
        },
        |_, _| {},
    );
    let name = if labels { "Labels" } else { "Assignees" };
    let name = text(t(app, name, &[])).font(font::SMALL_MEDIUM).color(app.colors.text_muted);
    row().w_full().items_start().child(row().w(88.0).h(28.0).items_center().child(name)).child(
        row()
            .grow(1.0)
            .w(0.0)
            .min_h(28.0)
            .gap(6.0)
            .items_center()
            .flex_wrap()
            .children(chips)
            .child(button),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template(key: &str, body: &str, labels: &[&str]) -> Template {
        serde_json::from_value(json!({
            "key": key, "name": key, "body": body, "labels": labels, "title": format!("{key}: "),
        }))
        .unwrap()
    }

    #[test]
    fn a_template_replaces_only_what_the_last_one_wrote() {
        let scope = serde_json::from_value(
            json!({ "projectId": "p", "tracker": "github", "scope": "acme/atlas" }),
        );
        let mut draft = Draft::new(("env".into(), scope.unwrap()));
        draft.templates = Load::Ready(Templates {
            templates: vec![template("bug", "Steps", &["bug"]), template("idea", "Why", &["idea"])],
            external_templates: Vec::new(),
            blank_issues_enabled: true,
        });
        draft.use_template(Some("bug".into()));
        draft.labels.push("urgent".into());
        draft.title.replace_text("bug: it crashes");
        draft.use_template(Some("idea".into()));
        assert_eq!(draft.title.text, "bug: it crashes");
        assert_eq!(draft.body.text, "Why");
        assert_eq!(draft.labels, ["urgent", "idea"]);
        draft.use_template(None);
        assert_eq!(draft.body.text, "");
        assert_eq!(draft.labels, ["urgent"]);
    }
}
