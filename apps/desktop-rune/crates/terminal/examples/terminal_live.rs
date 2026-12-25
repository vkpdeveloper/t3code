//! Uses a real shell on a throwaway server the way a person would, without a window, checks what
//! the shell made of it, and writes pictures to a folder:
//! `scripts/test-server.sh cargo run -p t3-terminal --example terminal_live -- <folder>`.
//! Set `HOME` to an empty folder and `SHELL=/bin/bash` to keep your own shell's files out of it.

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use rune::clipboard::MemoryClipboard;
use rune::tooling::{HeadlessStepper, HeadlessStepperConfig};
use rune::{AppSpec, Cx, El, Ime, Key, KeyEvent, Mods, PhysicalInput, Tx, col, el, row, text};
use t3_core::{App, Environment, EnvironmentId, Route, Slot, ThreadRef, intent, session::Session};
use t3_store::{ModelSelection, NewProject, NewThread, Store};

type Error = Box<dyn std::error::Error + Send + Sync>;

const NONE: Mods = Mods::NONE;
const CTRL: Mods = Mods { ctrl: true, cmd: true, ..Mods::NONE };
const CTRL_SHIFT: Mods = Mods { shift: true, ..CTRL };

thread_local! {
    static DRAWER: RefCell<[f32; 4]> = const { RefCell::new([0.0; 4]) };
}

/// What the terminal asked other features for.
#[derive(Default)]
struct Heard(Vec<String>);

/// Whether the right panel shows terminals.
#[derive(Default)]
struct Beside(bool);

fn view(app: &App, cx: &mut Cx<App>) -> El {
    if let Some(at) = cx.layout("terminal-drawer") {
        DRAWER.set(at);
    }
    let chat = el().grow(1.0).min_h(0.0).items_center().justify_center();
    let chat = chat.child(text("Chat").color(app.colors.text_faint));
    let chat = match &app.route {
        Route::Thread(thread) if app.get::<Beside>().0 => {
            let panel = el().w(420.0).h_full().child(t3_terminal::panel(app, cx, thread));
            row().w_full().grow(1.0).min_h(0.0).child(chat.h_full()).child(panel)
        }
        _ => chat,
    };
    let drawer = app.slot(&Slot::Terminal, cx).unwrap_or_else(el);
    let body = col().w_full().h_full().fill(app.colors.canvas).child(chat).child(drawer);
    app.compose(body, cx)
}

struct Person {
    window: HeadlessStepper<App>,
    folder: PathBuf,
    pictures: PathBuf,
    clipboard: MemoryClipboard,
    frames: Vec<[f64; 2]>,
}

impl Person {
    /// One frame at 60 Hz of real time.
    fn frame(&mut self) -> Result<(), Error> {
        let started = Instant::now();
        let spent = self.window.step_by(1.0 / 60.0)?;
        let total = started.elapsed();
        self.frames.push([spent.total_cpu_ms(), total.as_secs_f64() * 1000.0]);
        std::thread::sleep(Duration::from_secs_f64(1.0 / 60.0).saturating_sub(total));
        Ok(())
    }

    fn pause(&mut self, seconds: f64) -> Result<(), Error> {
        (0..(seconds * 60.0) as usize).try_for_each(|_| self.frame())
    }

    fn wait(
        &mut self,
        what: &str,
        seconds: u64,
        ready: impl Fn(&Self) -> bool,
    ) -> Result<Duration, Error> {
        let started = Instant::now();
        while !ready(self) {
            if started.elapsed() > Duration::from_secs(seconds) {
                self.picture("stuck")?;
                return Err(format!("still waiting: {what}").into());
            }
            self.frame()?;
        }
        println!("ok  {what} ({} ms)", started.elapsed().as_millis());
        Ok(started.elapsed())
    }

    /// Waits until the shell has written `text` to a file.
    fn file(&mut self, what: &str, name: &str, text: &str) -> Result<Duration, Error> {
        let path = self.folder.join(name);
        self.wait(what, 30, |_| std::fs::read_to_string(&path).is_ok_and(|now| now == text))
            .inspect_err(|_| {
                println!("    {name} is {:?}", std::fs::read_to_string(&path));
            })
    }

    fn press(&mut self, key: Key, mods: Mods) -> Result<(), Error> {
        self.window.runtime_mut().key(KeyEvent { key: key.clone(), mods });
        self.frame()?;
        self.window.runtime_mut().key_up(KeyEvent { key, mods });
        self.frame()
    }

