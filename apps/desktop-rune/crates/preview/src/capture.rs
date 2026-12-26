//! Screenshots and recordings of the page, made from the frames the server sends.

use std::io::{Error, ErrorKind, Read, Result, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use rune::Tx;
use rune::image::CropRect;
use t3_core::{App, ThreadRef, intent};
use t3_prefs::{client, now_ms, t};
use t3_ui::{Toast, toast};

use crate::frames::{self, FrameSink};
use crate::sessions::{Session, TabId};
use crate::state::{browser, browser_mut, failed};
use crate::web_tabs::{self, PictureFor};

pub struct Recording {
    /// The recorder stops when this is dropped.
    _stop: Sender<()>,
}

/// Where the Electron app keeps them too.
fn folder() -> PathBuf {
    t3_prefs::state_dir().join("browser-artifacts")
}

fn sink(app: &App) -> Option<FrameSink> {
    let live = browser(app).live.as_ref().filter(|live| live.drawn)?;
    Some(live.painter.as_ref()?.sink.clone())
}

pub fn can_capture(app: &App) -> bool {
    web_tabs::is_drawn(app) || sink(app).is_some()
}

pub fn screenshot(app: &mut App, tx: &mut Tx) {
    if web_tabs::is_drawn(app) {
        return web_tabs::take_picture(app, PictureFor::Screenshot);
    }
    let Some(live) = &browser(app).live else { return };
    save_screenshot(
        app,
        tx,
        live.thread.clone(),
        live.tab.clone(),
        sink(app).and_then(|sink| sink.latest()),
    );
}

pub fn save_screenshot(
    app: &mut App,
    tx: &mut Tx,
    thread: ThreadRef,
    tab: TabId,
    frame: Option<Arc<[u8]>>,
) {
    let Some(frame) = frame else {
        return failed(app, tx, "Unable to capture screenshot", "The page has not been drawn yet.");
    };
    save_png(app, frame, None, move |app, tx, saved| {
        let current = browser(app);
        if current.shown.as_ref() != Some(&thread)
            || current.tab().is_none_or(|it| it.tab_id != tab)
        {
            return;
        }
        match saved {
            Ok(path) => {
                let title = t(app, "Screenshot saved", &[]);
                offer(app, tx, thread, title, path);
            }
            Err(why) => failed(app, tx, "Unable to capture screenshot", &why.to_string()),
        }
    });
}

/// Writes a frame, or a part of it, to a file on another thread.
pub fn save_png(
    app: &App,
    frame: Arc<[u8]>,
    part: Option<CropRect>,
    then: impl FnOnce(&mut App, &mut Tx, Result<PathBuf>) + Send + 'static,
) {
    let Some(handle) = app.handle.clone() else {
        return;
    };
    let path = folder().join(format!("screenshot-{}.png", t3_store::new_id()));
    std::thread::spawn(move || {
        let saved = frames::png(frame, part).map_err(Error::other).and_then(|png| {
            std::fs::create_dir_all(folder())?;
            std::fs::write(&path, png)?;
            Ok(path)
        });
        handle.update(move |app: &mut App, tx: &mut Tx| then(app, tx, saved));
    });
}

pub fn downloaded(app: &mut App, tx: &mut Tx, thread: ThreadRef, path: PathBuf) {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let title = t3_prefs::t!(app, "Downloaded {fileName}", fileName = name);
    offer(app, tx, thread, title, path);
}

fn offer(app: &mut App, tx: &mut Tx, thread: ThreadRef, title: String, path: PathBuf) {
    let (attach, copy, reveal) =
        (t(app, "Attach to chat", &[]), t(app, "Copy path", &[]), t(app, reveal_label(), &[]));
    let (attached, copied) = (path.clone(), path.display().to_string());
    let offer = Toast::success(title)
        .thread(thread.clone())
        .action(attach, move |app, tx| {
            let paths = vec![attached.clone()];
            app.emit(tx, intent::AttachFiles { thread: thread.clone(), paths });
        })
        .action(copy, move |_, tx| t3_ui::copy(tx, copied.clone()))
        .action(reveal, move |app, tx| {
            if let Err(why) = tx.reveal_path(&path) {
                failed(app, tx, "Unable to open folder", &why.to_string());
            }
        });
    toast(app, tx, offer);
}

fn reveal_label() -> &'static str {
    match std::env::consts::OS {
        "macos" => "Reveal in Finder",
        "windows" => "Reveal in File Explorer",
        _ => "Reveal in Files",
    }
}

