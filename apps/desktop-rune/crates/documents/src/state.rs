//! Open files: decoding away from the UI thread, and keeping what was decoded.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use rune::{Cx, El, TextEdit, Tx};
use t3_core::App;

use crate::{chrome, notebook, office, pdf, table};

/// Files kept decoded. Going back and forth between a few files stays instant.
const KEPT: usize = 8;
const KEPT_BYTES: usize = 512 << 20;
const MEGABYTE: usize = 1 << 20;

pub(crate) const TOO_LARGE: &str = "This file is too large to preview.";
pub(crate) const BROKEN: &str = "Could not preview this file.";

pub(crate) type Id = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Pdf,
    Delimited,
    JsonLines,
    Parquet,
    Notebook,
    Office(office::Format),
}

impl Kind {
    pub fn of(path: &str) -> Option<Self> {
        let (_, extension) = path.rsplit_once('.')?;
        Some(match extension.to_ascii_lowercase().as_str() {
            "pdf" => Self::Pdf,
            "csv" | "tsv" | "tab" => Self::Delimited,
            "jsonl" | "ndjson" => Self::JsonLines,
            "parquet" => Self::Parquet,
            "ipynb" => Self::Notebook,
            other => Self::Office(office::Format::of(other)?),
        })
    }

    fn limit(self) -> usize {
        match self {
            Self::Delimited | Self::JsonLines | Self::Parquet => 256 * MEGABYTE,
            Self::Notebook | Self::Office(office::Format::Rtf) => 8 * MEGABYTE,
            Self::Pdf | Self::Office(_) => 50 * MEGABYTE,
        }
    }
}

#[derive(Debug)]
pub(crate) enum Failure {
    Message(String),
    Password { wrong: bool },
}

impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        Self::Message(message.to_owned())
    }
}

pub(crate) enum Body {
    Pdf(Box<pdf::Document>),
    Table(Box<table::Document>),
    Notebook(notebook::Document),
    Office(office::Document),
}

enum State {
    Failed(String),
    Locked { wrong: bool, busy: bool, password: Box<TextEdit> },
    Ready(Body),
}

pub(crate) struct Entry {
    id: Id,
    pub path: String,
    kind: Kind,
    /// The copy the caller last drew, so an unchanged file is recognised by its address.
    bytes: RefCell<Arc<[u8]>>,
    used: Cell<u64>,
    state: State,
}

impl Entry {
    pub fn size(&self) -> usize {
        self.bytes.borrow().len()
    }

    fn holds(&self, path: &str, bytes: &Arc<[u8]>) -> bool {
        if self.path != path {
            return false;
        }
        let mut mine = self.bytes.borrow_mut();
        if Arc::ptr_eq(&mine, bytes) {
            return true;
        }
        let same = **mine == **bytes;
        if same {
            *mine = bytes.clone();
        }
        same
    }
}

struct Opening {
    id: Id,
    path: String,
    kind: Kind,
    bytes: Arc<[u8]>,
}

/// Views only borrow the app, so a file met for the first time waits in `opening` until its
/// decoded form arrives and moves it to `entries`.
#[derive(Default)]
pub(crate) struct Docs {
    entries: Vec<Entry>,
    opening: RefCell<Vec<Opening>>,
    clock: Cell<u64>,
    ids: Cell<Id>,
    /// Takes what is typed into a field in the frame after its file has gone.
    stray: TextEdit,
}

impl Docs {
    pub fn entry(&self, id: Id) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    pub fn body(&self, id: Id) -> Option<&Body> {
        match &self.entry(id)?.state {
            State::Ready(body) => Some(body),
            _ => None,
        }
    }

    pub fn body_mut(&mut self, id: Id) -> Option<&mut Body> {
        match &mut self.entries.iter_mut().find(|entry| entry.id == id)?.state {
            State::Ready(body) => Some(body),
            _ => None,
        }
    }

