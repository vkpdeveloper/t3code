//! Messages of every kind, with files that were really uploaded to and come from a server:
//! `FILES=<folder> SHOW=<thread> scripts/test-server.sh cargo run -p t3-timeline-user \
//! --example messages -- --realtime --at 3 --snap out.png`. The threads are in `threads.rs`.

mod server;
mod threads;

use rune::{Cx, El, ScrollSpec, Tx, col, text};
use t3_core::intent::{AttachFiles, Connected, InsertText, Navigate, OpenPanel};
use t3_core::{App, Environment, Route, ThreadRef};
use t3_store::{ItemBody, NewMessage, Store};
use t3_ui::font;

/// What the rest of the app would have been asked to do.
#[derive(Default)]
struct Asked(Vec<String>);

fn main() {
    let width = std::env::var("WIDTH").ok().and_then(|width| width.parse().ok()).unwrap_or(900.0);
    let height =
        std::env::var("HEIGHT").ok().and_then(|height| height.parse().ok()).unwrap_or(900.0);
    t3_core::demo::run("Messages", (width, height), setup, view);
}

fn thread() -> ThreadRef {
    let name = std::env::var("SHOW").unwrap_or_else(|_| "text".into());
    ThreadRef { environment: "scene".into(), thread: name.into() }
}

fn setup(app: &mut App) {
    let state = std::env::temp_dir().join(format!("t3-timeline-user-{}", std::process::id()));
    t3_prefs::register_in(app, &state);
    t3_store::register(app);
    t3_ui::register(app);
    t3_documents::register(app);
    t3_timeline_user::register(app);
    app.insert(Asked::default());
    app.on::<InsertText>(|app, _, it| note(app, format!("Composer text: {}", it.text)));
    app.on::<AttachFiles>(|app, _, it| note(app, format!("Composer files: {:?}", it.paths)));
    app.on::<OpenPanel>(|app, _, it| note(app, format!("Panel: {:?}", it.panel)));
    app.on::<Navigate>(|app, _, it| note(app, format!("Go to: {:?}", it.0)));
    app.route = Route::Thread(thread());
    let handle = app.handle.clone().expect("the demo gives the app a handle");
    std::thread::spawn(move || {
        let server = server::start().expect("run this inside scripts/test-server.sh");
        handle.update(move |app: &mut App, tx: &mut Tx| {
            let environment = Environment {
                label: "This computer".into(),
                http_base: server.http_base,
                access_token: server.access_token,
                client: server.client,
            };
            app.environments.insert("scene".into(), environment);
            app.emit(tx, Connected("scene".into()));
            t3_store::open_thread(app, &thread());
            if std::env::var_os("SILENT").is_some() {
                let message = NewMessage { text: "On its way.".into(), ..NewMessage::default() };
                t3_store::send_message(app, tx, &thread(), message, t3_store::quiet);
            }
        });
    });
}

fn note(app: &mut App, line: String) {
    eprintln!("{line}");
    app.get_mut::<Asked>().0.push(line);
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let thread = thread();
    let ids: Vec<_> = app.get::<Store>().detail(&thread).map_or_else(Vec::new, |detail| {
        let own = |body: &ItemBody| matches!(body, ItemBody::UserMessage(_));
        detail
            .items()
            .map(|item| (item.id.clone(), own(&item.body), item.text().map(str::to_owned)))
            .collect()
    });
    let rows = ids.into_iter().map(|(id, own, words)| {
        if own {
            t3_timeline_user::row(app, cx, &thread, &id)
        } else {
            let words = text(words.unwrap_or_default()).font(font::BODY);
            words.color(app.colors.text_prose).wrap().key(format!("reply-{id}"))
        }
    });
    let rows: Vec<El> = rows.collect();
    let sending = app.get::<Store>().sending(&thread);
    let sending = sending.map(|it| t3_timeline_user::sending_row(app, &thread, it));
    let asked = app.get::<Asked>().0.iter();
    let asked =
        asked.map(|line| text(line.clone()).font(font::MONO).color(app.colors.text_faint).wrap());
    let column = col().max_w(768.0).w_full().gap(20.0).children(rows).children(sending);
    col()
        .key("timeline")
        .w_full()
        .h_full()
        .items_center()
        .padding(20.0)
        .scroll(ScrollSpec::default())
        .child(column.children(asked))
}
