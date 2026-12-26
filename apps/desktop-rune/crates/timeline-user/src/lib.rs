//! Your messages, their attachments and context chips, and the image viewer.
//!
//! Rows hold popups and pictures, so a timeline must not draw them inside `rune::memo`, or must
//! add [`revision`] to the key and keep the row out of the memo while it is hovered.
//!
//! Pictures for other features:
//!
//! ```ignore
//! let source = Source::media_file(&thread, "docs/plan.png");
//! let item = Media::image("plan", source, "plan.png");
//! // A thumbnail the viewer opens from and returns to.
//! thumbnail(app, &item, [160.0, 90.0], 8.0)
//!     .on_press(move |app: &mut App, tx: &mut Tx| {
//!         open_media(app, tx, vec![item.clone()], 0, Some(thread.clone()));
//!     })
//! ```

mod actions;
mod attachments;
mod chips;
mod folds;
mod media;
mod media_menu;
mod note;
mod playback;
mod preview;
mod row;
pub mod select;
mod text;
mod viewer;
mod zoom;

#[cfg(test)]
mod tests;

use rune::{Cx, El};
use t3_core::intent::{Connected, OpenPicture};
use t3_core::{App, Slot, ThreadRef};
use t3_store::DetailChanged;

pub use actions::fork_from_run;
use folds::Folds;
pub use media::{Picture, Source, fetch, image, retry};
pub use preview::fetch_html;
pub use row::{revision, sending_row};
pub use viewer::{Media, open_media, thumbnail};

pub fn register(app: &mut App) {
    app.insert_per_window::<select::Selected>();
    app.insert(media::Loads::default());
    app.insert(playback::Sounds::default());
    app.insert(viewer::Viewer::default());
    app.insert(preview::Preview::default());
    app.insert(actions::Edits::default());
    app.insert(Folds::default());
    app.fill(Slot::Overlay("media-viewer"), viewer::overlay);
    app.fill(Slot::Overlay("message-file"), preview::overlay);
    app.fill(Slot::Overlay("edit-from-here"), actions::overlay);
    app.on::<Connected>(|app, _, Connected(environment)| media::reconnected(app, environment));
    app.on::<OpenPicture>(viewer::open_picture);
    app.on::<DetailChanged>(|app, tx, DetailChanged(thread)| {
        actions::settle(app, tx, Some(thread));
    });
}

/// The cards crate renders workflow scripts and machine moves in place of a prompt.
pub struct MessageCard(pub fn(&App, &mut Cx<App>, &ThreadRef, &t3_store::Item) -> Option<El>);

/// One of the person's messages.
pub fn row(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, item: &str) -> El {
    row::row_of(app, cx, thread, item)
}

/// Files someone sent, as they are drawn inside a message that is not the person's own.
pub fn files(app: &App, thread: &ThreadRef, key: &str, files: &[t3_store::Attachment]) -> Vec<El> {
    let note = note::Note::new(app, thread, key, String::new(), None, files);
    let split = note.split();
    let gallery =
        (!split.gallery.is_empty()).then(|| attachments::small_gallery(&note, &split.gallery));
    let sounds = split.sounds.iter().map(|file| attachments::sound(&note, file));
    let cards = split.cards.iter().map(|file| attachments::line(&note, file));
    gallery.into_iter().chain(sounds).chain(cards).collect()
}
