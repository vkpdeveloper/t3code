//! Where a project is checked out, how checkouts group, and removing them.

use rune::{El, Tx, col, row, text};
use t3_core::App;
use t3_prefs::client::{self, ProjectGrouping};
use t3_prefs::{t, t_in};
use t3_settings_general::scope::{self, Selection};
use t3_sidebar_chrome::{self as chrome, Member};
use t3_store::{ConfirmedThreads, Store, delete_project};
use t3_ui::{
    Button, ButtonKind, ButtonSize, CONTROL_WIDTH, Confirm, FieldSize, Icon, Select, SettingsRow,
    SettingsSection, confirm, font,
};

use super::{Chosen, environment_label, failure};

const MODES: [(ProjectGrouping, &str); 3] = [
    (ProjectGrouping::Repository, "Group by repository"),
    (ProjectGrouping::RepositoryPath, "Group by repository path"),
    (ProjectGrouping::Separate, "Keep separate"),
];

fn mode_label(app: &App, mode: ProjectGrouping) -> String {
    let label = MODES.iter().find(|(known, _)| *known == mode).map_or("", |(_, label)| label);
    t_in(app, "sidebar project grouping mode", label, &[])
}

pub fn section(app: &App, chosen: &Chosen) -> El {
    let about = "Grouping rule decides how each checkout joins project groups in the sidebar. Changing it can move a checkout to a different project.";
    let mut section =
        SettingsSection::new(t(app, "Checkouts", &[])).description(t(app, about, &[]));
    let mut environments: Vec<_> = Vec::new();
    for member in &chosen.members {
        if !environments.contains(&&member.environment) {
            environments.push(&member.environment);
        }
    }
    for environment in environments {
        let here: Vec<_> =
            chosen.members.iter().filter(|m| m.environment == *environment).collect();
        let line = SettingsRow::new(
            format!("checkouts:{environment}"),
            environment_label(app, environment),
        );
        section = section.row(match here[..] {
            [one] => line
                .description(one.project.workspace_root.clone())
                .control(controls(app, chosen, one))
                .build(app),
            _ => {
                let rows = here.iter().map(|member| {
                    let path = text(member.project.workspace_root.clone())
                        .font(font::SMALL)
                        .color(app.colors.text_muted)
                        .wrap()
                        .min_w(160.0)
                        .grow(1.0)
                        .shrink();
                    row()
                        .key(format!("checkout:{}", member.key))
                        .w_full()
                        .gap(12.0)
                        .items_center()
                        .flex_wrap()
                        .child(path)
                        .child(controls(app, chosen, member))
                });
                row_below(line, rows).build(app)
            }
        });
    }
    section.build(app)
}

fn row_below(row: SettingsRow, rows: impl Iterator<Item = El>) -> SettingsRow {
    row.below(col().w_full().gap(8.0).children(rows))
}

fn controls(app: &App, chosen: &Chosen, member: &Member) -> El {
    let remove = (chosen.members.len() > 1).then(|| {
        let path = member.project.workspace_root.clone();
        let one = Chosen { group: chosen.group.clone(), members: vec![member.clone()] };
        Button::new(t_in(app, "verb, removes a checkout", "Remove", &[]))
            .key(format!("remove-checkout:{}", member.key))
            .size(ButtonSize::Sm)
            .on_press(move |app, tx| ask_to_remove(app, tx, &one))
            .build(app)
            .label(t3_prefs::t!(app, "Remove checkout {path}", path = path))
    });
    row().gap(8.0).items_center().child(grouping(app, member)).children(remove)
}

fn grouping(app: &App, member: &Member) -> El {
    let settings = client::settings(app);
    let usual = mode_label(app, settings.sidebar_project_grouping_mode);
    let own = settings.sidebar_project_grouping_overrides.get(&member.key).copied();
    let inherit = match own {
        Some(_) => t(app, "Use global default", &[]),
        None => t3_prefs::t!(app, "Default ({mode})", mode = usual),
    };
    let mut select = Select::new(format!("grouping:{}", member.key), t(app, "Grouping rule", &[]))
        .size(FieldSize::Sm)
        .width(CONTROL_WIDTH)
        .current(own.map_or("inherit", ProjectGrouping::as_str))
        .option("inherit", inherit);
    for (mode, _) in MODES {
        select = select.option(mode.as_str(), mode_label(app, mode));
    }
    let member = member.clone();
    select
        .on_change(move |app, choice, tx| {
            let mode = MODES.iter().map(|(mode, _)| *mode).find(|mode| mode.as_str() == choice);
            let key = member.key.clone();
            client::update(app, tx, move |settings| {
                let overrides = &mut settings.sidebar_project_grouping_overrides;
                match mode {
                    Some(mode) => overrides.insert(key.clone(), mode),
                    None => overrides.remove(&key),
                };
            });
            follow(app, tx, &member);
        })
        .build(app)
}

/// The project's key says how it is grouped, so another rule can put the checkout under a new one.
fn follow(app: &mut App, tx: &mut Tx, member: &Member) {
    let groups = chrome::scope(app);
    let group = groups.group_of(&member.environment, &member.project.id);
    let Some(key) = group.map(|group| group.key.clone()) else { return };
    if scope::selection(app).project.as_ref() != Some(&key) {
        let selection = scope::selection(app).clone();
        scope::select(app, tx, Selection { project: Some(key), ..selection });
    }
}

