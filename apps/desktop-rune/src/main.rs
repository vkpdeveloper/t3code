//! T3 Code's native desktop window. Features register here and draw into the layout's slots.

// Without this, Windows opens a console window next to the app.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use rune::{AppSpec, Cx, El, KeyEvent, Spring, SpringPair, Transition, Tx, col, el, row};
use t3_core::{App, Route, Slot};
use t3_prefs::t;
use t3_ui::motion;

fn main() {
    let spec = AppSpec {
        min_size: Some((840.0, 620.0)),
        families: (t3_ui::font::SANS, t3_ui::font::CODE),
        on_key: Some(t3_desktop::keep_from_menu),
        ..AppSpec::new("T3 Code", (1100.0, 780.0), App::default, view)
    };
    let app = t3_desktop::configure(rune::App::new(spec)).on_key_capture(
        |app: &mut App, key: &KeyEvent, tx: &mut Tx| {
            (!t3_palette::is_open(app) && t3_wrapped::on_key(app, key, tx))
                || app.on_key.is_some_and(|f| f(app, key, tx))
        },
    );
    let app = app.on_quit_request(t3_file_preview::before_quit);
    let app = t3_popout::configure(app.on_ime(t3_terminal::on_ime));
    let app = t3_native::configure(t3_notify::configure(app));
    let handle = app.handle();
    app.init(move || {
        let mut app = App::default();
        app.handle = Some(handle);
        register(&mut app);
        connect(&mut app);
        app
    })
    .run();
}

/// Each feature comes after the ones it builds on. Later overlays draw above earlier ones.
fn register(app: &mut App) {
    t3_store::register(app);
    t3_prefs::register(app);
    t3_ui::register(app);
    t3_backend::register(app);
    t3_server_updates::register(app);
    t3_markdown::register(app);
    t3_sidebar_row::register(app);
    t3_sidebar_chrome::register(app);
    t3_sidebar::register(app);
    t3_git_actions::register(app);
    t3_branch::register(app);
    t3_header::register(app);
    t3_timeline_work::register(app);
    t3_timeline_user::register(app);
    t3_chat_pages::register(app);
    t3_timeline_cards::register(app);
    t3_timeline::register(app);
    t3_thread_find::register(app);
    t3_composer_menus::register(app);
    t3_model_picker::register(app);
    t3_attachments::register(app);
    t3_queue::register(app);
    t3_requests::register(app);
    t3_composer::register(app);
    t3_thread_details::register(app);
    t3_diff::register(app);
    t3_files::register(app);
    t3_documents::register(app);
    t3_file_preview::register(app);
    t3_preview::register(app);
    t3_device::register(app);
    t3_terminal::register(app);
    t3_right_panel::register(app);
    app.fill(Slot::Overlay("modal"), modal);
    t3_palette::register(app);
    t3_pr_list::register(app);
    t3_pr_code::register(app);
    t3_pr_detail::register(app);
    t3_issues::register(app);
    t3_bots::register(app);
    t3_pets::register(app);
    t3_workflows::register(app);
    t3_usage::register(app);
    t3_wrapped::register(app);
    t3_machines::register(app);
    t3_onboarding::register(app);
    t3_cloud::register(app);
    t3_settings_general::register(app);
    t3_settings_appearance::register(app);
    t3_settings_providers::register(app);
    t3_settings_connections::register(app);
    t3_settings_tools::register(app);
    t3_settings_system::register(app);
    t3_desktop::register(app);
    t3_notify::register(app);
    t3_native::register(app);
    t3_popout::register(app, view);
}

