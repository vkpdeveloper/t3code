//! The projects on every server, and one project's own settings.

mod action_editor;
mod actions;
mod checkouts;
mod defaults;
mod file_picker;
mod folders;
mod icon_data;
mod icon_picker;
mod layout;
mod overview;
mod scripts;

use rune::{Cx, El, Tx, col, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, EnvironmentId, Route, RpcError};
use t3_prefs::{server, t};
use t3_settings_general::scope::{self, Kind};
use t3_sidebar_chrome::{self as chrome, Member, ProjectGroup};
use t3_store::{ProjectChange, update_project};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Empty, Icon, MenuItem, SettingsRow, SettingsSection, Toast,
    Tone, context_menu, font, notice, toast,
};

use super::{on_open, page, untitled, words};

pub fn register(app: &mut App) {
    actions::register(app);
    action_editor::register(app);
    file_picker::register(app);
    folders::register(app);
    icon_picker::register(app);
    layout::register(app);
}

/// The chosen project with only the checkouts the settings window is narrowed to.
#[derive(Clone)]
struct Chosen {
    group: ProjectGroup,
    members: Vec<Member>,
}

impl Chosen {
    fn new(app: &App) -> Option<Self> {
        let key = scope::selection(app).project.clone()?;
        let group = chrome::scope(app).groups.iter().find(|group| group.key == key)?.clone();
        let targets = scope::scope(app).targets;
        let chosen = |member: &&Member| {
            targets.iter().any(|target| {
                target.environment == member.environment
                    && target.project.as_ref() == Some(&member.project.id)
            })
        };
        let members: Vec<Member> = group.members.iter().filter(chosen).cloned().collect();
        (!members.is_empty()).then_some(Self { group, members })
    }

    /// Whether the project has checkouts besides the chosen ones.
    fn has_others(&self) -> bool {
        self.members.len() < self.group.members.len()
    }

    fn title(&self) -> String {
        match &self.members[..] {
            [one] if self.has_others() => one.project.title.clone(),
            _ => self.group.title.clone(),
        }
    }

    /// Folders the app made for threads without a project have no repositories to manage.
    fn checkouts(&self, app: &App) -> Vec<Member> {
        self.members.iter().filter(|member| !is_scratch(app, member)).cloned().collect()
    }
}

fn is_scratch(app: &App, member: &Member) -> bool {
    let config = server::config(app, &member.environment);
    let root = config.and_then(|config| config.get("scratchWorkspaceRoot")?.as_str());
    root.is_some_and(|root| {
        let inside = member.project.workspace_root.strip_prefix(root.trim_end_matches(['/', '\\']));
        inside.is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '\\']))
    })
}

pub fn view(app: &App, _: &mut Cx<App>) -> El {
    action_editor::dialog(app);
    file_picker::dialog(app);
    folders::dialog(app);
    icon_picker::dialog(app);
    let found = scope::scope(app);
    let project = matches!(found.kind, Kind::Project | Kind::Checkout);
    if let Some(chosen) = project.then(|| Chosen::new(app)).flatten() {
        return one(app, &chosen);
    }
    if found.kind == Kind::Unavailable {
        return unavailable(app, found.reason);
    }
    all(app)
}

fn one(app: &App, chosen: &Chosen) -> El {
    let ids: Vec<&str> = chosen.members.iter().map(|member| &*member.key).collect();
    let members = chosen.members.clone();
    let start = on_open(ids.join("\n"), move |app, tx| {
        folders::load(app, tx, &members);
        layout::load(app, tx, &members);
        actions::load_file(app, members.first());
    });
    let hint =
        "Can't find a setting? Keep this project picked above and hop to any other settings page.";
    let mut sections = vec![
        col().w_full().child(start).child(notice(app, Tone::Info, t(app, hint, &[]), None)),
        overview::section(app, chosen),
        defaults::section(app),
        actions::section(app),
    ];
    let checkouts = chosen.checkouts(app);
    sections.extend(folders::section(app, &checkouts));
    sections.extend(layout::sections(app, &checkouts));
    sections.push(checkouts::section(app, chosen));
    sections.push(checkouts::danger(app, chosen));
    page(sections)
}

fn unavailable(app: &App, reason: Option<String>) -> El {
    let selection = scope::selection(app);
    let narrowed = selection.environment.is_some() || selection.checkout.is_some();
    let words = text(reason.unwrap_or_default())
        .font(font::BODY)
        .color(app.colors.text_muted)
        .wrap()
        .shrink();
    let wider = narrowed.then(|| {
        Button::new(t(app, "Show all environments", &[]))
            .key("projects-all-environments")
            .lead(Icon::Layers)
            .size(ButtonSize::Xs)
            .on_press(|app, tx| {
                let selection = scope::selection(app).with_environment(None);
                scope::select(app, tx, selection);
            })
            .build(app)
    });
    let message = col().w_full().px(16.0).gap(12.0).items_start().child(words).children(wider);
    page(std::iter::once(message).chain(import(app)))
}

