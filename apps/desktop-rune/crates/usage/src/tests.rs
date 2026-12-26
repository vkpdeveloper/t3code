use serde_json::{Value, json};

use crate::limits::{Account, Login, Machine, Redeem, accounts, routed};
use crate::merge::{Merged, Reported, SavingsStatus, merge, source_messages};
use crate::pools::{Pace, pools};
use crate::window::{Window, iso};
use crate::wire::{LimitSource, Limits, Provider, Summary};

fn bucket(day: &str, model: &str, cost: f64, output: f64) -> Value {
    json!({
        "day": day, "provider": "claude", "model": model, "costUsd": cost,
        "totals": {
            "uncachedInputTokens": 0, "cachedInputTokens": 0, "cacheCreationTokens": 0,
            "outputTokens": output, "reasoningTokens": 0,
        },
        "costSource": "modelPriced", "records": 1, "unpricedRecords": 0, "sessions": 1,
    })
}

fn source(home: &str, status: &str, sessions: u64) -> Value {
    json!({
        "fingerprint": {
            "hostId": "host", "provider": "claude", "resolvedHomePath": home, "volumeId": "1",
        },
        "status": status, "distinctSessions": sessions, "malformedRecords": 0, "message": null,
    })
}

fn summary(read_at: &str, sources: Vec<Value>, buckets: Vec<Value>) -> Summary {
    serde_json::from_value(json!({
        "contractVersion": 6, "readAt": read_at, "sources": sources, "buckets": buckets,
    }))
    .unwrap()
}

fn merged(summaries: &[(&str, &Summary)]) -> Merged {
    merge(
        summaries
            .iter()
            .map(|(name, summary)| Reported { environment: name, label: name, summary })
            .collect(),
    )
}

const EARLY: &str = "2026-03-05T10:00:00.000Z";
const LATE: &str = "2026-03-05T11:00:00.000Z";

#[test]
fn adds_up_days_models_and_providers() {
    let mut codex = bucket("2026-03-05", "gpt", 9.0, 50.0);
    codex["provider"] = "codex".into();
    let mut home = source("/codex", "ok", 1);
    home["fingerprint"]["provider"] = "codex".into();
    let usage = summary(
        EARLY,
        vec![source("/a", "ok", 3), home],
        vec![
            bucket("2026-03-04", "opus", 2.0, 100.0),
            bucket("2026-03-05", "opus", 1.0, 200.0),
            bucket("2026-03-05", "haiku", 3.0, 10.0),
            codex,
        ],
    );
    let total = merged(&[("one", &usage)]);
    assert_eq!((total.total.cost, total.total.tokens, total.sessions), (15.0, 360.0, 4));
    let providers: Vec<_> = total.providers.iter().map(|p| (p.provider, p.sessions)).collect();
    assert_eq!(providers, [(Provider::Codex, 1), (Provider::Claude, 3)]);
    // Equal cost falls back to tokens.
    let models: Vec<_> = total.models.iter().map(|m| m.model.as_str()).collect();
    assert_eq!(models, ["gpt", "opus", "haiku"]);
    let day = &total.daily["2026-03-05"];
    assert_eq!(day.total.cost, 13.0);
    assert_eq!(day.by_provider[&Provider::Claude].tokens, 210.0);
}

#[test]
fn copilot_history_uses_the_servers_api_cost_and_total_tokens() {
    let mut home = source("/sessions", "ok", 1);
    home["fingerprint"]["provider"] = "githubCopilot".into();
    let mut usage = bucket("2026-03-05", "claude-sonnet-5.6", 0.25, 100.);
    usage["provider"] = "githubCopilot".into();
    usage["totals"]["cachedInputTokens"] = 20.into();
    usage["totals"]["reasoningTokens"] = 15.into();
    let report = summary(EARLY, vec![home], vec![usage]);
    let total = merged(&[("one", &report)]);
    let row = &total.daily["2026-03-05"].by_provider[&Provider::Copilot];
    assert_eq!((row.cost, row.tokens), (0.25, 120.));
}

#[test]
fn counts_a_shared_folder_once_and_prefers_a_full_reading() {
    let full =
        summary(EARLY, vec![source("/a", "ok", 2)], vec![bucket("2026-03-05", "opus", 2.0, 1.0)]);
    let partial = summary(
        LATE,
        vec![source("/a", "partial", 5)],
        vec![bucket("2026-03-05", "opus", 99.0, 1.0), bucket("2026-03-06", "opus", 1.0, 1.0)],
    );
    let total = merged(&[("one", &full), ("two", &partial)]);
    // The newer partial scan adds the day the full one lacks, and nothing it already has.
    assert_eq!((total.total.cost, total.sessions), (3.0, 5));
    assert_eq!(total.duplicates, ["two: /a"]);
}

