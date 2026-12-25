use rune::{El, Tx, col, el, row, text};
use rune_kit::{RadioGroup, RadioItem, SegmentedControl, Slider, Switch};
use t3_core::App;

use crate::icons::{Icon, icon};
use crate::{font, motion};

/// An on/off switch. `label` is read aloud; the visible words belong to the row around it.
pub fn switch(
    app: &App,
    key: impl Into<String>,
    label: impl Into<String>,
    on: bool,
    change: impl Fn(&mut App, bool, &mut Tx) + 'static,
) -> El {
    Toggle::new(key, label, on).on_change(change).switch(app)
}

/// A checkbox with its label beside it.
pub fn checkbox(
    app: &App,
    key: impl Into<String>,
    label: impl Into<String>,
    on: bool,
    change: impl Fn(&mut App, bool, &mut Tx) + 'static,
) -> El {
    Toggle::new(key, label, on).on_change(change).checkbox(app)
}

type Change<T> = Box<dyn Fn(&mut App, T, &mut Tx)>;

/// A switch or checkbox with more to say than [`switch`] and [`checkbox`] take. Finish with
/// [`Toggle::switch`] or [`Toggle::checkbox`].
#[must_use]
pub struct Toggle {
    key: String,
    label: String,
    on: bool,
    mixed: bool,
    disabled: bool,
    hide_label: bool,
    description: Option<String>,
    change: Option<Change<bool>>,
}

impl Toggle {
    pub fn new(key: impl Into<String>, label: impl Into<String>, on: bool) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            on,
            mixed: false,
            disabled: false,
            hide_label: false,
            description: None,
            change: None,
        }
    }

    /// The things it stands for disagree. Pressing it turns them all on.
    pub fn mixed(mut self, mixed: bool) -> Self {
        self.mixed = mixed;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Draws a checkbox without its words. They are still read aloud.
    pub fn hide_label(mut self) -> Self {
        self.hide_label = true;
        self
    }

    /// A second line under a checkbox's label.
    pub fn description(mut self, text: impl Into<String>) -> Self {
        self.description = Some(text.into());
        self
    }

    pub fn on_change(mut self, change: impl Fn(&mut App, bool, &mut Tx) + 'static) -> Self {
        self.change = Some(Box::new(change));
        self
    }

    fn handler(change: Option<Change<bool>>, next: bool) -> impl Fn(&mut App, &mut Tx) + 'static {
        move |app, tx| {
            if let Some(change) = &change {
                change(app, next, tx);
            }
        }
    }

    pub fn switch(self, app: &App) -> El {
        let next = self.mixed || !self.on;
        let track = app.colors.accent.alpha(if self.mixed { 0.45 } else { 1.0 });
        Switch::new(self.on || self.mixed)
            .key(self.key)
            .label(self.label)
            .hide_label()
            .flat()
            .track_on_color(track)
            .disabled(self.disabled)
            .on_toggle_tx(Self::handler(self.change, next))
            .build(&app.kit)
    }

    pub fn checkbox(self, app: &App) -> El {
        let c = &app.colors;
        let next = self.mixed || !self.on;
        let filled = self.on || self.mixed;
        let (fill, edge) = if filled { (c.accent, c.accent) } else { (c.raised, c.overlay_border) };
        let mark = match (self.mixed, self.on) {
            (true, _) => Some(Icon::Minus),
            (false, true) => Some(Icon::Check),
            _ => None,
        };
        let tick =
            el().size(16.0, 16.0).radius(4.0).fill(fill).border(1.0, edge).center().children(
                mark.map(|mark| {
                    icon(mark, 12.0)
                        .key(mark.glyph().name)
                        .color(rune::Color::WHITE)
                        .transition(motion::pop())
                }),
            );
        let mut line = row()
            .key(self.key)
            .gap(8.0)
            .items_start()
            .radius(4.0)
            .role("checkbox")
            .label(self.label.clone())
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, 2.0, c.focus)
            .checked(self.on)
            .disabled(self.disabled)
            .child(row().h(20.0).center_y().child(tick));
        if !self.hide_label {
            let words = col()
                .shrink()
                .child(text(self.label).font(font::BODY).color(c.text).wrap())
                .children(
                    self.description
                        .map(|line| text(line).font(font::SMALL).color(c.text_muted).wrap()),
                );
            line = line.child(words);
        }
        if self.disabled {
            return line.opacity(0.64);
        }
        line.on_press(Self::handler(self.change, next))
    }
}