fn all(app: &App) -> El {
    let start = on_open("projects", |app, _| actions::load_file(app, None));
    let empty = Empty::new(t(app, "Choose a project", &[]))
        .description(t(
            app,
            "Choose a project to manage its name, icon, checkouts and actions.",
            &[],
        ))
        .icon(Icon::FolderOpen)
        .action(
            Button::new(t(app, "Add project", &[]))
                .key("projects-add")
                .lead(Icon::FolderPlus)
                .on_press(|app, tx| {
                    app.run_command("project.add", tx);
                }),
        )
        .build(app);
    let mut sections = vec![col().w_full().child(start).child(empty)];
    sections.extend(import(app));
    sections.extend(list(app));
    sections.push(actions::section(app));
    page(sections)
}

/// Threads other tools left on a server, brought in on the welcome page.
fn import(app: &App) -> Option<El> {
    let environment = scope::environment(app)?;
    let title = t(app, "Import projects and their threads", &[]);
    let open = Button::new(t3_prefs::t_in(app, "verb, opens a page", "Open", &[]))
        .key("projects-import-open")
        .size(ButtonSize::Sm)
        .on_press(|app, tx| app.emit(tx, Navigate(Route::Page("welcome"))));
    let row = SettingsRow::new("import-projects", title)
        .description(scope::environment_label(app, &environment))
        .control(open.build(app));
    Some(untitled(app, [row.build(app)]))
}

fn list(app: &App) -> Option<El> {
    let groups = scope::projects(app);
    if groups.is_empty() {
        return None;
    }
    let mut section = col().w_full().padding(6.0).gap(2.0);
    for group in &groups {
        section = section.child(listed(app, group, &groups));
    }
    let title = t(app, "Your projects", &[]);
    Some(SettingsSection::new(title).row(section).build(app))
}

fn listed(app: &App, group: &ProjectGroup, all: &[ProjectGroup]) -> El {
    let c = &app.colors;
    let here = scope::selection(app).environment.clone();
    let mine = |member: &&Member| here.as_ref().is_none_or(|id| member.environment == *id);
    let members: Vec<Member> = group.members.iter().filter(mine).cloned().collect();
    let chosen = Chosen { group: group.clone(), members };
    let word = if chosen.has_others() { "Remove checkout" } else { "Remove project" };
    let name = t3_prefs::t!(app, "Remove {name}", name = chosen.title());
    let remove = Button::icon(Icon::Trash2, name)
        .key(format!("remove:{}", group.key))
        .kind(ButtonKind::GhostDanger)
        .size(ButtonSize::Xs)
        .tooltip(t(app, word, &[]))
        .on_press({
            let chosen = chosen.clone();
            move |app, tx| checkouts::ask_to_remove(app, tx, &chosen)
        });
    let key = group.key.clone();
    let open = row()
        .key(format!("open:{}", group.key))
        .grow(1.0)
        .min_w(0.0)
        .h(36.0)
        .px(8.0)
        .gap(10.0)
        .items_center()
        .radius(8.0)
        .role("button")
        .label(group.title.clone())
        .focusable(true)
        .press_on_return()
        .cursor(rune::Cursor::Pointer)
        .hover_fill(c.hover())
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            let selection = scope::selection(app).with_project(Some(key.clone()));
            scope::select(app, tx, selection);
        })
        .child(chrome::group_icon(app, group, 16.0))
        .child(text(group.title.clone()).font(font::BODY).color(c.text).truncate().shrink())
        .child(
            text(scope::project_details(app, group, all, true))
                .grow(1.0)
                .w(0.0)
                .font(font::SMALL)
                .color(c.text_muted)
                .truncate(),
        );
    let line = row()
        .key(format!("project:{}", group.key))
        .w_full()
        .gap(4.0)
        .items_center()
        .hover_group()
        .child(open)
        .child(row().group_opacity(0.0, 1.0).child(remove.build(app)));
    context_menu(app, &format!("project-menu:{}", group.key), line, |menu| {
        let item = MenuItem::new(t(app, word, &[])).icon(Icon::Trash2).danger();
        menu.item(item.on_select(move |app, tx| checkouts::ask_to_remove(app, tx, &chosen)))
    })
}

/// Changes every checkout, and says `failed` for each that could not be.
fn update(app: &mut App, tx: &mut Tx, members: &[Member], change: &ProjectChange, failed: &str) {
    for member in members {
        let title = t(app, failed, &[]);
        let (environment, project) = (&member.environment, &member.project.id);
        update_project(app, tx, environment, project, change, move |app, tx, result| {
            if let Err(error) = result {
                failure(app, tx, title, &error);
            }
        });
    }
}

fn failure(app: &mut App, tx: &mut Tx, title: String, error: &RpcError) {
    let why = words::why(app, error);
    toast(app, tx, Toast::error(title).description(why));
}

fn environment_label(app: &App, environment: &EnvironmentId) -> String {
    scope::environment_label(app, environment)
}