#[test]
fn one_folder_reached_two_ways_is_one_folder() {
    let with_id = |home: &str| {
        let mut source = source(home, "ok", 1);
        source["fingerprint"]["physicalSourceId"] = "disk-7".into();
        source
    };
    let read = |home: &str, cost: f64| {
        let mut bucket = bucket("2026-03-05", "opus", cost, 1.0);
        bucket["sourcePath"] = home.into();
        bucket
    };
    let usage = summary(
        EARLY,
        vec![with_id("C:/claude"), with_id("/mnt/c/claude")],
        vec![read("C:/claude", 4.0), read("/mnt/c/claude", 4.0)],
    );
    assert_eq!(merged(&[("one", &usage)]).total.cost, 4.0);
}

#[test]
fn leaves_out_servers_it_cannot_read() {
    let mut old =
        summary(EARLY, vec![source("/a", "ok", 1)], vec![bucket("2026-03-05", "m", 1.0, 1.0)]);
    old.contract_version = 3;
    let total = merged(&[("old", &old)]);
    assert_eq!(total.total.cost, 0.0);
    assert!(total.mismatches[0].server_behind);
}

#[test]
fn a_newer_servers_unknown_provider_does_not_lose_the_rest() {
    let mut unknown = bucket("2026-03-05", "m", 5.0, 1.0);
    unknown["provider"] = "brand-new".into();
    let usage = summary(
        EARLY,
        vec![source("/a", "ok", 1)],
        vec![unknown, bucket("2026-03-05", "m", 1.0, 1.0)],
    );
    assert_eq!(merged(&[("one", &usage)]).total.cost, 1.0);
}

#[test]
fn unpriced_records_make_cost_and_savings_unknown() {
    let mut free = bucket("2026-03-05", "local", 0.0, 100.0);
    free["costSource"] = "unpriced".into();
    free["unpricedRecords"] = 1.into();
    free["totals"]["cachedInputTokens"] = 50.into();
    let unknown = summary(EARLY, vec![source("/a", "ok", 1)], vec![free.clone()]);
    let total = merged(&[("one", &unknown)]);
    assert!(total.models[0].cost_unknown());
    assert_eq!(total.models[0].unpriced_tokens, 150.0);
    assert_eq!(total.savings.status(), SavingsStatus::Unavailable);

    let mut priced = bucket("2026-03-05", "opus", 1.0, 1.0);
    priced["totals"]["cachedInputTokens"] = 10.into();
    priced["cacheSavingsUsd"] = 2.into();
    let mixed = summary(EARLY, vec![source("/a", "ok", 1)], vec![free, priced]);
    let savings = merged(&[("one", &mixed)]).savings;
    assert_eq!((savings.status(), savings.amount), (SavingsStatus::Partial, 2.0));
}

#[test]
fn source_messages_count_a_folder_once() {
    let mut bad = source("/a", "partial", 0);
    bad["malformedRecords"] = 2.into();
    bad["message"] = "Disk error. 2 malformed or inconsistent usage record(s) were skipped; usage may be incomplete.".into();
    let one = summary(EARLY, vec![bad.clone()], vec![]);
    let two = summary(LATE, vec![bad], vec![]);
    let sources: Vec<_> = one.sources.iter().chain(&two.sources).collect();
    let messages = source_messages(sources, |count| format!("{count} skipped"));
    assert_eq!(messages, ["Disk error.", "2 skipped"]);
}

#[test]
fn windows_cover_whole_days_and_the_past_24_hours() {
    let now = 1_772_712_345_678;
    let month = Window::new(30, now);
    assert_eq!(month.periods().len(), 30);
    assert_eq!(month.periods().last(), Some(&month.until_day));
    let day = Window::new(1, now);
    let hours = day.periods();
    assert_eq!(hours.len(), 24);
    assert_eq!(Value::from(hours[0].as_str()), day.input()["sinceTime"]);
    assert!(hours[0].ends_with(":00.000Z"));
    assert_eq!(iso(now), "2026-03-05T12:05:45.678Z");
}

fn limits(checked_at: &str, windows: Value) -> Limits {
    serde_json::from_value(json!({ "checkedAt": checked_at, "windows": windows })).unwrap()
}

fn window(id: &str, kind: &str, used: f64, resets_at: &str, minutes: u32) -> Value {
    json!({
        "id": id, "kind": kind, "label": id, "usedPercent": used, "resetsAt": resets_at,
        "windowDurationMins": minutes,
    })
}

