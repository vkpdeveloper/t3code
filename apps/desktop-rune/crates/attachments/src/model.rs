//! What is attached to each thread's next message.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use rune::{Pixels, TextEdit};
use serde_json::Value;
use t3_core::ThreadRef;
use t3_store::{Attachment, Id};

use crate::kind::MESSAGE_SIZE_CAP;
use crate::viewer::Viewer;

pub type Key = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Image,
    File,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Memory(Arc<[u8]>),
    Disk(PathBuf),
    /// Uploaded before this window opened, and the bytes have not been fetched.
    Server,
}

#[derive(Clone, Debug)]
pub struct Upload {
    /// Tells a reply for this try from one for an earlier try.
    pub job: u64,
    pub cancel: Arc<AtomicBool>,
    pub id: Option<Id>,
    /// Unset until the upload has taken long enough to be worth showing.
    pub percent: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Again {
    Upload,
    /// The bytes are on the server, which could not be asked about them.
    Verify,
    Never,
}

#[derive(Clone, Debug)]
pub struct Failure {
    pub reason: String,
    pub id: Option<Id>,
    pub again: Again,
}

#[derive(Clone, Debug)]
pub enum State {
    Preparing,
    /// Uploaded in an earlier run, being checked.
    Checking(Id),
    Queued,
    Uploading(Upload),
    Ready(Id),
    Failed(Failure),
}

impl State {
    /// The file this item holds on the server, finished or not.
    pub fn stored(&self) -> Option<&Id> {
        match self {
            Self::Checking(id) | Self::Ready(id) => Some(id),
            Self::Uploading(upload) => upload.id.as_ref(),
            Self::Failed(failure) => failure.id.as_ref(),
            Self::Preparing | Self::Queued => None,
        }
    }
}

pub struct Item {
    pub key: Key,
    pub kind: Kind,
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub source: Source,
    /// Where it came from, sent along with it: pasted text, a screenshot.
    pub origin: Option<Value>,
    pub thumb: Option<Pixels>,
    pub state: State,
    /// It belongs to the queued message being edited, so taking it out must not delete it.
    pub is_queued: bool,
}

impl Item {
    pub fn attachment(&self, id: &Id) -> Attachment {
        Attachment {
            kind: if self.kind == Kind::Image { "image" } else { "file" }.into(),
            id: id.clone(),
            name: self.name.clone(),
            mime_type: self.mime.clone(),
            size_bytes: self.size.min(MESSAGE_SIZE_CAP),
            full_size_bytes: (self.size > MESSAGE_SIZE_CAP).then_some(self.size),
            source: self.origin.clone(),
        }
    }

    pub fn from_attachment(key: Key, file: &Attachment, state: State) -> Self {
        Self {
            key,
            kind: if &*file.kind == "image" { Kind::Image } else { Kind::File },
            name: file.name.clone(),
            mime: file.mime_type.clone(),
            size: file.full_size_bytes.unwrap_or(file.size_bytes),
            source: Source::Server,
            origin: file.source.clone(),
            thumb: None,
            state,
            is_queued: false,
        }
    }

    pub fn is_video(&self) -> bool {
        self.kind == Kind::File && self.mime.starts_with("video/")
    }
}

const ASIDE: &str = "#aside";

/// Where a thread's own files are while a queued message is edited. Uploads go on there.
fn aside(thread: &ThreadRef) -> ThreadRef {
    ThreadRef { thread: format!("{}{ASIDE}", thread.thread).into(), ..thread.clone() }
}

/// The thread whose own files these are.
pub fn owner(thread: &ThreadRef) -> ThreadRef {
    let own = thread.thread.strip_suffix(ASIDE).unwrap_or(&thread.thread);
    ThreadRef { thread: own.into(), ..thread.clone() }
}

#[derive(Default)]
pub struct Attachments {
    pub drafts: HashMap<ThreadRef, Vec<Item>>,
    /// The files of the last message sent, so a refused one gets its thumbnails back.
    sent: Vec<Item>,
    last_key: Key,
    pub dropping: Option<ThreadRef>,
    pub viewer: Option<Viewer>,
    /// Where a label field that is going away puts its last edits.
    pub no_label: TextEdit,
}

impl Attachments {
    /// A number no item or upload has had.
    pub fn next_key(&mut self) -> Key {
        self.last_key += 1;
        self.last_key
    }

