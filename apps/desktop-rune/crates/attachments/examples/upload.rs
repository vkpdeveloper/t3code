//! Uploads to a throwaway server the way the app does, without a window:
//! `scripts/test-server.sh cargo run -p t3-attachments --example upload`.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use rune::{AppSpec, Env, Runtime, Tx};
use serde_json::json;
use t3_attachments as files;
use t3_core::{App, Environment, EnvironmentId, ThreadRef, intent, session::Session};
use t3_store::Attachment;

type Error = Box<dyn std::error::Error + Send + Sync>;

const HOME: &str = "local";
const LARGE: u64 = 400 * 1024 * 1024;

fn thread() -> ThreadRef {
    ThreadRef { environment: HOME.into(), thread: "upload-example".into() }
}

struct Run {
    rt: Runtime<App>,
    handle: rune::AppHandle<App>,
    session: Rc<Session>,
    url: String,
}

impl Run {
    /// The app as it starts: preferences from `folder`, then a connection.
    fn start(url: &str, session: Rc<Session>, folder: &Path) -> Result<Self, Error> {
        let app =
            rune::App::new(AppSpec::new("upload", (640.0, 200.0), App::default, |app, cx| {
                files::strip(app, cx, &thread())
            }));
        let handle = app.handle();
        let mut rt = app.headless_runtime((640.0, 200.0), Env::default());
        rt.state.handle = Some(handle.clone());
        t3_ui::register(&mut rt.state);
        t3_prefs::register_in(&mut rt.state, folder);
        t3_store::register(&mut rt.state);
        files::register(&mut rt.state);
        let mut run = Self { rt, handle, session, url: url.into() };
        run.connect()?;
        Ok(run)
    }

    fn connect(&mut self) -> Result<(), Error> {
        let home = EnvironmentId::from(HOME);
        let environment = Environment {
            label: "Test".into(),
            http_base: self.url.clone(),
            access_token: self.session.access_token.clone(),
            client: self.session.connect(|_| {})?,
        };
        self.rt.state.environments.insert(home.clone(), environment);
        self.act(move |app, tx| app.emit(tx, intent::Connected(home)))
    }

    fn act(&mut self, then: impl FnOnce(&mut App, &mut Tx) + Send + 'static) -> Result<(), Error> {
        self.handle.update(then);
        self.rt.frame(0.004);
        Ok(())
    }

