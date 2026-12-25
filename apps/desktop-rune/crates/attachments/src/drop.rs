//! Taking files dragged in from another app.

use std::path::PathBuf;

use rune::{El, Tx, row, text};
use t3_core::{App, ThreadRef, motion};
use t3_prefs::t;
use t3_ui::{Icon, font, icon};

use crate::attach_files;
use crate::model::Attachments;

/// Makes `content` take files dropped anywhere on it and shows where they will go. Wrap the
/// largest area that belongs to the thread; a target inside it still gets its own drops.
pub fn drop_target(app: &App, thread: &ThreadRef, content: El) -> El {
    let (onto, over) = (thread.clone(), thread.clone());
    content
        .on_drop_files(move |app: &mut App, paths: &[PathBuf], tx: &mut Tx| {
            app.get_mut::<Attachments>().dropping = None;
            attach_files(app, tx, &onto, paths.to_vec());
        })
        .on_drop_hover(move |app: &mut App, here: bool, tx: &mut Tx| {
            app.get_mut::<Attachments>().dropping = here.then(|| over.clone());
            tx.animated();
        })
        .children(is_dropping(app, thread).then(|| overlay(app)))
}

/// Whether files are being dragged over the thread's drop target.
pub fn is_dropping(app: &App, thread: &ThreadRef) -> bool {
    app.get::<Attachments>().dropping.as_ref() == Some(thread)
}

fn overlay(app: &App) -> El {
    let c = &app.colors;
    let hint = row()
        .h(40.0)
        .px(16.0)
        .gap(8.0)
        .items_center()
        .radius(20.0)
        .fill(c.overlay)
        .border(1.0, c.overlay_border)
        .child(icon(Icon::Paperclip, 16.0).color(c.link))
        .child(text(t(app, "Drop files to attach", &[])).font(font::BODY_MEDIUM).color(c.text));
    row()
        .key("drop-files")
        .pin(Some(8.0), Some(8.0), Some(8.0), Some(8.0))
        .center()
        .radius(16.0)
        .fill(c.accent.alpha(0.06))
        .border(2.0, c.accent.alpha(0.6))
        .border_dash(6.0, 5.0)
        .transition(rune::Transition::opacity().springs(motion::OVERLAY))
        .child(hint)
}
