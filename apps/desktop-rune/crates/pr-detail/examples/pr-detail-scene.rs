//! The panel over made-up pull requests, without a server:
//! `cargo run -p t3-pr-detail --example pr-detail-scene -- --settle --snap out.png`.
//! `STATE=failing|ready|conflict|draft|merged|closed|behind|workflows|queue|stack|gitlab|missing`
//! picks the pull request, `TAB=2` opens the timeline, `TAB=4 OPEN=1` an artifact, `BESIDE=1` puts it next to a thread.

#[path = "../../images/examples/support/pictures.rs"]
mod pictures;

use rune::{Cx, El, Tx, el};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};

struct Scene {
    environment: EnvironmentId,
    url: String,
}

fn main() {
    t3_core::demo::run("Pull request", (760.0, 900.0), setup, view);
}

fn setup(app: &mut App) {
    t3_ui::register(app);
    t3_prefs::register_in(app, &std::env::temp_dir().join("pr-detail-scene"));
    t3_store::register(app);
    t3_markdown::register(app);
    t3_pr_code::register(app);
    t3_pr_detail::register(app);
    t3_images::register(app);
    if std::env::var("THEME").is_ok_and(|theme| theme == "light") {
        t3_settings_appearance::register(app);
        let light = t3_settings_appearance::library::Mode::Light;
        t3_settings_appearance::library::set_mode(app, &mut Tx::default(), light);
    }
    let shown = t3_store::fixtures::fill(app);
    let environment = shown.long.environment.clone();
    if std::env::var("BESIDE").is_ok() {
        app.route = t3_core::Route::Thread(shown.long);
    }
    let state = std::env::var("STATE").unwrap_or_default();
    let url = match state.as_str() {
        "gitlab" => "https://gitlab.com/acme/atlas/-/merge_requests/482",
        _ => "https://github.com/acme/atlas/pull/482",
    };
    if state != "missing" {
        let layers = if state == "stack" { stack() } else { Value::Null };
        let threads = json!({ "threads": [] });
        let parts = [detail(&state, url), activity(), layers, threads];
        t3_pr_detail::seed(app, &environment, url, parts);
        if state != "no-artifacts" {
            let open = std::env::var("OPEN").ok().and_then(|open| open.parse().ok());
            t3_pr_detail::seed_artifacts(app, &environment, url, artifacts(), open);
        }
    }
    app.insert(Scene { environment, url: url.to_owned() });
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let scene = app.get::<Scene>();
    let tab = std::env::var("TAB").ok().and_then(|tab| tab.parse::<usize>().ok()).unwrap_or(0);
    el().w_full()
        .h_full()
        .on_mount(move |app: &mut App, tx: &mut Tx| {
            let Scene { environment, url } = app.get::<Scene>();
            let (environment, url) = (environment.clone(), url.clone());
            t3_pr_detail::show(app, tx, &environment, &url, tab);
        })
        .child(t3_pr_detail::panel(app, cx, &scene.environment, &scene.url))
}

fn artifacts() -> Value {
    let item = |number: u64, name: &str, markdown: Option<&str>, html: Option<&str>| {
        json!({ "number": number, "name": name, "author": "mira", "commitSha": "4f1c2a9e77",
            "markdown": markdown, "htmlUpdatedAt": html })
    };
    let report = "## Coverage\n\nLines went from **81.2 %** to **83.9 %**.\n\n\
        | Package | Before | After |\n| :-- | --: | --: |\n| store | 78 % | 84 % |\n\
        | sync | 80 % | 83 % |\n";
    json!({
        "items": [
            item(1, "coverage.md", Some(report), None),
            item(2, "bundle-size-report.html", None, Some("2026-12-24T18:40:00Z")),
            item(3, "screenshots-of-every-changed-page-in-light-and-dark-mode.zip", None, None),
        ],
        "hasNextPage": true,
        "html": "<!doctype html>\n<h1>Bundle size</h1>\n<p>main.js: 412 kB</p>\n",
    })
}

fn person(login: &str) -> Value {
    json!({ "login": login, "isBot": login.ends_with("-bot"), "name": null,
        "avatarUrl": pictures::person(login) })
}

