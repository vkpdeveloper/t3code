//! The connection to the tab on screen: what the page shows, who controls it and what it asks.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use rune::{TextEdit, Tx};
use serde_json::{Value, json};
use t3_core::{App, ThreadRef};
use t3_prefs::client::BrowserViewport;
use t3_prefs::t;
use t3_ui::{Toast, after, toast};

use crate::frames::Painter;
use crate::sessions::TabId;
use crate::state::{browser, browser_mut, failed, sync};
use crate::stream::{
    Control, Downloaded, Ended, Event, FileChooser, Pointer, SelectMenu, Size, Stream, Target,
};
use crate::surface::Held;

const RESIZE_EVERY: Duration = Duration::from_millis(150);
/// Long enough for a slow page's first picture.
const FRAME_DUE: Duration = Duration::from_secs(10);
const POINTER_REST: Duration = Duration::from_millis(700);

pub struct Live {
    id: u64,
    pub thread: ThreadRef,
    pub tab: TabId,
    target: Target,
    stream: Option<Stream>,
    pub painter: Option<Painter>,
    pub drawn: bool,
    /// Connected for a while and still nothing to draw.
    pub overdue: bool,
    connections: u32,
    pub viewport: Option<Size>,
    pub control: Control,
    /// The first word on who controls the page has come.
    pub settled: bool,
    pub pointer: Option<Pointer>,
    pub pointer_rests: bool,
    pub chooser: Option<FileChooser>,
    pub uploading: bool,
    pub menu: Option<SelectMenu>,
    pub ended: Option<Ended>,
    pub held: Held,
    asked_size: Option<(u32, u32)>,
    cap: (u32, u32),
    fitting: bool,
}

pub fn open(app: &mut App, tx: &mut Tx, thread: ThreadRef, tab: TabId) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (Some(environment), Some(signer), Some(handle)) = (
        app.environments.get(&thread.environment),
        t3_cloud::signer(app, &thread.environment),
        app.handle.clone(),
    ) else {
        return;
    };
    let target = Target {
        http_base: environment.http_base.clone(),
        signer,
        thread: thread.thread.clone(),
        tab: tab.clone(),
    };
    let cap = frame_cap(browser(app).room, browser(app).scale);
    let first = handle.clone();
    let painter = Painter::new(move || {
        first.update(move |app: &mut App, _: &mut Tx| {
            if let Some(live) = current(app, id) {
                (live.drawn, live.overdue) = (true, false);
            }
        });
    });
    let opened = painter.and_then(|painter| {
        let sink = painter.sink.clone();
        let stream = Stream::open(
            target.clone(),
            cap,
            move |event| {
                handle.update(move |app: &mut App, tx: &mut Tx| hear(app, tx, id, event));
            },
            move |frame| sink.push(frame),
        )?;
        Ok((painter, stream))
    });
    let (painter, stream, ended) = match opened {
        Ok((painter, stream)) => (Some(painter), Some(stream), None),
        Err(why) => (None, None, Some(Ended::Unavailable(why.to_string()))),
    };
    browser_mut(app).live = Some(Live {
        id,
        thread,
        tab,
        target,
        stream,
        painter,
        drawn: false,
        overdue: false,
        connections: 0,
        viewport: None,
        control: Control::default(),
        settled: false,
        pointer: None,
        pointer_rests: false,
        chooser: None,
        uploading: false,
        menu: None,
        ended,
        held: Held::default(),
        asked_size: None,
        cap,
        fitting: false,
    });
    fit(app, tx);
}

/// Drops the connection and makes a new one, after the reason it ended is gone.
pub fn reopen(app: &mut App, tx: &mut Tx) {
    browser_mut(app).live = None;
    sync(app, tx);
}

fn current(app: &mut App, id: u64) -> Option<&mut Live> {
    browser_mut(app).live.as_mut().filter(|live| live.id == id)
}

/// Sends input to the page. Nothing happens while someone else controls it.
pub fn send(app: &App, input: Value) {
    if let Some(live) = &browser(app).live
        && let Some(stream) = &live.stream
        && live.control.can_operate
        && (live.control.is_yours() || input["type"] == "takeControl")
    {
        stream.send(input);
    }
}