/// Wiring between features that do not know each other.
fn connect(app: &mut App) {
    t3_desktop::set_snapshot_target(app, t3_composer::current);
    app.on::<t3_desktop::WindowClosed>(|app, _, _| {
        t3_composer::save_drafts(app);
        t3_file_preview::flush_all(app);
    });
    app.on::<t3_desktop::Quitting>(|app, _, _| t3_composer::save_drafts(app));
    app.on::<t3_native::OpenFolder>(|app, tx, open| {
        t3_palette::open_folder(app, tx, &open.environment, open.folder.clone());
    });
    app.on::<t3_desktop::AppLink>(|app, tx, link| {
        if !t3_native::receive_link(app, tx, &link.0)
            && !t3_palette::open_new_thread_link(app, tx, &link.0)
        {
            t3_cloud::receive_link(app, tx, &link.0);
        }
    });
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    t3_settings_appearance::library::themed(app, cx, |cx| window(app, cx))
}

fn window(app: &App, cx: &mut Cx<App>) -> El {
    if app.modal == Some(Route::Page("wrapped")) && app.window().is_none() {
        return app.compose(el().w_full().h_full(), cx);
    }
    let slot = |slot: Slot, cx: &mut Cx<App>| app.slot(&slot, cx).unwrap_or_else(el);
    // Retire the whole previous page together. Otherwise its text and composer linger over
    // the next one. Start the incoming page already readable, even on rapid switches.
    let mut change = Transition::opacity().springs(SpringPair::new(motion::CONTROL, Spring::NONE));
    change.insertion.opacity = 0.7;
    let main = match &app.route {
        Route::Home => thread(app, cx).key("home"),
        Route::Thread(id) => {
            thread(app, cx).key(format!("thread:{}:{}", id.environment, id.thread))
        }
        Route::Page(page) => slot(Slot::Page(page), cx),
        // Drawn over the page by `modal`.
        Route::Settings(_) => el(),
    }
    .transition(change);
    let mut window = row().w_full().h_full().fill(app.colors.canvas);
    if app.window().is_none() && !matches!(app.route, Route::Page("welcome" | "pair")) {
        window = window.child(slot(Slot::Sidebar, cx));
    }
    let window = window.child(col().key("main").grow(1.0).min_w(0.0).h_full().child(main));
    app.compose(el().w_full().h_full().child(window), cx)
}

/// Settings or usage over the page.
fn modal(app: &App, cx: &mut Cx<App>) -> El {
    match app.modal {
        Some(Route::Settings(section)) => {
            let content = app.slot(&Slot::Settings(section), cx).unwrap_or_else(el);
            let content = t3_settings_general::frame(app, cx, section, content);
            t3_ui::page_modal(app, cx, "settings", &t(app, "Settings", &[]), content)
        }
        Some(Route::Page("wrapped")) => app.slot(&Slot::Page("wrapped"), cx).unwrap_or_else(el),
        Some(Route::Page(page)) => {
            let content = app.slot(&Slot::Page(page), cx).unwrap_or_else(el);
            t3_ui::page_modal(app, cx, page, &t(app, "Usage", &[]), content)
        }
        _ => el().absolute(0.0, 0.0).w_full().h_full(),
    }
}

fn thread(app: &App, cx: &mut Cx<App>) -> El {
    if t3_onboarding::shows_home(app) {
        return t3_onboarding::home(app, cx);
    }
    if let Some(elsewhere) = t3_popout::elsewhere(app) {
        return elsewhere;
    }
    let slot = |slot: Slot, cx: &mut Cx<App>| app.slot(&slot, cx).unwrap_or_else(el);
    let thread = t3_composer::current(app);
    let chat = col()
        .key("chat")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(col().w_full().grow(1.0).min_h(0.0).child(slot(Slot::Timeline, cx)))
        .child(slot(Slot::Composer, cx));
    let column = col()
        .key("thread")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .child(slot(Slot::Header, cx))
        .child(chat)
        .child(slot(Slot::Terminal, cx));
    let column = match &thread {
        Some(thread) => t3_composer::drop_target(app, thread, column),
        None => column,
    };
    row().w_full().h_full().child(column).child(slot(Slot::RightPanel, cx))
}