fn checks(state: &str) -> Value {
    let check = |name: &str, status: &str| {
        json!({ "name": name, "status": status, "description": null,
            "url": format!("https://github.com/acme/atlas/actions/runs/90{}", name.len()) })
    };
    let (unit, e2e) = match state {
        "failing" | "" | "conflict" => ("failure", "pending"),
        "workflows" => ("action-required", "action-required"),
        _ => ("success", "success"),
    };
    json!([
        check("Lint and types", "success"),
        check("Unit tests (linux, node 24)", unit),
        check("End to end tests against the staging relay with a very long matrix name", e2e),
        check("Preview deploy", "skipped"),
        check("Build desktop", "success"),
        check("Build mobile", "success"),
    ])
}

fn detail(state: &str, url: &str) -> Value {
    let all = json!([
        "merge",
        "ready",
        "draft",
        "close",
        "reopen",
        "delete-branch",
        "update-branch",
        "enable-auto-merge",
        "disable-auto-merge",
        "revert",
        "approve-workflows"
    ]);
    let verdicts = json!(["comment", "approve", "request-changes"]);
    let done = matches!(state, "merged" | "closed");
    json!({
        "provider": if state == "gitlab" { "gitlab" } else { "github" },
        "capabilities": {
            "diff": true, "comment": true, "actions": all,
            "mergeMethods": ["squash", "merge", "rebase"], "deleteBranch": true,
            "updateMethods": ["merge", "rebase"], "reactions": true,
            "review": { "inlineComment": true, "reply": true, "resolve": true, "verdicts": verdicts },
            "reviewers": { "request": true, "listCandidates": true, "searchCandidates": true },
            "edit": { "changeRequest": true, "comment": true, "maintainerEdits": true },
            "stacks": true, "stackActions": state == "stack", "stackAutoMerge": state == "stack",
            "labels": true, "artifacts": true
        },
        "viewerPermissions": {
            "stackRebase": true, "actions": all, "comment": true, "resolve": true,
            "verdicts": verdicts, "requestReviewers": true, "updateMethods": ["merge", "rebase"],
            "labels": true, "editChangeRequest": true, "maintainerEdits": true,
            "approvalAdvisory": false
        },
        "projectId": "atlas", "workspaceRoot": "/work/atlas", "repository": "acme/atlas",
        "number": 482,
        "title": "Keep unsent drafts when a thread moves between machines",
        "body": BODY, "url": url, "author": person("mira"),
        "state": match state { "merged" => "merged", "closed" => "closed", _ => "open" },
        "isDraft": state == "draft",
        "mergeability": if state == "conflict" { "conflicting" } else { "mergeable" },
        "additions": 1284, "deletions": 96, "changedFiles": 23,
        "headBranch": "mira/keep-drafts-across-machines", "headRepositoryNameWithOwner": "acme/atlas",
        "headSha": "4f1c2a9e77", "baseBranch": "main",
        "createdAt": "2026-12-21T09:10:00Z", "updatedAt": "2026-12-24T18:40:00Z",
        "mergedAt": (state == "merged").then_some("2026-12-24T18:40:00Z"),
        "mergedBy": (state == "merged").then(|| person("jonas")),
        "closedAt": done.then_some("2026-12-24T18:40:00Z"),
        "reviewers": [person("jonas"), person("priya")],
        "labels": [{ "name": "sync", "color": "1d76db" }, { "name": "needs docs", "color": "fbca04" }],
        "checks": checks(state),
        "mergeCapabilities": { "merge": true, "squash": true, "rebase": true, "fast-forward": false },
        "viewer": "sam",
        "baseComparison": if state == "behind" { "behind" } else { "up-to-date" },
        "behindBy": (state == "behind").then_some(7),
        "autoMergeEnabled": matches!(state, "armed" | "queue"),
        "autoMergeMethod": (state == "armed").then_some("squash"),
        "mergeQueue": (state == "queue").then(|| json!({ "state": "awaiting-checks", "position": 2 })),
        "workflowApprovalsRequired": (state == "workflows").then_some(2),
        "reviewDecision": if state == "ready" { "approved" } else { "changes-requested" },
        "maintainerCanModify": true, "visibility": "private"
    })
}

const BODY: &str = "## Problem

A draft typed on the laptop vanished when the thread was opened on the desktop, because drafts were
keyed by machine.

## Fix

