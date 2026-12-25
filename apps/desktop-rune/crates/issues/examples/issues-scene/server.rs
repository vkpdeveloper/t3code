use std::net::{TcpListener, TcpStream};

use serde_json::{Value, json};
use tungstenite::{Message, WebSocket};

pub fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let url = format!("ws://{}/ws", listener.local_addr().expect("an address"));
    std::thread::spawn(move || {
        let stream = listener.accept().expect("the app connects").0;
        let mut socket = tungstenite::accept(stream).expect("a WebSocket");
        let mut tracker = Tracker::new();
        while let Ok(message) = socket.read() {
            if let Message::Text(frame) = message {
                let request: Value = serde_json::from_str(&frame).expect("JSON");
                if request["_tag"] == "Request" {
                    respond(&mut socket, &mut tracker, &request);
                }
            }
        }
    });
    url
}

fn respond(socket: &mut WebSocket<TcpStream>, tracker: &mut Tracker, request: &Value) {
    let (id, input) = (&request["id"], &request["payload"]);
    let tag = request["tag"].as_str().unwrap_or_default();
    if tag.starts_with("issue") || tag.starts_with("orchestration.dispatch") {
        eprintln!("{tag} {input}");
    }
    let frame = if tag == "subscribeServerConfig" {
        let config = json!({
            "environment": { "environmentId": "fixtures", "label": "This computer",
                "capabilities": { "issues": true, "issueLinkedThreads": true } },
            "settings": {}, "providers": [], "keybindings": [],
        });
        json!({ "_tag": "Chunk", "requestId": id,
            "values": [{ "version": 1, "type": "snapshot", "config": config }] })
    } else {
        let exit = match tracker.answer(tag, input) {
            Some(Ok(value)) => json!({ "_tag": "Success", "value": value }),
            Some(Err(why)) => json!({ "_tag": "Failure", "cause": [{ "_tag": "Fail",
                "error": { "_tag": "IssueError", "reason": "failed", "detail": why,
                    "message": why } }] }),
            None => return,
        };
        json!({ "_tag": "Exit", "requestId": id, "exit": exit })
    };
    let _ = socket.send(Message::text(frame.to_string()));
}

struct Tracker {
    issues: Vec<Value>,
    comments: Vec<Value>,
    scene: String,
}

const LABELS: [(&str, &str); 6] = [
    ("bug", "d73a4a"),
    ("enhancement", "a2eeef"),
    ("offline", "5319e7"),
    ("needs-triage", "fbca04"),
    ("good first issue", "7057ff"),
    ("documentation", "0075ca"),
];

fn label(name: &str) -> Value {
    let color = LABELS.iter().find(|(known, _)| *known == name).map(|(_, color)| color);
    json!({ "name": name, "color": color })
}

fn person(login: &str) -> Value {
    let name = match login {
        "priya-n" => "Priya Nair",
        "marcoantonio" => "Marco Antonio de la Vega",
        "sam" => "Sam Okafor",
        _ => return json!({ "login": login }),
    };
    let picture = crate::pictures::person(login);
    json!({ "login": login, "name": name, "avatarUrl": picture })
}

