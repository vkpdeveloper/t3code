//! Where the thread runs: its machine, checkout and branch, and ways into them.

use rune::{El, Side, Tx, text};
use serde_json::Value;
use t3_core::{App, ThreadRef, intent};
use t3_prefs::{keys, server, t, t_in, ui_state};
use t3_store::{Project, ProjectScript, ScriptIcon, Store};
use t3_ui::{Icon, MenuItem, context_menu, editor_icon, folder_icon, font, menu};

use crate::feed::Vcs;
use crate::row::{line, line_counts, mark, name, note, pressable, split, split_chevron};
use crate::state::state;

/// The header keeps the same two choices, so both offer the same editor and script.
const EDITOR: &str = "header.editor";
const LAST_SCRIPT: &str = "header.last-script";

fn project<'a>(app: &'a App, thread: &ThreadRef) -> Option<&'a Project> {
    let store = app.get::<Store>();
    let record = store.thread(thread)?;
    store.project(&thread.environment, &record.project_id).map(|project| &**project)
}

/// The folder the thread works in.
pub(crate) fn folder(app: &App, thread: &ThreadRef) -> Option<String> {
    let record = app.get::<Store>().thread(thread)?;
    let worktree = record.worktree_path.clone();
    worktree.or_else(|| Some(project(app, thread)?.workspace_root.clone()))
}

pub(crate) fn environment(app: &App, thread: &ThreadRef) -> Option<El> {
    let environment = app.environments.get(&thread.environment)?;
    let config = server::config(app, &thread.environment);
    let kind = config.and_then(|config| config.get("environment")?.get("machine")?.as_str());
    let glyph = t3_ui::machine_icon(app, kind.unwrap_or_default(), 16.0);
    let row = line("thread-details-environment")
        .child(glyph.color(app.colors.text_muted))
        .child(name(app, environment.label.clone()));
    Some(row)
}

pub(crate) fn checkout(app: &App, thread: &ThreadRef) -> Option<El> {
    let path = folder(app, thread)?;
    let worktree = app.get::<Store>().thread(thread)?.worktree_path.as_ref();
    let label = match worktree {
        Some(path) => base_name(path).to_owned(),
        None => t(app, "Local checkout", &[]),
    };
    let glyph = if worktree.is_some() { Icon::FolderGit2 } else { Icon::Folder };
    let row = line("thread-details-checkout")
        .help(path.clone())
        .help_side(Side::Left)
        .child(mark(app, glyph))
        .child(name(app, label));
    Some(context_menu(app, "thread-details-checkout-menu", row, |menu| {
        menu.item(
            MenuItem::new(t(app, "Copy path", &[]))
                .icon(Icon::Copy)
                .on_select(move |_, tx| t3_ui::copy(tx, path.clone())),
        )
    }))
}

