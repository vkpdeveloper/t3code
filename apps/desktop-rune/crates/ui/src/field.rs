use rune::{El, TextEdit};
use rune_kit::{TextArea, TextInput};

use crate::font;
use crate::icons::Icon;

/// Field heights: 28 with 12 px text, 28, 32 and 36.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FieldSize {
    Compact,
    Sm,
    #[default]
    Md,
    Lg,
}

impl FieldSize {
    pub(crate) fn height(self) -> f32 {
        match self {
            FieldSize::Compact | FieldSize::Sm => 28.0,
            FieldSize::Md => 32.0,
            FieldSize::Lg => 36.0,
        }
    }

    pub(crate) fn font(self) -> rune::TextStyle {
        if self == FieldSize::Compact { font::SMALL } else { font::BODY }
    }
}

/// A one-line field filling its parent. `label` is what a screen reader says; [`labelled`] draws
/// one. The text lives in your state:
///
/// ```ignore
/// input(&state.name, "Project name", FieldSize::Md)
///     .placeholder("my-project")
///     .on_edit(|app: &mut App| &mut app.get_mut::<Mine>().name)
///     .on_submit(|app: &mut App, tx: &mut Tx| save(app, tx))
///     .build(&app.kit)
/// ```
///
/// The kit builder also takes `.invalid(bool)`, `.secure()`, `.clear_button()`, `.trailing(El)`,
/// `.leading(El)`, `.disabled(bool)`, `.autofocus()` and `.on_key(..)`.
pub fn input(edit: &TextEdit, label: impl Into<String>, size: FieldSize) -> TextInput {
    TextInput::new(edit).label(label).width(None).height(size.height()).text_style(size.font())
}

/// [`input`] with a magnifier and a button that clears it.
pub fn search_input(edit: &TextEdit, placeholder: impl Into<String>, size: FieldSize) -> TextInput {
    let placeholder = placeholder.into();
    let field = input(edit, placeholder.clone(), size)
        .leading_icon(Icon::Search.glyph())
        .placeholder(placeholder);
    if edit.text.is_empty() { field } else { field.clear_button() }
}

/// A many-line field that grows with its text from `min_rows` to `max_rows`, then scrolls.
pub fn text_area(
    edit: &TextEdit,
    label: impl Into<String>,
    min_rows: usize,
    max_rows: usize,
) -> TextArea {
    TextArea::new(edit).label(label).width(None).auto_grow(min_rows, max_rows)
}

/// A field with its name above and, when `error` is set, what is wrong below.
pub fn labelled(
    app: &t3_core::App,
    label: impl Into<String>,
    field: El,
    error: Option<&str>,
) -> El {
    let c = &app.colors;
    rune::col()
        .w_full()
        .gap(6.0)
        .child(rune::text(label.into()).font(font::BODY_MEDIUM).color(c.text))
        .child(field)
        .children(
            error.map(|error| {
                rune::text(error).key("error").font(font::SMALL).color(c.error).wrap()
            }),
        )
}
