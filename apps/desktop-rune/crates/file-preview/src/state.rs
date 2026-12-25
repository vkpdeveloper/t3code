//! Every open file, kept while its tab is hidden so that drafts, undo and the place in it survive.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rune::{Image, ImageCache, TextEdit, Tx};
use rune_kit::{CodeLayoutHandle, ImageZoom};
use t3_core::{App, EnvironmentId, ThreadRef};
use t3_store::{Item, ItemBody, Store};

use crate::archive::{Archive, Row};
use crate::asset::Grants;
use crate::find::Find;
use crate::kind::{self, Kind};
use crate::large::LargeText;
use crate::media::Media;
use crate::save::Saves;
use crate::selection::Commenting;
use crate::sqlite::{Rows, Table};

/// Files kept once nothing shows them. Drafts are kept whatever this says.
const KEPT: usize = 12;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FileKey {
    pub environment: EnvironmentId,
    pub cwd: Arc<str>,
    /// Relative to `cwd`, or absolute for a file outside it.
    pub path: Arc<str>,
}

impl FileKey {
    pub fn absolute(&self) -> String {
        kind::absolute(&self.cwd, &self.path)
    }

    pub fn is_host(&self) -> bool {
        kind::is_host_path(&self.path)
    }

    /// The start of every element key in this file's panel. Rune reads a slash as a step into an
    /// element, so there are none.
    pub fn id(&self) -> String {
        format!("file:{}:{}", self.cwd, self.path).replace('/', "|")
    }

    pub fn name(&self) -> &str {
        kind::file_name(&self.path)
    }
}

/// Names a file the way the project knows it. None until the thread's project has loaded.
pub fn locate(app: &App, thread: &ThreadRef, path: &str) -> Option<FileKey> {
    let store = app.try_get::<Store>()?;
    let found = store.thread(thread).map(|thread| &**thread);
    let found = found.or_else(|| store.detail(thread).map(|detail| &detail.thread))?;
    let cwd = match &found.worktree_path {
        Some(path) => path.as_str(),
        None => &store.project(&thread.environment, &found.project_id)?.workspace_root,
    };
    Some(FileKey {
        environment: thread.environment.clone(),
        cwd: cwd.into(),
        path: kind::workspace_path(cwd, path).into(),
    })
}

pub struct OpenFile {
    /// The thread it was last opened from, which file addresses are signed for.
    pub thread: ThreadRef,
    pub kind: Kind,
    pub content: Content,
    pub loading: bool,
    /// The agent may have changed the file since it was read.
    pub stale: bool,
    /// The agent's work at the last read, to notice when there is more.
    pub seen: Option<String>,
    /// Tells the newest request's answer from an older one's.
    pub request: u64,
    /// The person chose to load it whatever its size.
    pub any_size: bool,
    /// The file's version, for contents that arrive by address.
    pub revision: Option<String>,
    /// Overrides the wrapping setting for this file.
    pub wrap: Option<bool>,
    /// Line to bring into view, counted from 1.
    pub reveal: Option<u32>,
    /// The revealed line stays marked until the text is clicked or edited.
    pub marked: Option<u32>,
    /// A revealed line shows the source whatever the saved view is.
    pub source: bool,
    pub saving_copy: bool,
    used: Cell<u64>,
}

