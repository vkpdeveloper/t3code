//! Opening the thread's folder in an editor or the file manager.

use std::path::Path;
use std::sync::LazyLock;

use rune::{El, Tx};
use serde_json::{Value, json};
use t3_core::{App, Environment, ThreadRef};
use t3_prefs::{server, t, t_in, ui_state};
use t3_ui::{Icon, Menu, MenuItem, Toast, editor_mark, open_link, toast};

use crate::{folder, report_value, shortcut, thread_and_project, thread_menu::encoded};

/// The editor picked last, on this device.
const FAVORITE: &str = "header.editor";
const FILES: &str = "file-manager";

/// How an editor opens a folder on another machine.
#[derive(Clone, Copy)]
enum Remote {
    No,
    /// VS Code and its forks, by URL scheme.
    Code(&'static str),
    Zed,
    /// JetBrains Gateway, by product code.
    Gateway(&'static str),
}

pub struct Editor {
    pub id: &'static str,
    label: &'static str,
    remote: Remote,
    /// Its programs on the `PATH`.
    programs: &'static [&'static str],
}

const fn editor(
    id: &'static str,
    label: &'static str,
    remote: Remote,
    programs: &'static [&'static str],
) -> Editor {
    Editor { id, label, remote, programs }
}

/// In menu order.
static EDITORS: [Editor; 22] = [
    editor("cursor", "Cursor", Remote::Code("cursor"), &["cursor"]),
    editor("trae", "Trae", Remote::No, &[]),
    editor("kiro", "Kiro", Remote::No, &[]),
    editor("vscode", "VS Code", Remote::Code("vscode"), &["code"]),
    editor(
        "vscode-insiders",
        "VS Code Insiders",
        Remote::Code("vscode-insiders"),
        &["code-insiders"],
    ),
    editor("vscodium", "VSCodium", Remote::Code("vscodium"), &["codium"]),
    editor("zed", "Zed", Remote::Zed, &["zed", "zeditor"]),
    editor("antigravity", "Antigravity", Remote::No, &[]),
    editor("devin", "Devin", Remote::No, &[]),
    editor("idea", "IntelliJ IDEA", Remote::Gateway("IU"), &["idea"]),
    editor("aqua", "Aqua", Remote::Gateway("QA"), &["aqua"]),
    editor("clion", "CLion", Remote::Gateway("CL"), &["clion"]),
    editor("datagrip", "DataGrip", Remote::Gateway("DB"), &["datagrip"]),
    editor("dataspell", "DataSpell", Remote::Gateway("DS"), &["dataspell"]),
    editor("goland", "GoLand", Remote::Gateway("GO"), &["goland"]),
    editor("phpstorm", "PhpStorm", Remote::Gateway("PS"), &["phpstorm"]),
    editor("pycharm", "PyCharm", Remote::Gateway("PY"), &["pycharm"]),
    editor("rider", "Rider", Remote::Gateway("RD"), &["rider"]),
    editor("rubymine", "RubyMine", Remote::Gateway("RM"), &["rubymine"]),
    editor("rustrover", "RustRover", Remote::Gateway("RR"), &["rustrover"]),
    editor("webstorm", "WebStorm", Remote::Gateway("WS"), &["webstorm"]),
    editor(FILES, "Files", Remote::No, &[]),
];

impl Editor {
    pub fn name(&self, app: &App) -> String {
        match self.id {
            FILES if cfg!(target_os = "macos") => t(app, "Finder", &[]),
            FILES if cfg!(windows) => {
                t_in(app, "the Windows file manager app", "File Explorer", &[])
            }
            FILES => t_in(app, "the Linux file manager app", "Files", &[]),
            _ => self.label.into(),
        }
    }
}

fn is_here(environment: &Environment) -> bool {
    let host = environment.http_base.split("://").nth(1).unwrap_or_default();
    ["127.0.0.1", "localhost", "[::1]"].iter().any(|here| host.starts_with(here))
}

fn on_this_machine(app: &App, environment: &str) -> bool {
    app.environments.get(environment).is_some_and(is_here)
}

