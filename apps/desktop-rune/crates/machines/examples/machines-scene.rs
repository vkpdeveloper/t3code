//! The machines page over made-up machines:
//! `cargo run -p t3-machines --example machines-scene -- --settle --snap out.png`.
//! `SCENE=details|calm|confirm|add|empty` starts elsewhere; the rest opens by `--script`.

use std::time::{SystemTime, UNIX_EPOCH};

use rune::{Cx, El, Tx, el};
use serde_json::{Value, json};
use t3_core::App;
use t3_machines::live::feed;

const GIB: u64 = 1 << 30;
const MINUTE: i64 = 60_000;

fn main() {
    t3_core::demo::run("Machines", (1280.0, 900.0), setup, view);
}

fn setup(app: &mut App) {
    t3_ui::register(app);
    t3_prefs::register_in(app, &std::env::temp_dir().join("machines-scene"));
    t3_store::register(app);
    t3_sidebar_chrome::register(app);
    t3_settings_connections::register(app);
    t3_machines::register(app);
    t3_store::fixtures::fill(app);
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let page = app.slot(&t3_core::Slot::Page("machines"), cx).unwrap_or_else(el);
    el().w_full().h_full().on_mount(act).child(page)
}

fn act(app: &mut App, tx: &mut Tx) {
    let scene = std::env::var("SCENE").unwrap_or_default();
    if t3_sidebar_chrome::is_open(app) {
        t3_sidebar_chrome::toggle(app, tx);
    }
    if scene == "empty" {
        return;
    }
    fill(app, tx);
    match scene.as_str() {
        "details" | "confirm" => {
            t3_machines::show_details(app, tx, "environment:fixtures");
        }
        "calm" => t3_machines::show_details(app, tx, "environment:laptop"),
        "add" => t3_ui::open(app, tx, "machines-add-ssh"),
        _ => {}
    }
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |it| it.as_millis() as i64)
}

fn group(name: &str, count: u32, cores: f64, gib: f64) -> Value {
    let processes = json!([{ "pid": 4000 + count, "startTimeMs": 1, "command": name,
        "cpuCores": cores, "memoryBytes": 1 }]);
    json!({ "name": name, "count": count, "cpuCores": cores,
        "memoryBytes": (gib * GIB as f64) as u64, "processes": processes })
}

/// An hour of readings around `cpu` and `memory`, both shares.
fn history(cpu: f64, memory: f64, total: u64) -> Value {
    let points = (0..=60).map(|at| {
        let wave = (f64::from(at) * 0.35).sin() * 0.08 + (f64::from(at) * 1.3).sin() * 0.03;
        let rise = f64::from(at) / 60.0;
        json!({ "sampledAt": now() - i64::from(60 - at) * MINUTE,
            "cpuUtilization": (cpu * rise + 0.12 + wave).clamp(0.0, 1.0),
            "memoryUsedBytes": ((memory + wave / 3.0) * total as f64) as u64 })
    });
    points.collect()
}

fn card(id: &str, kind: &str, label: &str, status: &str, more: Value) -> Value {
    let mut card = json!({ "id": id, "kind": kind, "label": label, "status": status,
        "hostname": label, "error": null, "agentVersion": "0.4.2", "osName": "Ubuntu 25.10",
        "kernel": "7.0.0-44-generic", "t3Version": null, "snapshot": null, "slow": null,
        "pressure": null, "latencyMs": null, "tailscale": null });
    if let (Some(card), Value::Object(more)) = (card.as_object_mut(), more) {
        card.extend(more);
    }
    card
}

fn snapshot(cpu: f64, cores: u32, used: u64, total: u64, disks: Value, more: Value) -> Value {
    let mut snapshot = json!({ "sampledAt": now(), "uptimeSeconds": 1_231_200,
        "cpu": { "count": cores, "utilization": cpu, "utilization1m": cpu },
        "memory": { "totalBytes": total * GIB, "availableBytes": (total - used) * GIB,
            "swapTotalBytes": 0, "swapUsedBytes": 0 },
        "disks": disks,
        "topByCpu": [group("node", 14, 1.2, 3.1), group("postgres", 6, 0.3, 0.8)],
        "topByMemory": [group("node", 14, 1.2, 3.1)] });
    if let (Some(snapshot), Value::Object(more)) = (snapshot.as_object_mut(), more) {
        snapshot.extend(more);
    }
    snapshot
}

fn disk(mount: &str, free: u64, total: u64) -> Value {
    json!({ "mount": mount, "label": null, "freeBytes": free * GIB, "totalBytes": total * GIB,
        "isT3Storage": mount == "/" })
}

