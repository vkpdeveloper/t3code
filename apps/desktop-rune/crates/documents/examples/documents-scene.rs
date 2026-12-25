//! One file in the viewer: `FILE=report.pdf cargo run -p t3-documents --example documents-scene -- --snap out.png`.
//! Decoding takes a moment on its own thread, so snaps need `--realtime` or a `--script` wait.

use std::sync::Arc;

use rune::{Cx, El, Tx, col, text};
use t3_core::App;
use t3_settings_appearance::library::Mode;
use t3_ui::font;

struct Scene {
    path: String,
    bytes: Arc<[u8]>,
}

fn main() {
    t3_core::demo::run("Documents", (960.0, 720.0), setup, view);
}

fn setup(app: &mut App) {
    t3_ui::register(app);
    let folder = format!("documents-scene-{}", std::process::id());
    t3_prefs::register_in(app, &std::env::temp_dir().join(folder));
    t3_documents::register(app);
    t3_settings_appearance::register(app);
    let light = std::env::var("THEME").is_ok_and(|theme| theme == "light");
    let mode = if light { Mode::Light } else { Mode::Dark };
    t3_settings_appearance::library::set_mode(app, &mut Tx::default(), mode);
    let path = std::env::var("FILE").unwrap_or_default();
    let bytes = std::fs::read(&path).unwrap_or_default().into();
    app.insert(Scene { path, bytes });
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let scene = app.get::<Scene>();
    if scene.path.is_empty() {
        let line = text("Name a file in FILE").font(font::SMALL).color(app.colors.text_muted);
        return col().w_full().h_full().center().child(line);
    }
    t3_documents::viewer(app, cx, &scene.path, &scene.bytes)
}