fn listed_by(app: &App, environment: &str) -> Vec<&'static Editor> {
    let config = server::config(app, environment);
    let ids = config.and_then(|config| config.get("availableEditors")?.as_array());
    let has = |id: &str| ids.is_some_and(|ids| ids.iter().any(|known| known == id));
    EDITORS.iter().filter(|editor| has(editor.id)).collect()
}

/// Editors with a program on the `PATH`, for a device that runs no server of its own.
static ON_PATH: LazyLock<Vec<&'static Editor>> = LazyLock::new(|| {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let folders: Vec<_> = std::env::split_paths(&path).collect();
    let extension = if cfg!(windows) { ".cmd" } else { "" };
    let found = |program: &&str| {
        folders.iter().any(|folder: &std::path::PathBuf| {
            Path::new(folder).join(format!("{program}{extension}")).is_file()
        })
    };
    EDITORS.iter().filter(|editor| editor.programs.iter().any(|program| found(&program))).collect()
});

/// The editors that can open a folder of this environment.
pub fn editors(app: &App, environment: &str) -> Vec<&'static Editor> {
    if on_this_machine(app, environment) {
        return listed_by(app, environment);
    }
    let local = app.environments.iter().find(|(_, environment)| is_here(environment));
    let installed = match local {
        Some((id, _)) => listed_by(app, id),
        None => ON_PATH.clone(),
    };
    installed.into_iter().filter(|editor| !matches!(editor.remote, Remote::No)).collect()
}

