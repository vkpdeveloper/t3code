use std::time::Duration;

use rune::{El, Tx, col};
use rune_kit::Placement;
use rune_kit::headless::FloatingPlacement;
use t3_core::App;

use crate::actions::after;
use crate::menu::surface;
use crate::motion;
use crate::state::{Ui, close, gather, is_open, show, toggle};

/// A small panel beside its trigger, holding anything. It opens on press, closes with Escape or a
/// press outside, and gives focus back.
///
/// ```ignore
/// Popover::new("filters").placement(Placement::BottomEnd).width(280.0).build(app, trigger, || {
///     filters(app)
/// })
/// ```
#[must_use]
pub struct Popover {
    key: String,
    label: Option<String>,
    placement: Placement,
    padding: f32,
    width: Option<f32>,
    gap: f32,
}

impl Popover {
    pub fn new(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: None,
            placement: Placement::BottomStart,
            padding: 16.0,
            width: None,
            gap: 4.0,
        }
    }

    /// Read aloud when it opens.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn placement(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    /// 16 unless set.
    pub fn padding(mut self, padding: f32) -> Self {
        self.padding = padding;
        self
    }

    /// As wide as its content unless set.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Returns the trigger. `content` runs only while it is open.
    pub fn build(self, app: &App, trigger: El, content: impl FnOnce() -> El) -> El {
        let trigger_key = format!("{}-trigger", self.key);
        let open = is_open(app, &self.key);
        if open {
            self.draw(app, &trigger_key, content);
        }
        let key = self.key;
        trigger
            .key(trigger_key)
            .expanded(open)
            .on_press(move |app: &mut App, tx: &mut Tx| toggle(app, tx, &key))
    }

    /// Draws it beside any keyed element, for one opened with [`crate::open`] instead of a press.
    pub fn build_beside(self, app: &App, anchor_key: &str, content: impl FnOnce() -> El) {
        if is_open(app, &self.key) {
            self.draw(app, anchor_key, content);
        }
    }

    fn draw(&self, app: &App, anchor: &str, content: impl FnOnce() -> El) {
        let (content, inner) = gather(app, content);
        let key = self.key.clone();
        let mut panel = surface(app, col(), 12.0)
            .key(format!("{}-popover", self.key))
            .role("dialog")
            .label(self.label.clone().unwrap_or_default())
            .padding(self.padding)
            .min_h(0.0)
            .child(content)
            .modal_tx(true, move |app: &mut App, tx: &mut Tx| close(app, tx, &key))
            .focus_return(anchor);
        if let Some(width) = self.width {
            panel = panel.w(width);
        }
        let panel = FloatingPlacement::new(self.placement)
            .gap(self.gap)
            .apply(panel, anchor)
            .transition(motion::from_trigger(self.placement));
        show(app, inner, |layer| layer.push(panel));
    }
}

/// Details that open once the pointer rests on `trigger` and stay while it moves onto them.
/// `content` runs only while open. The trigger answers to the key `"{key}-trigger"`.
pub fn hover_card(
    app: &App,
    key: &str,
    trigger: El,
    placement: Placement,
    content: impl FnOnce() -> El,
) -> El {
    let trigger_key = format!("{key}-trigger");
    let hovers = |part: El| {
        let key = key.to_owned();
        part.on_hover_change(move |app: &mut App, over, tx: &mut Tx| hover(app, &key, over, tx))
    };
    if app.get::<Ui>().hover_card.as_deref() == Some(key) {
        let (content, inner) = gather(app, content);
        let panel =
            surface(app, col(), 12.0).key(format!("{key}-card")).padding(12.0).child(content);
        let panel = FloatingPlacement::new(placement)
            .gap(6.0)
            .apply(hovers(panel), trigger_key.as_str())
            .transition(motion::from_trigger(placement));
        show(app, inner, |layer| layer.push(panel));
    }
    hovers(trigger.key(trigger_key))
}

/// Opens after a rest, and closes late enough for the pointer to cross from trigger to card.
fn hover(app: &mut App, key: &str, over: bool, tx: &mut Tx) {
    let ui = app.get_mut::<Ui>();
    if over {
        ui.hovering = Some(key.to_owned());
        // With one card already open, the next opens at once.
        if ui.hover_card.is_some() {
            ui.hover_card = Some(key.to_owned());
            tx.animated();
            return;
        }
    } else if ui.hovering.as_deref() == Some(key) {
        ui.hovering = None;
    }
    let key = key.to_owned();
    after(app, Duration::from_millis(if over { 400 } else { 150 }), move |app, tx| {
        let ui = app.get_mut::<Ui>();
        let still = ui.hovering.as_ref() == Some(&key);
        if over && still {
            ui.hover_card = Some(key);
        } else if !over && !still && ui.hover_card.as_ref() == Some(&key) {
            ui.hover_card = None;
        }
        tx.animated();
    });
}