impl Tracker {
    fn new() -> Self {
        let rows = [
            (
                "field-notes",
                31,
                "Photos taken offline lose their place on the map",
                "open",
                &["bug", "offline"][..],
                &["priya-n", "sam"][..],
                4,
                12,
            ),
            (
                "atlas",
                207,
                "Zooming out past the whole world shows a grey band",
                "open",
                &["bug"],
                &["sam"],
                2,
                55,
            ),
            (
                "atlas",
                198,
                "Search should find a place by the name people use for it, not only by the one on the official register",
                "open",
                &["enhancement", "needs-triage", "good first issue", "documentation"],
                &[],
                17,
                60 * 5,
            ),
            (
                "harbor",
                64,
                "Tide tables are an hour off after the clocks change",
                "open",
                &["bug"],
                &["marcoantonio"],
                0,
                60 * 27,
            ),
            (
                "atlas",
                188,
                "Print a map at a chosen scale",
                "open",
                &["enhancement"],
                &[],
                9,
                60 * 24 * 3,
            ),
            (
                "harbor",
                58,
                "Berths can be booked twice when two people press Book together",
                "open",
                &["bug", "needs-triage"],
                &["priya-n"],
                6,
                60 * 24 * 4,
            ),
            (
                "field-notes",
                27,
                "Notes keep the language they were written in",
                "closed",
                &["enhancement"],
                &[],
                1,
                60 * 24 * 9,
            ),
            ("atlas", 171, "Remove the old tile format", "closed", &[], &["sam"], 3, 60 * 24 * 16),
        ];
        let mut issues: Vec<Value> = rows
            .into_iter()
            .map(|(project, number, title, state, labels, people, comments, minutes)| {
                issue(project, number, title, state, labels, people, comments, minutes)
            })
            .collect();
        for number in (100..160).rev() {
            let title = format!("Older request number {number}");
            let old = 60 * 24 * (180 - number);
            issues.push(issue("atlas", number, &title, "open", &[], &[], 0, old));
        }
        let mut linear =
            issue("harbor", 0, "Crew rota for the summer season", "open", &[], &["sam"], 2, 90);
        for (name, value) in [
            ("tracker", json!("linear")),
            ("host", json!("linear.app/acme")),
            ("scope", json!("HAR")),
            ("key", json!("HAR-12")),
            ("displayKey", json!("HAR-12")),
            ("priority", json!("high")),
            ("url", json!("https://linear.app/acme/issue/HAR-12")),
            ("dueDate", json!("2027-01-15")),
            ("state", json!({ "category": "open", "name": "In Progress" })),
        ] {
            linear[name] = value;
        }
        issues.push(linear);
        let comments = vec![
            json!({ "id": "c1", "author": person("sam"), "createdAt": ago(60 * 20),
                "body": "I can reproduce this on the harbour walk:\n\n1. Turn on airplane mode\n2. Take a photo\n3. Go back online\n\nThe photo lands at `0, 0`.",
                "reactions": [{ "content": "thumbs-up", "count": 2, "actors": ["priya-n", "ada"], "viewerHasReacted": true }],
                "viewerCanEdit": false }),
            json!({ "id": "c2", "author": person("priya-n"), "createdAt": ago(60 * 18), "parentId": "c1",
                "body": "The queue drops the reading when it is older than a minute.", "reactions": [],
                "viewerCanEdit": false }),
            json!({ "id": "c3", "author": person("ada"), "createdAt": ago(40), "editedAt": ago(30),
                "body": "Keeping the reading with the photo fixes it. I will open a pull request.",
                "reactions": [], "viewerCanEdit": true }),
        ];
        Self { issues, comments, scene: std::env::var("SCENE").unwrap_or_default() }
    }

    fn answer(&mut self, tag: &str, input: &Value) -> Option<Result<Value, String>> {
        if tag == "issues.list" || tag == "issues.detail" {
            match self.scene.as_str() {
                "slow" => return None,
                "failing" => return Some(Err("The tracker did not answer in time.".into())),
                _ => {}
            }
        }
        let at = self
            .issues
            .iter()
            .position(|issue| issue["scope"] == input["scope"] && issue["key"] == input["key"]);
        if tag == "assets.createUrl" {
            return Some(Ok(crate::pictures::icon(input["resource"]["cwd"].as_str()?)));
        }
        let answer = match (tag, at) {
            ("issues.list", _) => self.list(input),
            ("issues.detail", Some(at)) => self.detail(at),
            ("issues.detail", None) => return Some(Err("No such issue.".into())),
            ("issues.linkedThreads", _) => json!({ "threads": [] }),
            ("issues.comments", _) => {
                let older = json!({ "id": "c0", "author": person("marcoantonio"), "createdAt": ago(60 * 30),
                    "body": "Seen by two people on the coast path as well.", "viewerCanEdit": false });
                json!({ "comments": [older], "nextCursor": null })
            }
            ("issues.candidates", _) => json!({
                "labels": (LABELS.map(|(name, _)| label(name))),
                "assignees": (["ada", "marcoantonio", "priya-n", "sam"].map(person)),
                "assigneeSearch": false, "truncated": false,
            }),
            ("issues.templates", _) => json!({
                "templates": [
                    { "key": "bug", "name": "Something is broken", "about": "What happened, and how to see it again",
                        "title": "", "labels": ["bug"], "assignees": [],
                        "body": "## What happened\n\n## How to see it again\n\n1. \n\n## What should happen\n" },
                    { "key": "idea", "name": "Idea", "about": "Something the app could do",
                        "title": "Idea: ", "labels": ["enhancement"], "assignees": ["sam"], "body": "## The problem\n" },
                ],
                "externalTemplates": [{ "name": "Ask a question", "about": "In the forum", "url": "https://example.com/forum" }],
                "blankIssuesEnabled": true,
            }),
            ("issues.create", _) => {
                let project = input["projectId"].as_str().unwrap_or("atlas").to_owned();
                let title = input["title"].as_str().unwrap_or_default();
                let mut made = issue(&project, 300, title, "open", &[], &[], 0, 0);
                made["labels"] = names(&input["labels"], label);
                made["assignees"] = names(&input["assignees"], person);
                self.issues.insert(0, made.clone());
                json!({ "key": made["key"], "url": made["url"], "displayKey": made["displayKey"] })
            }
            ("issues.setState", Some(at)) => {
                let open = input["state"] == "Open";
                self.issues[at]["state"] = json!({ "name": input["state"],
                    "category": if open { "open" } else { "closed" },
                    "closeReason": if input["state"] == "Closed" { "completed" } else { "not_planned" } });
                json!({})
            }
            ("issues.update", Some(at)) => {
                self.update(at, input);
                json!({})
            }
            ("issues.comment", Some(_)) => {
                let id = format!("c{}", self.comments.len() + 1);
                self.comments.push(json!({ "id": id, "author": person("ada"), "createdAt": ago(0),
                    "body": input["body"], "parentId": input["parentId"], "reactions": [], "viewerCanEdit": true }));
                json!({})
            }
            ("issues.updateComment", _) => {
                for comment in self.comments.iter_mut().filter(|it| it["id"] == input["commentId"])
                {
                    comment["body"] = input["body"].clone();
                }
                json!({})
            }
            ("issues.deleteComment", _) => {
                self.comments.retain(|comment| comment["id"] != input["commentId"]);
                json!({})
            }
            ("issues.react", _) => json!({}),
            ("issueTrackers.list", _) => json!({ "trackers": [], "bindings": {} }),
            _ => return None,
        };
        Some(Ok(answer))
    }

