use std::rc::Rc;

use rune::{Color, El, Side, TextStyle, Tx, row, text};
use t3_core::App;

use crate::badge::split_keys;
use crate::icons::{Icon, icon};
use crate::{font, motion};

pub(crate) type Handler = Rc<dyn Fn(&mut App, &mut Tx)>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonKind {
    /// The one main action of a view.
    Primary,
    Secondary,
    #[default]
    Outline,
    Ghost,
    /// Quiet until hovered: toolbars and row actions.
    GhostMuted,
    GhostDanger,
    Danger,
    DangerOutline,
    WarningOutline,
    /// Over an image or video.
    Overlay,
}

/// Heights 16, 20, 24, 28 (12 px text), 28, 32, 36 and 40.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonSize {
    Tiny,
    Micro,
    Xs,
    Compact,
    Sm,
    #[default]
    Md,
    Lg,
    Xl,
}

struct Shape {
    height: f32,
    padding: f32,
    font: TextStyle,
    radius: f32,
    icon: f32,
    gap: f32,
}

impl ButtonSize {
    fn shape(self) -> Shape {
        let (height, padding, size, radius, icon, gap) = match self {
            ButtonSize::Tiny => (16.0, 3.0, 10.0, 4.0, 12.0, 3.0),
            ButtonSize::Micro => (20.0, 5.0, 11.0, 4.0, 12.0, 4.0),
            ButtonSize::Xs => (24.0, 7.0, 12.0, 6.0, 14.0, 4.0),
            ButtonSize::Compact => (28.0, 8.0, 12.0, 6.0, 14.0, 6.0),
            ButtonSize::Sm => (28.0, 9.0, 13.0, 8.0, 16.0, 6.0),
            ButtonSize::Md => (32.0, 11.0, 14.0, 8.0, 16.0, 8.0),
            ButtonSize::Lg => (36.0, 13.0, 14.0, 8.0, 16.0, 8.0),
            ButtonSize::Xl => (40.0, 15.0, 16.0, 8.0, 18.0, 8.0),
        };
        Shape {
            height,
            padding,
            font: TextStyle::new(size, 500.0).lh(size + 6.0),
            radius,
            icon,
            gap,
        }
    }
}

struct Skin {
    fill: Color,
    hover: Color,
    border: Color,
    ink: Color,
    hover_ink: Color,
}

fn skin(app: &App, kind: ButtonKind) -> Skin {
    let c = &app.colors;
    let clear = Color::TRANSPARENT;
    let make = |fill, hover, border, ink, hover_ink| Skin { fill, hover, border, ink, hover_ink };
    match kind {
        ButtonKind::Primary => {
            make(c.accent, c.accent.mix(c.canvas, 0.14), clear, Color::WHITE, Color::WHITE)
        }
        ButtonKind::Secondary => make(c.row_highlight, c.border, clear, c.text, c.text),
        ButtonKind::Outline => make(c.raised, c.row_highlight, c.overlay_border, c.text, c.text),
        ButtonKind::Ghost => make(clear, c.hover(), clear, c.text, c.text),
        ButtonKind::GhostMuted => make(clear, c.hover(), clear, c.text_muted, c.text),
        ButtonKind::GhostDanger => make(clear, c.error.alpha(0.12), clear, c.error, c.error),
        ButtonKind::Danger => {
            let fill = c.error.mix(c.canvas, 0.3);
            make(fill, c.error.mix(c.canvas, 0.4), clear, Color::WHITE, Color::WHITE)
        }
        ButtonKind::DangerOutline => {
            make(c.raised, c.error.alpha(0.1), c.overlay_border, c.error, c.error)
        }
        ButtonKind::WarningOutline => {
            make(c.raised, c.attention.alpha(0.1), c.attention.alpha(0.3), c.attention, c.attention)
        }
        ButtonKind::Overlay => {
            let shade = c.canvas.alpha(0.7);
            make(shade, c.row_highlight, c.text.alpha(0.14), c.text, c.text)
        }
    }
}

