//! Find in a thread, thread search and file search over the store's fixtures. A stand-in server in
//! this process answers the searches, so the real calls are made and read.
//!
//! `cargo run -p t3-thread-find --example thread-find-scene -- --realtime --at 2 --snap out.png --script s.json`

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

use rune::{AppSpec, Cx, El, KeyEvent, ScrollSpec, TextEdit, Tx, col, row, text};
use serde_json::{Value, json};
use t3_core::intent::{Connected, Navigate, OpenPanel, RevealItem};
use t3_core::{App, Environment, Route, ThreadRef};
use t3_store::{ItemBody, Store, fixtures};
use t3_thread_find::{marks, ranges, search};
use t3_ui::{FieldSize, Icon, font, icon, search_input};
use tungstenite::{Message, WebSocket};

struct Scene {
    query: TextEdit,
    revealed: Option<Arc<str>>,
    opened: Option<String>,
}

type Texts = Vec<(String, String)>;

/// As `t3_core::demo::run`, with the app's shortcuts.
fn main() {
    let window = |app: &App, cx: &mut Cx<App>| {
        let body = view(app, cx).fill(app.colors.canvas);
        app.compose(body, cx)
    };
    let spec = AppSpec::new("Thread find", (1100.0, 720.0), App::default, window);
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
    let state = std::env::temp_dir().join(format!("t3-thread-find-{}", std::process::id()));
    t3_prefs::register_in(app, &state);
    t3_ui::register(app);
    t3_thread_find::register(app);
    app.on_key = Some(t3_prefs::keys::on_key);
    let threads = fixtures::fill(app);
    app.route = Route::Thread(threads.long.clone());
    app.insert(Scene { query: TextEdit::new("search"), revealed: None, opened: None });
    app.on::<RevealItem>(|app, tx, reveal| {
        app.get_mut::<Scene>().revealed = Some(reveal.item.clone());
        tx.scroll_into_view(format!("item-{}", reveal.item));
    });
    app.on::<Navigate>(|app, _, Navigate(route)| {
        app.route = route.clone();
        if let Route::Thread(thread) = route {
            t3_store::open_thread(app, thread);
        }
    });
    app.on::<OpenPanel>(|app, _, open| {
        app.get_mut::<Scene>().opened = Some(format!("{:?}", open.panel));
    });
    if std::env::var_os("NO_SERVER").is_some() {
        return;
    }
    let texts = messages(app, &threads.long).collect();
    let environment = threads.long.environment.clone();
    let handle = app.handle.clone().expect("the demo gives the app a handle");
    let url = serve(texts);
    let client = t3_rpc::Client::connect(&url, |_| {}).expect("the stand-in server is up");
    let connected = Environment {
        label: "This computer".into(),
        http_base: serve_history(),
        access_token: String::new(),
        client,
    };
    app.environments.insert(environment.clone(), connected);
    handle.update(move |app: &mut App, tx: &mut Tx| app.emit(tx, Connected(environment)));
}

fn messages<'a>(app: &'a App, thread: &ThreadRef) -> impl Iterator<Item = (String, String)> + 'a {
    let detail = app.get::<Store>().detail(thread);
    detail.into_iter().flat_map(|detail| detail.items()).filter_map(|item| {
        let id = match &item.body {
            ItemBody::UserMessage(message) => &message.message_id,
            ItemBody::AssistantMessage(message) => &message.message_id,
            _ => return None,
        };
        Some((id.to_string(), item.text()?.to_owned()))
    })
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let c = &app.colors;
    let scene = app.get::<Scene>();
    let results = search::results(app, &scene.query.text, |_, _| true);
    let folder = |app: &App, _: &ThreadRef| icon(Icon::Folder, 16.0).color(app.colors.text_faint);
    let field = search_input(&scene.query, "Search threads", FieldSize::Sm)
        .on_edit(|app: &mut App| &mut app.get_mut::<Scene>().query)
        .build(&app.kit)
        .key("query");
    let sidebar = col().w(272.0).h_full().padding(8.0).gap(8.0).child(field).child(
        col()
            .key("results")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(search::list(app, &results, Some(0), folder)),
    );
    row()
        .w_full()
        .h_full()
        .child(sidebar)
        .child(col().w(1.0).h_full().fill(c.hairline))
        .child(thread(app, cx))
}

