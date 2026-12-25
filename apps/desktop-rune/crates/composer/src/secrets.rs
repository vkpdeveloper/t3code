//! Pasted keys live alongside the draft until stored or explicitly inserted.

use crate::{Composer, input};
use rune::{TextEdit, Tx};
use std::ops::Range;
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_requests::pasted::{Keys, Target};
use t3_store::saved_secrets;

#[derive(Clone)]
pub(crate) struct Message(pub ThreadRef);

impl Target for Message {
    fn thread(&self) -> &ThreadRef {
        &self.0
    }

    fn draft<'a>(&self, app: &'a App) -> Option<(&'a Keys, &'a TextEdit)> {
        let draft = app.get::<Composer>().drafts.get(&self.0)?;
        Some((&draft.keys, &draft.edit))
    }

    fn keys_mut<'a>(&self, app: &'a mut App) -> Option<&'a mut Keys> {
        Some(&mut app.get_mut::<Composer>().drafts.get_mut(&self.0)?.keys)
    }

    fn replace(&self, app: &mut App, tx: &mut Tx, range: Range<usize>, text: &str) {
        input::replace(app, tx, &self.0, range, text);
        crate::focus(app, tx, &self.0);
    }
}

pub(crate) fn has_any(app: &App, thread: &ThreadRef) -> bool {
    let draft = app.get::<Composer>().drafts.get(thread);
    draft.is_some_and(|it| !it.keys.is_empty() || !saved_secrets(&it.prompt()).is_empty())
}

pub(crate) fn blocks(app: &App, thread: &ThreadRef) -> Option<String> {
    let draft = app.get::<Composer>().drafts.get(thread).filter(|it| !it.keys.is_empty())?;
    let why = match draft.keys.duplicates(&draft.edit).is_empty() {
        true => "Secure or remove pending keys before sending.",
        false => "Resolve duplicate key names before sending.",
    };
    Some(t(app, why, &[]))
}