    fn state(&mut self, id: Id) -> Option<&mut State> {
        self.entries.iter_mut().find(|entry| entry.id == id).map(|entry| &mut entry.state)
    }

    fn trim(&mut self) {
        let mut newest: Vec<_> =
            self.entries.iter().map(|entry| (entry.used.get(), entry.size())).collect();
        newest.sort_unstable_by(|a, b| b.cmp(a));
        let mut bytes = 0;
        let kept = newest.iter().take(KEPT).take_while(|(_, size)| {
            bytes += size;
            bytes <= KEPT_BYTES
        });
        // The file on screen stays however large it is.
        let kept = kept.count().max(1);
        if let Some(&(oldest, _)) = newest.get(kept - 1) {
            self.entries.retain(|entry| entry.used.get() >= oldest);
        }
    }
}

pub(crate) fn docs(app: &App) -> &Docs {
    app.get::<Docs>()
}

pub(crate) fn view(app: &App, cx: &mut Cx<App>, path: &str, bytes: &Arc<[u8]>) -> El {
    let docs = docs(app);
    let now = docs.clock.get() + 1;
    docs.clock.set(now);
    if let Some(entry) = docs.entries.iter().find(|entry| entry.holds(path, bytes)) {
        entry.used.set(now);
        return show(app, cx, entry);
    }
    let Some(kind) = Kind::of(path) else {
        return chrome::failure(app, BROKEN);
    };
    let known = docs
        .opening
        .borrow()
        .iter()
        .any(|it| it.path == path && (Arc::ptr_eq(&it.bytes, bytes) || *it.bytes == **bytes));
    if !known {
        let id = docs.ids.get() + 1;
        docs.ids.set(id);
        docs.opening.borrow_mut().push(Opening {
            id,
            path: path.to_owned(),
            kind,
            bytes: bytes.clone(),
        });
        decode(app, id, kind, bytes.clone(), path, String::new());
    }
    chrome::loading(app)
}

fn show(app: &App, cx: &mut Cx<App>, entry: &Entry) -> El {
    match &entry.state {
        State::Failed(message) => chrome::failure(app, message),
        State::Locked { wrong, busy, password } => {
            chrome::password(app, entry.id, password, *wrong, *busy)
        }
        State::Ready(Body::Pdf(doc)) => pdf::view(app, cx, entry.id, doc),
        State::Ready(Body::Table(doc)) => table::view(app, cx, entry.id, entry, doc),
        State::Ready(Body::Notebook(doc)) => notebook::view(app, cx, entry.id, entry, doc),
        State::Ready(Body::Office(doc)) => office::view(app, cx, entry.id, entry, doc),
    }
}

fn decode(app: &App, id: Id, kind: Kind, bytes: Arc<[u8]>, path: &str, password: String) {
    let Some(handle) = app.handle.clone() else {
        return;
    };
    let path = path.to_owned();
    let run = move || {
        let tell = handle.clone();
        let mut done = Some(move |result| {
            handle.update(move |app: &mut App, tx: &mut Tx| finish(app, tx, id, result));
        });
        // Decoders meet files nobody checked. One that trips over its file must not take the
        // app with it, and must still answer.
        let _ = catch_unwind(AssertUnwindSafe(|| {
            if bytes.len() > kind.limit() {
                return done.take().into_iter().for_each(|done| done(Err(TOO_LARGE.into())));
            }
            if kind == Kind::Pdf {
                return pdf::serve(id, &bytes, &password, &tell, &mut done);
            }
            let result = open(kind, &bytes, &path);
            if let Some(done) = done.take() {
                done(result);
            }
        }));
        if let Some(done) = done.take() {
            done(Err(BROKEN.into()));
        }
    };
    // Deeply nested files recurse further than a default thread's stack allows.
    let thread = std::thread::Builder::new().name("document".into()).stack_size(16 * MEGABYTE);
    if thread.spawn(run).is_err() {
        eprintln!("documents: could not start a decoding thread");
    }
}