fn login(instance: &str, driver: &str, email: Option<&str>, limits: Limits) -> Login {
    Login {
        instance: instance.into(),
        driver: driver.into(),
        name: None,
        accent: None,
        enabled: true,
        usable: true,
        authenticated: true,
        email: email.map(Into::into),
        workspace: None,
        plan: None,
        endpoint: None,
        limits: Some(limits),
        shares_subscription: false,
    }
}

fn machine(name: &str, logins: Vec<Login>) -> Machine {
    Machine { environment: name.into(), label: name.into(), logins, sources: Vec::new() }
}

const NOW: i64 = 1_772_712_000_000; // 2026-03-05T12:00:00Z
const HALFWAY: &str = "2026-03-05T14:30:00Z";

#[test]
fn an_account_on_two_machines_is_one_with_the_freshest_figures() {
    let read = |at: &str, used: f64| {
        limits(at, json!([window("five_hour", "session", used, HALFWAY, 300)]))
    };
    let machines = [
        machine("one", vec![login("claude", "claudeAgent", Some("me@x.dev"), read(EARLY, 10.0))]),
        machine("two", vec![login("claude", "claudeAgent", Some("Me@x.dev "), read(LATE, 40.0))]),
    ];
    let found = accounts(&machines);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].environments.len(), 2);
    let pool = &pools(found, NOW)[0];
    assert_eq!((pool.windows[0].remaining, pool.windows[0].time_left), (60, Some(50)));
    assert_eq!(pool.windows[0].pace, Some(Pace::Under));
}

#[test]
fn an_address_in_two_workspaces_stays_apart() {
    let read = || limits(EARLY, json!([window("primary", "session", 10.0, HALFWAY, 300)]));
    let in_workspace = |instance: &str, workspace: Option<&str>| Login {
        workspace: workspace.map(Into::into),
        ..login(instance, "codex", Some("me@x.dev"), read())
    };
    let logins =
        vec![in_workspace("a", Some("w1")), in_workspace("b", Some("w2")), in_workspace("c", None)];
    assert_eq!(accounts(&[machine("one", logins)]).len(), 3);
}

fn pooled(driver: &str, plans: &[(&str, f64)]) -> i64 {
    let logins = plans.iter().enumerate().map(|(at, (plan, used))| {
        let windows = json!([window("primary", "session", *used, HALFWAY, 300)]);
        let email = format!("{at}@x.dev");
        Login {
            plan: Some((*plan).into()),
            ..login("x", driver, Some(&email), limits(EARLY, windows))
        }
    });
    pools(accounts(&[machine("one", logins.collect())]), NOW)[0].windows[0].remaining
}

#[test]
fn known_plans_weigh_by_size_and_unknown_ones_count_once() {
    let (plus, pro) = ("ChatGPT Plus Subscription", "ChatGPT Pro 200 Subscription");
    assert_eq!(pooled("codex", &[(plus, 100.0), (pro, 0.0)]), 95);
    assert_eq!(pooled("codex", &[("Team", 100.0), (pro, 0.0)]), 50);
}

#[test]
fn a_spent_week_blocks_the_session() {
    let week = "2026-03-07T12:00:00Z";
    let windows = json!([
        window("five_hour", "session", 20.0, HALFWAY, 300),
        window("seven_day", "weekly", 100.0, week, 10080),
    ]);
    let found =
        accounts(&[machine("one", vec![login("c", "claudeAgent", None, limits(EARLY, windows))])]);
    let session = &pools(found, NOW)[0].windows[0];
    assert_eq!((session.remaining, session.pace), (0, None));
    assert_eq!(session.refills[0].at, crate::pools::resets_at(&session.members[0].window).unwrap());
    assert_eq!(session.members[0].window.resets_at.as_deref(), Some(week));
}

#[test]
fn cursor_hides_a_total_its_parts_already_say() {
    let at = "2026-03-20T12:00:00Z";
    let windows = json!([
        window("totalPercentUsed", "monthly", 30.0, at, 43200),
        window("apiPercentUsed", "monthly", 50.0, at, 43200),
        window("autoPercentUsed", "monthly", 10.0, at, 43200),
    ]);
    let found =
        accounts(&[machine("one", vec![login("c", "cursor", None, limits(EARLY, windows))])]);
    let pool = &pools(found, NOW)[0];
    let shown: Vec<_> = pool.shown().into_iter().map(|w| pool.describe(w).0).collect();
    assert_eq!(shown, [Some("Cursor Models"), Some("Other Models")]);
}

fn hub(accounts: Value) -> LimitSource {
    serde_json::from_value(json!({
        "id": "hub", "kind": "cliproxy", "label": "Hub", "checkedAt": LATE,
        "endpoint": "https://hub.example.com", "accounts": accounts,
    }))
    .unwrap()
}