pub(crate) fn base_name(path: &str) -> &str {
    path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Ids and names in menu order. The file manager goes by the name its system gives it.
const EDITORS: &[(&str, &str)] = &[
    ("cursor", "Cursor"),
    ("trae", "Trae"),
    ("kiro", "Kiro"),
    ("vscode", "VS Code"),
    ("vscode-insiders", "VS Code Insiders"),
    ("vscodium", "VSCodium"),
    ("zed", "Zed"),
    ("antigravity", "Antigravity"),
    ("devin", "Devin"),
    ("idea", "IntelliJ IDEA"),
    ("aqua", "Aqua"),
    ("clion", "CLion"),
    ("datagrip", "DataGrip"),
    ("dataspell", "DataSpell"),
    ("goland", "GoLand"),
    ("phpstorm", "PhpStorm"),
    ("pycharm", "PyCharm"),
    ("rider", "Rider"),
    ("rubymine", "RubyMine"),
    ("rustrover", "RustRover"),
    ("webstorm", "WebStorm"),
    (FILES, "Files"),
];
const FILES: &str = "file-manager";

fn editor_name(app: &App, id: &str, label: &str) -> String {
    match id {
        FILES if cfg!(target_os = "macos") => t(app, "Finder", &[]),
        FILES if cfg!(windows) => t_in(app, "the Windows file manager app", "File Explorer", &[]),
        FILES => t_in(app, "the Linux file manager app", "Files", &[]),
        _ => label.to_owned(),
    }
}

fn editor_mark(app: &App, id: &str, size: f32) -> El {
    if id == FILES { folder_icon(app, size) } else { editor_icon(app, id, size) }
}

/// Only for folders on this machine: the server starts the editor where it runs itself.
pub(crate) fn open_in(app: &App, thread: &ThreadRef) -> Option<El> {
    let host = app.environments.get(&thread.environment)?.http_base.split("://").nth(1)?;
    if !["127.0.0.1", "localhost", "[::1]"].iter().any(|here| host.starts_with(here)) {
        return None;
    }
    let ids = server::config(app, &thread.environment)?.get("availableEditors")?.as_array()?;
    let is_installed = |id: &str| ids.iter().any(|known| known == id);
    let editors: Vec<_> = EDITORS.iter().filter(|(id, _)| is_installed(id)).collect();
    let saved: Option<String> = ui_state::get(app, EDITOR);
    let chosen = editors.iter().find(|(id, _)| Some(*id) == saved.as_deref());
    let (id, label) = **chosen.or(editors.first())?;
    let words = t3_prefs::t!(app, "Open in {editor}", editor = editor_name(app, id, label));
    let main = line("thread-details-open")
        .child(editor_mark(app, id, 16.0))
        .child(name(app, words.clone()));
    let main = pressable(app, main, words, |app: &mut App, tx: &mut Tx| {
        app.run_command("editor.openFavorite", tx);
    });
    let chevron = split_chevron(app, t(app, "Choose editor", &[]));
    let choose = menu(app, "thread-details-editors", chevron, |menu| {
        menu.items(editors.iter().map(|(other, label)| {
            MenuItem::new(editor_name(app, other, label))
                .key(*other)
                .lead(editor_mark(app, other, 14.0))
                .radio(*other == id)
                .on_select(move |app, tx| {
                    ui_state::set(app, EDITOR, &Value::from(*other));
                    app.run_command("editor.openFavorite", tx);
                })
        }))
    });
    Some(split(app, "thread-details-open-in", main, choose))
}

/// The project's own scripts, or the server's defaults for a project that has none of its own.
fn scripts_of(app: &App, thread: &ThreadRef, project: &Project) -> Vec<ProjectScript> {
    let settings = server::settings(app, &thread.environment);
    let own = settings.project_settings_overrides.get(&*project.id);
    let own = own.and_then(|own| own.get("defaultProjectScripts"));
    if own.is_none() && !settings.project_settings_folded && !project.scripts.is_empty() {
        return project.scripts.clone();
    }
    match own {
        Some(own) => crate::feed::read(own).unwrap_or_default(),
        None => serde_json::to_value(&settings.default_project_scripts)
            .ok()
            .and_then(|scripts| crate::feed::read(&scripts))
            .unwrap_or_default(),
    }
}

fn primary<'a>(scripts: &'a [ProjectScript], last: Option<&str>) -> Option<&'a ProjectScript> {
    let on_settle = |script: &ProjectScript| script.run_on_settle == Some(true);
    let last = scripts.iter().find(|script| Some(&*script.id) == last);
    last.or_else(|| scripts.iter().find(|it| !it.run_on_worktree_create && !on_settle(it)))
        .or_else(|| scripts.iter().find(|it| !on_settle(it)))
}

fn script_glyph(script: &ProjectScript) -> Icon {
    match script.icon {
        ScriptIcon::Test => Icon::FlaskConical,
        ScriptIcon::Lint => Icon::ListChecks,
        ScriptIcon::Configure => Icon::Wrench,
        ScriptIcon::Build => Icon::Hammer,
        ScriptIcon::Debug => Icon::Bug,
        ScriptIcon::Play | ScriptIcon::Unknown => Icon::Play,
    }
}

