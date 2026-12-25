use rune::{El, Side, Tx, col, el, row, text};
use t3_core::App;

use crate::button::{Button, ButtonSize};
use crate::icons::{Icon, icon};
use crate::layout::{card, section_label};
use crate::{font, separator};

/// A titled group of [`SettingsRow`]s in one card.
#[must_use]
pub struct SettingsSection {
    title: String,
    icon: Option<Icon>,
    description: Option<String>,
    action: Option<El>,
    plain: bool,
    rows: Vec<El>,
}

impl SettingsSection {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            icon: None,
            description: None,
            action: None,
            plain: false,
            rows: Vec::new(),
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Only when the rows do not already say what the section is for.
    pub fn description(mut self, text: impl Into<String>) -> Self {
        self.description = Some(text.into());
        self
    }

    /// Opposite the title, such as an "Add" button.
    pub fn action(mut self, action: El) -> Self {
        self.action = Some(action);
        self
    }

    /// Rows without the card around them.
    pub fn plain(mut self) -> Self {
        self.plain = true;
        self
    }

    pub fn row(mut self, row: El) -> Self {
        self.rows.push(row);
        self
    }

    pub fn rows(mut self, rows: impl IntoIterator<Item = El>) -> Self {
        self.rows.extend(rows);
        self
    }

    pub fn build(self, app: &App) -> El {
        let c = &app.colors;
        let title = row()
            .w_full()
            .min_h(20.0)
            .px(16.0)
            .gap(6.0)
            .items_center()
            .children(self.icon.map(|mark| icon(mark, 14.0).color(c.text_faint)))
            .child(section_label(app, &self.title).shrink())
            .child(el().grow(1.0))
            .children(self.action);
        let description = self
            .description
            .map(|line| text(line).px(16.0).font(font::SMALL).color(c.text_muted).wrap());
        let mut group = if self.plain { col().w_full().gap(4.0) } else { card(app) };
        for (index, row) in self.rows.into_iter().enumerate() {
            if index > 0 && !self.plain {
                group = group.child(separator(app));
            }
            group = group.child(row);
        }
        let title = col().w_full().gap(2.0).child(title).children(description);
        col().w_full().gap(8.0).child(title).child(group)
    }
}

/// Below this width a row puts its control under its words.
const STACK_BELOW: f32 = 512.0;

/// A setting: its name, what it does, and its control at the end.
///
/// ```ignore
/// SettingsRow::new("wrap", "Wrap lines")
///     .description("Long lines in diffs continue on the next row.")
///     .on_reset(changed.then_some(reset))
///     .control(switch(app, "wrap-switch", "Wrap lines", on, change))
///     .build(app)
/// ```
#[must_use]
pub struct SettingsRow {
    key: String,
    title: String,
    description: Option<String>,
    status: Option<El>,
    control: Option<El>,
    below: Option<El>,
    after_title: Option<El>,
    locked: Option<String>,
    reset: Option<Box<dyn Fn(&mut App, &mut Tx)>>,
}

impl SettingsRow {
    pub fn new(key: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            description: None,
            status: None,
            control: None,
            below: None,
            after_title: None,
            locked: None,
            reset: None,
        }
    }

    pub fn description(mut self, text: impl Into<String>) -> Self {
        self.description = Some(text.into());
        self
    }

    /// A line under the description: a save error, a version.
    pub fn status(mut self, status: El) -> Self {
        self.status = Some(status);
        self
    }

    pub fn control(mut self, control: El) -> Self {
        self.control = Some(control);
        self
    }

    /// Full width content under the row.
    pub fn below(mut self, content: El) -> Self {
        self.below = Some(content);
        self
    }

    /// A small mark beside the title, such as where the value comes from.
    pub fn after_title(mut self, mark: El) -> Self {
        self.after_title = Some(mark);
        self
    }

    /// Turns the control off and explains why on hover.
    pub fn locked(mut self, reason: Option<String>) -> Self {
        self.locked = reason;
        self
    }

    /// Shows a reset button beside the title. Set it only while the value is not the default.
    pub fn on_reset(mut self, reset: impl Fn(&mut App, &mut Tx) + 'static) -> Self {
        self.reset = Some(Box::new(reset));
        self
    }

    pub fn build(self, app: &App) -> El {
        let c = &app.colors;
        let stacked =
            rune::memo::layout_with(&self.key, |rect| rect[2] > 0.0 && rect[2] < STACK_BELOW)
                .unwrap_or(false);
        let reset = self.reset.map(|reset| {
            Button::icon(Icon::Undo2, format!("Reset {} to default", self.title))
                .key(format!("{}-reset", self.key))
                .size(ButtonSize::Micro)
                .tooltip("Reset to default")
                .tooltip_side(Side::Top)
                .on_press(reset)
                .build(app)
        });
        let title = row()
            .min_h(20.0)
            .gap(6.0)
            .items_center()
            .child(text(self.title.clone()).font(font::BODY_MEDIUM).color(c.text).wrap().shrink())
            .children(reset)
            .children(self.after_title);
        let words =
            col()
                .gap(2.0)
                .min_w(0.0)
                .child(title)
                .children(self.description.map(|line| {
                    text(line).font(font::SMALL).color(c.text_muted).max_w(672.0).wrap()
                }))
                .children(self.status);
        let control = self.control.map(|control| match self.locked {
            Some(reason) => row()
                .items_center()
                .focusable(true)
                .radius(6.0)
                .focus_ring(1.5, 0.0, c.focus)
                .role("group")
                .label(self.title)
                .help(reason)
                .child(row().items_center().disabled(true).opacity(0.5).child(control)),
            None => row().gap(8.0).items_center().child(control),
        });
        let line = if stacked {
            col().w_full().gap(8.0).child(words.w_full()).children(control)
        } else {
            row()
                .w_full()
                .gap(24.0)
                .items_center()
                .child(words.grow(1.0).shrink())
                .children(control)
        };
        col()
            .key(self.key)
            .w_full()
            .min_h(44.0)
            .px(16.0)
            .py(10.0)
            .gap(8.0)
            .justify_center()
            .child(line)
            .children(self.below)
    }
}