fn thread(app: &App, _: &mut Cx<App>) -> El {
    let c = &app.colors;
    let scene = app.get::<Scene>();
    let pane = col().key("timeline").grow(1.0).w(0.0).h_full().scroll(ScrollSpec::default());
    let Route::Thread(thread) = &app.route else { return pane };
    let Some(detail) = app.get::<Store>().detail(thread) else {
        return pane.child(text("Not open").font(font::BODY).color(c.text_faint).padding(24.0));
    };
    let items = detail.items().filter_map(|item| {
        let own = matches!(item.body, ItemBody::UserMessage(_));
        let marks = marks(app, thread, &item.id);
        let shown = scene.revealed.as_ref() == Some(&item.id);
        let words = text(item.text()?.to_owned()).font(font::BODY).color(c.text_prose).wrap();
        let line = row()
            .key(format!("item-{}", item.id))
            .w_full()
            .padding(10.0)
            .radius(8.0)
            .border(1.0, if shown { c.focus } else { c.canvas })
            .child(words.grow(1.0).w(0.0))
            .highlight_texts(|text| marks.as_ref().map(|m| m.highlight(text)).unwrap_or_default());
        Some(if own { line.fill(c.raised) } else { line })
    });
    let opened = scene.opened.as_ref().map(|panel| text(format!("Opened {panel}")).color(c.text));
    pane.child(col().w_full().padding(24.0).gap(8.0).children(opened).children(items))
}

fn serve(texts: Texts) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let url = format!("ws://{}/ws", listener.local_addr().expect("an address"));
    std::thread::spawn(move || {
        let stream = listener.accept().expect("the app connects").0;
        let mut socket = tungstenite::accept(stream).expect("a WebSocket");
        while let Ok(message) = socket.read() {
            if let Message::Text(frame) = message {
                let request: Value = serde_json::from_str(&frame).expect("JSON");
                if request["_tag"] == "Request" {
                    answer(&mut socket, &request, &texts);
                }
            }
        }
    });
    url
}

const OLD: &str = "The avatars now come from disk, and a re-search only reads the index";

/// A thread too long to arrive whole: its newest messages, and [`OLD`] on the page before them.
fn paged(texts: &[&str], first: usize) -> Value {
    let rows = texts.iter().enumerate().map(|(at, text)| {
        let (at, now) = (first + at, "2026-12-25T01:36:05.215Z");
        let message = if at == 1 { "merged-message".into() } else { format!("message-{at}") };
        json!({ "visibility": "local", "sourceThreadId": "merged", "item": {
            "id": format!("item-{at}"), "threadId": "merged", "runId": "run", "ordinal": at,
            "type": "assistant_message", "messageId": message, "text": text, "streaming": false,
            "status": "completed", "startedAt": now, "completedAt": now, "updatedAt": now } })
    });
    rows.collect()
}

fn serve_history() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let base = format!("http://{}", listener.local_addr().expect("an address"));
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let head: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
            eprintln!("{}", head.first().map_or("", |line| line));
            let page = json!({ "items": paged(&[OLD], 1), "messages": [], "subagents": [],
                "nextCursor": null, "hasMoreHistory": false });
            let body = page.to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
                 connection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    base
}

fn keys(key: &str, shift: bool) -> Value {
    json!({ "key": key, "modKey": true, "shiftKey": shift,
        "metaKey": false, "ctrlKey": false, "altKey": false })
}

