//! The Appearance page. `T3_SCENE` picks what is open over it and `T3_THEME` the theme:
//! `T3_SCENE=editor T3_THEME=grove cargo run --example settings-appearance-scene -- --settle --snap page.png`.

use rune::{Cx, El, Tx, col};
use t3_core::{App, Slot};
use t3_settings_appearance::editor::{self, Session};
use t3_settings_appearance::theme::{Appearance, Theme};
use t3_settings_appearance::{library, row_layout, vscode};

fn setup(app: &mut App) {
    t3_ui::register(app);
    t3_store::register(app);
    t3_prefs::register_in(
        app,
        &std::env::temp_dir().join(format!("t3-look-{}", std::process::id())),
    );
    t3_store::fixtures::fill(app);
    t3_sidebar_chrome::register(app);
    t3_settings_general::register(app);
    t3_sidebar_row::register(app);
    t3_settings_appearance::register(app);
    let tx = &mut Tx::default();
    let rose = r##"{"version": 1, "name": "Rosewood", "appearance": "light", "colors": {"canvas": "#fbf1f0"}, "canvas": "#fbf1f0", "accent": "#b4233f"}"##;
    let rose = vscode::parse_import(rose).unwrap_or_else(|problem| panic!("{problem:?}"));
    let _ = library::install(app, tx, &rose);
    collection(app, tx);
    let of = |name: &str| std::env::var(name).unwrap_or_default();
    let theme = of("T3_THEME");
    if !theme.is_empty() {
        library::set_theme(app, tx, Some(theme.as_str()).filter(|id| *id != "t3-code"));
    }
    if of("T3_MODE") == "light" {
        library::set_mode(app, tx, library::Mode::Light);
    }
    match of("T3_SCENE").as_str() {
        "editor" => editor::open(app, tx, Session::default()),
        "advanced" => {
            let editing = Some("ink-dark".to_owned());
            editor::open(app, tx, Session { editing, ..Session::default() });
        }
        "rows" => row_layout::open_editor(app, tx),
        "import" => t3_settings_appearance::open_import(app, tx),
        _ => {}
    }
}

fn collection(app: &mut App, tx: &mut Tx) {
    let variant = |name: &str, appearance: Appearance, canvas: &str, accent: &str| {
        let file = format!(
            r#"{{"version": 1, "name": "Ink {name}", "appearance": "{}", "colors": {{"canvas": "{canvas}"}}, "canvas": "{canvas}",
            "accent": "{accent}", "collection": {{"id": "ink", "label": "Ink"}}}}"#,
            appearance.name(),
        );
        vscode::parse_import(&file).unwrap_or_else(|problem| panic!("{problem:?}"))
    };
    let mut themes: Vec<Theme> = vec![
        variant("Paper", Appearance::Light, "#f7f5ef", "#2f6f4f"),
        variant("Dark", Appearance::Dark, "#10151c", "#5aa9e6"),
        variant("Dark Ember", Appearance::Dark, "#1a1210", "#e07a3f"),
    ];
    for theme in &mut themes {
        theme.managed = false;
    }
    let _ = library::replace_collection(app, tx, "ink", &themes, &[]);
}

fn page(app: &App, cx: &mut Cx<App>) -> El {
    let page = app.slot(&Slot::Settings("appearance"), cx).unwrap_or_else(rune::el);
    let page = col().w_full().max_w(896.0).padding(20.0).child(page);
    col().key("page").w_full().h_full().items_center().scroll(Default::default()).child(page)
}

fn main() {
    let size = |name: &str, or: f32| {
        std::env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(or)
    };
    t3_core::demo::run("Appearance", (size("T3_W", 960.0), size("T3_H", 1000.0)), setup, page);
}
