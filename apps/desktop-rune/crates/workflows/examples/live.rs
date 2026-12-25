//! Works the pages against a throwaway server, without a window, the way a person would:
//! `scripts/test-server.sh cargo run -p t3-workflows --example live`.
//! Nothing here runs an automation, as that would start an agent.

use std::path::Path;
use std::time::{Duration, Instant};

use rune::{AppHandle, AppSpec, Env, Ime, Key, KeyEvent, Mods, Runtime, Tx, col};
use serde_json::{Value, json};
use t3_core::{App, Environment, Slot, intent, session::Session};
use t3_store::{NewProject, Store, create_project, quiet};
use t3_workflows::{Automation, Automations};

type Error = Box<dyn std::error::Error + Send + Sync>;

const HOME: &str = "local";

struct Run {
    rt: Runtime<App>,
    handle: AppHandle<App>,
}

/// What an answer asked for outside the pages said.
#[derive(Default)]
struct Answer(Option<Value>);

impl Run {
    fn start(url: &str, token: &str, folder: &Path) -> Result<Self, Error> {
        let app = rune::App::new(AppSpec::new("live", (1280.0, 900.0), App::default, |app, cx| {
            let app: &App = app;
            let page: &'static str = match &app.route {
                t3_core::Route::Page(page) => page,
                _ => "automations",
            };
            let page = app.slot(&Slot::Page(page), cx).unwrap_or_else(col);
            app.compose(page, cx)
        }));
        let handle = app.handle();
        let session = Session::sign_in(url, token)?;
        let mut rt = app.headless_runtime((1280.0, 900.0), Env::default());
        let state = &mut rt.state;
        state.handle = Some(handle.clone());
        t3_ui::register(state);
        t3_prefs::register_in(state, folder);
        t3_store::register(state);
        t3_sidebar_chrome::register(state);
        t3_markdown::register(state);
        t3_issues::register(state);
        t3_pr_code::register(state);
        t3_pr_detail::register(state);
        t3_settings_connections::register(state);
        t3_workflows::register(state);
        state.insert(Answer::default());
        let environment = Environment {
            label: "Test".into(),
            http_base: url.into(),
            access_token: session.access_token.clone(),
            client: session.connect(|_| {})?,
        };
        state.environments.insert(HOME.into(), environment);
        let mut run = Self { rt, handle };
        run.update(|app, tx| app.emit(tx, intent::Connected(HOME.into())));
        Ok(run)
    }

    fn update(&mut self, change: impl FnOnce(&mut App, &mut Tx) + Send + 'static) {
        self.handle.update(change);
        self.frames(3);
    }

    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            std::thread::sleep(Duration::from_millis(4));
            self.rt.frame(0.016);
        }
    }

    fn wait(&mut self, what: &str, ready: impl Fn(&mut Self) -> bool) -> Result<(), Error> {
        let started = Instant::now();
        while !ready(self) {
            if started.elapsed() > Duration::from_secs(20) {
                println!("{}", self.rt.a11y_json());
                return Err(format!("still waiting: {what}").into());
            }
            self.frames(1);
        }
        println!("{:>6} ms  {what}", started.elapsed().as_millis());
        self.frames(30);
        Ok(())
    }

    fn click(&mut self, role: &str, name: &str) {
        println!("           {role} {name}");
        self.rt.click_by_role(role, name);
        self.frames(30);
    }

    fn write(&mut self, field: &'static str, text: &str) {
        self.update(move |_, tx| tx.focus(field, true));
        self.rt.ime(Ime::Commit(text.into()));
        self.frames(3);
    }

    fn shows(&mut self, words: &str) -> bool {
        self.rt.a11y_json().contains(words)
    }

    fn ask(&mut self, method: &'static str, input: Value) -> Result<Value, Error> {
        self.update(move |app, _| {
            app.insert(Answer::default());
            app.call(HOME, method, input, |app, _, answer| {
                app.insert(Answer(Some(answer.unwrap_or_else(|error| json!(error.to_string())))));
            });
        });
        self.wait(method, |run| run.rt.state.get::<Answer>().0.is_some())?;
        Ok(self.rt.state.get::<Answer>().0.clone().unwrap_or_default())
    }

    fn task(&self) -> Option<&Automation> {
        self.rt.state.get::<Automations>().list(HOME)?.tasks.first().map(|task| &**task)
    }

    fn go(&mut self, page: &'static str) {
        self.update(move |app, tx| {
            app.route = t3_core::Route::Page(page);
            app.emit(tx, intent::Navigate(t3_core::Route::Page(page)));
        });
        self.frames(20);
    }
}

