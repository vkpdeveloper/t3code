//! The code tab over a made-up pull request, without a server:
//! `cargo run -p t3-pr-code --example pr-code-scene -- --settle --snap out.png`.
//! `SHOW=guide` opens the guide instead. `STATE=loading|failed|empty|raw|gitlab|read-only|unlinked`
//! changes the pull request, and `STATE=none|running|broken|stale` its guide. `BESIDE=1` puts it
//! next to a thread, `FOLDED=1` starts with the files folded, `TREE=1` opens the file tree, `SPLIT=1`
//! draws the diff side by side. `BIG=60` is a change of that many long files, to measure scrolling:
//! `BIG=60 ... --script wheel.json --frames 240` prints the time a frame takes.

use rune::{Cx, El, Tx, el};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::{client, ui_state};
use t3_settings_appearance::library::Mode;

struct Scene {
    environment: EnvironmentId,
    url: String,
}

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

fn main() {
    t3_core::demo::run("Pull request code", (1180.0, 900.0), setup, view);
}

fn setup(app: &mut App) {
    t3_ui::register(app);
    let prefs = std::env::temp_dir().join(match var("PREFS").as_str() {
        "" => format!("pr-code-scene-{}", std::process::id()),
        kept => format!("pr-code-scene-{kept}"),
    });
    t3_prefs::register_in(app, &prefs);
    t3_store::register(app);
    t3_markdown::register(app);
    t3_diff::register(app);
    t3_pr_code::register(app);
    t3_settings_appearance::register(app);
    let light = std::env::var("THEME").is_ok_and(|theme| theme == "light");
    let mode = if light { Mode::Light } else { Mode::Dark };
    t3_settings_appearance::library::set_mode(app, &mut Tx::default(), mode);
    let shown = t3_store::fixtures::fill(app);
    let environment = shown.long.environment.clone();
    if !var("BESIDE").is_empty() {
        app.route = t3_core::Route::Thread(shown.long);
    }
    let url = match var("STATE").as_str() {
        "unlinked" => "https://github.com/acme/elsewhere/pull/7",
        "gitlab" => "https://gitlab.com/acme/atlas/-/merge_requests/482",
        _ => "https://github.com/acme/atlas/pull/482",
    };
    app.insert(Scene { environment, url: url.to_owned() });
}

fn arrive(app: &mut App, tx: &mut Tx) {
    if !var("TREE").is_empty() {
        ui_state::set(app, "pr-code.file-tree", &true);
    }
    if var("FOLDED").is_empty() {
        client::update(app, tx, |settings| settings.diff_files_collapsed = false);
    }
    if !var("SPLIT").is_empty() {
        client::update(app, tx, |settings| settings.diff_layout = client::DiffLayout::Split);
    }
    let Scene { environment, url } = app.get::<Scene>();
    let (environment, url) = (environment.clone(), url.clone());
    let state = var("STATE");
    if state == "unlinked" {
        return;
    }
    let mut feed = |method: &str, answer: Value| {
        t3_pr_code::feed(app, tx, &environment, &url, method, answer);
    };
    feed("pullRequests.detail", detail(&state, &url));
    feed("pullRequests.activity", activity());
    match state.as_str() {
        "loading" => {}
        _ if big() > 0 => {
            feed("diff", json!({ "patch": big_patch(), "truncated": false, "nextCursor": null }));
            feed(
                "pullRequests.diffFileContents",
                json!({ "path": "src/area0/module7.ts",
                "newContents": big_text() }),
            );
        }
        "failed" => feed("diff", json!("not a page")),
        "empty" => feed("diff", json!({ "patch": "", "truncated": false, "nextCursor": null })),
        "raw" => feed(
            "diff",
            json!({
                "patch": "Submodule vendor/fonts 1c0de..2b1ff:\n  > Update the font files\n",
                "truncated": false, "nextCursor": null,
            }),
        ),
        _ => {
            feed(
                "diff",
                json!({ "patch": first_page(), "truncated": false, "nextCursor": "2",
                "withheldFilesReadable": true }),
            );
            feed(
                "diff",
                json!({ "patch": second_page(), "truncated": true, "nextCursor": null,
                "withheldFilesReadable": true,
                "omittedFileStats": [{ "path": "bun.lock", "additions": 4210, "deletions": 3877 }] }),
            );
        }
    }
    feed(
        "pullRequests.filesViewed",
        json!({ "truncated": false, "files": [
        { "path": "docs/retries.md", "state": "viewed" },
        { "path": "src/client/retry.ts", "state": "dismissed" },
    ] }),
    );
    if var("SHOW") == "guide" {
        feed("pullRequests.reviewGuide", guide(&state));
    }
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let Scene { environment, url } = app.get::<Scene>();
    let tab = match var("SHOW").as_str() {
        "guide" => t3_pr_code::guide_tab(app, cx, environment, url),
        _ => t3_pr_code::tab(app, cx, environment, url),
    };
    let review = t3_pr_code::review_button(app, cx, environment, url);
    el().w_full()
        .h_full()
        .on_mount(arrive)
        .child(tab)
        .child(el().pin(None, None, Some(16.0), Some(16.0)).child(review))
}