/// Recording needs ffmpeg, which most Linux desktops and developers have. Without it the app does
/// not offer to record. It is made from the server's frames, which a page in a web view has none of.
pub fn can_record(app: &App) -> bool {
    static FOUND: OnceLock<bool> = OnceLock::new();
    let from_server = !browser(app).tab().is_some_and(Session::is_own);
    from_server
        && *FOUND.get_or_init(|| {
            let name = format!("ffmpeg{}", std::env::consts::EXE_SUFFIX);
            let path = std::env::var_os("PATH").unwrap_or_default();
            std::env::split_paths(&path).any(|folder| folder.join(&name).is_file())
        })
}

pub fn toggle_recording(app: &mut App, tx: &mut Tx) {
    if browser(app).recording.is_some() {
        return finish_recording(app, tx);
    }
    let (Some(sink), Some(thread), Some(handle)) =
        (sink(app), browser(app).shown.clone(), app.handle.clone())
    else {
        return failed(app, tx, "Unable to start recording", "The page has not been drawn yet.");
    };
    let rate = client::settings(app).browser_recording_frame_rate.clamp(1, 60);
    let path = folder().join(format!("recording-{}.mp4", now_ms()));
    let (stop, stopped) = channel();
    browser_mut(app).recording = Some(Recording { _stop: stop });
    std::thread::spawn(move || {
        let done = record(&sink, &path, rate, &stopped);
        handle.update(move |app: &mut App, tx: &mut Tx| match done {
            Ok(()) => {
                let title = t(app, "Recording saved", &[]);
                offer(app, tx, thread, title, path);
            }
            Err(Failure::Start(why)) => {
                browser_mut(app).recording = None;
                failed(app, tx, "Unable to start recording", &why.to_string());
            }
            Err(Failure::Stop(why)) => {
                browser_mut(app).recording = None;
                failed(app, tx, "Unable to stop recording", &why.to_string());
            }
        });
    });
}

/// Ends the recording, if there is one. A toast says where it went once the file is complete.
pub fn finish_recording(app: &mut App, _: &mut Tx) {
    browser_mut(app).recording = None;
}

#[derive(Debug)]
enum Failure {
    Start(Error),
    Stop(Error),
}

fn record(
    sink: &FrameSink,
    path: &Path,
    rate: u32,
    stopped: &Receiver<()>,
) -> std::result::Result<(), Failure> {
    let mut encoder = start(sink, path, rate).map_err(Failure::Start)?;
    let written = feed(&mut encoder, sink, rate, stopped);
    drop(encoder.stdin.take());
    let mut why = String::new();
    if let Some(mut errors) = encoder.stderr.take() {
        let _ = errors.read_to_string(&mut why);
    }
    let status = encoder.wait().map_err(Failure::Stop)?;
    if status.success() {
        return written.map_err(Failure::Stop);
    }
    let _ = std::fs::remove_file(path);
    let why = why.lines().last().unwrap_or("ffmpeg stopped early").to_owned();
    Err(Failure::Stop(Error::other(why)))
}

fn start(sink: &FrameSink, path: &Path, rate: u32) -> Result<Child> {
    let first = sink.latest().ok_or(ErrorKind::NotFound)?;
    let (width, height, _) = frames::decode(first).map_err(Error::other)?;
    // The video has one size and H.264 wants it even; a page resized later is fitted into it.
    let (width, height) = ((width & !1).max(2), (height & !1).max(2));
    let fit = format!(
        "scale={width}:{height}:force_original_aspect_ratio=decrease,\
         pad={width}:{height}:(ow-iw)/2:(oh-ih)/2,setsar=1,format=yuv420p"
    );
    std::fs::create_dir_all(folder())?;
    rune::process::command("ffmpeg")
        .args(["-loglevel", "fatal", "-f", "image2pipe", "-c:v", "mjpeg", "-framerate"])
        .arg(rate.to_string())
        .args(["-i", "-", "-vf", &fit, "-c:v", "libx264", "-preset", "veryfast"])
        .args(["-movflags", "+faststart", "-y"])
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
}

/// Writes the newest frame at a steady rate. When the encoder falls behind, frames repeat so the
/// video keeps real time.
fn feed(encoder: &mut Child, sink: &FrameSink, rate: u32, stopped: &Receiver<()>) -> Result<()> {
    let input = encoder.stdin.as_mut().ok_or(ErrorKind::BrokenPipe)?;
    let began = Instant::now();
    let mut written = 0u32;
    loop {
        let due = (began.elapsed().as_secs_f64() * f64::from(rate)) as u32 + 1;
        if let Some(frame) = sink.latest() {
            for _ in written..due {
                input.write_all(&frame)?;
            }
        }
        written = due;
        let next = began + Duration::from_secs_f64(f64::from(due) / f64::from(rate));
        match stopped.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Err(RecvTimeoutError::Timeout) => {}
            _ => return Ok(()),
        }
    }
}
