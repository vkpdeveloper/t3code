//! The desktop pet over made-up bots, in its own window:
//! `SCENE=chat cargo run -p t3-pets --example pets-scene -- --realtime --at 4 --window desktop-pet --snap out.png`.
//! `SCENE` is one of the words in `act`; the menu, the chat and the rest open by `--script`.
//! `SCENE=drift LOOK=hearing` shows Drift instead, in the windows `drift` and `drift-screen`.
//! `SCENE=server`, run by `scripts/test-server.sh`, makes a bot there and shows its pet.

use std::time::Duration;

use rune::{Cx, El, Tx, el};
use serde_json::{Value, json};
use t3_core::{App, Environment, EnvironmentId, intent};
use t3_prefs::client;
use t3_store::Timestamp;

const MINUTE: i64 = 60_000;

fn main() {
    t3_core::demo::run("Pets", (400.0, 300.0), setup, view);
}

fn setup(app: &mut App) {
    let settings = std::env::temp_dir().join(format!("pets-{}", std::process::id()));
    t3_ui::register(app);
    t3_prefs::register_in(app, &settings);
    t3_store::register(app);
    t3_settings_system::register(app);
    t3_pets::register(app);
}

fn view(_: &App, _: &mut Cx<App>) -> El {
    el().w_full().h_full().on_mount(act)
}

fn bot(id: &str, name: &str, pet: &str, more: Value) -> Value {
    let mut bot = json!({
        "id": id, "name": name, "pet": pet, "threadId": format!("{id}-chat"),
        "updatedAt": Timestamp::now().plus(-MINUTE),
    });
    for (key, value) in more.as_object().unwrap() {
        bot[key] = value.clone();
    }
    bot
}

fn drift(app: &mut App) {
    let text = |name: &str| std::env::var(name).ok();
    let point = text("POINT").map(|at| {
        let (x, y) = at.split_once(',').expect("POINT is x,y");
        json!({ "x": x.parse::<f32>().unwrap(), "y": y.parse::<f32>().unwrap() })
    });
    let screen = json!({
        "id": "screen", "text": text("TEXT"), "scale": 1.0, "fill": text("FILL").is_some(),
        "position": text("POSITION").unwrap_or("center".into()), "point": point,
    });
    let look = text("LOOK").unwrap_or_default();
    let words = text("WORDS").unwrap_or("Listening".into());
    t3_pets::set_drift_fixture(app, &look, &words, screen);
}

/// The bot runs on the recorded agent of `apps/server/scripts`, so nothing calls a real model.
fn connect(app: &mut App, tx: &mut Tx) {
    let (url, token) = (std::env::var("T3_URL").unwrap(), std::env::var("T3_TOKEN").unwrap());
    let home = EnvironmentId::from("local");
    let session = t3_core::session::Session::sign_in(&url, &token).expect("signs in");
    let client = session.connect(|_| {}).expect("connects");
    let access_token = session.access_token.clone();
    let environment = Environment { label: "Local".into(), http_base: url, access_token, client };
    app.environments.insert(home.clone(), environment);
    app.emit(tx, intent::Connected(home.clone()));
    let agent =
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../apps/server/scripts/dev-replay-agent.ts");
    let replay = json!({ "driver": "acpRegistry", "displayName": "Replay", "enabled": true,
        "config": { "source": "local", "commandPath": "node", "commandArgs": [agent] } });
    let on = json!({ "patch": {
        "botsEnabled": true, "providerInstances": { "devReplay": replay } } });
    app.call(&home.clone(), "server.updateSettings", on, move |app, _, result| {
        result.expect("bots are on");
        let bot = json!({ "name": "Mochi", "pet": "rabbit", "instructions": "", "antiJobs": "",
            "modelSelection": { "instanceId": "devReplay", "model": "todo-list" } });
        app.call(&home, "bots.create", bot, |_, _, result| {
            result.expect("a bot");
        });
    });
}

fn act(app: &mut App, tx: &mut Tx) {
    if std::env::var("SCENE").as_deref() == Ok("drift") {
        return drift(app);
    }
    client::update(app, tx, |settings| {
        settings.desktop_pets_enabled = true;
        settings.drift_enabled = true;
        settings.desktop_pet_scale =
            std::env::var("SCALE").map_or(1.0, |scale| scale.parse().unwrap());
    });
    if std::env::var("SCENE").as_deref() == Ok("server") {
        return connect(app, tx);
    }
    let now = Timestamp::now();
    let said = |text: &str, answers: &str| json!({ "lastReply": { "text": text, "at": now.plus(-1_000), "answers": answers } });
    let asking = json!({ "at": now.plus(-MINUTE), "notice": {
        "_tag": "needs_you", "request": "question", "detail": "Which of the two flights should I book?",
        "requestId": "request", "questionId": "flight", "freeText": true } });
    let calling = |name: &str, seconds: i64, phase: &str| {
        json!({ "calling": { "name": name, "since": now.plus(-seconds * 1_000), "phase": phase,
            "reason": "unreachable" } })
    };
    let long = "The flights are booked. You leave on Friday at 9:40 from terminal 2 and land at noon, \
        which leaves an hour before the first meeting. I put both tickets in your calendar, asked \
        for an aisle seat, and told Sam you will be late for lunch. The hotel still wants a card.";
    let (mut own, mut bolt, mut cards) = (json!({}), json!({}), json!([]));
    match std::env::var("SCENE").as_deref().unwrap_or("message") {
        "short" => own = said("Done!", "pet"),
        "message" => own = said(long, "pet"),
        "chat" => {
            own = said(long, "chat");
            own["pendingOks"] = json!(1);
            cards = json!([{ "id": "card", "title": "Send the invoice to Lantern Studio",
                "detail": "1,240.00 USD, due on 15 January", "status": "pending" }]);
        }
        "asking" => own["asking"] = asking,
        "relay" => bolt["pendingOks"] = json!(1),
        "calling" => own = calling("Bolt", 1, "calling"),
        "slow" => own = calling("Bolt", 90, "answering"),
        "failed" => own = calling("Bolt", 2, "failed"),
        "asked" => bolt = calling("Mochi", 1, "calling"),
        "rest" => {}
        other => panic!("no scene named {other}"),
    }
    // What was there before the pet is old news to it, so the scene happens a moment later.
    show(app, tx, json!({}), json!({}), json!([]));
    t3_ui::after(app, Duration::from_secs(2), |app, tx| show(app, tx, own, bolt, cards));
}

fn show(app: &mut App, tx: &mut Tx, own: Value, bolt: Value, cards: Value) {
    let home = EnvironmentId::from("fixtures");
    let bots = json!([
        bot("mochi", "Mochi", &std::env::var("PET").unwrap_or("cat".into()), own),
        bot("bolt", "Bolt", "parrot", bolt),
        bot("pip", "Pip the second, keeper of spreadsheets", "hamster", json!({})),
    ]);
    t3_pets::set_fixture(app, tx, &home, bots, cards);
}