    fn write(&mut self, line: &str) -> Result<(), Error> {
        for c in line.chars() {
            let key = if c == '\n' { Key::Enter } else { Key::Text(c.to_string()) };
            self.window.runtime_mut().key(KeyEvent { key, mods: NONE });
        }
        self.frame()
    }

    /// A point in the drawer's text: columns and rows from the top left.
    fn at(&self, col: f32, row: f32) -> (f32, f32) {
        let [x, y, ..] = DRAWER.with_borrow(|at| *at);
        // The tabs above the text are 36 high.
        (x + 6.0 + col * 7.0, y + 42.0 + row * 16.0)
    }

    fn picture(&mut self, name: &str) -> Result<(), Error> {
        self.frame()?;
        let image = self.window.read_rgba_buffer()?;
        let path = self.pictures.join(format!("terminal-{name}.png"));
        rune::render::write_png(&path, image.width, image.height, &image.bytes)?;
        println!("    {}", path.display());
        Ok(())
    }

    fn times(&mut self, what: &str) {
        let frames = std::mem::take(&mut self.frames);
        for (part, name) in ["CPU", "with GPU and waits"].iter().enumerate() {
            let mut all: Vec<f64> = frames.iter().map(|frame| frame[part]).collect();
            all.sort_by(f64::total_cmp);
            let at = |share: f64| all[((all.len() - 1) as f64 * share) as usize];
            println!(
                "    {what}, {name}: {} frames, p50 {:.2} ms, p95 {:.2} ms, worst {:.2} ms",
                all.len(),
                at(0.5),
                at(0.95),
                at(1.0)
            );
        }
    }
}

fn connect(
    session: &Session,
    handle: &rune::AppHandle<App>,
    home: &EnvironmentId,
) -> Result<(), Error> {
    let client = {
        let (handle, home) = (handle.clone(), home.clone());
        session.connect(move |_| {
            handle.update(move |app: &mut App, tx| app.emit(tx, intent::Disconnected(home)));
        })?
    };
    let environment = Environment {
        label: "Test".into(),
        http_base: session.http_base.clone(),
        access_token: session.access_token.clone(),
        client,
    };
    let home = home.clone();
    handle.update(move |app: &mut App, tx| {
        app.environments.insert(home.clone(), environment);
        app.emit(tx, intent::Connected(home));
    });
    Ok(())
}