fn open(kind: Kind, bytes: &Arc<[u8]>, path: &str) -> Result<Body, Failure> {
    match kind {
        Kind::Pdf => Err(BROKEN.into()),
        Kind::Delimited => table::open_delimited(bytes, path).map(Box::new).map(Body::Table),
        Kind::JsonLines => table::open_json_lines(bytes).map(Box::new).map(Body::Table),
        Kind::Parquet => table::open_parquet(bytes).map(Box::new).map(Body::Table),
        Kind::Notebook => notebook::open(bytes).map(Body::Notebook),
        Kind::Office(format) => office::open(format, bytes).map(Body::Office),
    }
}

fn finish(app: &mut App, tx: &mut Tx, id: Id, result: Result<Body, Failure>) {
    let state = match result {
        Ok(body) => State::Ready(body),
        Err(Failure::Message(message)) => State::Failed(message),
        Err(Failure::Password { wrong }) => {
            State::Locked { wrong, busy: false, password: Box::default() }
        }
    };
    let docs = app.get_mut::<Docs>();
    let opening = docs.opening.get_mut();
    if let Some(at) = opening.iter().position(|it| it.id == id) {
        let Opening { path, kind, bytes, .. } = opening.swap_remove(at);
        let used = Cell::new(docs.clock.get());
        docs.entries.push(Entry { id, path, kind, bytes: RefCell::new(bytes), used, state });
        docs.trim();
    } else if let Some(old) = docs.state(id) {
        *old = state;
    }
    tx.animated();
}

pub(crate) fn password_mut(app: &mut App, id: Id) -> &mut TextEdit {
    let Docs { entries, stray, .. } = app.get_mut::<Docs>();
    match entries.iter_mut().find(|entry| entry.id == id).map(|entry| &mut entry.state) {
        Some(State::Locked { password, .. }) => password,
        _ => stray,
    }
}

/// The find field of a PDF.
pub(crate) fn query_mut(app: &mut App, id: Id) -> &mut TextEdit {
    let Docs { entries, stray, .. } = app.get_mut::<Docs>();
    match entries.iter_mut().find(|entry| entry.id == id).map(|entry| &mut entry.state) {
        Some(State::Ready(Body::Pdf(doc))) => &mut doc.find.query,
        _ => stray,
    }
}

pub(crate) fn unlock(app: &mut App, id: Id) {
    let Some(State::Locked { busy, password, .. }) = app.get_mut::<Docs>().state(id) else {
        return;
    };
    if *busy || password.text.is_empty() {
        return;
    }
    *busy = true;
    let password = password.text.clone();
    if let Some(entry) = docs(app).entry(id) {
        let bytes = entry.bytes.borrow().clone();
        decode(app, id, entry.kind, bytes, &entry.path, password);
    }
}

/// The file's own state, when it is still open.
macro_rules! body {
    ($name:ident, $name_mut:ident, $variant:ident, $doc:ty) => {
        pub(crate) fn $name(app: &App, id: Id) -> Option<&$doc> {
            match docs(app).body(id)? {
                Body::$variant(doc) => Some(doc),
                _ => None,
            }
        }

        pub(crate) fn $name_mut(app: &mut App, id: Id) -> Option<&mut $doc> {
            match app.get_mut::<Docs>().body_mut(id)? {
                Body::$variant(doc) => Some(doc),
                _ => None,
            }
        }
    };
}

body!(pdf, pdf_mut, Pdf, pdf::Document);
body!(notebook, notebook_mut, Notebook, notebook::Document);
body!(office, office_mut, Office, office::Document);

pub(crate) fn table_mut(app: &mut App, id: Id) -> Option<&mut table::Document> {
    match app.get_mut::<Docs>().body_mut(id)? {
        Body::Table(doc) => Some(doc),
        _ => None,
    }
}