pub fn preferred(app: &App, editors: &[&'static Editor]) -> Option<&'static Editor> {
    let saved: Option<String> = ui_state::get(app, FAVORITE);
    let saved = editors.iter().find(|editor| Some(editor.id) == saved.as_deref());
    saved.or_else(|| editors.first()).copied()
}

pub fn open_preferred(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let editors = editors(app, &thread.environment);
    match preferred(app, &editors) {
        Some(editor) => open(app, tx, thread, editor),
        None => {
            let title = t(app, "No installed editors found", &[]);
            toast(app, tx, Toast::error(title));
        }
    }
}

fn open(app: &mut App, tx: &mut Tx, thread: &ThreadRef, editor: &'static Editor) {
    let Some((found, project)) = thread_and_project(app, thread) else { return };
    let folder = folder(found, project);
    let environment = &thread.environment;
    if on_this_machine(app, environment) {
        let payload = json!({ "cwd": folder, "editor": editor.id, "position": {} });
        let done = report_value("Unable to open in editor");
        app.call(environment, "shell.openInEditor", payload, done);
        return;
    }
    let url = ssh_host(app, environment)
        .and_then(|(host, user)| remote_url(editor.remote, &host, user.as_deref(), &folder));
    match url {
        Some(url) => open_link(app, tx, &url),
        None => {
            let label = app.environments.get(environment).map(|it| it.label.clone());
            let label = label.unwrap_or_default();
            let title = t3_prefs::t!(app, "No SSH route to {environment}", environment = label);
            toast(app, tx, Toast::error(title));
        }
    }
}

fn ssh_host(app: &App, environment: &str) -> Option<(String, Option<String>)> {
    let target = server::config(app, environment)?.get("remoteOpenTargets")?.get(0)?;
    let text = |name: &str| target[name].as_str().map(str::to_owned);
    Some((text("host")?, text("username").filter(|user| !user.is_empty())))
}

fn remote_url(remote: Remote, host: &str, user: Option<&str>, path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    let path = if path.starts_with('/') { path } else { format!("/{path}") };
    let encoded_path = || path.split('/').map(encoded).collect::<Vec<_>>().join("/");
    let at = user.map(|user| format!("{user}@")).unwrap_or_default();
    match remote {
        Remote::No => None,
        Remote::Zed => {
            // Zed wants a path without the drive of a Windows machine.
            let encoded = encoded_path();
            let drive = path.as_bytes().get(2) == Some(&b':');
            let path = if drive { encoded.get(5..)?.to_owned() } else { encoded };
            Some(format!("zed://ssh/{at}{host}{path}"))
        }
        Remote::Code(scheme) => {
            let authority = if host.contains('+') || at.contains('+') {
                let named = match user {
                    Some(user) => json!({ "hostName": host, "user": user }),
                    None => json!({ "hostName": host }),
                };
                named.to_string().bytes().map(|byte| format!("{byte:02x}")).collect()
            } else {
                encoded(&format!("{at}{host}"))
            };
            let path = encoded_path();
            Some(format!("{scheme}://vscode-remote/ssh-remote+{authority}{path}?windowId=_blank"))
        }
        Remote::Gateway(product) => {
            let user = user.map(|user| format!("&u={}", encoded(user))).unwrap_or_default();
            Some(format!(
                "jetbrains://gateway/ssh/environment?h={}&launchIde=true&ideHint={product}\
                 &projectHint={}{user}",
                encoded(host),
                encoded(&path),
            ))
        }
    }
}

/// The editor's mark, or an icon in the colour its button gives it.
pub fn mark(app: &App, editor: &Editor, size: f32) -> El {
    match (editor.id, editor_mark(editor.id)) {
        (FILES, _) => t3_ui::folder_icon(app, size),
        (_, Some(mark)) => t3_ui::brand(app, mark, size),
        (id, None) => t3_ui::editor_icon(app, id, size),
    }
}

/// Lists the editors. Choosing one makes it the button's, and `opens` the folder too where there
/// is no button to press next.
pub fn fill(app: &App, menu: Menu, thread: &ThreadRef, opens: bool) -> Menu {
    let editors = editors(app, &thread.environment);
    let menu = menu.min_width(200.0);
    if editors.is_empty() {
        return menu.item(MenuItem::new(t(app, "No installed editors found", &[])).disabled(true));
    }
    let menu = match (
        on_this_machine(app, &thread.environment),
        app.environments.get(&thread.environment),
    ) {
        (false, Some(environment)) => {
            let label = environment.label.clone();
            menu.label(if ssh_host(app, &thread.environment).is_some() {
                t3_prefs::t!(
                    app,
                    "Opens over SSH. Needs your key on {environment}.",
                    environment = label
                )
            } else {
                t3_prefs::t!(app, "No SSH route to {environment}", environment = label)
            })
        }
        _ => menu,
    };
    let favorite = preferred(app, &editors).map(|editor| editor.id);
    menu.items(editors.into_iter().map(|editor| {
        let thread = thread.clone();
        let item = MenuItem::new(editor.name(app)).key(editor.id).lead(mark(app, editor, 14.0));
        let item = if favorite == Some(editor.id) {
            item.shortcut(shortcut(app, "editor.openFavorite"))
        } else {
            item
        };
        item.on_select(move |app, tx| {
            ui_state::set(app, FAVORITE, &Value::from(editor.id));
            if opens {
                open(app, tx, &thread, editor);
            }
            tx.animated();
        })
    }))
}

pub const FALLBACK: Icon = Icon::SquareArrowOutUpRight;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_folders_open_through_each_editors_own_link() {
        let url = |remote, user, path| remote_url(remote, "box.ts.net", user, path).unwrap();
        assert_eq!(
            url(Remote::Code("cursor"), Some("me"), "/home/me/a b"),
            "cursor://vscode-remote/ssh-remote+me%40box%2Ets%2Enet/home/me/a%20b?windowId=_blank"
        );
        assert_eq!(url(Remote::Zed, Some("me"), "/srv/app"), "zed://ssh/me@box.ts.net/srv/app");
        assert_eq!(url(Remote::Zed, None, "C:\\work\\app"), "zed://ssh/box.ts.net/work/app");
        assert_eq!(
            url(Remote::Gateway("RR"), None, "/srv/app"),
            "jetbrains://gateway/ssh/environment?h=box%2Ets%2Enet&launchIde=true&ideHint=RR\
             &projectHint=%2Fsrv%2Fapp"
        );
        assert_eq!(remote_url(Remote::No, "box", None, "/srv"), None);
    }
}
