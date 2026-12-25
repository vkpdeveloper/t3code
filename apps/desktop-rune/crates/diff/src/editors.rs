//! Opening a changed file in an editor on the server's machine.

use rune::Tx;
use serde_json::{Value, json};
use t3_core::{App, ThreadRef};
use t3_prefs::{server, ui_state};
use t3_ui::Toast;

/// The editor the header's button uses.
const PREFERRED: &str = "header.editor";

/// Ids and names from `packages/contracts/src/editor.ts`.
const EDITORS: [(&str, &str); 22] = [
    ("cursor", "Cursor"),
    ("trae", "Trae"),
    ("kiro", "Kiro"),
    ("vscode", "VS Code"),
    ("vscode-insiders", "VS Code Insiders"),
    ("vscodium", "VSCodium"),
    ("zed", "Zed"),
    ("antigravity", "Antigravity"),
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
    ("file-manager", "File Manager"),
    ("devin", "Devin"),
];

pub type Editor = (&'static str, &'static str);

/// The editors the server can open files in, the preferred one first.
pub fn available(app: &App, thread: &ThreadRef) -> Vec<Editor> {
    let config = server::config(app, &thread.environment);
    let ids = config.and_then(|config| config.get("availableEditors")?.as_array());
    let known = |id: &str| EDITORS.iter().find(|(known, _)| *known == id).copied();
    let mut editors: Vec<Editor> =
        ids.into_iter().flatten().filter_map(Value::as_str).filter_map(known).collect();
    let preferred: Option<String> = ui_state::get(app, PREFERRED);
    editors.sort_by_key(|(id, _)| preferred.as_deref() != Some(*id));
    editors
}

pub fn open(app: &mut App, _: &mut Tx, thread: &ThreadRef, path: &str, editor: &'static str) {
    let payload = json!({ "cwd": path, "editor": editor, "position": {} });
    app.call(&thread.environment, "shell.openInEditor", payload, |app, tx, reply| match reply {
        Ok(_) => tx.live_only(),
        Err(error) => {
            let title = t3_prefs::t(app, "Unable to open path", &[]);
            t3_ui::toast(app, tx, Toast::error(title).description(error.to_string()));
        }
    });
}