pub fn danger(app: &App, chosen: &Chosen) -> El {
    let count = chosen.members.len();
    let (title, about, word) = if chosen.has_others() {
        let about = "Deletes the selected machine's checkout entries and their threads. Other machines and files on disk are not touched.";
        ("Remove checkout", t(app, about, &[]), "Remove checkout")
    } else if count > 1 {
        let about = t3_prefs::t!(
            app,
            "Deletes all {count} checkout entries and their threads on every machine. Files on disk are not touched.",
            count = count
        );
        ("Remove this project everywhere", about, "Remove all entries")
    } else {
        let about = "Deletes the project entry and its threads. Files on disk are not touched.";
        ("Remove project", t(app, about, &[]), "Remove project")
    };
    let all = Chosen { group: chosen.group.clone(), members: chosen.members.clone() };
    let button = Button::new(t(app, word, &[]))
        .key("project-remove-button")
        .kind(ButtonKind::DangerOutline)
        .size(ButtonSize::Sm)
        .lead(Icon::Trash2)
        .on_press(move |app, tx| ask_to_remove(app, tx, &all));
    SettingsSection::new(t(app, "Danger", &[]))
        .row(
            SettingsRow::new("project-remove", t(app, title, &[]))
                .description(about)
                .control(button.build(app))
                .build(app),
        )
        .build(app)
}

/// Asks, naming what goes, then removes the chosen checkouts. Their folders stay.
pub fn ask_to_remove(app: &mut App, tx: &mut Tx, chosen: &Chosen) {
    let store = app.get::<Store>();
    let mut left: Vec<(Member, Option<ConfirmedThreads>)> = Vec::new();
    let mut threads = 0;
    for member in &chosen.members {
        let (environment, project) = (&member.environment, &*member.project.id);
        let shell = store.shell(environment);
        // Side chats and subagents go too, but never show in a list, so they are not counted.
        threads += shell.map_or(0, |shell| {
            let mine = |t: &&std::sync::Arc<t3_store::Thread>| &*t.project_id == project;
            shell.threads().filter(mine).filter(|thread| thread.is_listed()).count()
        });
        left.push((member.clone(), store.threads_to_confirm(environment, project)));
    }
    let checkout = chosen.has_others();
    let single = match &chosen.members[..] {
        [one] => Some(one),
        _ => None,
    };
    let label = single.map_or_else(|| chosen.title(), |one| one.project.title.clone());
    let title = match (threads, checkout) {
        (0, true) => t3_prefs::t!(app, "Remove checkout \"{label}\"?", label = label),
        (0, false) => t3_prefs::t!(app, "Remove project \"{label}\"?", label = label),
        (1, true) => t3_prefs::t!(
            app,
            "Remove checkout \"{label}\" and delete its {count} thread?",
            label = label,
            count = threads
        ),
        (_, true) => t3_prefs::t!(
            app,
            "Remove checkout \"{label}\" and delete its {count} threads?",
            label = label,
            count = threads
        ),
        (1, false) => t3_prefs::t!(
            app,
            "Remove project \"{label}\" and delete its {count} thread?",
            label = label,
            count = threads
        ),
        (_, false) => t3_prefs::t!(
            app,
            "Remove project \"{label}\" and delete its {count} threads?",
            label = label,
            count = threads
        ),
    };
    let mut body = Vec::new();
    match single {
        Some(one) => {
            let path = one.project.workspace_root.clone();
            let name = environment_label(app, &one.environment);
            body.push(t3_prefs::t!(app, "Path: {path}", path = path));
            body.push(t3_prefs::t!(app, "Environment: {environment}", environment = name));
        }
        None => body.push(t3_prefs::t!(
            app,
            "This removes {count} grouped project entries.",
            count = chosen.members.len()
        )),
    }
    let lines = [
        if threads > 0 {
            "Those threads and any archived threads are deleted from T3 Code. Provider sessions are kept."
        } else {
            "Any archived threads are deleted from T3 Code. Provider sessions are kept."
        },
        if checkout {
            "Other entries in this grouped project are unaffected."
        } else {
            "This removes only the project entries, not the files on disk."
        },
        "This action cannot be undone.",
    ];
    body.extend(lines.map(|line| t(app, line, &[])));
    let key = chosen.group.key.clone();
    let question = Confirm::new(title)
        .body(body.join("\n"))
        .action(t(app, "Remove", &[]))
        .danger()
        .on_confirm(move |app, tx| remove(app, tx, left.clone(), key.clone()));
    confirm(app, tx, question);
}

/// One after another, stopping at the first the server refuses.
fn remove(
    app: &mut App,
    tx: &mut Tx,
    mut left: Vec<(Member, Option<ConfirmedThreads>)>,
    group: String,
) {
    if left.is_empty() {
        let gone = !chrome::scope(app).groups.iter().any(|other| other.key == group);
        if gone && scope::selection(app).project.as_ref() == Some(&group) {
            let selection = scope::selection(app).with_project(None);
            scope::select(app, tx, selection);
        }
        return;
    }
    let (member, confirmed) = left.remove(0);
    let title = member.project.title.clone();
    let (environment, project) = (member.environment, member.project.id.clone());
    delete_project(app, tx, &environment, &project, confirmed.as_ref(), move |app, tx, result| {
        match result {
            Ok(()) => remove(app, tx, left, group),
            Err(error) => {
                let failed = t3_prefs::t!(app, "Failed to remove \"{title}\"", title = title);
                failure(app, tx, failed, &error);
            }
        }
    });
}
