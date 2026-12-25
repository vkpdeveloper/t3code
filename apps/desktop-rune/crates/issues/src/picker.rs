//! A searchable list to tick things in: labels, people and projects.

use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, row, text};
use t3_core::App;
use t3_ui::{FieldSize, Icon, font, icon, search_input};

use crate::filters::fold;
use crate::parts::note;
use crate::state::{issues, issues_mut};

/// A picker's search field and the row the arrow keys are on.
#[derive(Default)]
pub struct Search {
    pub edit: TextEdit,
    at: usize,
}

pub struct Choice {
    pub id: String,
    pub label: String,
    /// Shown after the label, and searched too.
    pub detail: Option<String>,
    pub lead: Option<El>,
    pub on: bool,
}

pub struct Picker {
    pub key: String,
    pub placeholder: String,
    pub choices: Vec<Choice>,
    pub loading: Option<String>,
    pub failed: Option<String>,
    pub empty: String,
    pub no_match: String,
    pub footnote: Option<String>,
}

pub fn query(app: &App, key: &str) -> String {
    issues(app).fields.get(key).map_or_else(String::new, |it| it.edit.text.trim().to_owned())
}

impl Picker {
    /// `pick` gets the ticked choice's id, `typed` runs after the search changes.
    pub fn build(
        self,
        app: &App,
        pick: impl Fn(&mut App, &mut Tx, &str) + Clone + 'static,
        typed: impl Fn(&mut App, &mut Tx) + 'static,
    ) -> El {
        let blank = Search::default();
        let search = issues(app).fields.get(&self.key).unwrap_or(&blank);
        let needle = fold(search.edit.text.trim());
        let matches = |choice: &Choice| {
            fold(&choice.label).contains(&needle)
                || choice.detail.as_ref().is_some_and(|detail| fold(detail).contains(&needle))
        };
        let had_any = !self.choices.is_empty();
        let shown: Vec<Choice> = self.choices.into_iter().filter(matches).collect();
        let at = search.at.min(shown.len().saturating_sub(1));
        let ids: Vec<String> = shown.iter().map(|choice| choice.id.clone()).collect();

        let own = self.key.clone();
        let (typing, moving, picking) = (self.key.clone(), self.key.clone(), pick.clone());
        let field = search_input(&search.edit, self.placeholder, FieldSize::Sm)
            .on_edit(move |app: &mut App| {
                &mut issues_mut(app).fields.entry(own.clone()).or_default().edit
            })
            .on_change(move |app: &mut App, tx: &mut Tx| {
                issues_mut(app).fields.entry(typing.clone()).or_default().at = 0;
                typed(app, tx);
            })
            .on_key_preview(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
                let next = match event.key {
                    Key::Down => (at + 1).min(ids.len().saturating_sub(1)),
                    Key::Up => at.saturating_sub(1),
                    Key::Enter => {
                        if let Some(id) = ids.get(at) {
                            picking(app, tx, id);
                        }
                        return true;
                    }
                    _ => return false,
                };
                issues_mut(app).fields.entry(moving.clone()).or_default().at = next;
                if let Some(id) = ids.get(next) {
                    tx.scroll_into_view(format!("{moving}-{id}"));
                }
                tx.instant();
                true
            })
            .autofocus()
            .build(&app.kit);

        let message = if !shown.is_empty() {
            None
        } else if let Some(failed) = self.failed {
            Some(failed)
        } else if self.loading.is_some() {
            self.loading
        } else if had_any {
            Some(self.no_match)
        } else {
            Some(self.empty)
        };
        let typing = !needle.is_empty();
        let rows = shown.into_iter().enumerate().map(|(index, choice)| {
            let (id, pick) = (choice.id.clone(), pick.clone());
            option_row(app, format!("{}-{id}", self.key), choice, typing && index == at)
                .on_press(move |app: &mut App, tx: &mut Tx| pick(app, tx, &id))
        });
        col()
            .w_full()
            .min_h(0.0)
            .gap(6.0)
            .child(field)
            .child(
                col()
                    .key(format!("{}-list", self.key))
                    .w_full()
                    .max_h(264.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec::default())
                    .children(rows)
                    .children(message.map(|words| col().px(8.0).py(8.0).child(note(app, words)))),
            )
            .children(self.footnote.map(|words| {
                col()
                    .px(8.0)
                    .child(text(words).font(font::TINY).color(app.colors.text_faint).wrap())
            }))
    }
}

/// One choice with a check at its end.
pub fn option_row(app: &App, key: String, choice: Choice, highlighted: bool) -> El {
    let c = &app.colors;
    let check = icon(Icon::Check, 14.0).color(c.text).opacity(if choice.on { 1.0 } else { 0.0 });
    let words =
        row()
            .grow(1.0)
            .min_w(0.0)
            .shrink()
            .gap(6.0)
            .items_center()
            .child(text(choice.label.clone()).font(font::ROW).color(c.text).truncate().shrink())
            .children(choice.detail.map(|detail| {
                text(detail).font(font::SMALL).color(c.text_faint).truncate().shrink()
            }));
    let line = row()
        .key(key)
        .w_full()
        .h(30.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .hover_fill(c.row_hover)
        .role("menuitemcheckbox")
        .label(choice.label)
        .checked(choice.on)
        .focusable(true)
        .focus_ring(1.5, -1.5, c.focus)
        .press_on_return()
        .children(choice.lead)
        .child(words)
        .child(check);
    if highlighted { line.fill(c.row_highlight) } else { line }
}
