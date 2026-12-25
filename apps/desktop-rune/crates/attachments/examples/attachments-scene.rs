//! The strip, the viewer and the drawing tools over real files:
//! `FILES=a.png:b.pdf cargo run -p t3-attachments --example attachments-scene -- --realtime --snap out.png`.
//! Without `T3_URL` and `T3_TOKEN` there is no server, so every upload fails and offers a retry.
//! Everything else opens by `--script`.

use std::path::PathBuf;

use rune::{ClipboardContent, Cx, El, TextEdit, Tx, col, el, text};
use t3_attachments::{Paste, attach_button, attach_files, block_reason, drop_target, strip};
use t3_core::{App, Environment, ThreadRef, intent, session::Session};
use t3_ui::font;

#[derive(Default)]
struct Scene {
    draft: TextEdit,
}

fn main() {
    t3_core::demo::run("Attachments", (820.0, 560.0), setup, view);
}

fn setup(app: &mut App) {
    t3_ui::register(app);
    let folder = format!("attachments-scene-{}", std::process::id());
    t3_prefs::register_in(app, &std::env::temp_dir().join(folder));
    t3_store::register(app);
    t3_attachments::register(app);
    app.insert(Scene::default());
}

fn thread() -> ThreadRef {
    ThreadRef { environment: "local".into(), thread: "scene".into() }
}

fn connect(app: &mut App, tx: &mut Tx) -> Option<()> {
    let (url, token) = (std::env::var("T3_URL").ok()?, std::env::var("T3_TOKEN").ok()?);
    let session = Session::sign_in(&url, &token).ok()?;
    let client = session.connect(|_| {}).ok()?;
    let environment = Environment {
        label: "Test".into(),
        http_base: url,
        access_token: session.access_token.clone(),
        client,
    };
    app.environments.insert("local".into(), environment);
    app.emit(tx, intent::Connected("local".into()));
    Some(())
}

/// The files go in once the server has said what it takes.
fn attach(app: &mut App, tx: &mut Tx) {
    let files = std::env::var("FILES").unwrap_or_default();
    let files = files.split(':').filter(|path| !path.is_empty()).map(PathBuf::from).collect();
    attach_files(app, tx, &thread(), files);
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let c = &app.colors;
    let thread = thread();
    let ready =
        std::env::var("T3_URL").is_err() || t3_prefs::server::config(app, "local").is_some();
    let state = block_reason(app, &thread).unwrap_or_else(|| "Ready to send".into());
    let editor = rune::text_input(&app.get::<Scene>().draft, font::BODY)
        .key("editor")
        .on_edit(|app: &mut App| &mut app.get_mut::<Scene>().draft)
        .w_full()
        .h(56.0)
        .color(c.text)
        .on_input_paste(|app: &mut App, content: &ClipboardContent, tx: &mut Tx| {
            let paste = Paste { text_chars: 0, as_text: false };
            t3_attachments::paste(app, tx, &self::thread(), content, paste)
        });
    let composer = col()
        .w_full()
        .padding(12.0)
        .radius(16.0)
        .fill(c.surface)
        .border(1.0, c.border)
        .child(strip(app, cx, &thread))
        .child(editor)
        .child(attach_button(app, &thread));
    let column = col()
        .w_full()
        .h_full()
        .padding(24.0)
        .gap(12.0)
        .on_mount(|app: &mut App, tx: &mut Tx| {
            connect(app, tx);
        })
        .child(el().grow(1.0))
        .children(ready.then(|| el().key("files").on_mount(attach)))
        .child(text(state).font(font::SMALL).color(c.text_muted))
        .child(composer);
    drop_target(app, &thread, column)
}