fn answer(socket: &mut WebSocket<TcpStream>, request: &Value, texts: &Texts) {
    let (id, input) = (&request["id"], &request["payload"]);
    let mut send = |message: Value| {
        let _ = socket.send(Message::text(message.to_string()));
    };
    let chunk = |value: Value| json!({ "_tag": "Chunk", "requestId": id, "values": [value] });
    let exit = |value: Value| {
        let exit = json!({ "_tag": "Success", "value": value });
        json!({ "_tag": "Exit", "requestId": id, "exit": exit })
    };
    let tag = request["tag"].as_str().unwrap_or_default();
    if tag.contains("search") {
        eprintln!("{tag} {input}");
    }
    match tag {
        "subscribeServerConfig" => send(chunk(json!({
            "version": 1, "type": "snapshot",
            "config": { "threadFind": true, "threadFindProgressive": true, "settings": {}, "keybindings": [
                { "command": "chat.find", "shortcut": keys("f", false) },
            ] },
        }))),
        "orchestration.subscribeThread" if input["threadId"] == "merged" => {
            let now = "2026-12-25T01:36:05.215Z";
            let rows = paged(&["Avatars are fetched once per day.", "The tests pass."], 2);
            send(chunk(json!({ "kind": "snapshot", "snapshotSequence": 2, "hasMoreHistory": true,
                "historyCursor": "before-2", "projection": {
                    "thread": { "id": "merged", "title": "Cache avatars on disk",
                        "createdAt": now, "updatedAt": now },
                    "runs": [], "messages": [], "turnItems": [], "visibleTurnItems": rows,
                    "updatedAt": now } })));
        }
        "orchestration.searchThreadStream" => {
            let old = vec![("merged-message".to_owned(), OLD.to_owned())];
            let found = find(if input["threadId"] == "merged" { &old } else { texts }, input);
            let mut first = found.clone();
            first["complete"] = json!(false);
            send(chunk(first));
            send(chunk(found));
            send(exit(Value::Null));
        }
        "orchestration.searchThreads" => {
            let hit = |thread: &str, source: &str, snippet: &str, quality: f64| {
                json!({ "threadId": thread, "projectId": "atlas", "source": source,
                    "snippet": snippet, "messageCreatedAt": null, "quality": quality,
                    "hits": 3, "messageId": format!("{thread}-message") })
            };
            send(exit(json!({ "matches": [
                hit("asking", "user", "Before that, can the login page keep its search box when cookies are off?", 1.0),
                hit("merged", "assistant", OLD, 0.6),
            ] })));
        }
        _ => {}
    }
}

/// What the real server does: every match in order, and the one to stand on.
fn find(texts: &Texts, input: &Value) -> Value {
    let query = input["query"].as_str().unwrap_or_default();
    let mut navigation = Vec::new();
    let mut total = 0;
    let mut active = 0;
    for (entry, text) in texts {
        let count = ranges(text, query).len();
        if input["start"]["entryId"] == **entry {
            active = total + input["start"]["occurrence"].as_u64().unwrap_or(0) as usize;
        }
        if count > 0 {
            navigation.push(
                json!({ "entryId": entry, "runId": null, "startIndex": total, "count": count }),
            );
            total += count;
        }
    }
    let offset = input["offset"].as_i64().unwrap_or(0);
    let active = (active as i64 + offset).rem_euclid(total.max(1) as i64) as usize;
    let on = navigation.iter().find(|entry| {
        let start = entry["startIndex"].as_u64().unwrap_or(0) as usize;
        (start..start + entry["count"].as_u64().unwrap_or(0) as usize).contains(&active)
    });
    let place = on.map(|entry| {
        let occurrence = active - entry["startIndex"].as_u64().unwrap_or(0) as usize;
        json!({ "entryId": entry["entryId"], "runId": null, "occurrence": occurrence })
    });
    json!({ "snapshotSequence": 1, "totalMatches": total, "activeIndex": active, "match": place,
        "navigation": navigation.iter().take(3).collect::<Vec<_>>() })
}
