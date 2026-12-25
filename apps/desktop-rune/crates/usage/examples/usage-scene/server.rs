//! A stand-in for a server that has agents, limits and months of usage.

use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use serde_json::{Value, json};
use t3_prefs::now_ms;
use tungstenite::{Message, WebSocket};

use crate::env;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

pub fn serve(machine: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let url = format!("ws://{}/ws", listener.local_addr().expect("an address"));
    std::thread::spawn(move || {
        let stream = listener.accept().expect("the app connects").0;
        let mut socket = tungstenite::accept(stream).expect("a WebSocket");
        while let Ok(message) = socket.read() {
            if let Message::Text(frame) = message {
                let request: Value = serde_json::from_str(&frame).expect("JSON");
                if request["_tag"] == "Request" {
                    answer(&mut socket, machine, &request);
                }
            }
        }
    });
    url
}

fn answer(socket: &mut WebSocket<TcpStream>, machine: &str, request: &Value) {
    let id = &request["id"];
    let input = &request["payload"];
    let mut send = |message: Value| {
        let _ = socket.send(Message::text(message.to_string()));
    };
    let exit = |exit: Value| json!({ "_tag": "Exit", "requestId": id, "exit": exit });
    let ok = |value: Value| exit(json!({ "_tag": "Success", "value": value }));
    let fail = |tag: &str| {
        let error = json!({ "_tag": tag, "message": "No." });
        exit(json!({ "_tag": "Failure", "cause": [{ "_tag": "Fail", "error": error }] }))
    };
    match request["tag"].as_str().unwrap_or_default() {
        "subscribeServerConfig" => send(json!({ "_tag": "Chunk", "requestId": id,
            "values": [{ "version": 1, "type": "snapshot", "config": config(machine) }] })),
        "server.getUsageSummary" => {
            let scene = env("SCENE");
            let second = machine == "mini";
            match scene.as_str() {
                "reading" => return,
                "failed" => return send(fail("UsageError")),
                "denied" => return send(fail("EnvironmentAuthorizationError")),
                "mixed" if second => return send(fail("UsageError")),
                _ => {}
            }
            let pause = env("PAUSE").parse().unwrap_or(0);
            std::thread::sleep(Duration::from_millis(pause));
            send(ok(summary(machine, input)));
        }
        "server.refreshProviders" => send(ok(json!({ "providers": [] }))),
        "provider.consumeResetCredit" => send(ok(json!({ "outcome": "reset" }))),
        tag if tag.starts_with("subscribe") || tag.contains(".subscribe") => {}
        tag => {
            eprintln!("{machine} {tag} {input}");
            send(ok(json!({})));
        }
    }
}

fn iso(at: i64) -> String {
    let days = at.div_euclid(DAY);
    // From days since 1970 to a calendar date.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let left = at.rem_euclid(DAY) / 1000;
    let (h, m, s) = (left / 3600, left / 60 % 60, left % 60);
    format!("{year:04}-{month:02}-{day:02}T{h:02}:{m:02}:{s:02}.000Z")
}

/// Provider, model, dollars on a usual day, and dollars per million tokens (0 has no price).
const MODELS: [(&str, &str, f64, f64); 9] = [
    ("claude", "claude-opus-4-8", 62.0, 1.1),
    ("claude", "claude-sonnet-4-5", 14.0, 0.6),
    ("claude", "claude-haiku-4-5", 1.2, 0.2),
    ("codex", "gpt-5.4", 38.0, 0.8),
    ("codex", "gpt-5.3-codex", 9.0, 0.7),
    ("cursor", "composer-2", 5.0, 0.5),
    ("grok", "grok-code-fast-1", 2.0, 0.3),
    ("opencode", "a-provider/some-model-with-a-very-long-name-nobody-would-choose", 0.0, 0.0),
    ("opencode", "kimi-k3", 3.0, 0.4),
];