    fn update(&mut self, at: usize, input: &Value) {
        let issue = &mut self.issues[at];
        for field in ["title", "body"] {
            if input[field].is_string() {
                issue[field] = input[field].clone();
            }
        }
        for (field, make) in [("labels", label as fn(&str) -> Value), ("assignees", person)] {
            if input[field].is_array() {
                issue[field] = names(&input[field], make);
            }
        }
    }

    fn list(&self, input: &Value) -> Value {
        let tracker = |kind: &str, host: &str, configured: bool| {
            json!({ "tracker": kind, "host": host, "projectCount": 3, "configured": configured,
                "detail": if configured { Value::Null } else { json!("Run `glab auth login` on this computer.") },
                "capabilities": { "create": true, "edit": true, "comment": true, "labels": true,
                    "assignees": true, "reactions": true, "templates": true, "search": true, "commentReplies": true } })
        };
        let signed_in = self.scene != "signed-out";
        let trackers = [
            tracker("github", "github.com", signed_in),
            tracker("linear", "linear.app/acme", true),
            tracker("gitlab", "gitlab.com", false),
        ];
        let query = input["query"].as_str().unwrap_or_default().to_lowercase();
        let wanted = input["state"].as_str().unwrap_or("open");
        let labels = input["labels"].as_array().cloned().unwrap_or_default();
        let hidden = input["excludeProjectIds"].as_array().cloned().unwrap_or_default();
        let fits = |issue: &&Value| {
            let has = |name: &Value| {
                issue["labels"]
                    .as_array()
                    .is_some_and(|all| all.iter().any(|it| it["name"] == *name))
            };
            let assigned = input["assignee"].as_str().is_none_or(|login| {
                issue["assignees"]
                    .as_array()
                    .is_some_and(|all| all.iter().any(|it| it["login"] == login))
            });
            self.scene != "empty"
                && (signed_in || issue["tracker"] != "github")
                && (wanted == "all" || issue["state"]["category"] == wanted)
                && issue["title"]
                    .as_str()
                    .is_some_and(|title| title.to_lowercase().contains(&query))
                && labels.iter().all(has)
                && assigned
                && !hidden.contains(&issue["projectId"])
        };
        let found: Vec<Value> = self.issues.iter().filter(fits).cloned().collect();
        let cursor = "github.com acme/atlas";
        let from = input["cursors"][cursor].as_str().and_then(|at| at.parse::<usize>().ok());
        let start = from.unwrap_or(0).min(found.len());
        let end = (start + 30).min(found.len());
        let mut entries = found[start..end].to_vec();
        if from.is_none() && end < found.len() {
            entries
                .extend(found[end..].iter().filter(|issue| issue["tracker"] == "linear").cloned());
        }
        let next = if end < found.len() { json!({ cursor: end.to_string() }) } else { json!({}) };
        let failed = json!([{ "projectId": "harbor", "projectTitle": "Harbor",
            "message": "The tracker is limiting requests. Try again in 12 minutes." }]);
        json!({ "trackers": trackers, "entries": entries, "nextCursors": next,
            "errors": if self.scene == "errors" { failed } else { json!([]) } })
    }

