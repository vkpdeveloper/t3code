//! The scripts people run from the top bar, on a project or for every project of an environment.

use rune::{El, col, row, text};
use serde_json::json;
use t3_core::App;
use t3_prefs::{keys, t, t_in};
use t3_settings_general::scope::Target;
use t3_sidebar_chrome::Member;
use t3_store::ProjectScript;
use t3_ui::{
    Button, ButtonSize, Icon, MenuItem, Placement, SettingsRow, SettingsSection, font, icon,
    keycaps, menu, outline_badge,
};

use super::action_editor;
use super::scripts::{self, FileScript, SETTING};
use crate::pages::scoped::Scoped;

/// The `t3.json` of the first chosen checkout.
#[derive(Default)]
struct File {
    member: Option<String>,
    scripts: Vec<FileScript>,
    invalid: bool,
}

pub fn register(app: &mut App) {
    app.insert(File::default());
}

pub fn load_file(app: &mut App, member: Option<&Member>) {
    let key = member.map(|member| member.key.to_string());
    let file = app.get_mut::<File>();
    if file.member != key {
        *file = File { member: key.clone(), ..Default::default() };
    }
    let Some(member) = member else { return };
    let payload = json!({
        "cwd": member.project.workspace_root,
        "relativePath": "t3.json",
        "allowMissing": true,
    });
    app.call(&member.environment, "projects.readFile", payload, move |app, _, answer| {
        let file = app.get_mut::<File>();
        if file.member != key {
            return;
        }
        // A folder without the file, or a server that cannot read it, offers nothing.
        let contents = answer.ok().and_then(|it| it["contents"].as_str().map(str::to_owned));
        let read = contents.filter(|text| !text.is_empty()).map(|text| scripts::read_file(&text));
        file.invalid = matches!(read, Some(None));
        file.scripts = read.flatten().unwrap_or_default();
    });
}

pub fn section(app: &App) -> El {
    let scoped = Scoped::new(app);
    let locked = scoped.locked(app, SETTING);
    let lists: Vec<Vec<ProjectScript>> =
        scoped.targets.iter().map(|target| scripts::of(app, target)).collect();
    let mixed = lists.windows(2).any(|pair| pair[0] != pair[1]);
    let scripts = lists.into_iter().next().unwrap_or_default();
    let inside = scoped.in_project();

    let title = if inside { "Actions" } else { "Default actions" };
    let mut section = SettingsSection::new(t(app, title, &[]));
    if !inside {
        let about = "Inherited by every project on this environment unless overridden.";
        section = section.description(t(app, about, &[]));
    }
    if let Some(import) = import(app, &scoped, &scripts, locked.is_some()) {
        section = section.action(import);
    }
    if mixed {
        let about = "Narrow the selection above to one checkout to edit its list. Adding an \
                     action here adds it to every selected checkout.";
        let row = SettingsRow::new(
            "project-actions-mixed",
            t(app, "Different actions across checkouts", &[]),
        );
        section = section.row(row.description(t(app, about, &[])).build(app));
    } else if scripts.is_empty() {
        let words = t(app, "No actions configured.", &[]);
        let words = text(words).font(font::SMALL).color(app.colors.text_muted);
        section = section.row(row().w_full().px(16.0).py(12.0).child(words));
    } else {
        let one = |script| listed(app, &scoped, script, locked.is_some());
        section = section.rows(scripts.iter().map(one));
    }
    section = section.row(add(app, &scoped, locked));
    if inside && app.get::<File>().invalid {
        let about = "A t3.json exists in this checkout but fails to parse, so every action and \
                     icon it declares is ignored. Check the JSON syntax and icon values.";
        let row = SettingsRow::new("t3-json-invalid", t(app, "t3.json is invalid", &[]));
        section = section.row(row.description(t(app, about, &[])).build(app));
    }
    section.build(app).key("project-actions")
}