    pub fn items(&self, thread: &ThreadRef) -> &[Item] {
        self.drafts.get(thread).map_or(&[], Vec::as_slice)
    }

    pub fn item(&self, thread: &ThreadRef, key: Key) -> Option<&Item> {
        self.items(thread).iter().find(|item| item.key == key)
    }

    pub fn item_mut(&mut self, thread: &ThreadRef, key: Key) -> Option<&mut Item> {
        self.drafts.get_mut(thread)?.iter_mut().find(|item| item.key == key)
    }

    /// The thread an item is in now: a draft can become a real thread while its files upload.
    pub fn thread_of(&self, key: Key) -> Option<ThreadRef> {
        let holds = |items: &Vec<Item>| items.iter().any(|item| item.key == key);
        self.drafts.iter().find(|(_, items)| holds(items)).map(|(thread, _)| thread.clone())
    }

    pub fn push(&mut self, thread: &ThreadRef, item: Item) {
        self.drafts.entry(thread.clone()).or_default().push(item);
    }

    pub fn remove(&mut self, thread: &ThreadRef, key: Key) -> Option<Item> {
        let items = self.drafts.get_mut(thread)?;
        let index = items.iter().position(|item| item.key == key)?;
        let item = items.remove(index);
        if items.is_empty() {
            self.drafts.remove(thread);
        }
        Some(item)
    }

    /// The uploaded files.
    pub fn stored(&self, thread: &ThreadRef) -> Vec<Attachment> {
        let ready = |item: &Item| match &item.state {
            State::Ready(id) => Some(item.attachment(id)),
            _ => None,
        };
        self.items(thread).iter().filter_map(ready).collect()
    }

    pub fn take(&mut self, thread: &ThreadRef) -> Vec<Attachment> {
        let taken = self.stored(thread);
        self.sent = self.drafts.remove(thread).unwrap_or_default();
        taken
    }

    /// Returns the images that need their picture fetched, like [`Self::put_back`].
    pub fn open_edit(&mut self, thread: &ThreadRef, files: &[Attachment]) -> Vec<(Key, Id)> {
        let own = self.drafts.remove(thread).unwrap_or_default();
        self.drafts.insert(aside(thread), own);
        let missing = self.put_back(thread, files.to_vec());
        for item in self.drafts.get_mut(thread).into_iter().flatten() {
            item.is_queued = true;
        }
        missing
    }

    /// Brings back the thread's own files, and returns those added to the edit.
    pub fn close_edit(&mut self, thread: &ThreadRef) -> Vec<Item> {
        let mut added = self.drafts.remove(thread).unwrap_or_default();
        added.retain(|item| !item.is_queued);
        if let Some(own) = self.drafts.remove(&aside(thread)).filter(|own| !own.is_empty()) {
            self.drafts.insert(thread.clone(), own);
        }
        added
    }

    pub fn has_aside(&self, thread: &ThreadRef) -> bool {
        !self.items(&aside(thread)).is_empty()
    }

    pub fn is_editing(&self, thread: &ThreadRef) -> bool {
        self.drafts.contains_key(&aside(thread))
    }

    /// Returns the images that need their picture fetched.
    pub fn put_back(&mut self, thread: &ThreadRef, files: Vec<Attachment>) -> Vec<(Key, Id)> {
        let mut sent = std::mem::take(&mut self.sent);
        let mut missing = Vec::new();
        for file in files {
            let known = sent
                .iter()
                .position(|item| item.state.stored() == Some(&file.id))
                .map(|index| sent.swap_remove(index));
            let item = known.unwrap_or_else(|| {
                let key = self.next_key();
                if &*file.kind == "image" {
                    missing.push((key, file.id.clone()));
                }
                Item::from_attachment(key, &file, State::Ready(file.id.clone()))
            });
            self.push(thread, item);
        }
        missing
    }
}