fn main() -> Result<(), Error> {
    let (url, token) = (std::env::var("T3_URL")?, std::env::var("T3_TOKEN")?);
    let pictures = PathBuf::from(std::env::args().nth(1).ok_or("name a folder for pictures")?);
    let work = std::env::temp_dir().join(format!("terminal-live-{}", std::process::id()));
    let folder = work.join("demo");
    std::fs::create_dir_all(folder.join("src"))?;
    std::fs::write(folder.join("src/app.ts"), "one\ntwo\nthree\n")?;
    std::fs::write(folder.join("demo.sh"), include_str!("demo.sh"))?;
    let home = EnvironmentId::from("local");
    let session = Session::sign_in(&url, &token)?;

    let spec = AppSpec::new("Terminal", (1100.0, 700.0), App::default, view);
    let app = rune::App::new(spec)
        .on_key_capture(|app: &mut App, key: &KeyEvent, tx: &mut Tx| {
            app.on_key.is_some_and(|f| f(app, key, tx))
        })
        .on_ime(t3_terminal::on_ime);
    let handle = app.handle();
    let config = HeadlessStepperConfig { scale: 2.0, ..HeadlessStepperConfig::default() };
    let mut window = app.headless_stepper(config)?;
    let clipboard = rune::clipboard::memory();
    window.runtime_mut().use_clipboard(&clipboard);
    window.runtime_mut().window_focus(true);
    let state = window.state_mut();
    state.handle = Some(handle.clone());
    t3_store::register(state);
    t3_prefs::register_in(state, &work.join("state"));
    state.on_key = Some(t3_prefs::keys::on_key);
    t3_ui::register(state);
    t3_terminal::register(state);
    state.insert(Heard::default());
    state.insert(Beside::default());
    state.on::<intent::AddContext>(|app, _, it| {
        let line = format!("chat: {} {:?}", it.label, it.body);
        app.get_mut::<Heard>().0.push(line);
    });
    state.on::<intent::OpenPanel>(|app, _, it| {
        app.get_mut::<Heard>().0.push(format!("panel: {:?}", it.panel));
        app.get_mut::<Beside>().0 |= matches!(it.panel, intent::Panel::Terminal { .. });
    });
    let mut me = Person { window, folder, pictures, clipboard, frames: Vec::new() };

    connect(&session, &handle, &home)?;
    me.wait("the server's projects arrive", 15, |me| {
        me.window.state().get::<Store>().shell("local").is_some_and(|shell| shell.is_loaded())
    })?;
    let (id, root) = (home.clone(), me.folder.display().to_string());
    handle.update(move |app: &mut App, tx| {
        let new =
            NewProject { title: "Demo".into(), workspace_root: root, ..NewProject::default() };
        t3_store::create_project(app, tx, &id, new, t3_store::quiet);
    });
    me.wait("the project is there", 15, |me| {
        me.window.state().get::<Store>().projects().count() == 1
    })?;
    let project = me.window.state().get::<Store>().projects().next().map(|(_, it)| it.id.clone());
    let project = project.ok_or("no project")?;
    let thread = ThreadRef { environment: home.clone(), thread: t3_store::new_id() };
    let (target, opened) = (thread.clone(), thread.clone());
    handle.update(move |app: &mut App, tx| {
        let model = ModelSelection {
            instance_id: "codex".into(),
            model: "gpt-5".into(),
            ..ModelSelection::default()
        };
        let new = NewThread {
            project,
            title: "First".into(),
            model_selection: model,
            id: Some(target.thread.clone()),
            ..NewThread::default()
        };
        t3_store::create_thread(app, tx, &target.environment, new, t3_store::quiet);
        app.route = Route::Thread(target);
    });
    me.wait("the thread is there", 15, |me| {
        me.window.state().get::<Store>().thread(&thread).is_some()
    })?;
    me.pause(0.2)?;

    let only = std::env::args().nth(2);
    let run = |part: &str| only.as_deref().is_none_or(|only| only == part);

    me.press(Key::Command('j'), CTRL)?;
    me.pause(0.1)?;
    me.write("pwd > pwd.txt\n")?;
    let root = format!("{}\n", me.folder.display());
    me.file("the shortcut opens a shell in the project", "pwd.txt", &root)?;
    if run("basics") {
        basics(&mut me)?;
    }
    if run("mouse") {
        mouse(&mut me)?;
    }
    if run("panes") {
        panes(&mut me)?;
    }
    if run("panel") {
        let shown = intent::Panel::Terminal { terminal: None };
        let open = intent::OpenPanel { thread: opened, panel: shown };
        handle.update(move |app: &mut App, tx| app.emit(tx, open));
        me.pause(0.8)?;
        me.write("echo beside > beside.txt; stty size\n")?;
        me.file("the right panel has its own shell and the keyboard", "beside.txt", "beside\n")?;
        me.pause(0.4)?;
        me.picture("panel")?;
        me.write("exit\n")?;
        me.pause(1.0)?;
        me.window.state_mut().get_mut::<Beside>().0 = false;
        let (x, y) = me.at(3.0, 3.0);
        me.window.runtime_mut().pointer_down(x, y);
        me.window.runtime_mut().pointer_up(x, y);
        me.frame()?;
    }
    if run("flood") {
        flood(&mut me)?;
    }
    if run("reconnect") {
        // Replacing the environment drops the old connection.
        handle.update(|app: &mut App, tx| {
            app.environments.clear();
            app.emit(tx, intent::Disconnected("local".into()));
        });
        me.write("lost\n")?;
        me.pause(0.5)?;
        connect(&session, &handle, &home)?;
        me.pause(1.0)?;
        me.write("echo back > back.txt\n")?;
        me.file("the same shell is there after a lost connection", "back.txt", "back\n")?;
        me.picture("reconnected")?;
    }
    me.write("exit\n")?;
    me.pause(1.5)?;
    me.picture("exited")?;
    for line in &me.window.state().get::<Heard>().0 {
        println!("    asked for {line}");
    }
    std::fs::remove_dir_all(&work)?;
    Ok(())
}

