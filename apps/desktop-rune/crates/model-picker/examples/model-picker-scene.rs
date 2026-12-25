//! The composer's model controls and the select for settings pages, over the store's fixtures and
//! a stand-in server in this process that lists made-up providers.
//!
//! `cargo run -p t3-model-picker --example model-picker-scene -- --realtime --at 2 --snap out.png --script s.json`
//! `STATE=draft|gone|signed-out|none|asking` picks the conversation or the providers,
//! `SCENE=select` shows the select, and `WIDTH=360` narrows the composer.

mod standin;

use rune::{AppSpec, Cx, El, KeyEvent, Tx, col, el, row, text};
use t3_core::intent::{Connected, Navigate};
use t3_core::{App, Environment, Route, ThreadRef};
use t3_model_picker::ModelSelect;
use t3_prefs::types::ModelSelection;
use t3_ui::font;

struct Scene {
    thread: ThreadRef,
    selected: Option<ModelSelection>,
}

fn state() -> String {
    std::env::var("STATE").unwrap_or_default()
}

/// As `t3_core::demo::run`, with the app's shortcuts.
fn main() {
    let window = |app: &App, cx: &mut Cx<App>| {
        let body = view(app, cx).fill(app.colors.canvas);
        app.compose(body, cx)
    };
    let spec = AppSpec::new("Model picker", (900.0, 640.0), App::default, window);
    let app = rune::App::new(spec).on_key_capture(|app: &mut App, key: &KeyEvent, tx: &mut Tx| {
        app.on_key.is_some_and(|f| f(app, key, tx))
    });
    let handle = app.handle();
    app.init(move || {
        let mut app = App::default();
        app.handle = Some(handle);
        setup(&mut app);
        app
    })
    .run();
}

fn setup(app: &mut App) {
    t3_store::register(app);
    let dir = std::env::temp_dir().join(format!("t3-model-picker-{}", std::process::id()));
    t3_prefs::register_in(app, &dir);
    t3_ui::register(app);
    t3_model_picker::register(app);
    app.on_key = Some(t3_prefs::keys::on_key);
    app.on::<Navigate>(|_, _, Navigate(route)| eprintln!("navigate {route:?}"));

    let shown = t3_store::fixtures::fill(app);
    let environment = shown.long.environment.clone();
    let thread = match state().as_str() {
        "draft" => {
            let draft =
                ThreadRef { environment: environment.clone(), thread: "not-sent-yet".into() };
            t3_model_picker::start_draft(app, &draft, &shown.project, None);
            draft
        }
        "asking" => shown.asking,
        _ => shown.long,
    };
    app.route = Route::Thread(thread.clone());
    app.insert(Scene { thread, selected: None });

    let handle = app.handle.clone().expect("the demo gives the app a handle");
    let client =
        t3_rpc::Client::connect(&standin::serve(), |_| {}).expect("the stand-in server is up");
    let connected = Environment {
        label: "This computer".into(),
        http_base: String::new(),
        access_token: String::new(),
        client,
    };
    app.environments.insert(environment.clone(), connected);
    handle.update(move |app: &mut App, tx: &mut Tx| app.emit(tx, Connected(environment)));
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let scene = app.get::<Scene>();
    let page = col().w_full().h_full().padding(24.0).gap(16.0);
    if std::env::var("SCENE").is_ok_and(|it| it == "select") {
        return page.child(selects(app, scene));
    }
    let c = &app.colors;
    let width = std::env::var("WIDTH").ok().and_then(|it| it.parse().ok()).unwrap_or(720.0);
    let footer = row()
        .w_full()
        .items_center()
        .child(t3_model_picker::control(app, cx, &scene.thread))
        .child(el().grow(1.0));
    let composer = col()
        .w(width)
        .padding(10.0)
        .gap(28.0)
        .radius(16.0)
        .fill(c.raised)
        .border(1.0, c.hairline)
        .child(text("Ask for follow-up changes").font(font::BODY).color(c.text_faint))
        .child(footer);
    page.items_center().child(el().grow(1.0)).child(composer)
}

fn selects(app: &App, scene: &Scene) -> El {
    let environment = scene.thread.environment.to_string();
    let gone = ModelSelection {
        instance_id: "removed".into(),
        model: "some-old-model".into(),
        options: None,
    };
    let select = ModelSelect::new("one", &environment).current(scene.selected.as_ref()).on_change(
        |app, _, picked| {
            eprintln!("{}", serde_json::to_string(&picked).expect("JSON"));
            app.get_mut::<Scene>().selected = Some(picked);
        },
    );
    let title = ModelSelect::new("two", &environment).for_text().placeholder("Same as the thread");
    let removed = ModelSelect::new("three", &environment).current(Some(&gone));
    let off =
        ModelSelect::new("four", &environment).current(scene.selected.as_ref()).disabled(true);
    let fields = [select, title, removed, off].map(|it| row().child(it.build(app)));
    col().gap(12.0).children(fields)
}