pub enum Content {
    Loading,
    Failed(Failed),
    Text(Box<TextFile>),
    Large(LargeText),
    Document(Arc<[u8]>),
    Image { image: Image, zoom: ImageZoom },
    Media(Box<Media>),
    Font(Vec<String>),
    Archive(Box<ArchiveView>),
    Database(Box<Database>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Failed {
    pub message: String,
    pub reason: Option<String>,
    /// Shown for paths that could not be read.
    pub attempted: Option<String>,
    pub folder: Option<String>,
    pub size: Option<u64>,
    pub too_large: bool,
    /// Nothing will change by asking again.
    pub fixed: bool,
}

pub struct TextFile {
    pub edit: TextEdit,
    /// The text on disk with its own line endings, as last read or written.
    pub loaded: String,
    pub bytes: u64,
    /// Only the start of the file is here.
    pub truncated: bool,
    pub read_only: bool,
    pub saves: Saves,
    pub timer: bool,
    pub layout: CodeLayoutHandle,
    pub commenting: Option<Commenting>,
    /// Counts selection changes, so the buttons wait for the last one.
    pub moves: u64,
    /// The text as the table view reads it, made when that view opens.
    pub table: Option<Arc<[u8]>>,
}

pub struct ArchiveView {
    pub archive: Archive,
    pub bytes: u64,
    /// Empty, or ends in a slash.
    pub folder: String,
    pub rows: Vec<Row>,
    pub member: Option<Member>,
    pub password: TextEdit,
    pub unlocked: Option<String>,
}

pub struct Member {
    pub entry: usize,
    pub path: String,
    pub content: MemberContent,
}

pub enum MemberContent {
    Loading,
    /// Holds whether the last one was wrong.
    Password(bool),
    Failed(String),
    Text {
        edit: TextEdit,
        truncated: bool,
    },
    Image {
        image: Image,
        zoom: ImageZoom,
    },
}

pub struct Database {
    pub bytes: Arc<[u8]>,
    pub tables: Vec<Table>,
    pub table: usize,
    pub page: u64,
    pub rows: Option<Rows>,
    pub busy: bool,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct Files {
    pub open: HashMap<FileKey, OpenFile>,
    pub grants: HashMap<EnvironmentId, Grants>,
    pub asking_grants: HashSet<EnvironmentId>,
    pub find: Find,
    pub folders: crate::header::Folders,
    pub spare_zoom: ImageZoom,
    images: Option<ImageCache>,
    /// Files the view asked for this frame, so that each is opened once.
    asked: RefCell<HashSet<FileKey>>,
    clock: Cell<u64>,
}

impl Files {
    pub fn file(&self, key: &FileKey) -> Option<&OpenFile> {
        self.open.get(key)
    }

    pub fn file_mut(&mut self, key: &FileKey) -> Option<&mut OpenFile> {
        self.open.get_mut(key)
    }

    pub fn text(&self, key: &FileKey) -> Option<&TextFile> {
        match &self.open.get(key)?.content {
            Content::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn text_mut(&mut self, key: &FileKey) -> Option<&mut TextFile> {
        match &mut self.open.get_mut(key)?.content {
            Content::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn archive_mut(&mut self, key: &FileKey) -> Option<&mut ArchiveView> {
        match &mut self.open.get_mut(key)?.content {
            Content::Archive(view) => Some(view),
            _ => None,
        }
    }

    pub fn database_mut(&mut self, key: &FileKey) -> Option<&mut Database> {
        match &mut self.open.get_mut(key)?.content {
            Content::Database(view) => Some(view),
            _ => None,
        }
    }

    pub fn media_mut(&mut self, key: &FileKey) -> Option<&mut Media> {
        match &mut self.open.get_mut(key)?.content {
            Content::Media(media) => Some(media),
            _ => None,
        }
    }

    pub fn can_write(&self, key: &FileKey) -> bool {
        !key.is_host() && self.grants.get(&key.environment).is_some_and(|it| it.write)
    }

    /// Notes that a view shows this file, and whether it is the first time since it was asked for.
    pub fn touch(&self, key: &FileKey) -> bool {
        self.clock.set(self.clock.get() + 1);
        if let Some(file) = self.open.get(key) {
            file.used.set(self.clock.get());
        }
        let due = self.open.get(key).is_none_or(|file| file.stale && !file.loading);
        due && self.asked.borrow_mut().insert(key.clone())
    }

    pub fn answered(&self, key: &FileKey) {
        self.asked.borrow_mut().remove(key);
    }

    /// Lets go of the files nobody has looked at for longest.
    pub fn make_room(&mut self) {
        if self.open.len() <= KEPT {
            return;
        }
        let idle = self.open.iter().filter(|(_, file)| !file.has_draft());
        let mut idle: Vec<_> = idle.map(|(key, file)| (file.used.get(), key.clone())).collect();
        idle.sort_by_key(|(used, _)| *used);
        for (_, key) in idle.into_iter().take(self.open.len() - KEPT) {
            self.open.remove(&key);
        }
    }

    pub fn images(&mut self, app_waker: impl FnOnce() -> rune::Waker) -> &mut ImageCache {
        self.images.get_or_insert_with(|| ImageCache::new(app_waker()))
    }
}

impl OpenFile {
    pub fn new(thread: ThreadRef, kind: Kind) -> Self {
        Self {
            thread,
            kind,
            content: Content::Loading,
            loading: false,
            stale: false,
            seen: None,
            request: 0,
            any_size: false,
            revision: None,
            wrap: None,
            reveal: None,
            marked: None,
            source: false,
            saving_copy: false,
            used: Cell::new(u64::MAX),
        }
    }

    pub fn has_draft(&self) -> bool {
        matches!(&self.content, Content::Text(text) if text.saves.is_pending())
    }
}

/// Redraws the window from any thread.
pub fn waker(app: &App) -> rune::Waker {
    let handle = app.handle.clone();
    Arc::new(move || {
        if let Some(handle) = &handle {
            handle.update(|_: &mut App, _: &mut Tx| {});
        }
    })
}

/// Names how far the agent's work on files has come. When it changes, files are worth reading
/// again.
pub fn work_seen(app: &App, thread: &ThreadRef) -> Option<String> {
    let detail = app.try_get::<Store>()?.detail(thread)?;
    let mut running = 0;
    let touches = |item: &&Arc<Item>| {
        matches!(
            item.body,
            ItemBody::CommandExecution(_)
                | ItemBody::FileChange(_)
                | ItemBody::DynamicTool(_)
                | ItemBody::Subagent(_)
        )
    };
    let settled = detail.items().rev().filter(touches).find(|item| {
        running += usize::from(!item.status.is_terminal());
        item.status.is_terminal()
    });
    let settled = settled.map(|item| item.id.to_string()).unwrap_or_default();
    Some(format!("{settled}:{running}:{}", detail.checkpoints.len()))
}
