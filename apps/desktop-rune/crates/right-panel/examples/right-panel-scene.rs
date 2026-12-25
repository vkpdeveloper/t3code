//! `cargo run -p t3-right-panel --example right-panel-scene -- --snap out.png`. `SCENE` picks what is open:
//! `tabs` (default), `empty`, `closed`, `many`, `agents`, `links`, `issue`, `drawer`, `browse` or `thread`.

use rune::{Cx, El, KeyEvent, Tx, col, el, row, text};
use t3_core::intent::{OpenPanel, Panel};
use t3_core::{App, Route, Slot, ThreadRef};
use t3_ui::{Button, font};

fn main() {
    t3_core::demo::run("Right panel", (1280.0, 780.0), setup, view);
}

fn setup(app: &mut App) {
    let dir = std::env::temp_dir().join(format!("t3-right-panel-scene-{}", std::process::id()));
    let dir = std::env::var_os("SCENE_STATE").map_or(dir, Into::into);
    t3_store::register(app);
    t3_prefs::register_in(app, &dir);
    t3_ui::register(app);
    t3_sidebar_chrome::register(app);
    t3_diff::register(app);
    t3_files::register(app);
    t3_documents::register(app);
    t3_file_preview::register(app);
    t3_preview::register(app);
    t3_device::register(app);
    t3_terminal::register(app);
    t3_pr_code::register(app);
    t3_pr_detail::register(app);
    t3_issues::register(app);
    t3_markdown::register(app);
    t3_requests::register(app);
    t3_timeline_cards::register(app);
    t3_timeline_user::register(app);
    t3_timeline_work::register(app);
    t3_right_panel::register(app);
    if std::env::var("THEME").is_ok_and(|theme| theme == "light") {
        t3_settings_appearance::register(app);
        let light = t3_settings_appearance::library::Mode::Light;
        t3_settings_appearance::library::set_mode(app, &mut rune::Tx::default(), light);
    }
    let shown = t3_store::fixtures::fill(app);
    let scene = std::env::var("SCENE").unwrap_or_default();
    let at =
        |id: &str| ThreadRef { environment: shown.long.environment.clone(), thread: id.into() };
    app.route = Route::Thread(match &*scene {
        "issue" => at("issue"),
        _ => shown.long,
    });
}

fn open(app: &mut App, tx: &mut Tx) {
    let Route::Thread(thread) = app.route.clone() else { return };
    let environment = thread.environment.clone();
    let file = |path: &str| Panel::File { path: path.into(), line: None };
    let agent = ThreadRef { environment: environment.clone(), thread: "agent".into() };
    let pull = "https://github.com/acme/atlas/pull/218".to_owned();
    let panels = match &*std::env::var("SCENE").unwrap_or_default() {
        "closed" => return,
        "drawer" => {
            t3_terminal::open(app, tx, &thread);
            return;
        }
        "browse" => {
            app.emit(tx, OpenPanel { thread: thread.clone(), panel: Panel::Files });
            for path in ["src/lib.rs", "src/index/tokenizer.rs"] {
                app.emit(tx, t3_files::PreviewFile { thread: thread.clone(), path: path.into() });
            }
            return;
        }
        // Reached the way a person would, from the empty panel.
        "empty" | "agents" | "links" | "issue" => {
            app.run_command("rightPanel.toggle", tx);
            return;
        }
        "many" => vec![
            Panel::Files,
            Panel::Diff { turn: None, path: None },
            file("src/index/tokenizer.rs"),
            file("src/a-rather-long-file-name-for-a-tab.tsx"),
            Panel::Browser { url: None },
            Panel::Terminal { terminal: None },
            Panel::Subagent(agent),
            Panel::PullRequest { environment, url: pull },
            Panel::Device,
        ],
        // The one fixture besides the main thread whose conversation is loaded.
        "thread" => {
            vec![Panel::Files, Panel::Subagent(ThreadRef { environment, thread: "asking".into() })]
        }
        _ => vec![
            Panel::Diff { turn: None, path: None },
            file("src/index/tokenizer.rs"),
            Panel::PullRequest { environment, url: pull },
            Panel::Subagent(agent),
        ],
    };
    for panel in panels {
        app.emit(tx, OpenPanel { thread: thread.clone(), panel });
    }
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let c = &app.colors;
    // Stands in for the timeline: enough wrapped text that making room for the panel costs work.
    let words = "Search now reads the index in the background and answers from what it has so far, \
                 so typing stays quick in large workspaces while the rest arrives.";
    let lines = (0..24).map(|index| {
        text(words).font(font::BODY).color(c.text).wrap().w_full().key(format!("line-{index}"))
    });
    let start = Button::new("Open").key("open").on_press(open).build(app);
    let drawer = app.slot(&Slot::Terminal, cx).unwrap_or_else(el);
    let thread = col()
        .key("thread")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .child(row().h(52.0).px(16.0).items_center().child(start))
        .child(col().w_full().grow(1.0).min_h(0.0).clip_y().px(24.0).gap(12.0).children(lines))
        .child(drawer);
    let panel = app.slot(&Slot::RightPanel, cx).unwrap_or_else(el);
    let sidebar = el().w(200.0).h_full().fill(c.surface);
    row()
        .w_full()
        .h_full()
        .key("window")
        .focusable(true)
        .on_key(|app: &mut App, key: &KeyEvent, tx: &mut Tx| t3_prefs::keys::on_key(app, key, tx))
        .child(sidebar)
        .child(
            col()
                .key("main")
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .child(row().w_full().h_full().child(thread).child(panel)),
        )
}