fn hear(app: &mut App, tx: &mut Tx, id: u64, event: Event) {
    let Some(live) = current(app, id) else {
        return;
    };
    match event {
        Event::Connected(true) => {
            live.connections += 1;
            let connection = live.connections;
            after(app, FRAME_DUE, move |app, _| {
                if let Some(live) = current(app, id)
                    && live.connections == connection
                {
                    live.overdue = !live.drawn;
                }
            });
        }
        // A picker or menu only reaches the connection that offered it.
        Event::Connected(false) => {
            (live.chooser, live.menu, live.pointer) = (None, None, None);
            (live.control, live.settled, live.asked_size) = (Control::default(), false, None);
            (live.held, live.overdue) = (Held::default(), false);
        }
        Event::Viewport(size) => live.viewport = Some(size),
        Event::Control(control) => {
            let gained = control.is_yours() && !live.control.is_yours();
            let asks = control.dialog != live.control.dialog;
            let default = control.dialog.as_ref().map(|dialog| dialog.default_value.clone());
            (live.control, live.settled) = (control, true);
            if gained {
                (live.pointer, live.asked_size) = (None, None);
            }
            if asks {
                let reply = &mut browser_mut(app).reply;
                reply.text = TextEdit::new(default.unwrap_or_default());
                reply.password = TextEdit::default();
            }
            fit(app, tx);
        }
        Event::Pointer(pointer) => {
            let sequence = pointer.sequence;
            (live.pointer, live.pointer_rests) = (Some(pointer), false);
            after(app, POINTER_REST, move |app, _| {
                if let Some(live) = current(app, id)
                    && live.pointer.as_ref().is_some_and(|now| now.sequence == sequence)
                {
                    live.pointer_rests = true;
                }
            });
        }
        Event::Popup(tab) => {
            let thread = live.thread.clone();
            let entry = browser_mut(app).threads.entry(thread).or_default();
            entry.tabs.select(&tab);
            sync(app, tx);
        }
        Event::Clipboard(text) => tx.copy(text),
        Event::Download(download) => offer_download(app, tx, &download),
        Event::FileChooser(chooser) => (live.chooser, live.uploading) = (Some(chooser), false),
        Event::FileChooserClosed(id) => {
            live.chooser.take_if(|chooser| chooser.id == id);
        }
        Event::SelectMenu(menu) => live.menu = Some(menu),
        Event::SelectMenuClosed(id) => {
            live.menu.take_if(|menu| menu.id == id);
        }
        Event::Ended(Ended::Gone) => {
            live.stream = None;
            let thread = live.thread.clone();
            crate::state::list(app, &thread);
        }
        Event::Ended(why) => (live.ended, live.stream) = (Some(why), None),
    }
}

/// Tells the server how much room the page has: its size when it fills the panel, and how large a
/// picture is worth sending. Waits a moment, so a dragged edge does not send every step.
pub fn fit(app: &mut App, _: &mut Tx) {
    let Some(live) = &mut browser_mut(app).live else {
        return;
    };
    if std::mem::replace(&mut live.fitting, true) {
        return;
    }
    let id = live.id;
    after(app, RESIZE_EVERY, move |app, _| {
        let fills = browser(app).tab().is_some_and(|tab| tab.viewport == BrowserViewport::Fill);
        let (room, scale) = (browser(app).room, browser(app).scale);
        let Some(live) = current(app, id) else {
            return;
        };
        live.fitting = false;
        if room[0] < 1.0 || room[1] < 1.0 {
            return;
        }
        let Some(stream) = &live.stream else {
            return;
        };
        let size = (room[0].round() as u32, room[1].round() as u32);
        if fills && live.control.is_yours() && live.asked_size != Some(size) {
            live.asked_size = Some(size);
            stream.send(json!({ "type": "resize", "width": size.0, "height": size.1 }));
        }
        let cap = frame_cap(room, scale);
        if worth_changing(live.cap, cap) {
            live.cap = cap;
            stream.set_frame_cap(cap.0, cap.1);
        }
    });
}

fn frame_cap(room: [f32; 2], scale: f32) -> (u32, u32) {
    if room[0] < 1.0 || room[1] < 1.0 {
        return (1920, 1080);
    }
    let pixels = |points: f32, most: f32| (points * scale.max(1.0)).round().clamp(1.0, most) as u32;
    (pixels(room[0], 7680.0), pixels(room[1], 4320.0))
}

