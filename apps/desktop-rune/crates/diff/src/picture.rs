//! Changed images, shown as they are in the working tree.

use std::io::Read;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

use rune::{El, ImageLimits, Pixels, SurfaceFit, Tx, col, el, row};
use rune_kit::diff::FileStatus;
use serde_json::{Value, json};
use t3_core::{App, ThreadRef};

use crate::file::thread_path;
use crate::load::files_near;
use crate::model::{Diffs, Entry, Patch, Picture};
use crate::paths;
use crate::scope::{Query, Scope};

const MAX_SIDE: u32 = 1200;
const MAX_BYTES: u64 = 40 * 1024 * 1024;

/// The working tree still has the new version, which a commit or an earlier turn may not.
fn can_show(query: &Query, entry: &Entry) -> bool {
    matches!(query, Query::Git { scope: Scope::Branch | Scope::Uncommitted, .. })
        && entry.patch == Patch::Ready
        && entry.status != FileStatus::Deleted
        && paths::is_image(&entry.path)
}

/// Asks for the images in view. Returns whether any were missing.
pub fn fill(app: &mut App, thread: &ThreadRef) -> bool {
    let Some(panel) = app.get::<Diffs>().panel(thread) else { return false };
    let Some(query) = &panel.asked else { return false };
    let mut wanted = Vec::new();
    for file in files_near(panel) {
        let Some(entry) = panel.entry(file) else { continue };
        let blank = panel.diff.files()[file].hunks.is_empty();
        if blank && entry.picture.is_none() && !panel.diff.collapsed(file) && can_show(query, entry)
        {
            wanted.push((panel.shown[file], entry.path.clone(), thread_path(app, thread, entry)));
        }
    }
    let any = !wanted.is_empty();
    for (index, path, on_disk) in wanted {
        let entry = &mut app.get_mut::<Diffs>().panel_mut(thread).entries[index];
        let Some(on_disk) = on_disk else {
            entry.picture = Some(Picture::Failed);
            continue;
        };
        entry.picture = Some(Picture::Loading);
        let resource =
            json!({ "_tag": "workspace-file", "threadId": thread.thread, "path": on_disk });
        let (owner, environment) = (thread.clone(), thread.environment.clone());
        app.call(&environment, "assets.createUrl", json!({ "resource": resource }), {
            move |app, _, reply| download(app, owner, path, reply.ok())
        });
    }
    any
}

fn download(app: &mut App, thread: ThreadRef, path: String, reply: Option<Value>) {
    let base = app.environments.get(&thread.environment).map(|it| it.http_base.clone());
    let relative = reply.and_then(|value| Some(value.get("relativeUrl")?.as_str()?.to_owned()));
    let Some(handle) = app.handle.clone() else { return };
    thread::spawn(move || {
        let picture = base.zip(relative).and_then(|(base, relative)| {
            read(&format!("{}/{}", base.trim_end_matches('/'), relative.trim_start_matches('/')))
        });
        handle.update(move |app: &mut App, _: &mut Tx| {
            let panel = app.get_mut::<Diffs>().panel_mut(&thread);
            if let Some(entry) = panel.entries.iter_mut().find(|entry| entry.path == path) {
                entry.picture = Some(picture.unwrap_or(Picture::Failed));
            }
        });
    });
}

fn read(url: &str) -> Option<Picture> {
    let mut bytes = Vec::new();
    let mut reply = ureq::get(url).call().ok()?;
    reply.body_mut().as_reader().take(MAX_BYTES).read_to_end(&mut bytes).ok()?;
    let limits = ImageLimits::new().with_first_frame_only(true);
    let decoded = block_on(rune::decode_rgba_scaled(bytes, MAX_SIDE, limits));
    let (width, height, rgba) = decoded.ok()?;
    let size = (width as f32, height as f32);
    Some(Picture::Ready { pixels: Pixels::from_rgba(width, height, rgba), size })
}

pub fn view(app: &App, path: &str, pixels: &Pixels, (width, height): (f32, f32), room: f32) -> El {
    // Never taller than a screenful.
    let scale = (360.0 / height).min(room.min(560.0) / width).min(1.0);
    let picture = el()
        .size(width * scale, height * scale)
        .pixels_fit(pixels, SurfaceFit::Fit)
        .role("img")
        .label(path.to_owned());
    let frame = row().radius(6.0).border(1.0, app.colors.hairline).padding(1.0).child(picture);
    // At the left, as unwrapped code makes this row wider than the panel.
    col().w_full().padding(16.0).items_start().fill(app.colors.canvas).child(frame)
}

struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn block_on<T>(future: impl Future<Output = T>) -> T {
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(value) => return value,
            Poll::Pending => thread::park(),
        }
    }
}
