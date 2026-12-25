//! The list above a bare field, over the store's made-up threads. `TYPED` is what the field starts
//! with. Files, commands and skills come from a server: run it through `scripts/test-server.sh`
//! with `--realtime`.

use rune::{Cx, El, KeyEvent, TextEdit, Tx, col, el, text_input};
use t3_composer_menus::{Accepted, menu, on_key, update};
use t3_core::{App, Environment, ThreadRef, demo, intent};
use t3_store::{Store, fixtures};
use t3_ui::font;

struct Scene {
    thread: ThreadRef,
    field: TextEdit,
}

fn main() {
    demo::run("Composer menus", (820.0, 460.0), setup, view);
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let c = &app.colors;
    let scene = app.get::<Scene>();
    let field = text_input(&scene.field, font::BODY)
        .label("Message")
        .key("field")
        .w_full()
        .h(88.0)
        .px(14.0)
        .py(14.0)
        .color(c.text)
        .on_edit(|app: &mut App| &mut app.get_mut::<Scene>().field)
        .on_input_key(|app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            let thread = app.get::<Scene>().thread.clone();
            on_key(app, tx, &thread, event)
        })
        .on_input_change(|app: &mut App, tx: &mut Tx| tell(app, tx, true))
        .on_input_selection(|app: &mut App, tx: &mut Tx| tell(app, tx, false));
    let field = el().w_full().radius(16.0).border(1.0, c.hairline).child(field);
    let thread = scene.thread.clone();
    let list = menu(app, cx, &thread);
    col().w_full().h_full().px(24.0).py(24.0).gap(8.0).justify_end().child(list).child(field)
}

fn tell(app: &mut App, tx: &mut Tx, edited: bool) {
    let Scene { thread, field } = app.get::<Scene>();
    let (thread, text, caret) = (thread.clone(), field.text.clone(), field.focus);
    update(app, tx, &thread, &text, caret, edited);
}

fn setup(app: &mut App) {
    let folder = std::env::temp_dir().join(format!("composer-menus-{}", std::process::id()));
    // Without its `register` the store does not follow the server, which would empty it.
    app.insert(Store::default());
    t3_prefs::register_in(app, &folder.join("prefs"));
    t3_ui::register(app);
    t3_composer_menus::register(app);
    app.on::<Accepted>(|app, tx, Accepted { edit, .. }| {
        println!("accepted {edit:?}");
        let field = &mut app.get_mut::<Scene>().field;
        field.text.replace_range(edit.range.clone(), &edit.text);
        field.set_caret(edit.range.start + edit.text.len());
        tell(app, tx, true);
    });
    let thread = fixtures::fill(app).long;
    let typed = std::env::var("TYPED").unwrap_or_default();
    let mut field = TextEdit::new(typed.clone());
    field.set_caret(typed.len());
    app.insert(Scene { thread: thread.clone(), field });
    if let (Ok(url), Ok(token)) = (std::env::var("T3_URL"), std::env::var("T3_TOKEN")) {
        connect(app, &thread, url, &token, &folder.join("atlas"));
    }
    let handle = app.handle.clone().expect("a running app");
    handle.update(|app: &mut App, tx| tell(app, tx, true));
}

/// Gives the made-up thread a real folder on the throwaway server.
fn connect(app: &mut App, thread: &ThreadRef, url: String, token: &str, root: &std::path::Path) {
    for name in FILES {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("a temp folder");
        std::fs::write(path, "---\nname: release-notes\ndescription: Write the notes for a release\n---\nList what changed.\n")
            .expect("a temp file");
    }
    let session = t3_core::session::Session::sign_in(&url, token).expect("signs in");
    let client = session.connect(|_| {}).expect("connects");
    let access_token = session.access_token.clone();
    let environment = Environment { label: "Test".into(), http_base: url, access_token, client };
    let id = thread.environment.clone();
    app.environments.insert(id.clone(), environment);
    let provider = std::env::var("PROVIDER").unwrap_or_else(|_| "codex".into());
    let context = t3_composer_menus::Context {
        cwd: Some(root.display().to_string()),
        provider: Some(provider),
        secret: true,
        fork: true,
        clear: true,
        compact: true,
        side_chat: t3_composer_menus::SideChat::Available,
        ..Default::default()
    };
    t3_composer_menus::set_context(app, thread, context);
    let handle = app.handle.clone().expect("a running app");
    handle.update(move |app: &mut App, tx| app.emit(tx, intent::Connected(id)));
}

const FILES: &[&str] = &[
    ".agents/skills/release-notes/SKILL.md",
    ".claude/skills/release-notes/SKILL.md",
    "Cargo.toml",
    "README.md",
    "package.json",
    "docs/importing a file.md",
    "src/importer/batch.rs",
    "src/importer/mod.rs",
    "src/importer/retry.rs",
    "src/importer/a/very/long/path/that/keeps/going/until/it/cannot/fit/the/row/importer_settings.rs",
    "src/lib.rs",
    "src/main.rs",
    "web/components/ImportButton.tsx",
    "web/components/ImportList.tsx",
    "web/styles/app.css",
];
