//! The header button in every state, over made-up data:
//! `cargo run -p t3-git-actions --example git-actions-scene -- --settle --snap out.png`.
//! `STATE=push|pull|view|create|clean|publish|init|confirm` picks what the checkout is like, and
//! `SCENE=menu|commit` opens a popup. The rest opens by `--script`.

use rune::{Cx, El, Tx, col, el, row, text};
use serde_json::{Value, json};
use t3_core::{App, ThreadRef};
use t3_git_actions::{checkout, control, feed, open_commit};
use t3_ui::font;

struct Scene {
    thread: ThreadRef,
    opened: bool,
}

fn main() {
    t3_core::demo::run("Git actions", (900.0, 640.0), setup, view);
}

fn setup(app: &mut App) {
    t3_ui::register(app);
    t3_prefs::register_in(app, &std::env::temp_dir().join("git-actions-scene"));
    t3_store::register(app);
    t3_git_actions::register(app);
    if std::env::var("THEME").is_ok_and(|theme| theme == "light") {
        t3_settings_appearance::register(app);
        let light = t3_settings_appearance::library::Mode::Light;
        t3_settings_appearance::library::set_mode(app, &mut rune::Tx::default(), light);
    }
    let shown = t3_store::fixtures::fill(app);
    app.route = t3_core::Route::Thread(shown.long.clone());
    let scene = std::env::var("SCENE").unwrap_or_default();
    let status = if scene.is_empty() { std::env::var("STATE").unwrap_or_default() } else { scene };
    receive(app, &shown.long, state(&status));
    app.insert(Scene { thread: shown.long, opened: false });
}

fn receive(app: &mut App, thread: &ThreadRef, status: Value) {
    if let Some(at) = checkout(app, thread) {
        feed::status(app, &at, status);
    }
}

/// A status by the name of what it offers.
fn state(name: &str) -> Value {
    let files: Vec<_> = [
        ("apps/web/src/components/GitActionsControl.tsx", 214, 38),
        ("apps/web/src/components/GitActionsControl.logic.ts", 96, 12),
        ("packages/client-runtime/src/state/gitActions.ts", 41, 7),
        ("packages/contracts/src/git.ts", 18, 0),
        ("docs/internals/01_architecture.md", 4, 4),
        ("apps/server/src/orchestration/providers/sourceControl/publishing/publishRepository.test.ts", 1204, 0),
        ("pnpm-lock.yaml", 12, 310),
        ("README.md", 1, 1),
    ]
    .iter()
    .map(|(path, plus, minus)| json!({ "path": path, "insertions": plus, "deletions": minus }))
    .collect();
    let dirty = !matches!(name, "push" | "pull" | "view" | "create" | "clean" | "publish" | "init");
    let remote = name != "publish";
    let main = matches!(name, "confirm" | "publish");
    let pr = (name == "view").then(|| {
        json!({ "number": 412, "title": "Keep drafts", "url": "https://github.com/a/b/pull/412",
            "baseRef": "main", "headRef": "topic", "state": "open" })
    });
    json!({
        "_tag": "snapshot",
        "local": {
            "isRepo": name != "init",
            "sourceControlProvider": { "kind": "github", "name": "GitHub", "baseUrl": "https://github.com" },
            "hasPrimaryRemote": remote,
            "isDefaultRef": main,
            "refName": if main { "main" } else { "refactor/desktop-rune-rewrite" },
            "hasWorkingTreeChanges": dirty,
            "workingTree": { "files": if dirty { files } else { Vec::new() }, "insertions": 0, "deletions": 0 },
        },
        "remote": {
            "hasUpstream": remote,
            "aheadCount": if name == "push" { 2 } else { 0 },
            "behindCount": if name == "pull" { 3 } else { 0 },
            "aheadOfDefaultCount": if name == "create" { 2 } else { 0 },
            "pr": pr,
        },
    })
}

fn hosts() -> Value {
    let some = |value: &str| json!({ "_tag": "Some", "value": value });
    let none = json!({ "_tag": "None" });
    let host = |kind: &str, label: &str, status: &str, auth: &str| {
        json!({ "kind": kind, "label": label, "status": status, "installHint": "Install its tool",
            "auth": { "status": auth, "account": some("vera"), "host": none, "detail": none } })
    };
    json!({ "sourceControlProviders": [host("github", "GitHub", "available", "authenticated")] })
}

/// What a person would press to get there.
fn act(app: &mut App, tx: &mut Tx) {
    if std::mem::replace(&mut app.get_mut::<Scene>().opened, true) {
        return;
    }
    let thread = app.get::<Scene>().thread.clone();
    match std::env::var("SCENE").as_deref() {
        Ok("menu") => t3_ui::open(app, tx, "git-menu"),
        Ok("commit") => {
            open_commit(app, tx, &thread);
            receive(app, &thread, state("commit"));
        }
        _ => {}
    }
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let thread = app.get::<Scene>().thread.clone();
    let c = &app.colors;
    let header = row()
        .w_full()
        .h(48.0)
        .px(16.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
        .child(text("Port the header").font(font::ROW_MEDIUM).color(c.text).truncate().shrink())
        .child(el().grow(1.0))
        .child(control(app, cx, &thread));
    let asked = t3_ui::is_open(app, "git-publish");
    col().w_full().h_full().on_mount(act).child(header).children(
        asked.then(|| {
            el().key("hosts").on_mount(|app: &mut App, _: &mut Tx| feed::hosts(app, hosts()))
        }),
    )
}