    /// Runs until `ready`, and returns every percentage the strip showed on the way.
    fn wait(&mut self, what: &str, ready: impl Fn(&App) -> bool) -> Result<Vec<u8>, Error> {
        let started = Instant::now();
        let mut seen = BTreeSet::new();
        loop {
            self.rt.frame(0.004);
            seen.extend(percents(&self.rt.a11y_json()));
            if ready(&self.rt.state) {
                break;
            }
            if started.elapsed() > Duration::from_secs(60) {
                return Err(format!("still waiting: {what}\n{}", self.rt.a11y_json()).into());
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        println!("{:>6} ms  {what}", started.elapsed().as_millis());
        Ok(seen.into_iter().collect())
    }

    fn attach(&mut self, paths: Vec<PathBuf>) -> Result<(), Error> {
        self.act(move |app, tx| files::attach_files(app, tx, &thread(), paths))
    }

    fn take(&mut self) -> Result<Vec<Attachment>, Error> {
        let (tx, rx) = channel();
        self.act(move |app, act| drop(tx.send(files::take(app, act, &thread()))))?;
        Ok(rx.recv_timeout(Duration::from_secs(5))??)
    }

    /// What the server has under an attachment's id, if anything.
    fn stored(&mut self, id: &str) -> Result<Vec<u8>, Error> {
        let (tx, rx) = channel();
        let resource = json!({ "resource": { "_tag": "attachment", "attachmentId": id } });
        self.act(move |app, _| {
            app.call(HOME, "assets.createUrl", resource, move |_, _, reply| drop(tx.send(reply)));
        })?;
        let started = Instant::now();
        let address = loop {
            self.rt.frame(0.004);
            if let Ok(reply) = rx.try_recv() {
                break reply.map_err(|error| format!("{error:?}"))?;
            }
            if started.elapsed() > Duration::from_secs(10) {
                return Err("no answer".into());
            }
            std::thread::sleep(Duration::from_millis(4));
        };
        let path = address["relativeUrl"].as_str().ok_or("no address")?;
        let mut bytes = Vec::new();
        let reply = ureq::get(format!("{}{path}", self.url)).call()?;
        reply.into_body().into_reader().read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

fn percents(tree: &str) -> Vec<u8> {
    let before = tree.match_indices('%').map(|(at, _)| &tree[..at]);
    before
        .filter_map(|text| {
            let digits = text.rfind(|c: char| !c.is_ascii_digit()).map_or(0, |at| at + 1);
            text[digits..].parse().ok()
        })
        .collect()
}

fn done(app: &App, expected: usize) -> bool {
    files::count(app, &thread()) == expected && files::block_reason(app, &thread()).is_none()
}

fn check(what: &str, holds: bool) -> Result<(), Error> {
    println!("           {} {what}", if holds { "ok  " } else { "FAIL" });
    if holds { Ok(()) } else { Err(what.into()) }
}

fn main() -> Result<(), Error> {
    let (url, token) = (std::env::var("T3_URL")?, std::env::var("T3_TOKEN")?);
    let folder = std::env::temp_dir().join(format!("attachments-upload-{}", std::process::id()));
    fs::create_dir_all(&folder)?;
    let result = steps(&url, Rc::new(Session::sign_in(&url, &token)?), &folder);
    fs::remove_dir_all(&folder)?;
    result
}

fn steps(url: &str, session: Rc<Session>, folder: &Path) -> Result<(), Error> {
    let (picture, notes, large) =
        (folder.join("picture.png"), folder.join("notes.txt"), folder.join("large.bin"));
    let pixels: Vec<u8> =
        (0..300u32 * 200).flat_map(|at| [(at % 300) as u8, (at / 300) as u8, 160, 255]).collect();
    fs::write(&picture, rune::image::encode_png_rgba8(300, 200, &pixels)?)?;
    fs::write(&notes, "One line of notes.\n".repeat(400))?;
    File::create(&large)?.set_len(LARGE)?;

    let mut run = Run::start(url, session.clone(), folder)?;
    run.wait("connected, with the server's limits", |app| {
        t3_prefs::server::config(app, HOME).is_some()
    })?;

    run.attach(vec![picture.clone(), notes.clone()])?;
    run.wait("a picture and a text file upload", |app| done(app, 2))?;
    let sent = run.take()?;
    println!("           {}", serde_json::to_string(&sent)?);
    check("the strip is empty after taking", files::count(&run.rt.state, &thread()) == 0)?;
    check("the picture comes back byte for byte", run.stored(&sent[0].id)? == fs::read(&picture)?)?;
    check("the text comes back byte for byte", run.stored(&sent[1].id)? == fs::read(&notes)?)?;

    let back = sent.clone();
    run.act(move |app, tx| files::put_back(app, tx, &thread(), back))?;
    run.wait("a refused message gets its files back", |app| done(app, 2))?;

    // The same preferences and a new process's state: what a restart sees.
    drop(run);
    let mut run = Run::start(url, session, folder)?;
    run.wait("a restart brings them back", |app| done(app, 2))?;
    run.act(|app, tx| files::discard(app, tx, &thread()))?;
    std::thread::sleep(Duration::from_millis(500));
    let gone = run.stored(&sent[0].id).err().map(|error| error.to_string()).unwrap_or_default();
    check("a discarded file is gone from the server", gone.contains("NotFound"))?;

    run.attach(vec![large.clone()])?;
    let shown = run.wait("a 400 MB file uploads", |app| done(app, 1))?;
    println!("           shown on the way: {shown:?}");
    check("progress was shown", shown.len() > 2)?;
    let sent = run.take()?;
    check("it arrived whole", run.stored(&sent[0].id)?.len() as u64 == LARGE)?;

    run.attach(vec![large])?;
    let started = Instant::now();
    while percents(&run.rt.a11y_json()).is_empty() && started.elapsed().as_secs() < 20 {
        std::thread::sleep(Duration::from_millis(4));
        run.rt.frame(0.004);
    }
    run.rt.click_by_role("button", "Remove large.bin");
    run.wait("removing it halfway stops it", |app| done(app, 0))?;

    let home = run.rt.state.environments.remove(HOME);
    run.attach(vec![notes])?;
    run.wait("without a connection the upload fails", |app| done(app, 1))?;
    check("and offers a retry", run.rt.a11y_json().contains("Retry upload for notes.txt"))?;
    drop(home);
    run.connect()?;
    run.wait("reconnecting retries it", |app| done(app, 1) && files::count(app, &thread()) == 1)?;
    run.wait("and it is ready", |app| done(app, 1))?;
    let sent = run.take()?;
    check("the retried file is on the server", !run.stored(&sent[0].id)?.is_empty())
}