fn basics(me: &mut Person) -> Result<(), Error> {
    me.write("sh demo.sh\n")?;
    me.pause(0.8)?;
    me.picture("demo")?;

    me.write("sleep 100\n")?;
    me.pause(0.3)?;
    me.press(Key::Command('c'), CTRL)?;
    me.write("echo $? > stop.txt\n")?;
    me.file("Control+C stops a program", "stop.txt", "130\n")?;

    me.write("cat > ime.txt\n")?;
    me.pause(0.3)?;
    me.window.runtime_mut().ime(Ime::Preedit("にほん".into(), Some((9, 9)), Vec::new()));
    me.pause(0.2)?;
    me.picture("composing")?;
    me.window.runtime_mut().ime(Ime::Commit("日本 é".into()));
    me.write("\n")?;
    me.pause(0.2)?;
    // Control+D splits by default, so end the file as a menu would.
    me.press(Key::Command('c'), CTRL)?;
    me.file("an input method's text arrives", "ime.txt", "日本 é\n")?;

    me.write("cat -v > keys.txt\n")?;
    me.pause(0.3)?;
    for (key, mods) in [
        (Key::Up, NONE),
        (Key::Left, CTRL),
        (Key::Function(5), NONE),
        (Key::Text("x".into()), Mods { alt: true, ..NONE }),
        (Key::Tab, Mods { shift: true, ..NONE }),
    ] {
        me.press(key, mods)?;
    }
    me.write("\n")?;
    me.pause(0.2)?;
    me.press(Key::Command('c'), CTRL)?;
    me.file("named keys and modifiers", "keys.txt", "^[[A^[[1;5D^[[15~^[x^[[Z\n")?;

    let long: String = (0..6000).map(|n| format!("line {n} ünïcode\n")).collect();
    me.write("cat > paste.txt\n")?;
    me.pause(0.3)?;
    me.clipboard.set_text(&long);
    me.press(Key::Command('v'), CTRL_SHIFT)?;
    me.file("a long paste arrives whole", "paste.txt", &long)?;
    me.press(Key::Command('c'), CTRL)?;
    me.clipboard.set_text("echo one\necho two > pasted.txt");
    me.press(Key::Command('v'), CTRL_SHIFT)?;
    me.pause(0.4)?;
    me.picture("bracketed")?;
    me.write("\n")?;
    me.file("a bracketed paste runs once it is entered", "pasted.txt", "two\n")?;
    Ok(())
}

fn mouse(me: &mut Person) -> Result<(), Error> {
    me.write("clear; echo src/app.ts:2 and src/none.ts; seq 1 200 | tail -5\n")?;
    me.pause(0.5)?;
    let (x, y) = me.at(3.0, 0.5);
    me.window.runtime_mut().pointer_move(x, y);
    me.pause(0.4)?;
    me.picture("link")?;
    me.window.runtime_mut().physical_input(PhysicalInput::Modifiers(CTRL));
    me.window.runtime_mut().pointer_down(x, y);
    me.window.runtime_mut().pointer_up(x, y);
    me.frame()?;
    me.window.runtime_mut().physical_input(PhysicalInput::Modifiers(NONE));
    let opened =
        |me: &Person| me.window.state().get::<Heard>().0.iter().any(|it| it.contains("app.ts"));
    me.wait("Control and a click open a path", 5, opened)?;

    let (from, to) = (me.at(0.1, 1.5), me.at(2.9, 3.5));
    me.window.runtime_mut().pointer_down(from.0, from.1);
    me.frame()?;
    me.window.runtime_mut().pointer_move(to.0, to.1);
    me.frame()?;
    me.window.runtime_mut().pointer_up(to.0, to.1);
    me.frame()?;
    me.press(Key::Command('c'), CTRL_SHIFT)?;
    let copied = me.clipboard.clone();
    me.wait("a drag selects and copies", 3, |_| {
        copied.text().is_some_and(|text| text.as_str() == "196\n197\n198")
    })
    .inspect_err(|_| println!("    copied {:?}", copied.text()))?;
    me.window.runtime_mut().secondary_down(to.0, to.1);
    me.window.runtime_mut().secondary_up(to.0, to.1);
    me.pause(0.4)?;
    me.picture("menu")?;
    me.press(Key::Down, NONE)?;
    me.press(Key::Enter, NONE)?;
    let added =
        |me: &Person| me.window.state().get::<Heard>().0.iter().any(|it| it.starts_with("chat"));
    me.wait("the menu sends lines to the chat", 5, added)?;

    me.write("clear; seq 1 3000\n")?;
    me.pause(0.5)?;
    me.press(Key::Command('f'), CTRL_SHIFT)?;
    me.pause(0.3)?;
    me.write("99")?;
    me.pause(0.4)?;
    me.picture("find")?;
    me.press(Key::Enter, Mods { shift: true, ..NONE })?;
    me.press(Key::Enter, Mods { shift: true, ..NONE })?;
    me.pause(0.2)?;
    me.picture("find-back")?;
    me.press(Key::Escape, NONE)?;
    for _ in 0..5 {
        me.window.runtime_mut().window_wheel(x, y + 60.0, 120.0);
        me.frame()?;
    }
    me.pause(0.4)?;
    me.picture("scrolled")?;

    me.write("clear; printf '\\033[?1000h\\033[?1006h'; cat -v > mouse.txt\n")?;
    me.pause(0.5)?;
    let (x, y) = me.at(4.5, 2.5);
    me.window.runtime_mut().pointer_move(x, y);
    me.window.runtime_mut().pointer_down(x, y);
    me.frame()?;
    me.window.runtime_mut().pointer_up(x, y);
    me.frame()?;
    me.window.runtime_mut().window_wheel(x, y, 16.0);
    me.pause(0.4)?;
    me.write("\n")?;
    me.pause(0.2)?;
    me.press(Key::Command('c'), CTRL)?;
    me.file("a program hears the mouse", "mouse.txt", "^[[<0;5;3M^[[<0;5;3m^[[<64;5;3M\n")?;
    me.write("printf '\\033[?1000l'; clear\n")?;
    Ok(())
}