/// A push button. `Button::new("Save").kind(ButtonKind::Primary).on_press(|app, tx| ..).build(app)`,
/// or `Button::icon(Icon::X, "Close")` for a square one whose label is its tooltip.
#[must_use]
pub struct Button {
    key: Option<String>,
    label: String,
    kind: ButtonKind,
    size: ButtonSize,
    lead: Option<Icon>,
    lead_el: Option<El>,
    trail: Option<Icon>,
    trail_el: Option<El>,
    icon_only: bool,
    pill: bool,
    fill_width: bool,
    pressed: Option<bool>,
    expanded: Option<bool>,
    disabled: bool,
    busy: bool,
    tooltip: Option<String>,
    shortcut: Option<String>,
    side: Side,
    autofocus: bool,
    on_press: Option<Handler>,
}

impl Button {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            key: None,
            label: label.into(),
            kind: ButtonKind::default(),
            size: ButtonSize::default(),
            lead: None,
            lead_el: None,
            trail: None,
            trail_el: None,
            icon_only: false,
            pill: false,
            fill_width: false,
            pressed: None,
            expanded: None,
            disabled: false,
            busy: false,
            tooltip: None,
            shortcut: None,
            side: Side::Bottom,
            autofocus: false,
            on_press: None,
        }
    }

    /// A square ghost button. `label` is read aloud and shown as the tooltip.
    pub fn icon(icon: Icon, label: impl Into<String>) -> Self {
        let label = label.into();
        let mut button = Self::new(label.clone()).kind(ButtonKind::GhostMuted).tooltip(label);
        button.lead = Some(icon);
        button.icon_only = true;
        button
    }

    /// Names the element, for focus, scripts and popups anchored to it.
    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn kind(mut self, kind: ButtonKind) -> Self {
        self.kind = kind;
        self
    }

    pub fn primary(self) -> Self {
        self.kind(ButtonKind::Primary)
    }

    pub fn ghost(self) -> Self {
        self.kind(ButtonKind::Ghost)
    }

    pub fn danger(self) -> Self {
        self.kind(ButtonKind::Danger)
    }

    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    /// An icon before the label.
    pub fn lead(mut self, icon: Icon) -> Self {
        self.lead = Some(icon);
        self
    }

    /// Anything before the label: a brand mark, an avatar.
    pub fn lead_el(mut self, lead: El) -> Self {
        self.lead_el = Some(lead);
        self
    }

    /// An icon after the label.
    pub fn trail(mut self, icon: Icon) -> Self {
        self.trail = Some(icon);
        self
    }

    pub fn trail_el(mut self, trail: El) -> Self {
        self.trail_el = Some(trail);
        self
    }

    /// The chevron of a button that opens a menu.
    pub fn chevron(self) -> Self {
        self.trail(Icon::ChevronDown)
    }

    pub fn pill(mut self) -> Self {
        self.pill = true;
        self
    }

    /// Takes the width of its parent.
    pub fn fill_width(mut self) -> Self {
        self.fill_width = true;
        self
    }

    /// Makes it a toggle and shows whether it is on.
    pub fn pressed(mut self, pressed: bool) -> Self {
        self.pressed = Some(pressed);
        self
    }

    /// Tells screen readers whether what it controls is open.
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Work it started is still running: a still mark takes the icon's place and presses wait.
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }

    pub fn tooltip(mut self, text: impl Into<String>) -> Self {
        self.tooltip = Some(text.into());
        self
    }

    /// Keys shown in the tooltip, as in `"mod+shift+k"`.
    pub fn shortcut(mut self, keys: impl Into<String>) -> Self {
        self.shortcut = Some(keys.into());
        self
    }

    /// Side the tooltip opens on. Below unless said otherwise.
    pub fn tooltip_side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }

    /// Takes the keyboard when it appears, such as the main action of a question.
    pub fn autofocus(mut self) -> Self {
        self.autofocus = true;
        self
    }

    pub fn on_press(mut self, press: impl Fn(&mut App, &mut Tx) + 'static) -> Self {
        self.on_press = Some(Rc::new(press));
        self
    }

    pub(crate) fn on_press_shared(mut self, press: Handler) -> Self {
        self.on_press = Some(press);
        self
    }

    pub fn build(self, app: &App) -> El {
        let shape = self.size.shape();
        let look = skin(app, self.kind);
        let on = self.pressed == Some(true);
        let ink = if on { app.colors.text } else { look.ink };
        let muted_icon = matches!(self.kind, ButtonKind::Ghost | ButtonKind::Outline) && !on;
        let icon_ink = if muted_icon { app.colors.text_muted } else { ink };
        // A lone icon answers the pointer itself. One beside words keeps still.
        let lift = if self.icon_only && !self.disabled { 1.1 } else { 1.0 };
        let glyph = |which: Icon, size: f32| {
            icon(which, size).color(icon_ink).group_color(look.hover_ink).group_scale(lift)
        };

        let mut button = row()
            .h(shape.height)
            .gap(shape.gap)
            .center()
            .radius(if self.pill { shape.height / 2.0 } else { shape.radius })
            .fill(if on { app.colors.accent_soft() } else { look.fill })
            .hover_group()
            .role("button")
            .focusable(true)
            .press_on_return()
            .label(self.label.clone())
            .disabled(self.disabled || self.busy);
        if look.border.a > 0.0 {
            button = button.border(1.0, look.border);
        }
        if self.disabled {
            button = button.opacity(0.64);
        }
        if !self.disabled && !self.busy {
            button = button
                .hover_fill(if on { app.colors.accent_soft() } else { look.hover })
                .press_scale(if self.icon_only { 0.9 } else { 0.96 });
        }
        button = button.focus_ring(1.5, -1.5, app.colors.focus);
        let lead = if self.busy {
            Some(glyph(Icon::LoaderCircle, shape.icon).key("busy"))
        } else {
            self.lead_el.or_else(|| self.lead.map(|lead| glyph(lead, shape.icon).key("lead")))
        };
        if self.icon_only {
            button = button.w(shape.height);
            // One icon replacing another in place, such as copy turning into a check.
            let name =
                if self.busy { "busy" } else { self.lead.map_or("lead", |i| i.glyph().name) };
            button = button.children(lead.map(|el| el.key(name)));
        } else {
            button = button.px(shape.padding).children(lead).child(
                text(self.label)
                    .key("label")
                    .font(shape.font)
                    .color(ink)
                    .group_color(look.hover_ink)
                    .truncate()
                    .shrink(),
            );
        }
        button = button.children(self.trail_el);
        if let Some(trail) = self.trail {
            let trail = glyph(trail, (shape.icon - 2.0).max(10.0));
            button = button.child(trail.key("trail"));
        }
        if self.fill_width {
            button = button.w_full();
        }
        if let Some(pressed) = self.pressed {
            button = button.checked(pressed);
        }
        if let Some(expanded) = self.expanded {
            button = button.expanded(expanded);
        }
        if let Some(tip) = self.tooltip {
            button = button.help(tip).help_side(self.side);
            if let Some(keys) = self.shortcut {
                button = button.help_keys(split_keys(&keys));
            }
        }
        if self.autofocus {
            button = button.autofocus();
        }
        if let Some(key) = self.key {
            button = button.key(key);
        }
        if let Some(press) = self.on_press.filter(|_| !self.disabled && !self.busy) {
            button = button.on_press(move |app: &mut App, tx: &mut Tx| press(app, tx));
        }
        button
    }
}

/// Text that acts like a button: underlined on hover, no box around it.
pub fn text_button(
    app: &App,
    key: impl Into<String>,
    label: impl Into<String>,
    press: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    let c = &app.colors;
    let label = label.into();
    row()
        .key(key.into())
        .hover_group()
        .role("button")
        .label(label.clone())
        .focusable(true)
        .press_on_return()
        .radius(3.0)
        .focus_ring(1.5, 0.0, c.focus)
        .child(text(label).font(font::SMALL_MEDIUM).color(c.text_muted).group_color(c.text))
        .on_press(press)
}

/// The chevron of a row that opens in place. It turns as `open` changes.
pub fn disclosure_chevron(app: &App, open: bool, size: f32) -> El {
    let turn = if open { 0.0 } else { -std::f32::consts::FRAC_PI_2 };
    icon(Icon::ChevronDown, size)
        .color(app.colors.text_faint)
        .rotate(turn)
        .rotate_motion(motion::CONTROL)
}
