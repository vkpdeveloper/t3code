//! A stand-in for Clerk and the relay on this machine. It refuses requests that lack the sign-in
//! or proof the real ones ask for, and prints what it was asked without any secret.
//!
//! `new@..` has no account and gets the waitlist, `two@..` has a second step, and the code is
//! always 424242. With `T3_URL` and `T3_TOKEN` one environment is that real server.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use t3_cloud::Config;

pub const SAVED: &str = "client-signed-in";

struct Request {
    method: String,
    path: String,
    query: String,
    headers: HashMap<String, String>,
    body: String,
}

#[derive(Default)]
struct World {
    environments: Vec<Value>,
    requests: Vec<Value>,
    chat: Value,
}

pub fn start() -> Config {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let base = format!("http://{}", listener.local_addr().expect("an address"));
    let world = Arc::new(Mutex::new(World {
        environments: environments(),
        requests: requests(),
        chat: chat(),
    }));
    let own = base.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (world, base) = (world.clone(), own.clone());
            std::thread::spawn(move || serve(stream, &world, &base));
        }
    });
    Config {
        clerk: base.clone(),
        relay: base,
        hosted_app: "https://app.t3.codes".into(),
        template: "t3-relay".into(),
        redirect: "t3code-dev://app/".into(),
    }
}

fn is(name: &str) -> bool {
    std::env::var("FAKE").is_ok_and(|fake| fake.split(',').any(|it| it == name))
}

fn environment(id: &str, label: &str, kind: &str) -> Value {
    json!({
        "environmentId": id,
        "label": label,
        "endpoint": {
            "httpBaseUrl": format!("https://{id}.example.test"),
            "wsBaseUrl": format!("wss://{id}.example.test"),
            "providerKind": kind,
        },
        "linkedAt": "2026-11-03T09:12:00.000Z",
    })
}

fn environments() -> Vec<Value> {
    if is("empty") {
        return Vec::new();
    }
    let mut all = vec![
        environment("studio", "Studio", "cloudflare_tunnel"),
        environment("attic", "Attic server with a rather long name", "cloudflare_tunnel"),
        environment("travel", "Travel laptop", "cloudflare_tunnel"),
        environment("phone-only", "Build box", "manual"),
    ];
    if let Some(id) = real_id() {
        all.insert(0, environment(&id, "Test server", "cloudflare_tunnel"));
    }
    all
}

/// The id of the throwaway server, when there is one.
fn real_id() -> Option<String> {
    let base = std::env::var("T3_URL").ok()?;
    let mut reply = ureq::get(format!("{base}/.well-known/t3/environment")).call().ok()?;
    let about: Value = reply.body_mut().read_json().ok()?;
    about["environmentId"].as_str().map(str::to_owned)
}

fn requests() -> Vec<Value> {
    if !is("hosts") {
        return Vec::new();
    }
    let at = |minutes: i64| {
        let ms = t3_prefs::now_ms() + minutes * 60_000;
        // The app only reads it back, so a day's worth of clock arithmetic is enough.
        let (days, rest) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000) / 1000);
        let (year, month, day) = civil(days);
        let (hour, minute, second) = (rest / 3600, rest / 60 % 60, rest % 60);
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.000Z")
    };
    vec![json!({
        "requestId": "4d3f0a4e-1c5b-4f60-9d53-2f0f4f1f7c11",
        "status": "pending",
        "environmentPublicKey": "not a key",
        "hostKeyThumbprint": "47DEQpj8HBSa-_TImW-5JCeuQeRkm5NMpJWZG3hSuFU",
        "reported": {
            "hostName": "build-02", "platform": "linux", "arch": "x64", "version": "0.1.4",
        },
        "observed": { "country": "DE", "city": "Berlin", "asOrganization": "Example Net" },
        "createdAt": at(-4),
        "expiresAt": at(11),
    })]
}

/// Days since 1970 as a date, after Howard Hinnant's `civil_from_days`.
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, doy - (153 * mp + 2) / 5 + 1)
}

fn chat() -> Value {
    if is("pro") {
        json!({ "available": true, "link": { "email": "sam@example.test", "plan": "pro" } })
    } else {
        json!({ "available": true, "link": null })
    }
}

fn serve(mut stream: TcpStream, world: &Mutex<World>, base: &str) {
    let Some(request) = read(&stream) else { return };
    if is("slow") && request.path == "/v1/client" {
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    let (status, token, body) = answer(&request, &mut world.lock().unwrap(), base);
    let scheme = request.headers.get("authorization").and_then(|it| it.split(' ').next());
    let proof = if request.headers.contains_key("dpop") { " with a proof" } else { "" };
    let (method, path) = (&request.method, &request.path);
    eprintln!("fake: {method} {path} [{}{proof}] {status}", scheme.unwrap_or("no sign-in"));
    let body = body.to_string();
    let token = token.map(|token| format!("authorization: {token}\r\n")).unwrap_or_default();
    let length = body.len();
    let _ = write!(
        stream,
        "HTTP/1.1 {status} Fake\r\ncontent-type: application/json\r\ncontent-length: {length}\r\n\
         connection: close\r\n{token}\r\n{body}"
    );
}

fn read(stream: &TcpStream) -> Option<Request> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let (mut method, target) = (parts.next()?.to_owned(), parts.next()?.to_owned());
    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let Some((name, value)) = line.trim_end().split_once(':') else { break };
        headers.insert(name.to_lowercase(), value.trim().to_owned());
    }
    let length = headers.get("content-length").and_then(|it| it.parse().ok()).unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    if let Some((_, other)) = query.split_once("_method=") {
        method = other.split('&').next()?.to_owned();
    }
    let body = String::from_utf8(body).ok()?;
    Some(Request { method, path: path.into(), query: query.into(), headers, body })
}

