//! What is typed in settings fields and not saved yet.

use std::collections::HashMap;

use rune::TextEdit;

/// Each text remembers the saved value it started from. A field reports a last edit just after it
/// saves on blur, and that one must not come back as an unsaved empty text.
#[derive(Default)]
pub struct Drafts(HashMap<String, Draft>);

struct Draft {
    base: String,
    edit: TextEdit,
}

impl Draft {
    fn new(base: &str, text: &str) -> Self {
        Self { base: base.into(), edit: TextEdit::new(text) }
    }
}

impl Drafts {
    /// What the field shows.
    pub fn shown(&self, key: &str, saved: &str) -> TextEdit {
        let current = self.0.get(key).filter(|draft| draft.base == saved);
        current.map_or_else(|| TextEdit::new(saved), |draft| draft.edit.clone())
    }

    /// For `on_edit`: starts from the saved text.
    pub fn edit(&mut self, key: &str, saved: &str) -> &mut TextEdit {
        let new = || Draft::new(saved, saved);
        let draft = self.0.entry(key.to_owned()).or_insert_with(new);
        if draft.base != saved {
            *draft = new();
        }
        &mut draft.edit
    }

    pub fn set(&mut self, key: &str, saved: &str, text: &str) {
        self.0.insert(key.to_owned(), Draft::new(saved, text));
    }

    /// The text when it differs from the saved one it started from.
    pub fn typed(&self, key: &str) -> Option<&str> {
        let draft = self.0.get(key)?;
        (*draft.edit.text != *draft.base).then_some(&*draft.edit.text)
    }

    /// Like [`Self::typed`], and forgets it.
    pub fn take(&mut self, key: &str) -> Option<String> {
        let typed = self.typed(key).map(str::to_owned);
        self.0.remove(key);
        typed
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::Drafts;

    #[test]
    fn an_edit_reported_after_the_save_does_not_hide_the_saved_text() {
        let mut drafts = Drafts::default();
        *drafts.edit("folder", "") = rune::TextEdit::new("/srv");
        assert_eq!(drafts.take("folder").as_deref(), Some("/srv"));
        drafts.edit("folder", "");
        assert_eq!(&*drafts.shown("folder", "/srv").text, "/srv");
        assert_eq!(drafts.take("folder"), None);
    }
}