fn detail(state: &str, url: &str) -> Value {
    let may = state != "read-only";
    let verdicts = if may { json!(["comment", "approve", "request-changes"]) } else { json!([]) };
    json!({
        "provider": if state == "gitlab" { "gitlab" } else { "github" },
        "capabilities": {
            "diff": true, "comment": true, "reactions": true, "viewedFiles": "host",
            "withheldFileDiff": true,
            "review": { "inlineComment": true, "rangeComment": true, "reply": true,
                "resolve": true, "verdicts": verdicts },
            "edit": { "comment": true },
        },
        "viewerPermissions": { "comment": may, "resolve": may, "verdicts": verdicts,
            "approvalAdvisory": true },
        "number": 482, "title": "Retry failed uploads instead of dropping them", "url": url,
        "state": "open", "isDraft": false, "changedFiles": 7, "headBranch": "retry-uploads",
        "headSha": "9f2c41d", "baseBranch": "main", "viewer": "mira",
    })
}

fn comment(id: &str, login: &str, body: &str) -> Value {
    json!({ "id": id, "author": { "login": login, "isBot": login.ends_with("bot") },
        "body": body, "createdAt": "2026-12-24T10:12:00Z",
        "url": "https://github.com/acme/atlas/pull/482#discussion_r1", "reactions": [] })
}

fn activity() -> Value {
    let mut first = comment(
        "c1",
        "theo",
        "Should this give up on a `413`? Sending the same file again cannot work, and the person waits through **five** tries for nothing.",
    );
    first["reactions"] = json!([
        { "content": "thumbs-up", "count": 2, "actors": ["mira", "julius"], "viewerHasReacted": true },
        { "content": "eyes", "count": 1, "actors": ["julius"], "viewerHasReacted": false },
    ]);
    let suggested = "It could stop there:\n\n```suggestion\n    if (response.status === 413) throw new TooLarge(file);\n    if (response.ok) return response;\n```\n\nThe rest can stay.";
    let commit = |oid: &str, headline: &str, date: &str| json!({ "oid": oid, "messageHeadline": headline, "committedDate": date, "changedFiles": 3 });
    json!({
        "reviewThreads": [
            { "id": "t1", "path": "src/client/upload.ts", "line": 14, "side": "right",
              "isResolved": false, "isOutdated": false, "commentCount": 5,
              "nextCommentsCursor": "more",
              "comments": [first, comment("c2", "review-bot", suggested)] },
            { "id": "t2", "path": "src/client/retry.ts", "line": 6, "side": "right",
              "isResolved": true, "isOutdated": false,
              "comments": [comment("c3", "julius", "Is a second enough here?"),
                           comment("c4", "mira", "It doubles each time, so yes.")] },
            { "id": "t3", "path": "src/client/queue.ts", "line": 88, "side": "right",
              "isResolved": false, "isOutdated": true,
              "comments": [comment("c5", "theo", "This file is gone now, is the limit kept anywhere?")] },
        ],
        "commits": [
            commit("1c0de5a7b", "Add a retry helper with growing waits", "2026-12-22T09:00:00Z"),
            commit("2b1ffa90c", "Use it for uploads", "2026-12-23T09:00:00Z"),
            commit("9f2c41d3e", "Say how long it waits in the docs, and stop at five tries so a broken server is not asked forever", "2026-12-24T09:00:00Z"),
        ],
    })
}

