//! One message as the rows draw it, whether it is in the timeline or still on its way.

use serde_json::Value;
use t3_core::{App, ThreadRef};
use t3_store::Attachment;

use crate::media::Source;
use crate::text::{FileKind, field, file_kind, references, without_references};
use crate::viewer::Media;

pub(crate) struct Note<'a> {
    pub app: &'a App,
    pub thread: &'a ThreadRef,
    /// Unique in the window.
    pub key: &'a str,
    /// What is left to read once the files it only points at are drawn on their own.
    pub text: String,
    pub context: Option<&'a Value>,
    pub files: &'a [Attachment],
    pub sending: bool,
}

/// The files of a message by how they are shown.
#[derive(Default)]
pub(crate) struct Files<'a> {
    pub gallery: Vec<Media>,
    pub sounds: Vec<&'a Attachment>,
    pub cards: Vec<&'a Attachment>,
}

impl<'a> Note<'a> {
    pub fn new(
        app: &'a App,
        thread: &'a ThreadRef,
        key: &'a str,
        text: String,
        context: Option<&'a Value>,
        files: &'a [Attachment],
    ) -> Self {
        let mut note = Self { app, thread, key, text, context, files, sending: false };
        let points_at_file = |id: &str, sounds_only: bool| {
            let file = note.record(id).and_then(|record| note.file(record));
            file.is_some_and(|file| !sounds_only || kind(file) == FileKind::Audio)
        };
        let words = without_references(&note.text, |it| points_at_file(&it.id, false));
        note.text = if words.trim().is_empty() {
            String::new()
        } else {
            without_references(&note.text, |it| points_at_file(&it.id, true))
        };
        note
    }

    pub fn record(&self, id: &str) -> Option<&'a Value> {
        crate::text::record(self.context, id)
    }

    /// The attachment a record stands for.
    pub fn file(&self, record: &Value) -> Option<&'a Attachment> {
        let id = field(record, "attachmentId")?;
        self.files.iter().find(|file| &*file.id == id)
    }

    pub fn media(&self, file: &Attachment) -> Media {
        let source = Source::attachment(&self.thread.environment, file);
        let key = format!("{}-{}", self.key, file.id);
        match kind(file) {
            FileKind::Video => Media::video(key, source, &file.name),
            _ => Media::image(key, source, &file.name),
        }
    }

    pub fn split(&self) -> Files<'a> {
        let records = self.context.and_then(|context| context.get("records")?.as_array());
        let records = records.map(Vec::as_slice).unwrap_or_default();
        // A screenshot under an annotation is shown with the annotation.
        let hidden: Vec<&str> = records
            .iter()
            .filter_map(|record| field(record, "screenshotContextId"))
            .filter_map(|id| Some(&*self.file(self.record(id)?)?.id))
            .collect();
        let named: Vec<&str> = references(&self.text)
            .iter()
            .filter_map(|it| Some(&*self.file(self.record(&it.id)?)?.id))
            .collect();
        let mut split = Files::default();
        for file in self.files.iter().filter(|file| !hidden.contains(&&*file.id)) {
            match kind(file) {
                FileKind::Image | FileKind::Video => split.gallery.push(self.media(file)),
                FileKind::Audio => split.sounds.push(file),
                FileKind::Other if !named.contains(&&*file.id) => split.cards.push(file),
                FileKind::Other => {}
            }
        }
        split
    }
}

pub(crate) fn kind(file: &Attachment) -> FileKind {
    file_kind(&file.name, &file.mime_type)
}
