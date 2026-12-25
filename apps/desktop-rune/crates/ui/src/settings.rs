use rune::{Color, El, Side, Tx, col, el, row, text};
use rune_kit::SelectAppearance;
use t3_core::App;

use crate::button::{Button, ButtonSize};
use crate::font;
use crate::icons::{Icon, icon};

type Reset = Box<dyn Fn(&mut App, &mut Tx)>;

/// The width of selects and fields at the end of a settings row, so they share both edges.
pub const CONTROL_WIDTH: f32 = 224.0;
/// The height of those controls, the same as a small button.
pub const CONTROL_HEIGHT: f32 = 28.0;
/// From the edge of a group to its words. Lines between rows start here too.
const INSET: f32 = 16.0;

/// The box around a group of settings: one soft fill that reads on any surface, without an edge.
pub fn settings_card(app: &App) -> El {
    col().w_full().radius(12.0).fill(app.colors.text.alpha(if app.colors.is_dark() {
        0.05
    } else {
        0.035
    }))
}

/// The colour of a line on a [`settings_card`], where the theme's own hairline would not show.
pub fn settings_line_ink(app: &App) -> Color {
    app.colors.text.alpha(if app.colors.is_dark() { 0.07 } else { 0.08 })
}

/// The line between two rows of a [`settings_card`], inset to their words.
pub fn settings_line(app: &App) -> El {
    let line = el().grow(1.0).h(1.0).fill(settings_line_ink(app));
    row().w_full().px(INSET).child(line).role("separator")
}

/// The button of a menu at the end of a row, which looks like the selects around it.
pub fn settings_menu_button(
    app: &App,
    key: &str,
    label: impl Into<String>,
    value: impl Into<String>,
    lead: Option<El>,
) -> El {
    let mut button = rune_kit::Select::new::<&str>(key, &[])
        .label(label)
        .current_label(Some(value))
        .appearance(SelectAppearance::Field)
        .width(CONTROL_WIDTH);
    if let Some(lead) = lead {
        button = button.leading(lead);
    }
    button.trigger(&app.kit).h(CONTROL_HEIGHT).radius(8.0).px(9.0)
}

/// The name of a group of settings, for groups that are not a [`SettingsSection`].
pub fn settings_label(app: &App, label: impl Into<String>) -> El {
    text(label.into()).font(font::ROW_MEDIUM).color(app.colors.text_muted).truncate()
}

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
    /// An empty title leaves the heading out, for a group its page's title already names.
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
        let named = !self.title.is_empty() || self.action.is_some() || self.description.is_some();
        let title = row()
            .w_full()
            .min_h(20.0)
            .px(INSET)
            .gap(6.0)
            .items_center()
            .children(self.icon.map(|mark| icon(mark, 14.0).color(c.text_faint)))
            .child(settings_label(app, self.title).shrink())
            .child(el().grow(1.0))
            .children(self.action);
        let description = self
            .description
            .map(|line| text(line).px(INSET).font(font::SMALL).color(c.text_faint).wrap());
        let mut group = if self.plain { col().w_full().gap(4.0) } else { settings_card(app) };
        for (index, row) in self.rows.into_iter().enumerate() {
            if index > 0 && !self.plain {
                group = group.child(settings_line(app));
            }
            group = group.child(row);
        }
        let title = named.then(|| col().w_full().gap(2.0).child(title).children(description));
        col().w_full().gap(8.0).children(title).child(group)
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
    reset: Option<Reset>,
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
                    text(line).font(font::SMALL).color(c.text_muted).max_w(560.0).wrap()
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
            .px(INSET)
            .py(10.0)
            .gap(8.0)
            .justify_center()
            .child(line)
            .children(self.below)
    }
}