fn first_page() -> String {
    let long = (1..=60).map(|n| format!("+| {n} | waits {} ms before the next try |\n", n * 50));
    format!(
        "diff --git a/src/client/upload.ts b/src/client/upload.ts
index 1111111..2222222 100644
--- a/src/client/upload.ts
+++ b/src/client/upload.ts
@@ -1,16 +1,22 @@
 import {{ request }} from \"./http\";
+import {{ retry }} from \"./retry\";
 import type {{ Upload }} from \"./types\";
 
 const PART_SIZE = 8 * 1024 * 1024;
 
-export async function upload(file: File): Promise<Upload> {{
-  const response = await request(\"/uploads\", {{ method: \"POST\", body: file }});
-  if (!response.ok) throw new Error(\"The upload failed\");
-  return response.json();
+export async function upload(file: File, signal?: AbortSignal): Promise<Upload> {{
+  const response = await retry(async (attempt) => {{
+    const headers = {{ \"x-attempt\": String(attempt) }};
+    const response = await request(\"/uploads\", {{ method: \"POST\", body: file, headers, signal }});
+    if (response.status >= 500) throw new Error(`The server answered ${{response.status}} while it was taking the file`);
+    if (response.ok) return response;
+    throw new Error(\"The upload failed\");
+  }}, {{ signal }});
+  return response.json();
 }}
 
 export function parts(file: File): number {{
-  return Math.ceil(file.size / PART_SIZE)
+  return Math.max(1, Math.ceil(file.size / PART_SIZE));
 }}
diff --git a/src/client/retry.ts b/src/client/retry.ts
new file mode 100644
index 0000000..3333333
--- /dev/null
+++ b/src/client/retry.ts
@@ -0,0 +1,17 @@
+import {{ sleep }} from \"../time\";
+
+const TRIES = 5;
+const FIRST_WAIT = 1000;
+
+/** Runs `work` again after a failure, waiting twice as long each time. */
+export async function retry<T>(work: (attempt: number) => Promise<T>): Promise<T> {{
+  for (let attempt = 1; ; attempt++) {{
+    try {{
+      return await work(attempt);
+    }} catch (error) {{
+      if (attempt === TRIES) throw error;
+      await sleep(FIRST_WAIT * 2 ** (attempt - 1));
+    }}
+  }}
+}}
+
diff --git a/docs/retries.md b/docs/retries.md
new file mode 100644
index 0000000..4444444
--- /dev/null
+++ b/docs/retries.md
@@ -0,0 +1,60 @@
{}",
        long.collect::<String>()
    )
}

fn big() -> usize {
    var("BIG").parse().unwrap_or(0)
}

/// Files of twelve hunks, each with lines that stay, go and come.
fn big_patch() -> String {
    let mut patch = String::new();
    for file in 1..=big() {
        let path = format!("src/area{}/module{file}.ts", file % 7);
        patch += &format!(
            "diff --git a/{path} b/{path}\nindex 1111111..2222222 100644\n--- a/{path}\n+++ b/{path}\n"
        );
        for hunk in 0..12 {
            let at = hunk * 60 + 1;
            let to = at + hunk * 2;
            patch += &format!("@@ -{at},16 +{to},18 @@ export function step{hunk}() {{\n");
            for n in 0..4 {
                patch += &format!(
                    "   const kept{n} = await store.read(\"key-{n}\", {{ fresh: true }});\n"
                );
            }
            for n in 0..8 {
                patch +=
                    &format!("-  if (kept{n}.size > {n}) return queue.add(kept{n}, \"slow\");\n");
            }
            for n in 0..10 {
                patch += &format!(
                    "+  if (kept{n}.size >= {n}) return queue.push(kept{n}, \"fast\", {n});\n"
                );
            }
            for n in 0..4 {
                patch += &format!("   log.debug(`step ${{kept{n}.name}} is done`);\n");
            }
        }
    }
    patch
}

/// The whole text of any file in [`big_patch`].
fn big_text() -> String {
    let mut text = String::new();
    for hunk in 0..12 {
        for n in 0..4 {
            text +=
                &format!("  const kept{n} = await store.read(\"key-{n}\", {{ fresh: true }});\n");
        }
        for n in 0..10 {
            text +=
                &format!("  if (kept{n}.size >= {n}) return queue.push(kept{n}, \"fast\", {n});\n");
        }
        for n in 0..4 {
            text += &format!("  log.debug(`step ${{kept{n}.name}} is done`);\n");
        }
        for n in 0..44 {
            text += &format!("  const same{n} = part({hunk}, {n});\n");
        }
    }
    text
}

fn second_page() -> &'static str {
    "diff --git a/src/old/queue.ts b/src/client/waiting.ts
similarity index 100%
rename from src/old/queue.ts
rename to src/client/waiting.ts
diff --git a/public/upload.png b/public/upload.png
index 5555555..6666666 100644
Binary files a/public/upload.png and b/public/upload.png differ
diff --git a/bun.lock b/bun.lock
index 7777777..8888888 100644
diff --git a/src/client/retry.test.ts b/src/client/retry.test.ts
new file mode 100644
index 0000000..9999999
--- /dev/null
+++ b/src/client/retry.test.ts
@@ -0,0 +1,5 @@
+import { retry } from \"./retry\";
+
+test(\"gives up after five tries\", async () => {
+  await expect(retry(() => Promise.reject(new Error(\"no\")))).rejects.toThrow(\"no\");
+});
"
}

fn guide(state: &str) -> Value {
    let run = match state {
        "running" => json!({ "_tag": "Running" }),
        "broken" => json!({ "_tag": "Failed", "headSha": "9f2c41d",
            "detail": "The model answered with text that is not a guide: unexpected end of input at line 1" }),
        _ => Value::Null,
    };
    let head = if state == "stale" { "aaaaaaa" } else { "9f2c41d" };
    let written = json!({
        "headSha": "9f2c41d", "generatedAt": "2026-12-24T11:00:00Z",
        "stops": [
            { "title": "How a failed request is tried again",
              "summary": "Every retry in this change goes through one helper. It runs the work, and after a failure waits a second, then two, then four. **After five tries** it gives up and passes the last error on.",
              "attention": { "kind": "tradeoff", "note": "Five tries take 15 seconds in all. A person looking at a stuck upload may close the window before that." },
              "excerpts": [{ "path": "src/client/retry.ts", "side": "new", "start": 7, "end": 16,
                  "caption": "The whole loop: `attempt` counts from one." }],
              "files": [{ "path": "src/client/retry.ts" },
                        { "path": "src/client/retry.test.ts", "note": "Covers giving up, not the waiting in between." },
                        { "path": "src/old/gone.ts", "note": "Not part of the diff." }],
              "notes": [
                  { "path": "src/client/retry.ts", "line": 12, "title": "The last error wins",
                    "body": "Earlier failures are dropped, so the log only shows the fifth." },
                  { "path": "src/client/retry.ts", "line": 13, "title": "No jitter",
                    "body": "Many clients failing together come back together." }],
              "questions": ["Should a request the server refused with `413` be tried again at all?",
                            "Is 15 seconds the right place to stop?"] },
            { "title": "Uploads use it",
              "summary": "The upload call moves inside the helper and sends which try it is.",
              "attention": null,
              "excerpts": [
                  { "path": "src/client/upload.ts", "side": "new", "start": 7, "end": 16, "caption": "" },
                  { "path": "src/client/upload.ts", "side": "old", "start": 6, "end": 9, "caption": "What it replaces." },
                  { "path": "src/client/missing.ts", "side": "new", "start": 3, "end": 9, "caption": "" }],
              "files": [], "notes": [], "questions": [] },
            { "title": "What the people running it need to know", "summary": "Nothing to configure.",
              "attention": null, "excerpts": [], "files": [], "notes": [], "questions": [] },
        ],
    });
    let written = match state {
        "none" | "running" | "broken" => Value::Null,
        _ => written,
    };
    json!({ "guide": written, "run": run, "currentHeadSha": head })
}