fn main() -> Result<(), Error> {
    let (url, token) = (std::env::var("T3_URL")?, std::env::var("T3_TOKEN")?);
    let folder = std::env::temp_dir().join(format!("workflows-live-{}", std::process::id()));
    let result = Run::start(&url, &token, &folder).and_then(|mut run| {
        automations(&mut run, &folder)?;
        workflows(&mut run)?;
        run.go("tasks");
        run.wait("tasks asks for a Plane account", |run| run.shows("Connect Plane"))
    });
    let _ = std::fs::remove_dir_all(&folder);
    result
}

fn automations(run: &mut Run, folder: &Path) -> Result<(), Error> {
    run.go("automations");
    let root = folder.join("project").to_string_lossy().into_owned();
    run.update(move |app, tx| {
        let model = json!({ "instanceId": "codex", "model": "gpt-5-codex" });
        let new = NewProject {
            title: "Trial".into(),
            workspace_root: root,
            create_folder: true,
            default_model_selection: serde_json::from_value(model).ok(),
        };
        create_project(app, tx, &HOME.into(), new, quiet);
    });
    run.wait("the project is listed", |run| {
        run.rt.state.get::<Store>().projects().any(|(_, project)| project.title == "Trial")
    })?;
    run.wait("ready to create an automation", |run| {
        run.shows("No automations yet")
            && t3_settings_connections::permission(&run.rt.state, HOME, "orchestration:operate")
                == Some(true)
    })?;

    run.rt.click("first");
    run.wait("the editor opened", |run| run.shows("Create task"))?;
    run.write("title", "Weekly tidy");
    run.write("prompt", "Tidy up");
    run.click("button", "Create task");
    run.wait("created", |run| run.task().is_some())?;
    let task = run.task().ok_or("no task")?;
    println!("           {:?} next {:?}", task.schedule, task.next_run_at);

    run.click("switch", "Enable Weekly tidy");
    run.wait("paused", |run| run.task().is_some_and(|task| !task.enabled))?;

    run.click("button", "Actions for Weekly tidy");
    run.click("menuitem", "Edit");
    run.write("title", " up");
    run.click("button", "Save task");
    run.wait("renamed and still paused", |run| {
        run.task().is_some_and(|task| task.title != "Weekly tidy" && !task.enabled)
    })?;
    let title = run.task().map(|task| task.title.clone()).unwrap_or_default();
    println!("           {title}");

    run.click("button", &format!("Actions for {title}"));
    run.click("menuitem", "Delete");
    run.click("button", "Delete");
    run.wait("deleted", |run| run.task().is_none())
}

fn workflows(run: &mut Run) -> Result<(), Error> {
    run.go("workflows");
    run.wait("workflows are off", |run| run.shows("Workflows are off"))?;
    run.ask("server.updateSettings", json!({ "patch": { "workflowsEnabled": true } }))?;
    run.wait("workflows are on", |run| run.shows("All runs"))?;
    run.rt.click("definitions");
    run.wait("the folder is read", |run| run.shows("New file"))?;
    run.click("button", "New file");
    run.write("file-name", "trial.ts");
    run.click("button", "Create");
    run.wait("the file is open", |run| run.shows("trial.ts"))?;
    run.write("workflow-file-trial.ts", "// a trial\n");
    let folder = run.ask("workflows.getDefinition", json!({}))?;
    println!("           before saving: {}", folder["files"]);
    run.click("button", "Save");
    run.frames(200);
    let folder = run.ask("workflows.getDefinition", json!({}))?;
    println!("           after saving: {}", folder["files"]);
    run.click("button", "Delete");
    run.rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
    run.frames(200);
    let folder = run.ask("workflows.getDefinition", json!({}))?;
    println!("           after deleting: {}", folder["files"]);
    Ok(())
}
