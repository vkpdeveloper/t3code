//! Turns the browser's JPEG frames into pixels on a thread of their own, always the newest one.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::Thread;

use rune::Pixels;
use rune::image::{CropRect, EncodeFormat, ImageLimits, crop_and_encode, decode_rgba_scaled};

/// The largest frame the server sends is 7680 by 4320.
const MAX_SIDE: u32 = 8192;

#[derive(Default)]
struct Slot {
    waiting: Option<Arc<[u8]>>,
    latest: Option<Arc<[u8]>>,
    closed: bool,
}

#[derive(Default)]
struct Shared {
    slot: Mutex<Slot>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Where the socket thread leaves frames. Never blocks on decoding.
#[derive(Clone)]
pub struct FrameSink(Arc<Shared>);

impl FrameSink {
    pub fn push(&self, jpeg: Vec<u8>) {
        let jpeg: Arc<[u8]> = jpeg.into();
        let mut slot = self.0.lock();
        slot.latest = Some(jpeg.clone());
        slot.waiting = Some(jpeg);
        self.0.changed.notify_one();
    }

    /// The newest frame as it came, for a recording or a screenshot.
    pub fn latest(&self) -> Option<Arc<[u8]>> {
        self.0.lock().latest.clone()
    }
}

/// The decoding thread; it ends when this is dropped.
pub struct Painter {
    pub sink: FrameSink,
    pub pixels: Pixels,
}

impl Painter {
    /// `on_first` runs once, off the UI thread, when there is something to show.
    pub fn new(on_first: impl FnOnce() + Send + 'static) -> std::io::Result<Self> {
        let sink = FrameSink(Arc::default());
        let pixels = Pixels::new();
        let (from, to) = (sink.clone(), pixels.clone());
        std::thread::Builder::new()
            .name("t3-preview-frames".into())
            .spawn(move || paint(&from.0, &to, on_first))?;
        Ok(Self { sink, pixels })
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        self.sink.0.lock().closed = true;
        self.sink.0.changed.notify_one();
    }
}

fn paint(shared: &Shared, pixels: &Pixels, on_first: impl FnOnce()) {
    let mut on_first = Some(on_first);
    loop {
        let jpeg = {
            let mut slot = shared
                .changed
                .wait_while(shared.lock(), |slot| slot.waiting.is_none() && !slot.closed)
                .unwrap_or_else(PoisonError::into_inner);
            if slot.closed {
                return;
            }
            slot.waiting.take()
        };
        // A frame that does not decode is skipped: the next one replaces it anyway.
        if let Some(jpeg) = jpeg
            && let Ok((width, height, rgba)) = decode(jpeg)
        {
            pixels.set(width, height, rgba);
            if let Some(on_first) = on_first.take() {
                on_first();
            }
        }
    }
}

/// Decodes on the calling thread's time, so never call it on the UI thread.
pub fn decode(jpeg: Arc<[u8]>) -> Result<(u32, u32, Vec<u8>), String> {
    wait(decode_rgba_scaled(jpeg, MAX_SIDE, ImageLimits::new())).map_err(|error| error.to_string())
}

/// A frame, or a part of it in pixels, as PNG. As slow as [`decode`].
pub fn png(jpeg: Arc<[u8]>, part: Option<CropRect>) -> Result<Vec<u8>, String> {
    wait(crop_and_encode(jpeg, part, MAX_SIDE, EncodeFormat::Png, ImageLimits::new()))
        .map_err(|error| error.to_string())
}

struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn wait<T>(work: impl Future<Output = T>) -> T {
    let mut work = std::pin::pin!(work);
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    loop {
        match work.as_mut().poll(&mut Context::from_waker(&waker)) {
            Poll::Ready(done) => return done,
            Poll::Pending => std::thread::park(),
        }
    }
}