fn fill(app: &mut App, tx: &mut Tx) {
    let busy = snapshot(
        0.97,
        16,
        29,
        30,
        json!([disk("/", 4, 512), disk("/mnt/archive", 1400, 4096)]),
        json!({ "cpuTemperatureCelsius": 71, "fansRpm": [2140, 1980],
            "memory": { "totalBytes": 30 * GIB, "availableBytes": GIB, "swapTotalBytes": 8 * GIB,
                "swapUsedBytes": 5 * GIB, "zramUsedBytes": GIB },
            "topByCpu": [group("rustc", 12, 11.4, 9.6), group("node", 31, 2.1, 7.2),
                group("chrome", 44, 0.8, 5.5)],
            "topByMemory": [group("rustc", 12, 11.4, 9.6),
                group("a-process-with-a-very-long-name-that-has-to-be-cut-somewhere-helper", 1, 0.0, 2.0)] }),
    );
    let slow = json!({
        "services": { "failedUnits": ["snapd.service"], "watched": [
            { "unit": "t3code-server.service", "scope": "user", "state": "failed" },
            { "unit": "docker.service", "scope": "system", "state": "active" }] },
        "containers": [{ "name": "postgres", "state": "running" }, { "name": "mailer", "state": "restarting" }],
        "devServers": [{ "name": "web", "url": "http://localhost:5733" }],
        "pendingUpdates": 14,
        "worktrees": [
            { "path": "/home/dev/.t3/worktrees/atlas/t3-1f0c9a", "uniqueBytes": 21 * GIB, "modifiedAt": now() - 9 * 24 * 60 * MINUTE },
            { "path": "/home/dev/.t3/worktrees/relay/t3-77ab02", "uniqueBytes": 3 * GIB, "modifiedAt": now() - 50 * MINUTE }],
        "caches": [
            { "kind": "cargo-target", "path": "/home/dev/atlas/target", "bytes": 64 * GIB },
            { "kind": "pnpm", "path": "/home/dev/.local/share/pnpm", "bytes": 11 * GIB }],
        "worktreesScannedAt": now() - 130 * MINUTE });
    let workstation = card(
        "local",
        "local",
        "workstation",
        "online",
        json!({ "snapshot": busy, "slow": slow, "t3Version": "0.0.31",
            "pressure": { "memory": "severe", "cpu": "elevated", "io": "none", "disk": "none" } }),
    );
    let ssh =
        |id: &str, label: &str, status: &str, more: Value| card(id, "ssh", label, status, more);
    let builder = ssh(
        "ssh-builder",
        "builder",
        "online",
        json!({ "latencyMs": 24, "tailscale": { "direct": false, "relay": "fra" },
            "snapshot": snapshot(0.22, 8, 6, 16, json!([disk("/", 90, 256)]), json!({})) }),
    );
    let events = vec![json!({ "type": "cards",
        "cards": [workstation, builder,
            ssh("ssh-attic", "attic", "offline", json!({ "error": "ssh: connect to host attic port 22: Connection refused" })),
            ssh("ssh-new", "render-box", "installing", json!({}))],
        "history": { "local": history(0.8, 0.85, 30 * GIB), "ssh-builder": history(0.1, 0.4, 16 * GIB) } })];
    let studio = card(
        "local",
        "local",
        "studio",
        "online",
        json!({ "osName": "macOS 26.1", "snapshot": snapshot(0.08, 12, 20, 64, json!([disk("/", 610, 994)]), json!({})) }),
    );
    let linked = vec![
        json!({ "type": "links", "links": [
            { "environmentId": "studio", "label": "Studio" },
            { "environmentId": "cabin", "label": "Cabin server" }] }),
        json!({ "type": "machines", "environmentId": "studio",
            "event": { "type": "cards", "cards": [studio], "history": {} } }),
        json!({ "type": "unreachable", "environmentId": "cabin", "message": "The request timed out" }),
    ];
    feed(app, tx, "fixtures", "Workstation", events, linked);

    let laptop = card(
        "local",
        "local",
        "laptop",
        "online",
        json!({ "osName": "macOS 26.1", "t3Version": "0.0.31", "latencyMs": 3,
            "tailscale": { "direct": true, "relay": null },
            "snapshot": snapshot(0.14, 10, 11, 24, json!([disk("/", 210, 494)]), json!({
                "battery": { "percent": 82, "charging": true, "onPower": true, "healthPercent": 91,
                    "chargeLimitPercent": 80 } })) }),
    );
    let events = vec![json!({ "type": "cards", "cards": [laptop],
        "history": { "local": history(0.1, 0.45, 24 * GIB) } })];
    feed(app, tx, "laptop", "A laptop with quite a long name for one card", events, Vec::new());
}