#[test]
fn a_hub_redeems_the_credit_of_an_account_it_shares() {
    let windows = json!([window("primary", "session", 10.0, HALFWAY, 300)]);
    let mut one = machine(
        "one",
        vec![login("codex", "codex", Some("me@x.dev"), limits(EARLY, windows.clone()))],
    );
    one.sources = vec![hub(json!([{
        "id": "me.json", "driver": "codex", "email": "me@x.dev",
        "usageLimits": {
            "checkedAt": LATE, "windows": windows,
            "resetCredits": { "availableCount": 1, "nextCreditId": "c1" },
        },
    }]))];
    let found: Vec<Account> = accounts(&[one]);
    assert_eq!(found.len(), 1);
    assert!(matches!(&found[0].redeem, Some(Redeem::Hub { credit, .. }) if credit == "c1"));
    assert_eq!(found[0].source, None);
}

#[test]
fn a_hub_routes_a_model_to_the_accounts_that_list_it() {
    let account = |id: &str, driver: &str, models: Value| {
        json!({
            "id": id, "driver": driver, "models": models,
            "usageLimits": { "checkedAt": LATE, "windows": [] },
        })
    };
    let hub = hub(json!([
        account("a", "codex", json!(["gpt-5.2"])),
        account("b", "codex", json!(["gpt-4"])),
        account("c", "claudeAgent", json!(["opus-4"])),
    ]));
    let ids = |model: &str| -> Vec<String> {
        let hubs = routed(&[&hub], "codex", Some(model));
        hubs[0].accounts.iter().map(|account| account.id.clone()).collect()
    };
    assert_eq!(ids("gpt-5.2(high)"), ["a"]);
    assert_eq!(ids("opus-4[1m]"), ["c"]);
    assert_eq!(ids("alias"), ["a", "b"]);
}

#[test]
fn gridlines_are_round_and_reach_the_peak() {
    use crate::chart::scale;
    assert_eq!(scale(87.0, 0.01), [0.0, 50.0, 100.0]);
    assert_eq!(scale(0.0, 0.01), [0.0]);
    // Steps below a cent, or below one token, would repeat their labels.
    assert_eq!(scale(2.0, 1.0), [0.0, 1.0, 2.0]);
}

#[test]
fn a_curve_meets_its_values_and_stays_between_them() {
    let line = crate::chart::curve(&[0.0, 0.0, 1.0, 0.2, 0.2], 241);
    assert_eq!([line[0], line[60], line[120], line[180], line[240]], [0.0, 0.0, 1.0, 0.2, 0.2]);
    assert!(line.iter().all(|height| (0.0..=1.0).contains(height)));
    assert!(line[180..].iter().all(|height| (height - 0.2).abs() < 1e-6));
    assert_eq!(crate::chart::curve(&[0.4], 3), [0.4; 3]);
}

#[test]
fn the_meter_shows_the_hub_when_a_login_cannot_be_read() {
    let tr = t3_prefs::tr(&t3_core::App::default());
    let read = |used: f64| {
        json!({ "checkedAt": LATE, "windows": [
        window("seven_day", "weekly", used, "2026-03-07T12:00:00Z", 10080),
    ] })
    };
    let own: Limits = serde_json::from_value(read(85.0)).unwrap();
    let mut one = machine("one", vec![login("codex", "codex", Some("me@x.dev"), own)]);
    one.logins[0].endpoint = Some("https://hub.example.com".into());
    one.sources = vec![hub(json!([
        { "id": "a", "driver": "codex", "email": "a@x.dev", "usageLimits": read(20.0) },
        { "id": "b", "driver": "codex", "email": "b@x.dev", "usageLimits": read(60.0) },
    ]))];
    one.sources[0].origin = one.logins[0].endpoint.clone();
    let meter = |one: &Machine| crate::meter::resolve(&tr, one, "codex", None, NOW).unwrap();

    let alone = meter(&one);
    assert_eq!(alone.groups[0].readings[0].left, 15);
    assert_eq!(alone.groups[0].readings[0].tone, crate::meter::Tone::Low);

    let failed =
        json!({ "checkedAt": LATE, "windows": [], "unavailable": { "reason": "probeFailed" } });
    one.logins[0].limits = Some(serde_json::from_value(failed).unwrap());
    let pooled = &meter(&one).groups[0].readings[0];
    assert_eq!((pooled.left, pooled.accounts, pooled.members.len()), (60, 2, 2));

    one.sources.clear();
    let nothing = meter(&one);
    assert!(nothing.groups.is_empty() && nothing.notice.is_some());
}