fn panes(me: &mut Person) -> Result<(), Error> {
    me.write("clear; seq -s ' ' 1 90; stty size > before.txt\n")?;
    me.pause(0.5)?;
    me.window.resize((640.0, 700.0), 2.0)?;
    me.pause(0.8)?;
    me.picture("narrow")?;
    me.write("stty size > after.txt\n")?;
    me.pause(0.5)?;
    let size = |name: &str| std::fs::read_to_string(me.folder.join(name)).unwrap_or_default();
    println!("    stty size went from {:?} to {:?}", size("before.txt"), size("after.txt"));
    me.window.resize((1100.0, 700.0), 2.0)?;
    me.pause(0.5)?;
    let top = DRAWER.with_borrow(|at| at[1]);
    me.window.runtime_mut().pointer_move(500.0, top + 1.0);
    me.window.runtime_mut().pointer_down(500.0, top + 1.0);
    me.frame()?;
    for step in 1..=10 {
        me.window.runtime_mut().pointer_move(500.0, top + 1.0 - 8.0 * step as f32);
        me.frame()?;
    }
    me.window.runtime_mut().pointer_up(500.0, top - 79.0);
    let taller = |_: &Person| DRAWER.with_borrow(|at| (at[3] - 360.0).abs() < 1.0);
    me.wait("dragging the edge makes the drawer taller", 3, taller)?;
    me.pause(0.5)?;
    me.write("printf '\\a'; stty size > tall.txt\n")?;
    me.file("the shell hears the new size", "tall.txt", "19 155\n")?;
    me.press(Key::Command('d'), CTRL)?;
    me.pause(0.8)?;
    me.write("echo $((6*7)) > split.txt; tty\n")?;
    me.file("a split has its own shell and the keyboard", "split.txt", "42\n")?;
    me.press(Key::Command('n'), CTRL)?;
    me.pause(0.8)?;
    me.write("sleep 30\n")?;
    me.pause(1.5)?;
    me.picture("sidebar")?;
    me.press(Key::Text("[".into()), Mods { alt: true, ..CTRL })?;
    me.press(Key::Command('['), Mods { alt: true, ..CTRL })?;
    me.pause(0.6)?;
    me.picture("split")?;
    me.press(Key::Command('w'), CTRL)?;
    me.pause(0.5)?;
    me.picture("closing")?;
    me.press(Key::Enter, NONE)?;
    me.pause(0.8)?;
    me.picture("closed")?;
    Ok(())
}

fn flood(me: &mut Person) -> Result<(), Error> {
    me.pause(1.0)?;
    me.frames.clear();
    me.pause(1.0)?;
    me.times("idle");
    let runtime = me.window.runtime_mut();
    println!("    animating: {}, next wake: {:?}", runtime.animating(), runtime.next_wake());
    me.write("yes 'a line of output that keeps coming'\n")?;
    me.pause(0.5)?;
    me.frames.clear();
    me.pause(5.0)?;
    me.picture("yes")?;
    me.times("yes");
    me.press(Key::Command('c'), CTRL)?;
    me.write("echo done > yes.txt\n")?;
    let time = me.file("Control+C stops the flood", "yes.txt", "done\n")?;
    println!("    after {} ms", time.as_millis());
    me.write("seq 1 5000000 > big.txt; echo ready > ready.txt\n")?;
    me.file("a 39 MB file is ready", "ready.txt", "ready\n")?;
    me.pause(1.0)?;
    me.frames.clear();
    let started = Instant::now();
    me.write("cat big.txt; echo done > cat.txt\n")?;
    let path = me.folder.join("cat.txt");
    me.wait("cat has written 39 MB", 180, |_| path.exists())?;
    let bytes = std::fs::metadata(me.folder.join("big.txt"))?.len() as f64;
    println!("    {:.1} MB/s", bytes / 1e6 / started.elapsed().as_secs_f64());
    me.times("cat");
    me.pause(0.5)?;
    me.picture("cat")?;
    Ok(())
}
