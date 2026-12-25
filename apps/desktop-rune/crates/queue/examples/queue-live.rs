//! Stashes a prompt with a picture stored on a throwaway server and brings it back a day later:
//! `scripts/test-server.sh cargo run -p t3-queue --example queue-live`.

use std::time::{Duration, Instant};

use rune::{AppSpec, Env, Runtime, Tx, el};
use serde_json::{Value, json};
use t3_core::{App, Environment, EnvironmentId, Route, ThreadRef, intent, session::Session};
use t3_queue::{Composer, Draft};

type Error = Box<dyn std::error::Error + Send + Sync>;

#[derive(Default)]
struct Field {
    draft: Draft,
    attached: Vec<std::path::PathBuf>,
}

fn wait(rt: &mut Runtime<App>, what: &str, ready: impl Fn(&App) -> bool) -> Result<(), Error> {
    let started = Instant::now();
    while !ready(&rt.state) {
        if started.elapsed() > Duration::from_secs(15) {
            return Err(format!("still waiting: {what}").into());
        }
        std::thread::sleep(Duration::from_millis(4));
        rt.frame(0.004);
    }
    println!("{:>5} ms  {what}", started.elapsed().as_millis());
    Ok(())
}

fn main() -> Result<(), Error> {
    let (url, token) = (std::env::var("T3_URL")?, std::env::var("T3_TOKEN")?);
    let copies = t3_prefs::state_dir().join("prompt-stash");
    let thread = ThreadRef { environment: EnvironmentId::from("local"), thread: "t".into() };
    let picture = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><rect width="8" height="8"/></svg>"#;

    let app = rune::App::new(AppSpec::new("live", (320.0, 240.0), App::default, |_, _| el()));
    let handle = app.handle();
    let session = Session::sign_in(&url, &token)?;
    let client = session.connect(|_| {})?;
    let mut rt = app.headless_runtime((320.0, 240.0), Env::default());
    let state = &mut rt.state;
    state.handle = Some(handle.clone());
    t3_prefs::register(state);
    t3_ui::register(state);
    t3_store::register(state);
    t3_queue::register(state);
    state.insert(Field::default());
    state.on::<intent::AttachFiles>(|app, _, files| {
        app.get_mut::<Field>().attached = files.paths.clone();
    });
    state.route = Route::Thread(thread.clone());
    let composer = Composer {
        current: |_| None,
        draft: |app, _, _| Ok(app.get::<Field>().draft.clone()),
        clear: |app, _, _| app.get_mut::<Field>().draft = Draft::default(),
        restore: |app, _, _, draft| app.get_mut::<Field>().draft = draft,
        open_edit: |_, _, _, _| {},
        close_edit: |_, _, _, _| {},
        leave_edit: |_, _, _| None,
        at_start: |_, _| true,
    };
    t3_queue::connect_composer(state, composer);
    let environment = Environment {
        label: "Test".into(),
        http_base: url.clone(),
        access_token: session.access_token.clone(),
        client,
    };
    state.environments.insert(thread.environment.clone(), environment);

    let run = |then: Box<dyn FnOnce(&mut App, &mut Tx) + Send>| handle.update(then);
    let place = thread.clone();
    run(Box::new(move |app, _| {
        // SVG is not among the image types the server takes, so it goes up as a file.
        let file = json!({ "type": "file", "name": "a.svg", "mimeType": "image/svg+xml", "sizeBytes": picture.len() });
        app.call(&place.environment, "attachments.createUploadUrl", file, move |app, _, reply| {
            let reply = reply.expect("an upload address");
            let address = format!("{url}{}", reply["relativeUrl"].as_str().unwrap_or_default());
            let sent = ureq::post(&address).header("content-type", "image/svg+xml").send(&picture[..]);
            println!("          upload: {:?}", sent.map(|reply| reply.status()));
            let image = json!({ "type": "image", "id": reply["attachmentId"], "name": "a.svg", "mimeType": "image/svg+xml", "sizeBytes": picture.len() });
            app.get_mut::<Field>().draft = Draft {
                prompt: "Look at this".into(),
                attachments: vec![serde_json::from_value(image).expect("an attachment")],
                context: None,
            };
        });
    }));
    wait(&mut rt, "the picture is uploaded", |app| {
        !app.get::<Field>().draft.attachments.is_empty()
    })?;
    let id = rt.state.get::<Field>().draft.attachments[0].id.clone();
    let copy = copies.join(&*id).join("a.svg");

    run(Box::new(|app, tx| _ = app.run_command("composer.stash", tx)));
    wait(&mut rt, "the composer is empty", |app| app.get::<Field>().draft == Draft::default())?;
    wait(&mut rt, "the picture is kept here", |_| {
        std::fs::read(&copy).is_ok_and(|bytes| bytes == picture)
    })?;

    // A day passes and the app starts again.
    let mut saved: Value = t3_prefs::ui_state::get(&rt.state, "queue.stash").ok_or("no stash")?;
    saved[0]["createdAt"] = json!(t3_prefs::now_ms() - 25 * 60 * 60 * 1000);
    t3_prefs::ui_state::set(&mut rt.state, "queue.stash", &saved);
    t3_queue::register(&mut rt.state);
    t3_queue::connect_composer(&mut rt.state, composer);
    run(Box::new(|app, tx| _ = app.run_command("composer.stash", tx)));
    wait(&mut rt, "the prompt is back", |app| app.get::<Field>().draft.prompt == "Look at this")?;
    wait(&mut rt, "its picture is attached from the copy", |app| {
        app.get::<Field>().attached == std::slice::from_ref(&copy)
    })?;
    let left: Value = t3_prefs::ui_state::get(&rt.state, "queue.stash").ok_or("no stash")?;
    println!("          left in the stash: {left}");
    Ok(())
}
