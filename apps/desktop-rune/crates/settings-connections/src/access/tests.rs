use serde_json::{Value, json};
use t3_prefs::Translator;
use t3_prefs::server::EnvironmentIcon;

use super::live::{Env, Read};
use super::model::Snapshot;
use super::rows::{self, Kind, State};

const NOW: i64 = 1_770_000_000_000;

fn iso(at: i64) -> String {
    // Only whole minutes before or after `NOW`, 2026-02-02T02:40:00Z.
    let minutes = 160 + (at - NOW) / 60_000;
    format!("2026-02-02T{:02}:{:02}:00.000Z", minutes / 60, minutes % 60)
}

fn session(id: &str, change: Value) -> Value {
    let mut session = json!({
        "sessionId": id,
        "subject": "one-time-token",
        "scopes": ["orchestration:read", "orchestration:operate"],
        "method": "bearer-access-token",
        "client": { "label": "Pixel 9", "deviceType": "mobile", "os": "Android" },
        "issuedAt": iso(NOW - 3_600_000),
        "expiresAt": iso(NOW + 3_600_000),
        "lastConnectedAt": iso(NOW - 300_000),
        "connected": false,
        "current": false,
    });
    let fields = session.as_object_mut().unwrap();
    fields.extend(change.as_object().unwrap().clone());
    session
}

fn snapshot(sessions: Vec<Value>, links: Vec<Value>, devices: Vec<Value>) -> Snapshot {
    let mut lists = None;
    let payload =
        json!({ "clientSessions": sessions, "pairingLinks": links, "connectDevices": devices });
    Snapshot::apply(&mut lists, json!({ "type": "snapshot", "payload": payload })).unwrap();
    lists.unwrap()
}

fn env<'a>(label: &'a str, lists: Option<&'a Snapshot>) -> Env<'a> {
    Env {
        id: label.into(),
        label,
        machine: EnvironmentIcon::Laptop,
        online: true,
        read: if lists.is_some() { Read::Ready } else { Read::Pending },
        failure: None,
        retrying: false,
        lists,
        scopes: None,
        can_write: true,
        can_create_link: true,
        approval_required: true,
    }
}

fn english() -> Translator {
    Translator::load("en", Default::default())
}

#[test]
fn a_device_key_is_one_client_everywhere_and_lookalikes_are_counted() {
    let me = session("me", json!({ "current": true, "client": { "label": "T3 Code" } }));
    let keyed = |id: &str, label: &str, at: i64| {
        let client = json!({ "label": label, "deviceType": "tablet" });
        let last = iso(at);
        session(
            id,
            json!({ "proofKeyThumbprint": "key", "client": client, "lastConnectedAt": last }),
        )
    };
    let one = snapshot(
        vec![me.clone(), keyed("k1", "Old name", NOW - 600_000), session("a", json!({}))],
        vec![],
        vec![],
    );
    let two = snapshot(
        vec![me, keyed("k2", "iPad", NOW - 60_000), session("b", json!({ "connected": true }))],
        vec![],
        vec![],
    );
    let envs = [env("laptop", Some(&one)), env("server", Some(&two)), env("slow", None)];
    let rows = rows::build(&english(), &envs, NOW);
    let shown: Vec<_> = rows.iter().map(|row| (row.kind, row.name.as_str())).collect();
    assert_eq!(shown, [(Kind::Me, "T3 Code"), (Kind::Device, "iPad"), (Kind::Sessions, "Pixel 9")]);
    let ago = |text: &str| State::Time(text.to_owned());
    assert_eq!(rows[1].states, [ago("10m ago"), ago("1m ago"), State::Unknown]);
    assert_eq!(rows[2].states, [ago("5m ago"), State::Now, State::Unknown]);
    assert_eq!(rows[2].detail.as_deref(), Some("2 sessions"));
}

#[test]
fn requests_lead_links_trail_and_expired_ones_are_gone() {
    let link = |id: &str, expires: i64, request: Option<Value>| {
        let mut link = json!({
            "id": id,
            "scopes": [],
            "subject": "x",
            "createdAt": iso(NOW - 60_000),
            "expiresAt": iso(expires),
        });
        if let Some(request) = request {
            link["connectDeviceRequest"] = request;
        }
        link
    };
    let request = json!({ "verificationCode": "ABCD-EFGH", "client": { "os": "iOS" } });
    let lists = snapshot(
        vec![session("me", json!({ "current": true }))],
        vec![
            link("open", NOW + 300_000, None),
            link("over", NOW - 60_000, None),
            link("ask", NOW + 60_000, Some(request)),
        ],
        vec![json!({ "proofKeyThumbprint": "away" })],
    );
    let envs = [env("laptop", Some(&lists))];
    let rows = rows::build(&english(), &envs, NOW);
    let shown: Vec<_> = rows.iter().map(|row| (row.name.as_str(), &row.states[0])).collect();
    assert_eq!(
        shown,
        [
            ("iOS", &State::Waiting),
            ("Pixel 9", &State::Now),
            ("Unknown device", &State::Allowed),
            ("Pairing link", &State::Time("5m left".into())),
        ]
    );
}

#[test]
fn linked_machines_go_by_their_own_name() {
    let client = json!({ "label": "T3 Code · server", "deviceType": "bot" });
    let linked = json!({
        "subject": "mcp-client", "client": client, "scopes": [], "permissions": ["orchestration:read"],
    });
    let lists = snapshot(vec![session("x", linked)], vec![], vec![]);
    let mut envs = [env("laptop", Some(&lists)), env("server", None)];
    envs[1].machine = EnvironmentIcon::Cloud;
    let rows = rows::build(&english(), &envs, NOW);
    assert_eq!(rows[0].name, "server");
    assert_eq!(rows[0].machine, Some(EnvironmentIcon::Cloud));
    assert_eq!(rows[0].detail.as_deref(), Some("Linked machine · Limited"));
}

#[test]
fn stream_events_change_one_entry() {
    let mut lists = Some(snapshot(vec![session("a", json!({}))], vec![], vec![]));
    let connected = session("a", json!({ "connected": true }));
    Snapshot::apply(&mut lists, json!({ "type": "clientUpserted", "payload": connected })).unwrap();
    let sessions = &lists.as_ref().unwrap().client_sessions;
    assert!(sessions.len() == 1 && sessions[0].connected);
    let gone = json!({ "type": "clientRemoved", "payload": { "sessionId": "a" } });
    Snapshot::apply(&mut lists, gone).unwrap();
    assert!(lists.unwrap().client_sessions.is_empty());
}