    fn detail(&self, at: usize) -> Value {
        let mut issue = self.issues[at].clone();
        let all = json!({ "create": true, "edit": true, "comment": true, "labels": true, "assignees": true,
            "reactions": true, "templates": true, "search": true, "commentReplies": true, "setState": true });
        let more = json!({
            "writable": true, "capabilities": all, "viewerPermissions": all,
            "states": [
                { "category": "open", "name": "Open" },
                { "category": "closed", "name": "Closed", "closeReason": "completed" },
                { "category": "closed", "name": "Closed as not planned", "closeReason": "not_planned" },
            ],
            "reactions": [{ "content": "heart", "count": 3, "actors": ["sam", "ada"], "viewerHasReacted": false }],
            "comments": self.comments, "commentsCursor": "older",
            "events": [
                { "id": "e1", "kind": "labeled", "actor": person("sam"), "createdAt": ago(60 * 21), "detail": "offline" },
                { "id": "e2", "kind": "assigned", "actor": person("sam"), "createdAt": ago(60 * 19), "detail": "priya-n" },
                { "id": "e3", "kind": "referenced", "actor": person("ada"), "createdAt": ago(20),
                    "reference": { "repository": "acme/field-notes", "number": 33, "kind": "pull-request",
                        "url": "https://github.com/acme/field-notes/pull/33" } },
            ],
            "linkedPullRequests": [
                { "repository": "acme/field-notes", "number": 33, "title": "Keep the reading with the photo",
                    "url": "https://github.com/acme/field-notes/pull/33", "state": "open", "isDraft": false, "closesIssue": true },
            ],
            "attachments": [{ "name": "coast-path.jpg", "url": "https://example.com/coast-path.jpg",
                "contentType": "image/jpeg", "size": 482_113 }],
        });
        for (name, value) in more.as_object().expect("an object") {
            issue[name] = value.clone();
        }
        issue
    }
}

fn names(from: &Value, make: fn(&str) -> Value) -> Value {
    from.as_array().into_iter().flatten().filter_map(Value::as_str).map(make).collect()
}

#[allow(clippy::too_many_arguments, reason = "one line of a fixture table")]
fn issue(
    project: &str,
    number: i64,
    title: &str,
    state: &str,
    labels: &[&str],
    people: &[&str],
    comments: i64,
    minutes: i64,
) -> Value {
    json!({
        "tracker": "github", "host": "github.com", "scope": format!("acme/{project}"),
        "key": number.to_string(), "displayKey": format!("#{number}"), "title": title,
        "url": format!("https://github.com/acme/{project}/issues/{number}"), "author": person("ada"),
        "state": { "category": state, "name": if state == "open" { "Open" } else { "Closed" } },
        "createdAt": ago(minutes + 60 * 24), "updatedAt": ago(minutes),
        "assignees": people.iter().map(|login| person(login)).collect::<Vec<_>>(),
        "labels": labels.iter().map(|name| label(name)).collect::<Vec<_>>(),
        "commentCount": comments, "projectId": project, "projectTitle": project,
        "body": "Photos taken without a connection show up at the wrong place once the phone is back online.\n\n**Where it happens**\n\n- The coast path, past the second lighthouse\n- Anywhere the [offline maps](https://example.com/maps) are used\n\n```rust\nlet place = reading.or(last_known)?;\n```\n",
    })
}

fn ago(minutes: i64) -> String {
    let now = std::time::UNIX_EPOCH.elapsed().expect("a clock").as_secs() as i64;
    let at = now - minutes * 60;
    let (days, rest) = (at.div_euclid(86_400), at.rem_euclid(86_400));
    // Days since 1970 to a date, after Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let year = yoe + era * 400 + i64::from(month <= 2);
    let (hour, minute) = (rest / 3600, rest % 3600 / 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:00Z")
}