fn add(app: &App, scoped: &Scoped, locked: Option<String>) -> El {
    let about = if scoped.in_project() {
        "Runs in this checkout or its worktree, with an optional shortcut."
    } else {
        "Runs in each project's checkout or worktree, with an optional shortcut."
    };
    let targets = scoped.targets.clone();
    let button = Button::new(t_in(app, "verb, adds a project action", "Add", &[]))
        .key("project-action-add")
        .lead(Icon::Plus)
        .size(ButtonSize::Sm)
        .disabled(targets.is_empty())
        .on_press(move |app, tx| action_editor::open(app, tx, targets.clone(), None));
    let own = scoped.targets.iter().any(|target: &Target| scripts::is_own(app, target));
    let mut row = SettingsRow::new("project-action-add-row", t(app, "Add action", &[]))
        .description(t(app, about, &[]))
        .locked(locked.clone())
        .control(button.build(app));
    if scoped.in_project() && own && locked.is_none() {
        let scoped = scoped.clone();
        row = row.on_reset(move |app, tx| scoped.clear_overrides(app, tx, SETTING));
    }
    row.build(app)
}

fn listed(app: &App, scoped: &Scoped, script: &ProjectScript, locked: bool) -> El {
    let c = &app.colors;
    let mut badges = Vec::new();
    if script.run_on_worktree_create {
        let context = "badge, action runs when a worktree is created";
        badges.push(outline_badge(app, t_in(app, context, "setup", &[])));
    }
    if script.run_on_settle == Some(true) {
        badges.push(outline_badge(app, t(app, "on settle", &[])));
    }
    if script.preview_url.is_some() {
        badges.push(outline_badge(app, t(app, "preview · desktop only", &[])));
    }
    let name = text(script.name.clone()).font(font::BODY_MEDIUM).color(c.text).truncate().shrink();
    let words = col()
        .grow(1.0)
        .w(0.0)
        .gap(2.0)
        .child(row().w_full().gap(6.0).items_center().child(name).children(badges))
        .child(text(script.command.clone()).font(font::MONO).color(c.text_faint).truncate());
    let shortcut = keys::label(app, &scripts::command(&script.id));
    let (targets, own) = (scoped.targets.clone(), script.clone());
    let edit =
        Button::icon(Icon::Settings, t3_prefs::t!(app, "Edit {name}", name = script.name.clone()))
            .key(format!("edit-action:{}", script.id))
            .ghost()
            .size(ButtonSize::Xs)
            .disabled(locked)
            .on_press(move |app, tx| action_editor::open(app, tx, targets.clone(), Some(&own)));
    row()
        .key(format!("action:{}", script.id))
        .w_full()
        .min_h(44.0)
        .px(16.0)
        .py(8.0)
        .gap(12.0)
        .items_center()
        .child(icon(scripts::glyph(script.icon), 16.0).color(c.text_muted))
        .child(words)
        .children(shortcut.map(|keys| keycaps(app, &keys)))
        .child(edit.build(app))
}

fn import(app: &App, scoped: &Scoped, have: &[ProjectScript], locked: bool) -> Option<El> {
    let c = &app.colors;
    let offered = scripts::importable(&app.get::<File>().scripts, have);
    if offered.is_empty() || !scoped.in_project() {
        return None;
    }
    let trigger = Button::new(t(app, "Import scripts", &[]))
        .key("import-scripts")
        .ghost()
        .size(ButtonSize::Xs)
        .trail(Icon::ChevronDown)
        .disabled(locked)
        .build(app);
    Some(menu(app, "import-scripts-menu", trigger, |menu| {
        let about = "Add actions declared by this checkout without editing them first.";
        let about = text(t(app, about, &[])).font(font::SMALL).color(c.text_muted).wrap();
        let items = offered.into_iter().map(|script| {
            let targets = scoped.targets.clone();
            MenuItem::new(script.name.clone())
                .key(format!("import:{} {}", script.name, script.command))
                .icon(scripts::glyph(script.icon))
                .detail(script.command.clone())
                .on_select(move |app, tx| {
                    scripts::save(app, tx, &targets, script.clone().into_script());
                })
        });
        menu.placement(Placement::BottomEnd)
            .max_width(320.0)
            .label(t(app, "Import from t3.json", &[]))
            .custom(col().w_full().px(8.0).pb(6.0).child(about))
            .separator()
            .items(items)
    }))
}