type Answer = (u16, Option<&'static str>, Value);

fn answer(request: &Request, world: &mut World, base: &str) -> Answer {
    let path: Vec<&str> = request.path.trim_matches('/').split('/').collect();
    let sign_in = request.headers.get("authorization").map(String::as_str).unwrap_or_default();
    let proven = request.headers.contains_key("dpop");
    let ok = |body: Value| (200, None, body);
    let response = |body: Value| ok(json!({ "response": body }));
    let refused =
        || (401, None, json!({ "_tag": "RelayAuthInvalidError", "reason": "invalid_bearer" }));
    match (request.method.as_str(), path.as_slice()) {
        ("GET", ["v1", "environment"]) => ok(clerk_environment()),
        ("GET", ["v1", "client"]) if sign_in.ends_with(SAVED) => response(client()),
        ("GET", ["v1", "client"]) => response(Value::Null),
        ("DELETE", ["v1", "client", "sessions"]) => response(Value::Null),
        ("POST", ["v1", "waitlist"]) => ok(json!({ "id": "wle_1" })),
        ("POST", ["v1", "client", "sign_ins"]) => start_sign_in(&request.body),
        ("GET", ["v1", "client", "sign_ins", _]) if request.query.contains("nonce=good") => {
            (200, Some(SAVED), json!({ "response": complete() }))
        }
        ("GET", ["v1", "client", "sign_ins", _]) => response(json!({
            "id": "sia_1",
            "status": "needs_identifier",
            "first_factor_verification": { "error": {
                "code": "oauth_access_denied", "message": "Access denied",
            } },
        })),
        ("POST", ["v1", "client", "sign_ins", _, "prepare_first_factor"]) => response(question()),
        ("POST", ["v1", "client", "sign_ins", id, attempt]) if attempt.starts_with("attempt_") => {
            let right = request.body.contains("code=424242") || request.body.contains("password=");
            if !right {
                return (
                    422,
                    None,
                    json!({ "errors": [{
                    "code": "form_code_incorrect", "long_message": "Incorrect code",
                }] }),
                );
            }
            if *id == "sia_two" && *attempt == "attempt_first_factor" {
                return response(json!({
                    "id": "sia_two",
                    "status": "needs_second_factor",
                    "supported_second_factors": [{ "strategy": "totp" }, { "strategy": "backup_code" }],
                }));
            }
            (200, Some(SAVED), json!({ "response": complete() }))
        }
        ("POST", ["v1", "client", "sessions", "sess_1", "tokens", "t3-relay"])
            if sign_in.ends_with(SAVED) =>
        {
            ok(json!({ "jwt": jwt() }))
        }
        ("POST", ["v1", "client", "dpop-token"])
            if proven && request.body.contains("subject_token=") =>
        {
            ok(json!({ "access_token": "bound", "token_type": "DPoP", "expires_in": 300 }))
        }
        ("POST", ["v1", "environments", id, "status"]) if proven && sign_in == "DPoP bound" => {
            match *id {
                "attic" => ok(json!({ "status": "offline", "offlineReason": "tunnel_released" })),
                "travel" => ok(json!({ "status": "offline" })),
                _ => ok(json!({ "status": "online" })),
            }
        }
        ("POST", ["v1", "environments", id, "connect"]) if proven && sign_in == "DPoP bound" => {
            connect(id)
        }
        _ if !sign_in.starts_with("Bearer ey") => refused(),
        ("GET", ["v1", "environments"]) if is("broken") => {
            (503, None, json!({ "_tag": "RelayInternalError", "traceId": "trace-1" }))
        }
        ("GET", ["v1", "environments"]) => ok(json!({ "environments": world.environments })),
        ("GET", ["v2", "client", "devices"]) => ok(json!({ "devices": devices() })),
        ("GET", ["v1", "client", "host-requests"]) => ok(json!({ "requests": world.requests })),
        ("POST", ["v1", "client", "host-requests", _, "reject"]) => {
            world.requests.clear();
            ok(json!({ "ok": true }))
        }
        ("GET", ["v1", "client", "t3chat-link"]) => ok(world.chat.clone()),
        ("DELETE", ["v1", "client", "t3chat-link"]) => {
            world.chat = json!({ "available": true, "link": null });
            ok(json!({ "ok": true }))
        }
        ("POST", ["v1", "client", "t3chat-link-requests"]) => {
            ok(json!({ "url": format!("{base}/confirm") }))
        }
        ("DELETE", ["v1", "client", "environment-links", id]) => {
            world.environments.retain(|it| it["environmentId"] != *id);
            ok(json!({ "ok": true }))
        }
        ("POST", ["v1", "client", "environment-link-challenges"]) if is("full") => (
            409,
            None,
            json!({
                "_tag": "RelayEnvironmentLinkLimitExceededError", "limit": 3, "traceId": "trace-2",
            }),
        ),
        ("POST", ["v1", "client", "environment-link-challenges"]) => {
            ok(json!({ "challenge": jwt(), "expiresAt": "2030-01-01T00:00:00.000Z" }))
        }
        _ => (404, None, json!({ "_tag": "NotFound" })),
    }
}

fn clerk_environment() -> Value {
    let social = |name: &str| json!({ "enabled": true, "authenticatable": true, "name": name });
    json!({
        "user_settings": {
            "social": {
                "oauth_apple": social("Apple"),
                "oauth_github": social("GitHub"),
                "oauth_google": social("Google"),
                "oauth_microsoft": social("Microsoft"),
            },
            "attributes": { "email_address": { "enabled": true, "used_for_first_factor": true } },
            "sign_up": { "mode": "waitlist" },
        },
        "display_config": {
            "user_profile_url": "https://accounts.example.test/user",
            "preferred_sign_in_strategy": "otp",
        },
    })
}

fn client() -> Value {
    json!({
        "last_active_session_id": "sess_1",
        "sessions": [{
            "id": "sess_1",
            "status": "active",
            "user": {
                "id": "user_1",
                "first_name": "Sam",
                "last_name": "Example",
                "primary_email_address_id": "e1",
                "email_addresses": [{ "id": "e1", "email_address": "sam@example.test" }],
            },
        }],
    })
}

fn start_sign_in(body: &str) -> Answer {
    if body.contains("strategy=oauth_") {
        return (
            200,
            None,
            json!({ "response": {
            "id": "sia_1",
            "status": "needs_identifier",
            "first_factor_verification": {
                "status": "unverified",
                "external_verification_redirect_url": "https://provider.example.test/authorize",
            },
        } }),
        );
    }
    if body.contains("new%40") {
        return (422, None, json!({ "errors": [{ "code": "form_identifier_not_found" }] }));
    }
    let mut question = question();
    if body.contains("two%40") {
        question["id"] = "sia_two".into();
    }
    (200, None, json!({ "response": question }))
}

fn question() -> Value {
    json!({
        "id": "sia_1",
        "status": "needs_first_factor",
        "supported_first_factors": [
            { "strategy": "email_code", "email_address_id": "e1", "safe_identifier": "s***@example.test" },
            { "strategy": "password" },
        ],
    })
}

fn complete() -> Value {
    json!({ "id": "sia_1", "status": "complete", "created_session_id": "sess_1" })
}

fn jwt() -> String {
    let part = |value: Value| URL_SAFE_NO_PAD.encode(value.to_string());
    let exp = t3_prefs::now_ms() / 1000 + 300;
    format!("{}.{}.c2ln", part(json!({ "alg": "none" })), part(json!({ "exp": exp })))
}

/// Hands out the throwaway server's own credential for it, and none for the made-up ones.
fn connect(id: &str) -> Answer {
    let real = std::env::var("T3_URL").ok().zip(std::env::var("T3_TOKEN").ok());
    match real.filter(|_| Some(id) == real_id().as_deref()) {
        Some((url, token)) => (
            200,
            None,
            json!({
                "environmentId": id,
                "endpoint": {
                    "httpBaseUrl": url,
                    "wsBaseUrl": format!("{}/ws", url.replacen("http", "ws", 1)),
                    "providerKind": "cloudflare_tunnel",
                },
                "credential": token,
                "expiresAt": "2030-01-01T00:00:00.000Z",
            }),
        ),
        None => (
            403,
            None,
            json!({
                "_tag": "RelayEnvironmentConnectNotAuthorizedError",
                "reason": "environment_link_not_found",
                "traceId": "trace-3",
            }),
        ),
    }
}

fn devices() -> Value {
    if is("empty") {
        return json!([]);
    }
    json!([
        {
            "deviceId": "d1",
            "label": "Sam's iPhone",
            "platform": "ios",
            "iosMajorVersion": 18,
            "appVersion": "0.1.4",
            "notifications": {
                "enabled": true, "notifyOnApproval": true, "notifyOnInput": true,
                "notifyOnCompletion": false, "notifyOnFailure": true,
            },
            "liveActivities": { "enabled": true },
            "updatedAt": "2026-12-20T18:30:00.000Z",
        },
        {
            "deviceId": "d2",
            "label": "Tablet",
            "platform": "android",
            "notifications": { "enabled": false },
            "liveActivities": { "enabled": false },
            "updatedAt": "2026-12-01T08:00:00.000Z",
        },
    ])
}