fn summary(machine: &str, input: &Value) -> Value {
    let hourly = input["resolution"] == "hour";
    let time = |key: &str| t3_prefs::parse_time(input[key].as_str()?);
    let day = |key: &str| {
        t3_prefs::parse_time(&format!("{}T00:00:00.000Z", input[key].as_str().unwrap_or_default()))
            .expect("a day")
    };
    let (start, end, step) = match hourly {
        true => (time("sinceTime").expect("a time"), time("untilTime").expect("a time"), HOUR),
        false => (day("sinceDay"), day("untilDay") + 1, DAY),
    };
    let scale = if machine == "mini" { 0.35 } else { 1.0 };
    let mut buckets = Vec::new();
    let periods = (0..).map(|n| start + n * step).take_while(|at| *at < end);
    for (n, at) in periods.enumerate() {
        for (which, (provider, model, usual, price)) in MODELS.iter().enumerate() {
            let phase = n as f64 * 0.7 + which as f64 * 1.9;
            let wave = 0.55 + 0.45 * phase.sin() * (phase * 0.37).cos();
            let quiet = if !hourly && (at / DAY) % 7 < 2 { 0.15 } else { 1.0 };
            let cost = usual * wave.max(0.0) * quiet * scale / if hourly { 24.0 } else { 1.0 };
            let priced = *price > 0.0;
            let tokens = if priced { cost / price * 1e6 } else { 4e5 * scale };
            buckets.push(json!({
                "day": iso(at)[..10], "hourStart": hourly.then(|| iso(at)),
                "provider": provider, "model": model,
                "totals": { "uncachedInputTokens": (tokens * 0.05).round(),
                    "cachedInputTokens": (tokens * 0.86).round(),
                    "cacheCreationTokens": (tokens * 0.06).round(),
                    "outputTokens": (tokens * 0.03).round(),
                    "reasoningTokens": (tokens * 0.01).round() },
                "costUsd": cost, "cacheSavingsUsd": cost * 3.1,
                "pricedCachedInputTokens": if priced { (tokens * 0.86).round() } else { 0.0 },
                "categoryCostUsd": { "input": cost * 0.1, "cacheRead": cost * 0.45,
                    "cacheWrite": cost * 0.2, "output": cost * 0.25 },
                "fastCostUsd": if which == 3 { cost * 0.4 } else { 0.0 },
                "speedPremiumUsd": if which == 3 { cost * 0.2 } else { 0.0 },
                "costSource": if priced { "modelPriced" } else { "unpriced" },
                "records": 40, "unpricedRecords": if priced { 0 } else { 40 },
                "unpricedTokens": if priced { 0.0 } else { tokens },
            }));
        }
    }
    let scene = env("SCENE");
    let settle = input["awaitRefresh"] == true;
    let sources = ["claude", "codex", "cursor", "grok", "opencode"].map(|provider| {
        let broken = provider == "cursor" && scene == "partway";
        json!({ "fingerprint": { "hostId": machine, "provider": provider,
                "resolvedHomePath": format!("/home/me/.{provider}"), "volumeId": "1" },
            "status": if broken { "failed" } else { "ok" }, "malformedRecords": 0,
            "distinctSessions": 37, "refreshing": scene == "partway" && provider == "codex",
            "message": broken.then_some("Could not read the usage of this account.") })
    });
    if settle && scene == "partway" {
        std::thread::sleep(Duration::from_secs(60));
    }
    let asks = match (scene.as_str(), machine) {
        ("access", "desk") => json!([{ "instanceId": "claudeAgent", "driver": "claudeAgent" },
            { "instanceId": "cursor", "driver": "cursor" }]),
        ("access", _) => json!([{ "instanceId": "codex", "driver": "codex" }]),
        _ => json!([]),
    };
    json!({ "contractVersion": 6, "readAt": iso(now_ms()), "revision": "one",
        "buckets": if scene == "quiet" { json!([]) } else { buckets.into() },
        "sources": sources, "accessRequests": asks })
}