/// One choice out of a short visible list, as `(id, label)` pairs.
pub fn radio_group(
    app: &App,
    key: impl Into<String>,
    label: impl Into<String>,
    options: &[(&str, &str)],
    selected: &str,
    change: impl Fn(&mut App, &str, &mut Tx) + 'static,
) -> El {
    let key = key.into();
    let change = std::rc::Rc::new(change);
    let group = RadioGroup::new().key(key.clone()).label(label).gap(10.0);
    options
        .iter()
        .fold(group, |group, (id, label)| {
            let (change, picked) = (change.clone(), (*id).to_owned());
            group.item(
                RadioItem::new(*label, *id == selected)
                    .key(format!("{key}-{id}"))
                    .on_select_tx(move |app: &mut App, tx: &mut Tx| change(app, &picked, tx)),
            )
        })
        .build(&app.kit)
}

/// A slider. `change` gets each value while dragging and `true` once it is let go, which is when to
/// save.
#[allow(clippy::too_many_arguments)]
pub fn slider(
    app: &App,
    key: impl Into<String>,
    label: impl Into<String>,
    value: f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    change: impl Fn(&mut App, f32, bool, &mut Tx) + 'static,
) -> El {
    Slider::new(key, value)
        .label(label)
        .range(range)
        .step(step)
        .on_change_tx(change)
        .build(&app.kit)
}

/// A few exclusive choices in one track, with the selection sliding between them.
#[must_use]
pub struct Segmented {
    control: SegmentedControl,
    fill: bool,
}

impl Segmented {
    pub fn new<S: AsRef<str>>(key: impl Into<String>, labels: &[S], selected: usize) -> Self {
        let control = SegmentedControl::new(labels, Some(selected)).key(key).fit();
        Self { control, fill: false }
    }

    pub fn icon(mut self, index: usize, icon: Icon) -> Self {
        self.control = self.control.icon(index, icon.glyph());
        self
    }

    /// Icons alone. The labels become tooltips.
    pub fn icon_only(mut self) -> Self {
        self.control = self.control.icon_only(true);
        self
    }

    pub fn tooltip(mut self, index: usize, text: impl Into<String>) -> Self {
        self.control = self.control.help(index, text);
        self
    }

    pub fn fill_width(mut self) -> Self {
        self.fill = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.control = self.control.aria_disabled(disabled);
        self
    }

    pub fn on_change(
        mut self,
        change: impl Fn(&mut App, usize, &mut Tx) + Clone + 'static,
    ) -> Self {
        self.control = self.control.on_pick(change);
        self
    }

    pub fn build(self, app: &App) -> El {
        let control = if self.fill { self.control.width(None) } else { self.control };
        control.build(&app.kit)
    }
}

/// Views of one page, underlined, with the line sliding to the selected tab.
pub fn tabs<S: AsRef<str>>(
    app: &App,
    key: &str,
    labels: &[S],
    selected: usize,
    change: impl Fn(&mut App, usize, &mut Tx) + Clone + 'static,
) -> El {
    let c = &app.colors;
    let tab = |(index, label): (usize, &S)| {
        let on = index == selected;
        let label = label.as_ref();
        let change = change.clone();
        let line = on.then(|| {
            el().absolute(0.0, 34.0)
                .w_full()
                .h(2.0)
                .radius(1.0)
                .fill(c.accent)
                .matched(format!("{key}-line"))
                .matched_motion(motion::CONTROL)
        });
        col()
            .key(format!("{key}-{index}"))
            .h(36.0)
            .center()
            .radius(4.0)
            .hover_group()
            .role("tab")
            .label(label)
            .a11y_selected(on)
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, -1.5, c.focus)
            .on_press(move |app: &mut App, tx: &mut Tx| change(app, index, tx))
            .child(
                text(label)
                    .font(font::ROW_MEDIUM)
                    .color(if on { c.text } else { c.text_muted })
                    .group_color(c.text),
            )
            .children(line)
    };
    row()
        .key(key.to_owned())
        .role("tablist")
        .gap(18.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
        .children(labels.iter().enumerate().map(tab))
}
