//! Runs one feature in its own window, for the crates' examples. Rune's `--snap`, `--tree` and
//! scripted input work on it, so a feature can be seen without the rest of the app.

use rune::{AppSpec, Cx, El, KeyEvent, Tx, el};

use crate::{App, Slot, View};

const FEATURE: Slot = Slot::Page("demo");

pub fn run(title: &'static str, size: (f32, f32), setup: fn(&mut App), feature: View) {
    let app = rune::App::new(AppSpec::new(title, size, App::default, view)).on_key_capture(
        |app: &mut App, key: &KeyEvent, tx: &mut Tx| app.on_key.is_some_and(|f| f(app, key, tx)),
    );
    let handle = app.handle();
    app.init(move || {
        let mut app = App::default();
        app.handle = Some(handle);
        setup(&mut app);
        app.fill(FEATURE, feature);
        app
    })
    .run();
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let feature = app.slot(&FEATURE, cx).unwrap_or_else(el);
    let window = el().w_full().h_full().fill(app.colors.canvas).child(feature);
    app.compose(window, cx)
}
