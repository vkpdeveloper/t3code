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
    let dir = std::env::temp_dir().join(format!("t3-right-panel-scene-{}", t3_store::new_id()));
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
    t3_machines::register(app);
    t3_branch::register(app);
    t3_composer_menus::register(app);
    t3_model_picker::register(app);
    t3_attachments::register(app);
    t3_queue::register(app);
    t3_thread_find::register(app);
    t3_composer::register(app);
    t3_timeline::register(app);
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

#[cfg(test)]
#[path = "../../model-picker/examples/standin/mod.rs"]
mod standin;

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{AppSpec, Env, Runtime};
    use t3_core::{ChatPane, Environment, intent};
    use t3_store::fixtures;

    fn two_chats() -> (Runtime<App>, ThreadRef, ThreadRef) {
        chats_with_queue(ChatPane::Main)
    }

    fn chats_with_queue(pane: ChatPane) -> (Runtime<App>, ThreadRef, ThreadRef) {
        let size = (1400.0, 800.0);
        let scene =
            rune::App::new(AppSpec::new("Two chats", size, App::default, |app: &App, cx| {
                let main = col()
                    .key("thread")
                    .grow(1.0)
                    .min_w(0.0)
                    .h_full()
                    .children(app.slot(&Slot::Timeline, cx))
                    .children(app.slot(&Slot::Composer, cx));
                let thread = t3_composer::current(app).unwrap();
                let main = t3_composer::drop_target(app, &thread, main);
                row().w_full().h_full().child(main).children(app.slot(&Slot::RightPanel, cx))
            }));
        let handle = scene.handle();
        let mut rt = scene.headless_runtime(size, Env::default());
        rt.state.handle = Some(handle.clone());
        setup(&mut rt.state);
        let Route::Thread(long) = rt.state.route.clone() else { unreachable!() };
        let asking = ThreadRef { thread: "asking".into(), ..long.clone() };
        let (main, side) = match pane {
            ChatPane::Main => (long, asking.clone()),
            ChatPane::Side => (asking.clone(), long),
        };
        rt.state.route = Route::Thread(main.clone());
        let client = t3_rpc::Client::connect(&standin::serve(), |_| {}).unwrap();
        rt.state.environments.insert(
            main.environment.clone(),
            Environment {
                client,
                label: "Local".into(),
                http_base: String::new(),
                access_token: String::new(),
            },
        );
        let (parent, child) = (main.clone(), side.clone());
        handle.update(move |app, tx| {
            app.emit(tx, intent::Connected(parent.environment.clone()));
            app.emit(tx, intent::Navigate(Route::Thread(parent.clone())));
            for id in ["approval", "questions"] {
                fixtures::resolve(app, tx, &asking, id);
            }
            app.emit(tx, OpenPanel { thread: parent, panel: Panel::Subagent(child) });
        });
        for _ in 0..32 {
            rt.frame(0.016);
        }
        assert_eq!(ChatPane::Side.thread(&rt.state), Some(&side));
        (rt, main, side)
    }

    #[test]
    fn edit_queued_message_uses_only_the_focused_queue() {
        for pane in [ChatPane::Main, ChatPane::Side] {
            let (mut rt, main, side) = chats_with_queue(pane);
            let (queued, empty) = if pane == ChatPane::Main { (main, side) } else { (side, main) };
            for target in [&empty, &queued] {
                rt.update(|app, tx| t3_composer::focus(app, tx, target));
                rt.frame(0.016);
                rt.update(|app, tx| assert!(app.run_command("thread.editQueuedMessage", tx)));
                assert_eq!(t3_queue::is_editing(&rt.state, &queued), target == &queued);
                assert!(!t3_queue::is_editing(&rt.state, &empty));
            }
        }
    }

    #[test]
    fn the_stash_opens_only_in_the_focused_chat() {
        let (mut rt, _main, side) = two_chats();
        rt.update(|app, tx| t3_composer::focus(app, tx, &side));
        rt.frame(0.016);
        rt.update(|app, tx| assert!(app.run_command("composer.stash", tx)));
        for _ in 0..16 {
            rt.frame(0.016);
        }
        assert_eq!(rt.a11y_json().matches("Nothing stashed yet.").count(), 1);
        rt.update(|_, tx| assert!(ChatPane::focused(tx) == ChatPane::Side));
    }

    #[test]
    fn pastes_and_drops_stay_in_their_own_chat() {
        let key = format!("ghp_{}", "aB3dEF".repeat(6));
        for pane in [ChatPane::Main, ChatPane::Side] {
            let (mut rt, main, side) = two_chats();
            let (thread, other) =
                if pane == ChatPane::Main { (&main, &side) } else { (&side, &main) };
            rt.update(|app, tx| t3_composer::focus(app, tx, thread));
            rt.frame(0.016);
            let other_text = t3_composer::text(&rt.state, other);
            let holds = t3_requests::pasted::holds_keys(&rt.state, thread);
            rt.paste(format!("test\n{key}"));
            rt.frame(0.016);
            let text = t3_composer::text(&rt.state, thread);
            assert!(text.starts_with("test"));
            assert_eq!(text.contains(&key), !holds);
            assert_eq!(t3_composer::text(&rt.state, other), other_text);

            let image = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../native/assets/menu-bar.png");
            rt.settle_all();
            rt.frame(0.016);
            let point = rt.find(&t3_timeline::viewport_key(thread)).unwrap();
            rt.drag_files(vec![image.clone()], Some(point));
            for _ in 0..16 {
                rt.frame(0.016);
            }
            assert!(t3_attachments::is_dropping(&rt.state, thread));
            rt.drop_files(vec![image], Some(point));
            for _ in 0..16 {
                rt.frame(0.016);
            }
            assert_eq!(t3_attachments::count(&rt.state, thread), 1, "drop in {thread:?}");
            assert_eq!(t3_attachments::count(&rt.state, other), 0);
        }
    }

    #[test]
    fn tabs_opened_from_a_side_chat_keep_their_source() {
        let (mut rt, main, side) = two_chats();
        rt.update(|app, tx| {
            app.emit(tx, OpenPanel { thread: side.clone(), panel: Panel::Browser { url: None } })
        });
        for _ in 0..16 {
            rt.frame(0.016);
        }
        assert!(t3_right_panel::is_open(&rt.state, &main));
        assert!(rt.find(&format!("browser-{}-{}", side.environment, side.thread)).is_some());
        assert!(ChatPane::Side.thread(&rt.state).is_none());

        rt.update(|app, tx| app.emit(tx, OpenPanel { thread: side.clone(), panel: Panel::Files }));
        for _ in 0..16 {
            rt.frame(0.016);
        }
        assert!(
            rt.find(&format!("files:{}:{}:/home/dev/atlas", side.environment, side.thread))
                .is_some()
        );
    }

    #[test]
    fn find_targets_the_focused_conversation() {
        let (mut rt, main, side) = two_chats();
        for thread in [&side, &main] {
            rt.update(|app, tx| t3_composer::focus(app, tx, thread));
            rt.frame(0.016);
            rt.update(|app, tx| assert!(app.run_command("chat.find", tx)));
            rt.frame(0.016);
            assert!(t3_thread_find::is_open(&rt.state, &side));
            assert_eq!(t3_thread_find::is_open(&rt.state, &main), thread == &main);
        }
        rt.update(|app, tx| t3_right_panel::toggle(app, tx, &main));
        rt.frame(0.016);
        assert!(ChatPane::Side.thread(&rt.state).is_none());
        assert!(!t3_thread_find::is_open(&rt.state, &side));
        assert!(t3_thread_find::is_open(&rt.state, &main));
    }

    #[test]
    fn sending_beside_a_draft_keeps_the_draft_and_scroll_position() {
        for pane in [ChatPane::Main, ChatPane::Side] {
            let (mut rt, main, side) = chats_with_queue(pane);
            let (reading, sending) =
                if pane == ChatPane::Main { (main, side) } else { (side, main) };
            rt.update(|app, tx| {
                t3_composer::set_text(app, tx, &reading, "Unfinished");
                t3_composer::set_text(app, tx, &sending, "Only for the agent");
                t3_composer::focus(app, tx, &sending);
            });
            rt.frame(0.016);
            let viewport = t3_timeline::viewport_key(&reading);
            let (x, y) = rt.find(&viewport).unwrap();
            rt.wheel(x, y, 1200.0);
            for _ in 0..32 {
                rt.frame(0.016);
            }
            assert_eq!(rt.scroll_pinned(&viewport), Some(false));
            let before = rt.scroll_offset_f64(&viewport).unwrap();
            rt.update(|app, tx| assert!(app.run_command("composer.sendAlternate", tx)));
            for _ in 0..32 {
                rt.frame(0.016);
            }
            assert!(t3_composer::is_empty(&rt.state, &sending));
            assert_eq!(t3_composer::text(&rt.state, &reading), "Unfinished");
            assert_eq!(rt.scroll_pinned(&viewport), Some(false));
            assert_eq!(rt.scroll_offset_f64(&viewport), Some(before));

            rt.update(|app, tx| app.emit(tx, t3_store::MessageSending(reading)));
            for _ in 0..32 {
                rt.frame(0.016);
            }
            assert_eq!(rt.scroll_pinned(&viewport), Some(true));
        }
    }
}