/// Growing always needs sharper pictures. A little shrinking does not need smaller ones.
fn worth_changing(old: (u32, u32), new: (u32, u32)) -> bool {
    let shrunk = |old: u32, new: u32| f64::from(new) < f64::from(old) * 0.85;
    new.0 > old.0 || new.1 > old.1 || shrunk(old.0, new.0) || shrunk(old.1, new.1)
}

fn offer_download(app: &mut App, tx: &mut Tx, download: &Downloaded) {
    let title = t3_prefs::t!(app, "Downloaded {fileName}", fileName = download.file_name.clone());
    let save = t(app, "Save", &[]);
    let download = download.clone();
    let offer = Toast::success(title).action(save, move |app, tx| {
        save_download(app, tx, download.id.clone(), &download.file_name);
    });
    toast(app, tx, offer);
}

/// Asks where to keep a file the page downloaded, then fetches it from the server.
pub fn save_download(app: &mut App, tx: &mut Tx, id: String, file_name: &str) {
    let Some(target) = browser(app).live.as_ref().map(|live| live.target.clone()) else {
        return;
    };
    // The page chose this name, so only its last part counts.
    let name = file_name.rsplit(['/', '\\']).next().unwrap_or_default().to_owned();
    let title = t(app, "Save", &[]);
    t3_ui::choose_save_path(tx, &title, &name, move |app, path, _| {
        let Some(handle) = app.handle.clone() else {
            return;
        };
        std::thread::spawn(move || {
            let saved = fetch(&target, &id, &path);
            handle.update(move |app: &mut App, tx: &mut Tx| match saved {
                Ok(()) => {
                    let title = t(app, "Saved", &[]);
                    toast(app, tx, Toast::success(title).description(path.display().to_string()));
                }
                Err(why) => failed(app, tx, "Could not save the file", &why.to_string()),
            });
        });
    });
}

type Error = Box<dyn std::error::Error + Send + Sync>;

fn fetch(target: &Target, id: &str, path: &std::path::Path) -> Result<(), Error> {
    let mut reply = ureq::get(target.url("download", &[("id", id)])?).call()?;
    let mut file = std::fs::File::create(path)?;
    std::io::copy(&mut reply.body_mut().as_reader(), &mut file)?;
    Ok(())
}

/// Hands files to the page that asked for them. None cancels its picker.
pub fn upload(app: &mut App, paths: Vec<std::path::PathBuf>) {
    let Some(handle) = app.handle.clone() else {
        return;
    };
    let Some(live) = &mut browser_mut(app).live else {
        return;
    };
    let Some(chooser) = &live.chooser else {
        return;
    };
    live.uploading = true;
    let (id, target, chooser) = (live.id, live.target.clone(), chooser.id.clone());
    std::thread::spawn(move || {
        let sent = post(&target, &chooser, &paths);
        handle.update(move |app: &mut App, tx: &mut Tx| {
            if let Some(live) = current(app, id) {
                live.uploading = false;
                if sent.is_ok() {
                    live.chooser.take_if(|open| open.id == chooser);
                }
            }
            if let Err(why) = sent {
                failed(app, tx, "Could not send the files to the page", &why.to_string());
            }
        });
    });
}

fn post(target: &Target, chooser: &str, paths: &[std::path::PathBuf]) -> Result<(), Error> {
    const BOUNDARY: &str = "t3-code-upload-6f1d3c0a9b7e";
    let mut body = Vec::new();
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = name.replace('"', "%22").replace(['\r', '\n'], " ");
        body.extend_from_slice(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\
                 Content-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend(std::fs::read(path)?);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    let mut reply = ureq::post(target.url("upload", &[("chooser", chooser)])?)
        .config()
        .http_status_as_error(false)
        .build()
        .content_type(format!("multipart/form-data; boundary={BOUNDARY}"))
        .send(&body)?;
    if reply.status().is_success() {
        return Ok(());
    }
    let why = reply.body_mut().read_to_string().unwrap_or_default();
    Err(if why.is_empty() { "The upload was refused.".into() } else { why.into() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_shrink_keeps_the_picture_size() {
        assert_eq!(frame_cap([400.0, 300.5], 2.0), (800, 601));
        assert!(worth_changing((800, 600), (801, 600)));
        assert!(!worth_changing((800, 600), (700, 560)));
        assert!(worth_changing((800, 600), (600, 600)));
    }
}
