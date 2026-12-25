//! Every kind of queued message at once.

use rune::{Cx, El, ScrollSpec, col};
use serde_json::json;
use t3_core::{App, Route, ThreadRef};
use t3_queue::{Queued, Sender, Workflow};
use t3_store::{Attachment, Timestamp, fixtures};

struct Scene(ThreadRef, Workflow);

fn main() {
    t3_core::demo::run("Queued messages", (820.0, 900.0), setup, view);
}

fn setup(app: &mut App) {
    let dir = std::env::temp_dir().join(format!("queue-cards-{}", std::process::id()));
    t3_prefs::register_in(app, &dir);
    t3_ui::register(app);
    t3_store::register(app);
    let long = fixtures::fill(app).long;
    t3_queue::register(app);
    app.route = Route::Thread(long.clone());
    t3_queue::show_image(app, "shot.png".into(), &picture());

    let agent = Sender::Agent { thread: Some(long.clone()), title: None };
    let guest = Sender::Guest("Robin".into());
    let files = vec![
        file("image", "shot.png", "image/png"),
        file("image", "loading.png", "image/png"),
        file("file", "quarterly-report-final-version-with-a-long-name.pdf", "application/pdf"),
    ];
    let mut items = vec![
        item(
            "a",
            "Make the header match this, and keep the back button where it is now.",
            files,
            Sender::Person,
        ),
        item(
            "b",
            "Checks are green.\n\nThe branch is rebased and nothing else changed.",
            vec![],
            agent,
        ),
        item(
            "c",
            "Summarise what merged since yesterday and list anything still waiting on review from us.",
            vec![],
            Sender::Automation,
        ),
        item("d", "Can the export also include archived projects?", vec![], guest),
        item("e", "The connection came back, so carry on.", vec![], Sender::App),
        item(
            "f",
            "Use https://example.com/a/very/long/address/that/does/not/break/anywhere/on/its/own/because/it/has/no/spaces/in/it for the redirect.",
            vec![],
            Sender::Person,
        ),
        item("g", "And bump the version.", vec![], Sender::Person),
    ];
    items[6].run = None;
    let flow =
        Workflow { items, active_run: Some("run".into()), can_steer: true, ..Workflow::default() };
    app.insert(Scene(long, flow));
}

fn picture() -> Vec<u8> {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 40"><rect width="64" height="40" fill="#2563eb"/><circle cx="32" cy="20" r="12" fill="#fde68a"/></svg>"##;
    svg.into()
}

fn file(kind: &str, name: &str, mime: &str) -> Attachment {
    let file =
        json!({ "type": kind, "id": name, "name": name, "mimeType": mime, "sizeBytes": 4000 });
    serde_json::from_value(file).expect("an attachment")
}

fn item(id: &str, text: &str, attachments: Vec<Attachment>, sender: Sender) -> Queued {
    Queued {
        message: id.into(),
        run: Some(format!("run-{id}").into()),
        text: text.into(),
        preview: text.into(),
        attachments,
        context: None,
        sender,
        at: Timestamp(t3_prefs::now_ms()),
        starts_own_turn: false,
        is_command: false,
    }
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let Scene(thread, flow) = app.get::<Scene>();
    col()
        .w_full()
        .h_full()
        .px(16.0)
        .py(16.0)
        .scroll(ScrollSpec::default())
        .children(t3_queue::queued_of(app, cx, thread, flow))
}
