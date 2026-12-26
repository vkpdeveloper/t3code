use serde::Deserialize;
use serde_json::{Value, json};

use crate::add::is_target;
use crate::health::{Health, Kind, Level, SilenceKind, judge};
use crate::live::grants;
use crate::model::*;
use crate::state::*;
use crate::words::plain_reason;

fn event(value: Value) -> MachinesEvent {
    MachinesEvent::deserialize(value).expect("a machines event")
}

fn card(id: &str, kind: &str, hostname: &str, status: &str) -> Value {
    json!({ "id": id, "kind": kind, "label": hostname, "hostname": hostname, "status": status })
}

fn cards(cards: Vec<Value>) -> Option<Cards> {
    let mut state = None;
    apply(&mut state, event(json!({ "type": "cards", "cards": cards })));
    state
}

fn source(id: &str, label: &str, machines: Option<Cards>) -> Source {
    Source {
        environment: id.into(),
        label: label.into(),
        connected: true,
        stale: false,
        machines,
        linked: Vec::new(),
    }
}

fn sample(at: i64, cpu: f64, free_gib: u64) -> MachinesEvent {
    let gib = 1u64 << 30;
    event(json!({ "type": "sample", "id": "local", "pressure": {}, "latencyMs": 4,
        "snapshot": { "sampledAt": at, "cpu": { "count": 8, "utilization": cpu },
            "memory": { "totalBytes": 16 * gib, "availableBytes": 8 * gib },
            "disks": [{ "mount": "/", "freeBytes": free_gib * gib, "totalBytes": 500 * gib,
                "isT3Storage": true }] },
        "point": { "sampledAt": at, "cpuUtilization": cpu, "memoryUsedBytes": 8 * gib } }))
}

#[test]
fn events_before_the_first_list_are_dropped_and_later_ones_fold_in() {
    let mut state = None;
    apply(&mut state, sample(1, 0.1, 100));
    assert!(state.is_none());

    let mut state = cards(vec![card("local", "local", "one", "online")]);
    apply(&mut state, sample(0, 0.1, 100));
    apply(&mut state, sample(HOUR, 0.2, 100));
    let known = state.as_ref().unwrap();
    assert_eq!(known.cards[0].latency_ms, Some(4));
    // A reading exactly an hour old has left the last hour.
    assert_eq!(known.history["local"].iter().map(|it| it.sampled_at).collect::<Vec<_>>(), [HOUR]);

    apply(&mut state, event(json!({ "type": "removed", "id": "local" })));
    let known = state.unwrap();
    assert!(known.cards.is_empty() && known.history.is_empty());
}

#[test]
fn a_machine_reached_two_ways_shows_once() {
    let own = cards(vec![
        card("local", "local", "Alpha.local", "online"),
        card("ssh-1", "ssh", "beta", "offline"),
        card("ssh-2", "ssh", "gamma", "offline"),
    ]);
    let mut first = source("a", "Alpha", own);
    first.linked.push(Linked {
        environment: "b".into(),
        label: "Beta".into(),
        machines: cards(vec![
            card("local", "local", "beta", "online"),
            card("ssh-9", "ssh", "gamma", "online"),
        ]),
        error: None,
    });
    let entries = merge(&[first.clone()]);
    let keys: Vec<_> = entries.iter().map(|entry| entry.key.as_str()).collect();
    // The SSH card of beta gives way to its own server, and of gamma's two the online one stays.
    assert_eq!(keys, ["environment:a", "environment:b", "ssh:b:ssh-9"]);
    assert_eq!(entries[1].via.as_deref(), Some("Alpha"));

    let direct = source("b", "Beta", first.linked[0].machines.clone());
    let entries = merge(&[first, direct]);
    assert_eq!(entries[1].via, None);
    assert_eq!((entries[2].key.as_str(), &entries[2].via), ("ssh:b:ssh-9", &None));
}

fn entry(state: &Option<Cards>) -> Entry {
    merge(&[source("a", "Alpha", state.clone())]).remove(0)
}

#[test]
fn a_problem_starts_and_ends_at_different_readings() {
    let mut state = cards(vec![card("local", "local", "alpha", "online")]);
    let mut previous: Option<Health> = None;
    let mut read = |at: i64, cpu: f64, free: u64| {
        apply(&mut state, sample(at, cpu, free));
        let health = judge(&entry(&state), previous.as_ref(), None);
        previous = Some(health.clone());
        health
    };
    // A single high reading is no problem until it lasted a minute.
    assert_eq!(read(1_000, 0.95, 100).level, Level::Good);
    assert_eq!(read(31_000, 0.95, 100).level, Level::Good);
    assert!(read(61_000, 0.95, 100).severity(&[Kind::Cpu]).is_some());
    assert!(read(76_000, 0.85, 100).severity(&[Kind::Cpu]).is_some());
    assert_eq!(read(91_000, 0.7, 100).level, Level::Good);

    assert_eq!(read(106_000, 0.1, 4).level, Level::Critical);
    assert_eq!(read(121_000, 0.1, 6).level, Level::Critical);
    assert_eq!(read(136_000, 0.1, 24).level, Level::Warning);
    assert_eq!(read(151_000, 0.1, 26).level, Level::Good);
}

#[test]
fn a_machine_that_is_gone_stays_offline_while_the_server_retries() {
    let mut offline = card("ssh-1", "ssh", "beta", "offline");
    offline["error"] = json!("connect: Connection refused");
    let ssh = |card: Value| merge(&[source("a", "Alpha", cards(vec![card]))]).remove(1);
    let gone = judge(&ssh(offline), None, None);
    assert_eq!(gone.level, Level::Offline);
    let retrying = ssh(card("ssh-1", "ssh", "beta", "connecting"));
    assert_eq!(judge(&retrying, Some(&gone), None), gone);
    let first = judge(&retrying, None, None);
    assert_eq!(first.silence.map(|it| it.kind), Some(SilenceKind::Connecting));
}

#[test]
fn permissions_come_from_the_scopes_a_session_has() {
    let parent = Some("orchestration:operate");
    let older = json!({ "authenticated": true, "auth": {}, "scopes": ["orchestration:operate"] });
    assert!(grants(&older, "settings:write", parent));
    let current = json!({ "authenticated": true, "auth": { "serverUpdateScope": "x" },
        "scopes": ["orchestration:operate"] });
    assert!(!grants(&current, "settings:write", parent));
    assert!(grants(&current, "orchestration:operate", None));
    let narrowed = json!({ "authenticated": true, "permissions": [],
        "scopes": ["orchestration:operate"] });
    assert!(!grants(&narrowed, "orchestration:operate", None));
}

#[test]
fn ssh_targets_and_reasons() {
    assert!(is_target("dev@host") && is_target("nas"));
    assert!(!is_target("") && !is_target("-oProxyCommand=x") && !is_target("a b"));
    assert_eq!(
        plain_reason("ssh: connect to host x port 22: Connection refused"),
        Some("Refused the SSH connection")
    );
    assert_eq!(plain_reason("something new"), None);
}