/// Runs it the way its shortcut does, in a terminal of the open thread.
fn run(app: &mut App, tx: &mut Tx, thread: &ThreadRef, script: &ProjectScript) {
    let environment = thread.environment.clone();
    app.emit(tx, keys::RunScript { environment, script: script.id.to_string() });
}

pub(crate) fn scripts(app: &App, thread: &ThreadRef) -> Option<El> {
    let project = project(app, thread)?;
    let scripts = scripts_of(app, thread, project);
    let last: Option<String> = ui_state::get(app, &format!("{LAST_SCRIPT}.{}", project.id));
    let script = primary(&scripts, last.as_deref()).or(scripts.first())?;
    let tip = t3_prefs::t!(app, "Run {name}", name = script.name.clone());
    let main = line("thread-details-run")
        .help(tip.clone())
        .help_side(Side::Left)
        .child(mark(app, script_glyph(script)))
        .child(name(app, script.name.clone()));
    let (reference, wanted) = (thread.clone(), script.clone());
    let main = pressable(app, main, tip, move |app: &mut App, tx: &mut Tx| {
        run(app, tx, &reference, &wanted);
    });
    let chevron = split_chevron(app, t(app, "Script actions", &[]));
    let all = menu(app, "thread-details-scripts", chevron, |menu| {
        menu.items(scripts.iter().map(|script| {
            let (reference, wanted) = (thread.clone(), script.clone());
            MenuItem::new(script.name.clone())
                .key(script.id.to_string())
                .icon(script_glyph(script))
                .on_select(move |app, tx| run(app, tx, &reference, &wanted))
        }))
    });
    Some(split(app, "thread-details-project-scripts", main, all))
}

/// What the thread's own folder reports, once it is known to be a repository.
pub(crate) fn repository<'a>(app: &'a App, thread: &ThreadRef) -> Option<&'a Vcs> {
    state(app).live.vcs.get(&folder(app, thread)?).filter(|vcs| vcs.local.is_repo)
}

pub(crate) fn branch(app: &App, thread: &ThreadRef) -> Option<El> {
    let known = repository(app, thread);
    let saved = app.get::<Store>().thread(thread)?.branch.clone();
    let branch = known.and_then(|vcs| vcs.local.ref_name.clone()).or(saved);
    if known.is_none() && branch.is_none() {
        return None;
    }
    let label = branch.clone().unwrap_or_else(|| t(app, "Detached HEAD", &[]));
    let row = line("thread-details-branch")
        .help_when_truncated(label.clone())
        .child(mark(app, Icon::GitBranch))
        .child(name(app, label));
    let Some(branch) = branch else { return Some(row) };
    Some(context_menu(app, "thread-details-branch-menu", row, |menu| {
        menu.item(
            MenuItem::new(t(app, "Copy branch name", &[]))
                .icon(Icon::Copy)
                .on_select(move |_, tx| t3_ui::copy(tx, branch.clone())),
        )
    }))
}

pub(crate) fn changes(app: &App, thread: &ThreadRef) -> Option<El> {
    let c = &app.colors;
    let lines = repository(app, thread)?.changes();
    let against = match &lines.base_ref {
        Some(base) => t3_prefs::t!(app, "vs {ref}", ref = base.clone()),
        None => t(app, "Uncommitted", &[]),
    };
    let label = t(app, "Changes", &[]);
    let row = line("thread-details-changes")
        .child(mark(app, Icon::FileDiff))
        .child(text(label.clone()).font(font::ROW_MEDIUM).color(c.text_prose))
        .child(note(against, c.text_muted).grow(1.0))
        .child(line_counts(app, &thread.thread, lines.insertions, lines.deletions));
    let reference = thread.clone();
    Some(pressable(app, row, label, move |app: &mut App, tx: &mut Tx| {
        let panel = intent::Panel::Diff { turn: None, path: None };
        app.emit(tx, intent::OpenPanel { thread: reference.clone(), panel });
    }))
}