fn window(id: &str, kind: &str, label: &str, used: f64, left: i64, minutes: i64) -> Value {
    json!({ "id": id, "kind": kind, "label": label, "usedPercent": used,
        "resetsAt": iso(now_ms() + left * MINUTE), "windowDurationMins": minutes })
}

fn session(used: f64, left: i64) -> Value {
    window("five_hour", "session", "5h limit", used, left, 300)
}

fn weekly(used: f64, left: i64) -> Value {
    window("seven_day", "weekly", "Weekly limit", used, left, 10_080)
}

fn limits(windows: Value, more: Value) -> Value {
    let mut limits = json!({ "checkedAt": iso(now_ms() - 3 * MINUTE), "windows": windows });
    limits.as_object_mut().expect("one").extend(more.as_object().expect("one").clone());
    limits
}

fn config(machine: &str) -> Value {
    let desk = machine == "desk";
    let agent = |id: &str, driver: &str, email: &str, plan: &str, limits: Value, more: Value| {
        let mut agent = json!({ "instanceId": id, "driver": driver, "enabled": true,
            "installed": true, "status": "ready", "models": [], "usageLimits": limits,
            "auth": { "status": "authenticated", "email": email, "label": plan } });
        agent.as_object_mut().expect("one").extend(more.as_object().expect("one").clone());
        agent
    };
    let fable = window("fable", "weekly", "Fable", 88.0, 3100, 10_080);
    let claude = limits(json!([session(34.0, 190), weekly(61.0, 3100), fable]), json!({}));
    let codex = limits(
        json!([session(72.0, 45), weekly(18.0, 8000)]),
        json!({ "resetCredits": { "availableCount": 2, "nextExpiresAt": iso(now_ms() + 9 * DAY) } }),
    );
    let mut providers = vec![
        agent("claudeAgent", "claudeAgent", "me@example.com", "Claude Max 20x", claude, json!({})),
        agent("codex", "codex", "me@example.com", "ChatGPT Pro", codex, json!({})),
    ];
    if desk {
        let work = limits(json!([session(100.0, 72), weekly(83.0, 5200)]), json!({}));
        let more = json!({ "displayName": "Work account", "accentColor": "#e5484d" });
        providers.push(agent(
            "claude_work",
            "claudeAgent",
            "me@work.example",
            "Claude Max 5x",
            work,
            more,
        ));
        let month = window("month", "monthly", "Monthly limit", 47.0, 17_000, 43_200);
        let cursor = limits(json!([month]), json!({}));
        providers.push(agent("cursor", "cursor", "me@example.com", "Pro", cursor, json!({})));
        let grok = limits(
            json!([]),
            json!({ "unavailable": { "reason": "probeFailed", "message": "Grok did not answer." } }),
        );
        providers.push(agent("grok", "grok", "me@example.com", "SuperGrok", grok, json!({})));
    }
    let instances: serde_json::Map<_, _> = providers
        .iter()
        .map(|it| {
            let id = it["instanceId"].as_str().expect("an id").to_owned();
            (id, json!({ "driver": it["driver"], "enabled": true, "config": {} }))
        })
        .collect();
    let account = |id: &str, email: &str, used: f64| {
        json!({ "id": id, "driver": "codex", "email": email, "plan": "ChatGPT Plus",
            "usageLimits": limits(json!([session(used, 130), weekly(used / 2.0, 6000)]), json!({})) })
    };
    let hub = json!({ "id": "hub", "kind": "cliproxy", "label": "Team hub",
        "endpoint": "https://hub.example.com", "checkedAt": iso(now_ms()),
        "accounts": [account("a", "first@team.example", 12.0), account("b", "second@team.example", 58.0)] });
    json!({
        "environment": { "capabilities": {} },
        "providers": providers,
        "usageLimitSources": if desk { json!([hub]) } else { json!([]) },
        "settings": {
            "providerInstances": instances,
            "usagePriceOverrides": { "kimi-k3": { "inputCostPerMillionTokens": 0.6,
                "outputCostPerMillionTokens": 2.5 } },
        },
        "keybindings": [],
    })
}
