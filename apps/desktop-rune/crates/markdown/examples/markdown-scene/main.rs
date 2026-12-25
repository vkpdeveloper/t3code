//! Every kind of block, and with `T3_STREAM` set, the same message arriving a few letters a frame.
//! `T3_TEXT` names another file to show, and `T3_MODE=light` draws it on the light theme.

use rune::{Cx, El, Tx, col, el};
use rune_kit::ScrollBar;
use t3_core::{App, ThreadRef};

const SAMPLE: &str = include_str!("sample.md");

struct Scene {
    text: String,
    shown: usize,
    thread: ThreadRef,
}

fn main() {
    t3_core::demo::run("Markdown", (900.0, 1000.0), setup, scene);
}

fn setup(app: &mut App) {
    t3_ui::register(app);
    let folder = std::env::temp_dir().join("t3-markdown-scene");
    t3_prefs::register_in(app, &folder);
    t3_store::register(app);
    t3_store::fixtures::fill(app);
    t3_markdown::register(app);
    if std::env::var("T3_MODE").is_ok_and(|mode| mode == "light") {
        use t3_settings_appearance::library::{Mode, set_mode};
        t3_settings_appearance::register(app);
        set_mode(app, &mut Tx::default(), Mode::Light);
    }
    let store = app.get::<t3_store::Store>();
    let thread = store.threads().next().map(|(environment, thread)| ThreadRef {
        environment: environment.clone(),
        thread: thread.id.clone().into(),
    });
    let stream = std::env::var_os("T3_STREAM").is_some();
    let text =
        std::env::var_os("T3_TEXT").map(|file| std::fs::read_to_string(file).expect("T3_TEXT"));
    let text = text.unwrap_or_else(|| SAMPLE.to_owned());
    let shown = if stream { 0 } else { text.len() };
    app.insert(Scene { text, shown, thread: thread.expect("the fixtures hold a thread") });
    let handle = app.handle.clone().expect("the demo sets it");
    handle.update(|app: &mut App, tx: &mut Tx| {
        t3_prefs::client::update(app, tx, |settings| settings.math_rendering_enabled = true);
    });
    if stream {
        step(app);
    }
}

fn step(app: &mut App) {
    t3_ui::after(app, std::time::Duration::from_millis(16), |app: &mut App, _: &mut Tx| {
        let scene = app.get_mut::<Scene>();
        scene.shown = scene.text.ceil_char_boundary(scene.shown + 9);
        if scene.shown < scene.text.len() {
            step(app);
        }
    });
}

fn scene(app: &App, cx: &mut Cx<App>) -> El {
    let Scene { text, shown, thread } = app.get::<Scene>();
    let streaming = *shown < text.len();
    let message = t3_markdown::markdown(app, cx, "scene", &text[..*shown], streaming, Some(thread));
    let page = col().w_full().max_w(760.0).self_center().px(20.0).py(24.0).child(message);
    let page = col()
        .key("scroll")
        .w_full()
        .h_full()
        .scroll(rune::ScrollSpec { stick_bottom: true })
        .child(page)
        .scroll_bar(&app.kit);
    el().w_full().h_full().child(page)
}