- Drafts are keyed by thread and carry the time they were typed
- The newest one wins, and the older one stays in history
- [x] Works offline
- [ ] Documented

See `packages/client-runtime/src/state/drafts.ts` for the merge rule.
<!-- template note that nobody should see -->";

fn activity() -> Value {
    let comment = |id: &str, kind: &str, who: &str, at: &str, body: &str, state: Option<&str>| {
        json!({ "id": id, "kind": kind, "author": person(who), "body": body,
            "createdAt": format!("2026-12-{at}:00Z"), "url": format!("https://github.com/x#{id}"),
            "path": null, "reviewState": state, "reactions": [] })
    };
    let mut liked = comment(
        "c1",
        "issue-comment",
        "priya",
        "22T10:00",
        "Tried it with two machines on a slow link and the draft came through both ways.",
        None,
    );
    liked["reactions"] = json!([
        { "content": "thumbs-up", "count": 3, "actors": [person("sam"), person("mira")], "viewerHasReacted": true },
        { "content": "rocket", "count": 1, "actors": [person("jonas")], "viewerHasReacted": false },
    ]);
    let long = "The merge rule reads well, but I would like the older draft to stay reachable.\n\n"
        .repeat(8);
    let commit = |oid: &str, at: &str, words: &str, plus: u32, minus: u32| {
        json!({ "oid": oid, "messageHeadline": words, "committedDate": format!("2026-12-{at}:00Z"),
            "additions": plus, "deletions": minus })
    };
    json!({
        "currentApprovers": null, "author": person("mira"), "reviewers": null,
        "comments": [
            liked,
            comment("c2", "issue-comment", "mira", "22T10:30", "Thanks, that was the case I could not test here.", None),
            comment("c3", "issue-comment", "coverage-bot", "22T11:00", "Coverage went up by 0.4%.", None),
            comment("r1", "review", "jonas", "23T09:00", &long, Some("CHANGES_REQUESTED")),
            comment("r2", "review", "priya", "24T12:00", "", Some("APPROVED")),
            comment("c4", "issue-comment", "sam", "24T13:00", "I can take the docs part.", None),
        ],
        "commentCount": 9, "commentsTruncated": false,
        "reviewThreads": [
            { "id": "t1", "path": "packages/client-runtime/src/state/drafts.ts", "line": 88,
              "isResolved": false, "isOutdated": false, "canResolve": true, "commentCount": 5,
              "comments": [
                comment("t1a", "review-comment", "jonas", "23T09:01", "What happens when both clocks disagree by more than a minute?", None),
                comment("t1b", "review-comment", "mira", "23T14:00", "The server stamps it on arrival, so only its clock counts.", None),
              ] },
            { "id": "t2", "path": "apps/server/src/drafts/store.ts", "line": 12,
              "isResolved": true, "isOutdated": true, "canResolve": true, "commentCount": 1,
              "comments": [comment("t2a", "review-comment", "jonas", "23T09:02", "This **import** is unused.", None)] },
        ],
        "overviewThreads": [],
        "commits": [
            commit("9b1f04c2aa", "21T09:00", "Key drafts by thread instead of machine", 640, 80),
            commit("77d0c1e3bb", "22T16:00", "Keep the older draft in history", 420, 12),
            commit("4f1c2a9e77", "24T08:00", "Stamp drafts on arrival so clocks on two machines can disagree without losing text", 224, 4),
        ],
        "reactions": [{ "content": "heart", "count": 2, "actors": [person("jonas"), person("priya")], "viewerHasReacted": false }]
    })
}

fn stack() -> Value {
    let layer = |number: u64, title: &str, branch: &str, state: &str| {
        json!({ "number": number, "title": title, "isDraft": false, "headSha": format!("{number}abc"),
            "headBranch": branch, "state": state })
    };
    json!({ "number": 12, "url": "https://github.com/acme/atlas/stacks/12", "base": "main", "layers": [
        layer(480, "Stamp drafts on the server", "mira/stamp-drafts", "merged"),
        layer(481, "Move drafts out of local storage", "mira/drafts-store", "open"),
        layer(482, "Keep unsent drafts when a thread moves between machines", "mira/keep-drafts", "open"),
        layer(483, "Show older drafts in history", "mira/draft-history", "open"),
    ] })
}
